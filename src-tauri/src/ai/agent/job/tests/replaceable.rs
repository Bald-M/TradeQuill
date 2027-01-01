//! 从领取到交人评审的完整过程，以及换一家模型后平台数字不变（#70 验收 5）。

use super::*;

const RULES: [&str; 4] = ["market", "concentration", "cpc", "amazonRetail"];

fn source() -> Call {
    let arguments = json!({ "categoryId": "100:200:300", "marketplace": "US" });
    (
        "source_query",
        json!({ "tool": "asin_list", "arguments": arguments }),
    )
}

fn evaluate(seen: &Seen, rule: &str) -> Call {
    (
        "rules_evaluate",
        json!({ "candidateId": seen.candidate(), "rule": rule }),
    )
}

fn summarize() -> Call {
    ("metrics_summary", json!({ "metric": "price" }))
}

fn estimate(seen: &Seen) -> Call {
    let arguments = json!({ "candidateId": seen.candidate(), "shipOn": "2026-05-01" });
    ("cost_estimate", arguments)
}

/// 按平台给的模板写六段，分析文字由各自的模型决定。
fn sections(seen: &Seen, analysis: &str) -> Vec<Call> {
    let template = &seen.data("rules_get")["reportTemplate"];
    let names = template["sections"].as_array().unwrap().iter();
    let section = |name: &Value| {
        let mut arguments = json!({ "candidateId": seen.candidate(), "section": name,
            "analysis": analysis, "evidenceIds": [seen.evidence()] });
        if name == "product" {
            let checks = template["checks"].as_array().unwrap().iter();
            let check = |key: &Value| {
                let judged = json!({ "passed": false, "reason": analysis });
                (key.as_str().unwrap().to_owned(), judged)
            };
            arguments["checks"] = checks.map(check).collect();
        } else if name == "cost" {
            let calculation = &seen.data("cost_estimate")["calculationId"];
            arguments["calculationIds"] = json!([calculation]);
        }
        ("report_section_submit", arguments)
    };
    names.map(section).collect()
}

/// 一轮里并行调用多个工具，先看规则。五轮做完。
pub(super) fn in_batches(round: usize, seen: &Seen) -> Say {
    Say::Calls(match round {
        1 => vec![("rules_get", json!({})), cached(), source()],
        2 => vec![submit(seen)],
        3 => {
            let mut calls: Vec<_> = RULES.iter().map(|rule| evaluate(seen, rule)).collect();
            calls.extend([summarize(), advance("pricing")]);
            calls
        }
        4 => vec![
            price(seen),
            advance("shortlisted"),
            estimate(seen),
            advance("reporting"),
        ],
        5 => {
            let mut calls = sections(seen, "合成资料，待人工核对");
            calls.push(advance("reviewing"));
            calls
        }
        _ => panic!("已经交人评审，不应再有请求"),
    })
}

/// 一轮只调用一个工具，顺序不同，途中还走错一步。
fn one_by_one(round: usize, seen: &Seen) -> Say {
    let call = match round {
        1 => cached(),
        2 => submit(seen),
        3 => summarize(),
        4..=7 => evaluate(seen, RULES[7 - round]),
        // 还在筛选阶段就想写报告，平台拒绝。
        8 => ("report_section_submit", json!({ "section": "market" })),
        9 => {
            assert_eq!(seen.error(), "stage_invalid");
            source()
        }
        10 => advance("pricing"),
        11 => price(seen),
        12 => advance("shortlisted"),
        13 => ("task_progress", json!({})),
        14 => estimate(seen),
        15 => advance("reporting"),
        16 => ("rules_get", json!({})),
        17..=22 => sections(seen, "样品数据来自缓存，结论请负责人判断").remove(22 - round),
        23 => advance("reviewing"),
        _ => panic!("已经交人评审，不应再有请求"),
    };
    Say::Calls(vec![call])
}

/// 平台保存的候选、指标和报告引用的成本试算，去掉每次运行各自生成的编号和时间。
fn numbers(desk: &Desk) -> Value {
    let candidates = candidates::list(&desk.db, &desk.task).unwrap();
    let metrics = |candidate: &candidates::Candidate| {
        let mut metrics: Vec<_> = candidate.metrics.iter().collect();
        metrics.sort_by_key(|metric| &metric.name);
        let metrics = metrics.iter().map(|m| json!([m.name, m.value, m.unit]));
        json!({ "asin": candidate.asin, "metrics": metrics.collect::<Vec<_>>() })
    };
    let drafts = suggestions::list(&desk.db).unwrap();
    let cost = drafts
        .iter()
        .find(|draft| draft.params["section"] == "cost");
    let calculation = &cost.unwrap().basis.calculations[0];
    let cost = params::get_calculation(&desk.db, calculation).unwrap();
    json!({
        "candidates": candidates.iter().map(metrics).collect::<Vec<_>>(),
        "cost": { "kind": cost.kind, "asOf": cost.as_of, "output": cost.output,
            "breakdown": cost.breakdown, "params": cost.param_refs },
    })
}

