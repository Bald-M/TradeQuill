//! 模型能调用什么：声明、阶段、任务和租约、采购价，以及续租。

use super::*;

/// 已经领取、还没有请求模型的一次运行，直接代替模型调用工具。
fn hold(desk: &Desk) -> Run {
    let input = desk.input();
    desk.start(Deepseek, "http://127.0.0.1:9", input).unwrap().1
}

fn ask(run: &Run, (name, arguments): Call) -> std::result::Result<Value, ToolError> {
    let Value::Object(arguments) = arguments else {
        panic!("参数必须是对象")
    };
    block_on(run.host.call(name, arguments))
}

#[track_caller]
fn refuse(run: &Run, call: Call, code: &str) {
    let shown = format!("{} {}", call.0, call.1);
    assert_eq!(ask(run, call).expect_err(&shown).code, code, "{shown}");
}

/// 提交合成候选，返回候选和证据的编号。
fn screen(run: &Run) -> (Value, Value) {
    let evidence = ask(run, cached()).unwrap()["items"][0]["evidenceId"].take();
    let item = json!({ "asin": "B0TEST0001", "evidenceId": evidence });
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
    let (candidate, evidence) = screen(&run);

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

    let (_, evidence) = screen(&run);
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
fn a_purchase_price_is_saved_only_when_it_is_in_the_notes() {
    let desk = Desk::new();
    let run = hold(&desk);
    let (candidate, evidence) = screen(&run);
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
    ask(&run, price("7", 10)).unwrap();
    assert_eq!(saved().as_deref(), Some("7 CNY"));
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
