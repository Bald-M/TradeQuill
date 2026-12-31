//! s70b：附带任务资料的对话。
//!
//! 任务、候选、证据、指标和参数都由产品自己的函数写入，参数和 ai/agent/provenance/tests.rs 的相同。
//! 两个候选共用一条类目列表证据，个人业务资料带标记，用来核对发出的内容里没有另一个商品和它们。
//! 第二个候选没有采购价和成本方案，算不出成本；它有一条要判定的风险和一项可以放行的门槛。

use super::super::{chosen, connect, logged, StepError, DATABASES};
use amazon_ops::{
    evidence, params, tasks,
    tools::{Caller, TOOLS},
    Actor,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{collections::BTreeMap, error::Error, fs, path::Path};

pub(super) type Outcome<T> = Result<T, Box<dyn Error>>;
/// 参数表：表名、键、值。
pub(super) type Tables = BTreeMap<String, BTreeMap<String, Value>>;

const CATEGORY: &str = "100:200:300";
/// 名称较长，用来看各处会不会截断或溢出。没有候选。
const KEYWORD: &str = "带盖可折叠收纳盒 大号三件套 客厅卧室办公室通用 附收纳袋";
pub(super) const PRIVATE: &str = "
  INSERT INTO customers(name,company,email,phone,country,source,notes)
    VALUES('SAMPLE-CUSTOMER','SAMPLE-COMPANY','','','US','','');
  INSERT INTO inquiries(customer_id,received_on,content,source,country,products_json,stage)
    VALUES(1,'2026-12-01','SAMPLE-INQUIRY','','US','[]','new');
  INSERT INTO quote_records(customer_id,quoted_on,content,amount_minor,currency,notes)
    VALUES(1,'2026-12-01','SAMPLE-QUOTE',1,'USD','');
  INSERT INTO samples(customer_id,product,quantity,requested_on,current_stage)
    VALUES(1,'SAMPLE-GOODS',1,'2026-12-01','requested');
";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "附带资料的对话数据准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    let open = || connect(dir, DATABASES[0]).map_err(|error| format!("{error:?}"));
    match step {
        "base" => base(&mut crate::storage::open(dir.to_path_buf())?, tables()?)?,
        // 应用里没有删除任务的入口。
        "gone" => {
            let changed = open()?.execute(
                "UPDATE ops_tasks SET deleted = 1, version = version + 1
                 WHERE title LIKE '%' || ?1 AND deleted = 0",
                [CATEGORY],
            )?;
            if changed != 1 {
                return Err(format!("应当删除一个任务，实际有 {changed} 个。").into());
            }
        }
        // 把当前业务库存成一份单独的文件，供「加载数据库文件」选中，见步骤 import。
        "export" => {
            let target = chosen()
                .map_err(|error| format!("{error:?}"))?
                .with_extension("sqlite3");
            if target.is_file() {
                fs::remove_file(&target)?;
            }
            open()?.execute("VACUUM INTO ?1", [target.to_string_lossy()])?;
        }
        _ => return Err("没有这个步骤。".into()),
    }
    Ok(None)
}

pub(super) fn base(db: &mut Connection, tables: Tables) -> Outcome<()> {
    save(db, tables)?;
    let task = add_task(db, "category", CATEGORY)?;
    add_task(db, "keyword", KEYWORD)?;
    let evidence = listing(db, &task)?;

    let lease = call(db, "task_claim", json!({ "taskId": task }))?["leaseId"].take();
    let submitted = call(
        db,
        "candidates_submit",
        json!({ "taskId": task, "leaseId": lease, "items": [
            { "asin": "B0TEST0001", "evidenceId": evidence },
            { "asin": "B0TEST0002", "evidenceId": evidence,
              "risks": [{ "code": "strong_seasonality", "note": "合成风险备注乙" }] },
        ] }),
    )?;
    call(
        db,
        "price_1688_submit",
        json!({ "taskId": task, "leaseId": lease, "candidateId": submitted["candidateIds"][0],
            "evidenceId": evidence, "url": "https://detail.1688.com/offer/123.html",
            "moq": 10, "priceCny": "7" }),
    )?;
    let lease = lease.as_str().ok_or("没有领取到任务。")?;
    tasks::finish_run(db, &Actor::Agent("a1".into()), lease, 0, None)?;
    Ok(db.execute_batch(PRIVATE)?)
}

