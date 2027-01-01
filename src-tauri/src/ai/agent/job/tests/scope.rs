//! 模型能调用什么：声明、阶段、任务和租约、采购价，以及续租。

use super::*;
use host::Outcome;

/// 已经领取、还没有请求模型的一次运行，直接代替模型调用工具。
pub(super) fn hold(desk: &Desk) -> Run {
    let input = desk.input();
    desk.start(Deepseek, "http://127.0.0.1:9", input).unwrap().1
}

#[track_caller]
fn refuse(run: &Run, call: Call, code: &str) {
    let shown = format!("{} {}", call.0, call.1);
    assert_eq!(ask(run, call).expect_err(&shown).code, code, "{shown}");
}

/// 提交合成候选，返回候选和证据的编号。
pub(super) fn screen(run: &Run, risks: Value) -> (Value, Value) {
    let evidence = ask(run, cached()).unwrap()["items"][0]["evidenceId"].take();
    let item = json!({ "asin": "B0TEST0001", "evidenceId": evidence, "risks": risks });
    let submitted = ask(run, ("candidates_submit", json!({ "items": [item] })));
    (submitted.unwrap()["candidateIds"][0].take(), evidence)
}

#[test]
fn tools_are_declared_without_the_parameters_the_platform_fills_in() {
    let names = |allow_source| -> Vec<_> {
        let declared = host::declarations(allow_source).into_iter();
        declared.map(|tool| tool.name).collect()
    };
    let tools = [
        "rules_get",
        "rules_evaluate",
        "quote_get",
        "cost_estimate",
        "data_query",
        "metrics_summary",
        "cache_lookup",
        "candidates_submit",
        "price_1688_submit",
        "report_section_submit",
        "task_progress",
        "task_fail",
    ];
    assert_eq!(names(false), tools);
    assert_eq!(names(true), [&tools[..], &["source_query"]].concat());
    for tool in host::declarations(true) {
        let schema = json!(tool.schema).to_string();
        for name in ["\"taskId\"", "\"leaseId\""] {
            assert!(!schema.contains(name), "{}：{schema}", tool.name);
        }
    }
}

#[test]
fn the_same_tools_and_rules_are_sent_in_every_round() {
    let desk = Desk::new();
    let done = desk.run(
        Anthropic,
        desk.input(),
        after_screening(|round, seen| match round {
            // 进入下一阶段时，新的说明书就在这次结果里。
            3 => {
                let playbook = &seen.data("task_progress")["playbook"];
                assert_eq!(playbook["goal"], "补录合成样品的采购价");
                Say::Calls(vec![price(seen)])
            }
            _ => Say::Done,
        }),
    );
    let same = |field: &str| {
        let mut requests = done.requests.iter();
        requests.all(|request| request[field] == done.requests[0][field])
    };
    assert_eq!(done.requests.len(), 4);
    assert!(same("tools") && same("system"));
    let declared = done.requests[0]["tools"].as_array().unwrap();
    assert_eq!(declared.len(), 12);
    let system = done.requests[0]["system"].as_str().unwrap();
    assert!(system.starts_with("提示词版本：selection-job-1"));
}

#[test]
fn the_task_and_lease_always_come_from_the_platform() {
    let mut desk = Desk::new();
    let run = hold(&desk);
    let other = tasks::NewTask {
        module: tasks::Module::Selection,
        title: String::new(),
        input: json!({ "source": "category", "value": "100:200:300" }),
        assignee: None,
        agent: None,
    };
    let other = tasks::create(&mut desk.db, &Actor::local_human(), other);
    let other = other.unwrap().id;
    let (candidate, evidence) = screen(&run, json!([]));

    // 写成别的任务和租约也没有用，写入的仍是这次的任务。
    let progress = json!({ "taskId": other, "leaseId": "SAMPLE-1", "to": "pricing" });
    ask(&run, ("task_progress", progress)).unwrap();
    assert_eq!(desk.task().status, Stage::Pricing);
    let stage = tasks::get(&desk.db, &other).unwrap().status;
    assert_eq!(stage, Stage::Pending);

    // 只能读取自己的任务和候选。
    let mut elsewhere = cached();
    elsewhere.1["taskId"] = json!(other);
    refuse(&run, elsewhere, "scope_denied");
    let stranger = json!({ "candidateId": "SAMPLE-1", "shipOn": "2026-05-01" });
    refuse(&run, ("cost_estimate", stranger), "scope_denied");
    let scope = json!({ "metric": "price", "scope": { "taskId": other } });
    refuse(&run, ("metrics_summary", scope), "scope_denied");
    let own = json!({ "metric": "price", "scope": { "candidateId": candidate } });
    ask(&run, ("metrics_summary", own)).unwrap();
    assert!(evidence.is_string());
}

#[test]
fn undeclared_tools_and_tools_of_another_stage_are_not_executed() {
    let desk = Desk::new();
    let run = hold(&desk);
    // 平台有这些工具，但没有声明给这次运行。
    for name in ["task_claim", "quote_draft_submit", "source_query"] {
        refuse(&run, (name, json!({})), "permission_denied");
    }
    refuse(&run, ("report_approve", json!({})), "unknown_tool");
    let section = json!({ "candidateId": "SAMPLE-1", "section": "market" });
    refuse(&run, ("report_section_submit", section), "stage_invalid");

    let (_, evidence) = screen(&run, json!([]));
    ask(&run, advance("pricing")).unwrap();
    // 进入补价阶段后，不能再提交候选。
    let item = json!({ "asin": "B0TEST0002", "evidenceId": evidence });
    let call = ("candidates_submit", json!({ "items": [item] }));
    refuse(&run, call, "stage_invalid");
    let candidates = candidates::list(&desk.db, &desk.task).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(
        desk.audit(),
        [
            "task_claim ok",
            "task_claim denied permission_denied",
            "quote_draft_submit denied permission_denied",
            "source_query denied permission_denied",
            "unknown error unknown_tool",
            "report_section_submit error stage_invalid",
            "cache_lookup ok",
            "candidates_submit ok",
            "task_progress ok",
            "candidates_submit error stage_invalid",
        ]
    );
}

