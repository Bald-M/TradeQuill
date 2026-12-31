//! s70c：交给内置 Agent 的选品任务。
//!
//! 四个类目任务各有一次本机采集记录，商品和数字相同，规则要用的指标齐全。参数与 s70b 相同。
//! 另有一个任务和个人业务资料带标记，用来核对发出的内容里没有它们。

use super::super::{chosen, logged, snapshot, StepError};
use super::s70b::{self, add_task, call, Outcome};
use amazon_ops::{candidates, evidence, params, suggestions, tasks, Actor};
use chrono::{Days, Local};
use rusqlite::{params_from_iter, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Cursor, ErrorKind, Read},
    path::Path,
};

const CATEGORIES: [&str; 4] = ["300", "301", "302", "303"];
/// 不交给内置 Agent 的任务，名称较长。
const OTHER: &str = "SAMPLE-OTHER 带盖可折叠收纳盒 大号三件套 客厅卧室办公室通用";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "后台任务的数据准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    let open = || crate::storage::open(dir.to_path_buf());
    match step.split_once('-').unwrap_or((step, "")) {
        ("base", _) => base(&mut open()?).map(|()| None),
        // 再加这么多个任务，看板变长。
        ("crowd", count) => {
            let mut db = open()?;
            for number in 0..count.parse::<u32>()? {
                add_task(
                    &mut db,
                    "keyword",
                    &format!("SAMPLE-CROWD {count}-{number}"),
                )?;
            }
            Ok(None)
        }
        // 外部 Agent 领取这个任务，马上放回。返回它看到的阶段。
        ("claim", number) => claim(&mut open()?, number).map(Some),
        // 让正在进行的领取超过十五分钟没有续租，用来模拟电脑休眠。返回改了几条。
        ("expire", _) => {
            let changed = open()?.execute(
                "UPDATE ops_task_runs SET updated_at = '2026-01-01T00:00:00.000Z'
                 WHERE outcome = 'running'",
                [],
            )?;
            Ok(Some(changed.to_string()))
        }
        // 这一家的单价到昨天为止，用来模拟确认框打开以后单价到期。返回改了几条。
        ("lapse", provider) => {
            let today = Local::now().date_naive();
            let changed = open()?.execute(
                "UPDATE ops_params SET effective_from = ?1, effective_to = ?2
                 WHERE table_name = 'model.price' AND param_key LIKE ?3 || '/%'",
                params_from_iter([
                    (today - Days::new(7)).to_string(),
                    today.to_string(),
                    provider.to_owned(),
                ]),
            )?;
            Ok(Some(changed.to_string()))
        }
        // numbers-300 读当前的库，numbers-300-<名> 读 keep-<名> 留下的副本。
        ("numbers", rest) => {
            let (number, db) = match rest.split_once('-') {
                Some((number, name)) => (number, Connection::open(snapshot::kept(dir, name))?),
                None => (rest, open()?),
            };
            Ok(Some(numbers(&db, number)?.to_string()))
        }
        ("leaks", _) => {
            let files = chosen().map_err(|error| format!("{error:?}"))?;
            let files = files.parent().ok_or("没有放备份的目录。")?;
            Ok(Some(json!(leaks(&[dir, files])?).to_string()))
        }
        _ => Err("没有这个步骤。".into()),
    }
}

fn category(number: &str) -> String {
    format!("100:200:{number}")
}

fn base(db: &mut Connection) -> Outcome<()> {
    s70b::save(db, s70b::tables()?)?;
    for number in CATEGORIES {
        let value = category(number);
        let task = add_task(db, "category", &value)?;
        collected(
            db,
            &task,
            json!({ "marketplace": "US", "categoryId": value }),
            "合成样品：轻便挂钩",
        )?;
    }
    let task = add_task(db, "keyword", OTHER)?;
    let title = "SAMPLE-OTHER 另一个任务的商品";
    collected(
        db,
        &task,
        json!({ "marketplace": "US", "keyword": OTHER }),
        title,
    )?;
    Ok(db.execute_batch(s70b::PRIVATE)?)
}

/// 一次本机已有的商品列表查询。
fn collected(db: &mut Connection, task: &str, arguments: Value, title: &str) -> Outcome<()> {
    let item = json!({
        "asin": "B0TEST0001", "title": title, "price": "12.39", "monthlyUnits": 800,
        "weightG": "120.5", "lengthCm": "18", "widthCm": "12", "heightCm": "2",
        "top100MonthlyUnits": 40123, "rank5MonthlyUnits": 1000,
        "listingTop3Units": 300, "listingTop100Units": 1000,
        "brandTop3Units": 310, "brandTop100Units": 1000,
        "sellerTop3Units": 320, "sellerTop100Units": 1000,
        "coreKeywordCpcUsd": "0.61",
        "amazonRetailTop5": 0, "amazonBasicsInHead": 0, "vcInHead": 0,
    });
    let input = evidence::NewEvidence {
        task_id: Some(task.into()),
        source: "sellersprite".into(),
        tool: "asin_list".into(),
        arguments,
        response: json!({ "items": [item] }).to_string(),
        device: "fixture".into(),
        quota_used: 0,
    };
    evidence::record(db, &Actor::Platform, input)?;
    Ok(())
}