/// 筛选规则和成本参数。B0TEST0001 有确认的成本方案，可以试算。
pub(super) fn tables() -> Outcome<Tables> {
    let mut tables: Tables =
        serde_json::from_str(include_str!("../../agents/tests/selection.json"))?;
    let costs: Tables = serde_json::from_str(include_str!(
        "../../../amazon-ops/src/tests/fixtures/agent_cost.json"
    ))?;
    tables.extend(costs);
    let rules = tables.entry("screen_rule".into()).or_default();
    let levels = json!({ "P2": ["strong_seasonality"] });
    rules.insert("risk_levels".into(), levels);
    Ok(tables)
}

/// 由负责人录入并生效。
pub(super) fn save(db: &mut Connection, tables: Tables) -> Outcome<()> {
    for (table, entries) in tables {
        for (key, value) in entries {
            let content = match value.as_str() {
                Some(text) if key != "season" => params::Content::Number(text.into()),
                _ => params::Content::Json(value),
            };
            let input = params::ParamInput {
                id: None,
                version: 1,
                table: table.clone(),
                key,
                content,
                effective_from: "2026-01-01".into(),
                effective_to: None,
                status: params::Status::Active,
                document: Some("合成样本".into()),
            };
            params::save(db, &Actor::local_human(), input)?;
        }
    }
    Ok(())
}

/// 标题由平台按来源和值生成，如“类目节点：100:200:300”。
pub(super) fn add_task(db: &mut Connection, source: &str, value: &str) -> Outcome<String> {
    let input = tasks::NewTask {
        module: tasks::Module::Selection,
        title: String::new(),
        input: json!({ "source": source, "value": value }),
        assignee: None,
        agent: None,
    };
    Ok(tasks::create(db, &Actor::local_human(), input)?.id)
}

/// 一次类目列表查询，里面有两个商品。
fn listing(db: &mut Connection, task: &str) -> Outcome<String> {
    let input = evidence::NewEvidence {
        task_id: Some(task.into()),
        source: "sellersprite".into(),
        tool: "asin_list".into(),
        arguments: json!({ "marketplace": "US", "categoryId": CATEGORY }),
        response: json!({ "items": [
            { "asin": "B0TEST0001", "title": "合成样品甲 折叠收纳盒", "price": "12.39",
              "monthlyUnits": 800, "weightG": "120.5", "lengthCm": "18", "widthCm": "12",
              "heightCm": "2", "rating": "4.6", "bsr": 123, "top100MonthlyUnits": 40123,
              "rank5MonthlyUnits": 1000 },
            { "asin": "B0TEST0002", "title": "合成样品乙 带盖可折叠收纳盒三件套 适合客厅卧室与办公室",
              "price": "23.79", "monthlyUnits": 650, "weightG": "431.5", "lengthCm": "28",
              "widthCm": "19", "heightCm": "7", "rating": "4.3", "bsr": 457,
              "coreKeywordCpcUsd": "4", "top100MonthlyUnits": 40123, "rank5MonthlyUnits": 1000 },
        ] })
        .to_string(),
        device: "fixture".into(),
        quota_used: 0,
    };
    Ok(evidence::record(db, &Actor::Platform, input)?)
}

/// 以外部 Agent 的身份调用平台工具。
pub(super) fn call(db: &mut Connection, name: &str, arguments: Value) -> Outcome<Value> {
    let caller = Caller {
        id: "a1".into(),
        unique_name: None,
        can_submit: true,
    };
    let tool = TOOLS
        .iter()
        .find(|tool| tool.name == name)
        .ok_or("没有这个工具。")?;
    tool.call(db, &caller, arguments)
        .map_err(|error| format!("{name}：{}", error.message).into())
}