#[test]
fn nothing_is_written_once_the_built_in_agent_is_disabled() {
    let desk = Desk::new();
    let run = hold(&desk);
    screen(&run, json!([]));
    disable(desk.path());
    refuse(&run, advance("pricing"), "AGENT_DISABLED");
    assert_eq!(desk.task().status, Stage::Screening);
    assert_eq!(run.host.outcome(), Some(Outcome::Disabled));
}

#[test]
fn a_queued_source_call_loses_its_grant_even_if_the_agent_is_re_enabled() {
    let desk = Desk::new();
    let run = hold(&desk);
    let identity = crate::ai::agent::host::job_identity(desk.path(), run.slot.revision).unwrap();
    let lock = crate::sources::access::query_lock(desk.path()).unwrap();
    block_on(async {
        let request = dispatch::call(
            run.dir.clone(),
            &identity,
            "source_query",
            serde_json::Map::new(),
        );
        tokio::pin!(request);
        tokio::select! {
            biased;
            _ = &mut request => panic!("尚未放开查询锁"),
            _ = std::future::ready(()) => {}
        }
        disable(desk.path());
        store::set_status(&desk.local(), &identity.ops.id, AgentStatus::Active).unwrap();
        drop(lock);
        assert_eq!(request.await.unwrap_err().code, "AGENT_DISABLED");
    });
    assert_eq!(
        desk.audit(),
        ["task_claim ok", "source_query denied AGENT_DISABLED"]
    );
}

#[test]
fn a_reason_to_stop_is_forgotten_once_the_task_moves_on() {
    let mut desk = Desk::new();
    let levels = rank_liquid(&mut desk.db, "P2", None);
    let run = hold(&desk);
    let risk = json!({ "code": "liquid_paste_powder", "note": "需核实包装内液体" });
    let (candidate, evidence) = screen(&run, json!([risk]));
    ask(&run, advance("pricing")).unwrap();
    let price = json!({ "candidateId": candidate, "evidenceId": evidence, "moq": 10,
        "url": "https://detail.1688.com/offer/123.html", "priceCny": "7" });
    ask(&run, ("price_1688_submit", price)).unwrap();
    refuse(&run, advance("shortlisted"), "human_review_required");
    assert_eq!(run.host.unfinished(), "HUMAN_REVIEW_REQUIRED");
    // 负责人把这类风险降级，任务可以往下走。之后再停下，就是别的原因了。
    rank_liquid(&mut desk.db, "P3", Some(levels));
    ask(&run, advance("shortlisted")).unwrap();
    assert_eq!(run.host.unfinished(), "NO_SUBMISSION");
}

#[test]
fn a_purchase_price_is_saved_only_when_it_is_in_the_notes() {
    let desk = Desk::new();
    let run = hold(&desk);
    let (candidate, evidence) = screen(&run, json!([]));
    ask(&run, advance("pricing")).unwrap();
    let price = |price: &str, moq: u32| {
        let arguments = json!({ "candidateId": candidate, "evidenceId": evidence, "moq": moq,
            "url": "https://detail.1688.com/offer/123.html", "priceCny": price });
        ("price_1688_submit", arguments)
    };
    let saved = || {
        let candidates = candidates::list(&desk.db, &desk.task).unwrap();
        let mut metrics = candidates[0].metrics.iter();
        let found = metrics.find(|metric| metric.name == "purchase_price");
        found.map(|metric| format!("{} {}", metric.value, metric.unit))
    };
    refuse(&run, price("6.9", 10), "price_not_in_notes");
    refuse(&run, price("7", 5), "price_not_in_notes");
    assert_eq!(saved(), None);
    assert_eq!(run.host.unfinished(), "PRICE_MISSING");
    ask(&run, price("7", 10)).unwrap();
    assert_eq!(saved().as_deref(), Some("7 CNY"));
    // 价格补上之后再停下，就不是因为缺价了。
    assert_eq!(run.host.unfinished(), "NO_SUBMISSION");
}

#[test]
fn the_lease_is_renewed_only_after_five_minutes() {
    let desk = Desk::new();
    let run = hold(&desk);
    let renewals = || {
        desk.audit()
            .iter()
            .filter(|row| *row == "task_progress ok")
            .count()
    };
    for (minutes, expected) in [(4, 0), (6, 1), (4, 1)] {
        run.host.age(TimeDelta::minutes(minutes));
        block_on(run.host.before_round(0)).unwrap();
        // 续租之后重新计时，所以最后一次又不用续。
        assert_eq!(renewals(), expected, "{minutes}");
        if expected == 0 {
            run.host.age(-TimeDelta::minutes(minutes));
        }
    }
    // 续租不改变阶段，也不影响正在做的事。
    assert_eq!(desk.task().status, Stage::Screening);
    assert_eq!(run.host.outcome(), None);
}