fn task(db: &Connection, number: &str) -> Outcome<String> {
    let value = category(number);
    let found = db
        .query_row(
            "SELECT uid FROM ops_tasks WHERE json_extract(input, '$.value') = ?1 AND deleted = 0",
            [&value],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.ok_or_else(|| format!("没有任务 {value}。"))?)
}

fn claim(db: &mut Connection, number: &str) -> Outcome<String> {
    let task = task(db, number)?;
    let claimed = call(db, "task_claim", json!({ "taskId": task }))?;
    let lease = claimed["leaseId"].as_str().ok_or("没有领取到任务。")?;
    tasks::finish_run(db, &Actor::Agent("a1".into()), lease, 0, None)?;
    Ok(claimed["stage"].as_str().unwrap_or_default().to_owned())
}

/// 平台保存的候选、指标、报告草稿和成本段引用的试算，去掉每次运行各自生成的编号和时间。
fn numbers(db: &Connection, number: &str) -> Outcome<Value> {
    let task = task(db, number)?;
    let candidates = candidates::list(db, &task)?;
    let candidates = candidates.iter().map(|candidate| {
        let metrics: BTreeMap<_, _> = candidate
            .metrics
            .iter()
            .map(|metric| (&metric.name, [&metric.value, &metric.unit]))
            .collect();
        json!({ "asin": candidate.asin, "metrics": metrics })
    });
    let candidates: Vec<_> = candidates.collect();
    let drafts: Vec<_> = suggestions::list(db)?
        .into_iter()
        .filter(|draft| draft.task_id.as_ref() == Some(&task))
        .collect();
    let cost = drafts
        .iter()
        .find(|draft| draft.params["section"] == "cost")
        .and_then(|draft| draft.basis.calculations.first())
        .map(|id| params::get_calculation(db, id))
        .transpose()?
        .map(|cost| {
            json!({ "kind": cost.kind, "asOf": cost.as_of, "output": cost.output,
                "breakdown": cost.breakdown, "params": cost.param_refs })
        });
    let drafts: BTreeMap<_, _> = drafts
        .iter()
        .map(|draft| {
            let section = draft.params["section"].as_str().unwrap_or_default();
            (section, &draft.status)
        })
        .collect();
    Ok(json!({ "candidates": candidates, "cost": cost, "drafts": drafts }))
}

/// 这两个目录里哪些文件含有补充资料、模型写的文字和密钥。
/// 验收自己写的模型脚本和请求记录也会列出，用来确认查得到。
fn leaks(roots: &[&Path]) -> Outcome<BTreeMap<&'static str, BTreeSet<String>>> {
    let markers = [
        ("notes", "SAMPLE-NOTES"),
        ("words", "SAMPLE-WORDS"),
        ("key", "qa-synthetic-key"),
    ];
    let mut found: BTreeMap<_, _> = markers.map(|(name, _)| (name, BTreeSet::new())).into();
    let mut folders: Vec<_> = roots.iter().map(|root| root.to_path_buf()).collect();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let name = name.into_owned();
            if path.is_dir() {
                // 浏览器组件自己的目录，不是应用数据。
                if !name.starts_with("webview") {
                    folders.push(path);
                }
                continue;
            }
            for bytes in contents(&path)? {
                let text = String::from_utf8_lossy(&bytes);
                for (marker, word) in markers {
                    // 同时查 UTF-8 和 UTF-16。
                    let wide: String = word.chars().flat_map(|c| [c, '\0']).collect();
                    if text.contains(word) || text.contains(&wide) {
                        found.entry(marker).or_default().insert(name.clone());
                    }
                }
            }
        }
    }
    Ok(found)
}

/// 文件内容。备份是压缩包，再加上里面每个文件的内容。
fn contents(path: &Path) -> Outcome<Vec<Vec<u8>>> {
    // 锁文件和 SQLite 的共享内存里没有内容，Windows 上被锁住时读不了。
    let name = path.to_string_lossy();
    if name.ends_with(".lock") || name.ends_with("-shm") {
        return Ok(Vec::new());
    }
    let bytes = match fs::read(path) {
        // 数据库的临时日志随时会删掉。
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        read => read?,
    };
    let mut all = Vec::new();
    if bytes.starts_with(b"PK") {
        let mut archive = zip::ZipArchive::new(Cursor::new(&bytes))?;
        for index in 0..archive.len() {
            let mut entry = Vec::new();
            archive.by_index(index)?.read_to_end(&mut entry)?;
            all.push(entry);
        }
    }
    all.push(bytes);
    Ok(all)
}