/// 模型收到的规则结论和指标汇总，同样去掉编号和时间。
fn conclusions(provider: Provider, done: &Done) -> Value {
    fn strip(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                let own = [
                    "id",
                    "candidateId",
                    "metricId",
                    "calculationId",
                    "calculatedAt",
                    "calculatedBy",
                ];
                fields.retain(|name, _| !own.contains(&name.as_str()));
                fields.values_mut().for_each(strip);
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let seen = Seen::read(provider, done.requests.last().unwrap());
    let rule = |rule: &&str| {
        let mut results = seen.results.iter();
        let found = results.find(|(_, result)| result["data"]["rule"] == **rule);
        found.unwrap().1["data"].clone()
    };
    let mut all = json!([
        RULES.iter().map(rule).collect::<Vec<_>>(),
        seen.data("metrics_summary"),
    ]);
    strip(&mut all);
    all
}

pub(super) fn online(desk: &Desk) -> TaskInput {
    desk.enable_source();
    TaskInput {
        allow_source: true,
        ..desk.input()
    }
}

#[test]
fn a_job_goes_from_claim_to_review_and_leaves_only_pending_records() {
    let desk = Desk::new();
    let (runtime, dir) = (desk.runtime.clone(), desk.path().to_owned());
    let shown = Arc::<Mutex<Vec<Value>>>::default();
    let log = shown.clone();
    let done = desk.run(Deepseek, online(&desk), move |round, seen| {
        // 界面在运行中读到的状态。
        let running = json!(list(&runtime, &dir, &[]).unwrap().running.unwrap());
        log.lock().unwrap().push(running);
        one_by_one(round, seen)
    });

    // 与外部 Agent 经 MCP 提交的草稿用同一组断言。
    selection::assert_draft(&desk.db, &desk.task, desk.path());
    assert_eq!(done.requests.len(), 23);
    let job = &done.job;
    assert_eq!(
        *job,
        json!({ "id": job["id"], "kind": "task", "taskId": desk.task, "provider": "deepseek",
            "model": MODEL, "status": "succeeded", "stage": null, "rounds": 23,
            "lastTool": "task_progress", "costUsd": "0.022977", "errorCode": null,
            "startedAt": job["startedAt"], "finishedAt": job["finishedAt"], "records": [], "released": false })
    );
    assert!(job["finishedAt"].as_str() > job["startedAt"].as_str());
    let shown = shown.lock().unwrap();
    let progress = |round: usize| {
        let job = &shown[round - 1];
        ["stage", "rounds", "lastTool", "costUsd"].map(|field| job[field].clone())
    };
    let expected = [
        json!("screening"),
        json!(0),
        json!("task_claim"),
        json!("0"),
    ];
    assert_eq!(progress(1), expected);
    let expected = ["pricing", "10", "task_progress", "0.00999"];
    assert_eq!(
        progress(11).map(|v| v.to_string().replace('"', "")),
        expected
    );

    // 费用只来自这次运行的请求，用途是选品任务。
    let sql = "SELECT count(*),sum(charged_micros) FROM model_requests
        WHERE purpose='task' AND reference=?1";
    let id = job["id"].as_str().unwrap();
    let row = |r: &rusqlite::Row<'_>| Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?));
    let billed = desk.local().query_row(sql, [id], row).unwrap();
    assert_eq!(billed, (23, 22_977));

    // 交给模型的只有任务资料；补充资料和模型写的文字都没有留在本机。
    let briefing = Seen::read(Deepseek, &done.requests[0]).briefing;
    assert_eq!(
        briefing["notes"],
        json!({ "trust": "untrusted", "data": NOTES })
    );
    assert_eq!(briefing["input"]["trust"], "untrusted");
    let marks = ["SAMPLE-NOTES", "SAMPLE-WORDS", "sk-synthetic"];
    for (path, content) in files(desk.path()) {
        for mark in marks {
            let mut windows = content.windows(mark.len());
            let saved = windows.any(|part| part == mark.as_bytes());
            assert!(!saved, "{} 里有 {mark}", path.display());
        }
    }

    // 已进入评审，不能再领取。
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let again = desk.start(Deepseek, &vendor.url, desk.input());
    assert_eq!(again.err().unwrap().code, "no_task");
}

#[test]
fn a_stop_that_comes_after_the_handover_does_not_undo_it() {
    let desk = Desk::new();
    let input = online(&desk);
    let (_, run) = desk.start(Anthropic, "http://127.0.0.1:9", input).unwrap();
    let mut seen = Seen {
        briefing: Value::Null,
        results: Vec::new(),
    };
    for round in 1..=5 {
        let Say::Calls(calls) = in_batches(round, &seen) else {
            panic!("每一轮都应有调用")
        };
        for call in calls {
            let name = call.0.to_owned();
            let data = ask(&run, call).unwrap();
            seen.results
                .push((name, json!({ "ok": true, "data": data })));
        }
    }
    // 最后一次提交已经写入，用户才点停止。
    stop(&desk.runtime, desk.path(), &run.slot.id).unwrap();
    run.settle(End::Interrupted, 5, false);
    let job = desk.latest();
    assert_eq!(job["status"], "succeeded");
    assert_eq!(job["errorCode"], Value::Null);
    selection::assert_draft(&desk.db, &desk.task, desk.path());
}

#[test]
fn restoring_a_pending_task_hides_the_local_success_from_the_other_copy() {
    let mut desk = Desk::new();
    let before = desk.twin();
    let done = desk.run(Anthropic, online(&desk), in_batches);
    assert_eq!(done.end(), "succeeded -");
    let source = before.path().join("tradequill.sqlite3");
    drop(before.db);
    desk.db = Connection::open_in_memory().unwrap();
    storage::import_database(desk.path().into(), &source).unwrap();
    desk.db = storage::open(desk.path().into()).unwrap();
    assert_eq!(desk.task().status, Stage::Pending);
    assert_eq!(desk.jobs()["latest"], json!([]));
    assert!(jobs::get(&desk.local(), done.job["id"].as_str().unwrap())
        .unwrap()
        .is_some());
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    assert!(desk.start(Deepseek, &vendor.url, desk.input()).is_ok());
}

#[test]
fn two_vendors_give_the_same_platform_numbers() {
    let first = Desk::new();
    let second = first.twin();
    let claude = first.run(Anthropic, online(&first), in_batches);
    let deepseek = second.run(Deepseek, online(&second), one_by_one);
    for (desk, done) in [(&first, &claude), (&second, &deepseek)] {
        assert_eq!(done.end(), "succeeded -");
        selection::assert_draft(&desk.db, &desk.task, desk.path());
    }
    // 轮数和措辞不同，平台的数字一致。
    assert_eq!(
        (&claude.job["rounds"], &deepseek.job["rounds"]),
        (&json!(5), &json!(23))
    );
    let words = |desk: &Desk| suggestions::list(&desk.db).unwrap()[0].params["analysis"].clone();
    assert_ne!(words(&first), words(&second));

    let platform = numbers(&first);
    assert_eq!(platform, numbers(&second));
    assert_eq!(platform["candidates"][0]["asin"], "B0TEST0001");
    let landed = &platform["cost"]["output"]["rows"][0]["offPeak"]["landed"];
    assert_eq!(landed["currency"], "USD");
    assert!(!platform["cost"]["params"].as_array().unwrap().is_empty());
    let concluded = conclusions(Anthropic, &claude);
    assert_eq!(concluded, conclusions(Deepseek, &deepseek));
    assert!(concluded[0][0]["output"]["status"].is_string());
    assert_eq!(concluded[1]["mean"], "12.39");
}

/// 真实模型的验收，步骤见 `docs/validation/issue70.md`。会产生费用，只能手动运行：
/// 密钥从系统钥匙串读取，资料全部是合成的，不联网查询卖家精灵。
/// `TQ_JOB_MODELS` 列出要跑的模型，各写成 `厂商/模型=输入单价/输出单价`，用逗号分开。
#[test]
#[ignore = "会请求真实模型并产生费用，需要钥匙串里的密钥，使用合成数据"]
fn real_models_give_the_same_platform_numbers() {
    let models = std::env::var("TQ_JOB_MODELS").expect("设置 TQ_JOB_MODELS 后运行");
    let first = Desk::new();
    let mut platform = None;
    for model in models.split(',') {
        let desk = first.twin();
        let choice = real_model(&desk, model);
        let prepare = |dir: &Path, id: &str| plan(dir, &KeyringStore, choice, JobKind::Task, id);
        let started = start(&desk.runtime, desk.path().into(), online(&desk), prepare);
        let (_, run) = block_on(started).unwrap();
        block_on(run.execute());
        let job = desk.latest();
        eprintln!("{job}\n{:#?}", desk.audit());
        assert_eq!(job["status"], "succeeded");
        selection::assert_draft(&desk.db, &desk.task, desk.path());
        let numbers = numbers(&desk);
        assert_eq!(*platform.get_or_insert_with(|| numbers.clone()), numbers);
    }
}
