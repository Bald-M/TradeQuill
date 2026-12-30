use super::*;
use crate::tools::{Caller, TOOLS};
use crate::workflow::rules::{Join, Route, RuleSet, Step, BOOK};
use crate::workflow::{
    self, BusinessObject, NewEvent, Receipt, SampleInput, Scope, ScopeKind, SourceKind,
};
use serde_json::Value;

fn finalized(store: &str) -> NewEvent {
    NewEvent {
        scope: Scope {
            kind: ScopeKind::Store,
            id: store.into(),
        },
        source: SourceKind::Manual,
        source_key: "request-1".into(),
        event_type: "product.finalized".into(),
        object: BusinessObject {
            kind: "product".into(),
            id: "SAMPLE-STYLE-9".into(),
            version: "1".into(),
        },
        payload: json!({ "a": 1, "b": 2 }),
        occurred_at: "2027-01-05T02:00:00Z".into(),
    }
}

fn batch(source: SourceKind, event_type: &str) -> NewEvent {
    NewEvent {
        scope: Scope {
            kind: ScopeKind::LaunchPool,
            id: "pool".into(),
        },
        source,
        source_key: "key-1".into(),
        event_type: event_type.into(),
        object: BusinessObject {
            kind: "supplierBatch".into(),
            id: "SAMPLE-BATCH-9".into(),
            version: "1".into(),
        },
        payload: json!({}),
        occurred_at: "2027-01-05T02:00:00Z".into(),
    }
}

fn submit(conn: &mut Connection, event: NewEvent) -> Receipt {
    workflow::submit(conn, &human(), event).unwrap()
}

fn complete(conn: &mut Connection, id: &str) -> Receipt {
    let version = tasks::get(conn, id).unwrap().version;
    workflow::complete(conn, &human(), id, version).unwrap()
}

fn fail(conn: &mut Connection, id: &str, note: &str) -> Result<tasks::Task, workflow::Error> {
    let version = tasks::get(conn, id).unwrap().version;
    workflow::fail(
        conn,
        &human(),
        id,
        version,
        ExceptionKind::DataMissing,
        note,
    )
}

/// 从界面传入的 JSON 解析，字段名和取值与 `src/lib/workflow.ts` 一致。
fn sample(sample: &str, store: Option<&str>, version: &str) -> SampleInput {
    let input = json!({ "sample": sample, "storeId": store, "objectVersion": version });
    serde_json::from_value(input).unwrap()
}

fn flows(conn: &Connection) -> Vec<Value> {
    let page = json!(workflow::flows(conn, 1).unwrap());
    page["entries"].as_array().unwrap().clone()
}

fn flow(conn: &Connection, object: &str, scope: &str) -> Value {
    flows(conn)
        .into_iter()
        .find(|flow| flow["object"]["id"] == object && flow["scope"]["id"] == scope)
        .unwrap()
}

fn reasons(flow: &Value) -> Vec<&str> {
    flow["joins"][0]["blockers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|blocker| blocker["reason"].as_str().unwrap())
        .collect()
}

fn summaries(conn: &Connection) -> i64 {
    count(
        conn,
        "SELECT count(*) FROM ops_task_origins WHERE step = 'listing.summary'",
    )
}

/// 让指定的写入失败，模拟两次提交之间中断。
fn interrupt(conn: &Connection, on: &str) {
    conn.execute_batch(&format!(
        "CREATE TEMP TRIGGER stop BEFORE {on} BEGIN SELECT RAISE(ABORT, 'stop'); END;"
    ))
    .unwrap();
}

fn reconnect(conn: &Connection) {
    conn.execute_batch("DROP TRIGGER stop;").unwrap();
}

// ---------- 四类事件 ----------

#[test]
fn each_source_has_a_replayable_sample() {
    let mut conn = db();
    let replay = |conn: &mut Connection| {
        ["schedule", "externalMessage", "manual", "upstreamCompleted"].map(|source| {
            workflow::replay_sample(conn, &human(), sample(source, None, "1")).unwrap()
        })
    };
    let first = replay(&mut conn);
    assert!(first.iter().all(|r| !r.duplicate && !r.pending));
    assert_eq!(first.each_ref().map(|r| r.created.len()), [1, 1, 2, 3]);

    // 来源、归属、对象版本、规则版本、触发时间和生成的步骤都能查到。
    for (object, scope, source, key, event_type, occurred_at, steps) in [
        (
            "SAMPLE-BATCH-1",
            json!({ "kind": "launchPool", "id": "sample-pool" }),
            "schedule",
            "2027-01-04",
            "supplier.checkDue",
            "2027-01-04T01:00:00.000Z",
            vec!["sourcing.batchReview"],
        ),
        (
            "SAMPLE-BATCH-2",
            json!({ "kind": "launchPool", "id": "sample-pool" }),
            "externalMessage",
            "sample-message-1",
            "supplier.batchReceived",
            "2027-01-04T02:00:00.000Z",
            vec!["sourcing.batchReview"],
        ),
        (
            "SAMPLE-STYLE-1",
            json!({ "kind": "store", "id": "sample-store-a" }),
            "manual",
            "sample-finalize-1",
            "product.finalized",
            "2027-01-04T03:00:00.000Z",
            vec!["listing.images", "listing.copy"],
        ),
        (
            "SAMPLE-STYLE-2",
            json!({ "kind": "store", "id": "sample-store-a" }),
            "manual",
            "sample-finalize-2",
            "product.finalized",
            "2027-01-04T03:00:00.000Z",
            vec!["listing.images", "listing.copy", "listing.summary"],
        ),
    ] {
        let flow = flow(&conn, object, scope["id"].as_str().unwrap());
        assert_eq!(flow["scope"], scope);
        assert_eq!(flow["object"]["version"], "1");
        assert_eq!(
            (&flow["ruleVersion"], &flow["synthetic"]),
            (&json!(1), &json!(true))
        );
        let event = &flow["events"][0];
        assert_eq!(event["source"], source);
        assert_eq!(event["sourceKey"], key);
        assert_eq!(event["eventType"], event_type);
        assert_eq!(event["occurredAt"], occurred_at);
        assert_eq!(event["causeTaskId"], Value::Null);
        let tasks = flow["tasks"].as_array().unwrap();
        let actual: Vec<_> = tasks.iter().map(|task| &task["step"]).collect();
        assert_eq!(actual, steps, "{object}");
        assert_eq!(tasks[0]["eventId"], event["id"]);
    }

    // 上游完成：事件指向完成的任务，汇总任务指向触发它的事件，因果链可以逐级回溯。
    let chain = flow(&conn, "SAMPLE-STYLE-2", "sample-store-a");
    for index in [0, 1] {
        let event = &chain["events"][index + 1];
        assert_eq!(event["source"], "upstreamCompleted");
        assert_eq!(event["causeTaskId"], chain["tasks"][index]["id"]);
        assert_eq!(chain["tasks"][index]["status"], "done");
    }
    assert_eq!(chain["tasks"][2]["eventId"], chain["events"][2]["id"]);
    assert_eq!(
        chain["events"][2]["created"],
        json!([chain["tasks"][2]["id"]])
    );

    let before = conn.total_changes();
    for receipt in replay(&mut conn) {
        assert!(receipt.duplicate && receipt.created.is_empty());
        assert!(!receipt.existing.is_empty());
    }
    assert_eq!(conn.total_changes(), before, "回放不应写入任何内容");
}

#[test]
fn manual_sample_replays_per_store_and_object_version() {
    let mut conn = db();
    for (store, version) in [
        ("sample-store-a", "1"),
        ("sample-store-b", "1"),
        ("sample-store-a", "2"),
    ] {
        let input = sample("manual", Some(store), version);
        let receipt = workflow::replay_sample(&mut conn, &human(), input).unwrap();
        assert_eq!((receipt.duplicate, receipt.created.len()), (false, 2));
    }
    assert_eq!(count(&conn, "SELECT count(*) FROM ops_tasks"), 6);
}

// ---------- 去重 ----------

#[test]
fn replaying_the_same_event_creates_one_task() {
    let mut conn = db();
    let event = || batch(SourceKind::ExternalMessage, "supplier.batchReceived");
    let first = submit(&mut conn, event());
    assert_eq!((first.duplicate, first.created.len()), (false, 1));
    let before = conn.total_changes();
    // 同一时刻换一种时区写法、键前后带空白，仍是同一次投递。
    let same_instant = NewEvent {
        occurred_at: "2027-01-05T10:00:00+08:00".into(),
        source_key: " key-1 ".into(),
        ..event()
    };
    for again in [event(), same_instant] {
        let receipt = submit(&mut conn, again);
        assert_eq!(receipt.event_id, first.event_id);
        assert!(receipt.duplicate && !receipt.pending && receipt.created.is_empty());
        assert_eq!(receipt.existing, first.created);
    }
    assert_eq!(conn.total_changes(), before);
    assert_eq!(count(&conn, "SELECT count(*) FROM ops_tasks"), 1);
}

#[test]
fn the_same_code_in_two_stores_is_independent() {
    let mut conn = db();
    let a = submit(&mut conn, finalized("A"));
    let b = submit(&mut conn, finalized("B"));
    let pool = submit(
        &mut conn,
        NewEvent {
            scope: Scope {
                kind: ScopeKind::LaunchPool,
                id: "A".into(),
            },
            ..finalized("A")
        },
    );
    for receipt in [&a, &b, &pool] {
        assert_eq!((receipt.duplicate, receipt.created.len()), (false, 2));
    }
    for id in &a.created {
        complete(&mut conn, id);
    }
    assert_eq!(summaries(&conn), 1);
    let other = flow(&conn, "SAMPLE-STYLE-9", "B");
    assert_eq!(reasons(&other), ["图片准备尚未完成", "文案准备尚未完成"]);
    for id in &b.created {
        assert_eq!(tasks::get(&conn, id).unwrap().version, 1);
    }
}

#[test]
fn two_sources_for_one_batch_share_one_task() {
    let mut conn = db();
    let first = submit(&mut conn, batch(SourceKind::Schedule, "supplier.checkDue"));
    let second = submit(
        &mut conn,
        batch(SourceKind::ExternalMessage, "supplier.batchReceived"),
    );
    assert_ne!(first.event_id, second.event_id);
    assert!(!second.duplicate && second.created.is_empty());
    assert_eq!(second.existing, first.created);
    let flow = flow(&conn, "SAMPLE-BATCH-9", "pool");
    assert_eq!(flow["events"].as_array().unwrap().len(), 2);
    assert_eq!(flow["events"][1]["existing"], json!(first.created));
    assert_eq!(flow["tasks"].as_array().unwrap().len(), 1);
}

const IMAGES: Step = Step {
    code: "listing.images",
    label: "图片准备",
};
const COPY: Step = Step {
    code: "listing.copy",
    label: "文案准备",
};
const SUMMARY: Step = Step {
    code: "listing.summary",
    label: "刊登资料汇总",
};
const OLD_RULES: RuleSet = RuleSet {
    version: 1,
    effective_from: "2026-01-01T00:00:00Z",
    routes: &[Route {
        event_type: "product.finalized",
        steps: &[IMAGES, COPY],
    }],
    joins: &[],
};
const NEW_RULES: RuleSet = RuleSet {
    version: 2,
    effective_from: "2027-02-01T00:00:00Z",
    routes: &[Route {
        event_type: "product.finalized",
        steps: &[IMAGES],
    }],
    joins: &[],
};

#[test]
fn new_object_or_rule_version_creates_new_tasks() {
    let mut conn = db();
    let first = workflow::submit_with(&mut conn, &human(), finalized("A"), &[OLD_RULES]).unwrap();
    let revised = NewEvent {
        object: BusinessObject {
            version: "2".into(),
            ..finalized("A").object
        },
        ..finalized("A")
    };
    let revised = workflow::submit_with(&mut conn, &human(), revised, &[OLD_RULES]).unwrap();
    assert_eq!((revised.duplicate, revised.created.len()), (false, 2));
    assert_eq!(tasks::get(&conn, &first.created[0]).unwrap().version, 1);

    // 升级后重投旧消息不会重复建任务。来源键相同就是同一个事件，不看触发时间。
    let upgraded = &[OLD_RULES, NEW_RULES];
    for occurred_at in [finalized("A").occurred_at, "2027-02-01T00:00:00Z".into()] {
        let again = NewEvent {
            occurred_at,
            ..finalized("A")
        };
        let late = workflow::submit_with(&mut conn, &human(), again, upgraded).unwrap();
        assert!(late.duplicate);
        assert_eq!(late.event_id, first.event_id);
    }
    // 生效时刻起的新事件用新规则，同一对象版本另建任务。
    let effective = NewEvent {
        source_key: "request-2".into(),
        occurred_at: "2027-02-01T00:00:00Z".into(),
        ..finalized("A")
    };
    let new = workflow::submit_with(&mut conn, &human(), effective, upgraded).unwrap();
    assert_eq!((new.duplicate, new.created.len()), (false, 1));
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM ops_task_origins WHERE rule_version = 2"
        ),
        1
    );
}

/// 新规则已经生效、应用还没升级时，事件按旧规则保存。升级后原样重投仍是同一事件。
#[test]
fn redelivery_after_an_upgrade_keeps_the_original_rules() {
    // 第二种新规则不再处理这类事件，收到过的仍要认出来。
    const NARROWED: RuleSet = RuleSet {
        routes: &[],
        ..NEW_RULES
    };
    for newer in [NEW_RULES, NARROWED] {
        let mut conn = db();
        let event = || NewEvent {
            occurred_at: "2027-02-10T00:00:00Z".into(),
            ..finalized("A")
        };
        let first = workflow::submit_with(&mut conn, &human(), event(), &[OLD_RULES]).unwrap();
        assert_eq!(first.created.len(), 2);
        let before = conn.total_changes();
        let upgraded = &[OLD_RULES, newer];
        let again = workflow::submit_with(&mut conn, &human(), event(), upgraded).unwrap();
        assert!(again.duplicate && !again.pending && again.created.is_empty());
        assert_eq!(again.event_id, first.event_id);
        assert_eq!(again.existing, first.created);
        let changed = NewEvent {
            payload: json!({ "a": 2 }),
            ..event()
        };
        let error = workflow::submit_with(&mut conn, &human(), changed, upgraded).unwrap_err();
        assert_eq!(error.code, "OPS_EVENT_CONFLICT");
        assert_eq!(conn.total_changes(), before);

        // 数据库的唯一键同样不含规则版本。
        let copy = conn.execute(
            "INSERT INTO ops_events
                (uid, team_id, scope_kind, scope_id, object_type, object_id, object_version,
                 rule_version, source_kind, source_key, event_type, payload, occurred_at,
                 received_at, updated_by, updated_at)
             SELECT 'copy', team_id, scope_kind, scope_id, object_type, object_id, object_version,
                 2, source_kind, source_key, event_type, payload, occurred_at,
                 received_at, updated_by, updated_at FROM ops_events",
            [],
        );
        assert!(copy.unwrap_err().to_string().contains("UNIQUE"));
    }
}

#[test]
fn the_same_key_with_different_content_is_rejected() {
    let mut conn = db();
    submit(&mut conn, finalized("A"));
    let before = conn.total_changes();
    let reordered = NewEvent {
        payload: serde_json::from_str(r#"{"b":2,"a":1}"#).unwrap(),
        ..finalized("A")
    };
    assert!(submit(&mut conn, reordered).duplicate);
    let changed = NewEvent {
        payload: json!({ "a": 1, "b": 3 }),
        ..finalized("A")
    };
    let error = workflow::submit(&mut conn, &human(), changed).unwrap_err();
    assert_eq!(error.code, "OPS_EVENT_CONFLICT");
    assert_eq!(conn.total_changes(), before);
}

#[test]
fn invalid_or_unsupported_events_write_nothing() {
    let mut conn = db();
    let scope = |id: &str| finalized(id);
    let object = |id: &str| NewEvent {
        object: BusinessObject {
            id: id.into(),
            ..finalized("A").object
        },
        ..finalized("A")
    };
    let payload = |payload: Value| NewEvent {
        payload,
        ..finalized("A")
    };
    let at = |occurred_at: &str| NewEvent {
        occurred_at: occurred_at.into(),
        ..finalized("A")
    };
    let kind = |event_type: &str| NewEvent {
        event_type: event_type.into(),
        ..finalized("A")
    };
    for (event, code) in [
        (scope(" "), "OPS_EVENT_INVALID"),
        (scope(&"A".repeat(65)), "OPS_EVENT_INVALID"),
        (object("A\nB"), "OPS_EVENT_INVALID"),
        (
            NewEvent {
                source_key: "k".repeat(129),
                ..finalized("A")
            },
            "OPS_EVENT_INVALID",
        ),
        (payload(json!([])), "OPS_EVENT_INVALID"),
        (
            payload(json!({ "text": "x".repeat(16 * 1024) })),
            "OPS_EVENT_INVALID",
        ),
        (at("2027-01-05"), "OPS_EVENT_INVALID"),
        (at("2025-12-31T23:59:59Z"), "OPS_EVENT_INVALID"),
        // 完成事件只能由完成任务产生。
        (
            NewEvent {
                source: SourceKind::UpstreamCompleted,
                ..finalized("A")
            },
            "OPS_EVENT_INVALID",
        ),
        (kind("task.completed"), "OPS_EVENT_UNSUPPORTED"),
        (kind("order.paid"), "OPS_EVENT_UNSUPPORTED"),
    ] {
        let error = workflow::submit(&mut conn, &human(), event).unwrap_err();
        assert_eq!(error.code, code, "{}", error.message);
    }
    for input in [
        sample("manual", Some("sample-store-c"), "1"),
        sample("upstreamCompleted", Some("sample-store-b"), "1"),
        sample("schedule", None, "3"),
    ] {
        let error = workflow::replay_sample(&mut conn, &human(), input).unwrap_err();
        assert_eq!(error.code, "OPS_EVENT_INVALID");
    }
    assert_eq!(count(&conn, "SELECT count(*) FROM ops_events"), 0);
    assert_eq!(count(&conn, "SELECT count(*) FROM ops_audit_log"), 0);
}

// ---------- 汇总 ----------

#[test]
fn parallel_completion_creates_exactly_one_summary() {
    for (order, interrupted) in [([0, 1], false), ([1, 0], false), ([0, 1], true)] {
        let mut conn = db();
        let ids = submit(&mut conn, finalized("A")).created;
        if interrupted {
            // 两条完成事件都已落库，还没有一条开始派发。
            interrupt(&conn, "UPDATE ON ops_events");
            for index in order {
                let receipt = complete(&mut conn, &ids[index]);
                assert!(receipt.pending && receipt.created.is_empty());
            }
            assert_eq!(summaries(&conn), 0);
            reconnect(&conn);
            let recovery = workflow::recover(&mut conn).unwrap();
            assert_eq!((recovery.processed, recovery.remaining), (2, 0));
        } else {
            assert!(complete(&mut conn, &ids[order[0]]).created.is_empty());
            assert_eq!(summaries(&conn), 0);
            assert_eq!(complete(&mut conn, &ids[order[1]]).created.len(), 1);
        }
        let chain = flow(&conn, "SAMPLE-STYLE-9", "A");
        assert_eq!(chain["joins"], json!([]));
        let summary = &chain["tasks"][2];
        assert_eq!(chain["tasks"].as_array().unwrap().len(), 3);
        assert_eq!(summary["label"], "刊登资料汇总");
        // 汇总任务固定它依据的上游任务及版本。
        let task = tasks::get(&conn, summary["id"].as_str().unwrap()).unwrap();
        assert_eq!(
            task.input,
            json!({ "upstream": [
                { "step": "listing.images", "taskId": ids[0], "taskVersion": 2 },
                { "step": "listing.copy", "taskId": ids[1], "taskVersion": 2 },
            ] })
        );
        // 汇总完成是任务链的终点，不再生成任务。
        let last = complete(&mut conn, &task.id);
        assert!(!last.pending && last.created.is_empty() && last.existing.is_empty());
        assert_eq!(summaries(&conn), 1);
    }
}

#[test]
fn missing_failed_paused_and_cancelled_inputs_are_listed() {
    const COPY_ONLY: RuleSet = RuleSet {
        version: 1,
        effective_from: "2026-01-01T00:00:00Z",
        routes: &[Route {
            event_type: "product.finalized",
            steps: &[COPY],
        }],
        joins: &[Join {
            needs: &[IMAGES, COPY],
            step: SUMMARY,
        }],
    };
    let mut conn = db();
    workflow::submit_with(&mut conn, &human(), finalized("copy-only"), &[COPY_ONLY]).unwrap();
    let missing = flow(&conn, "SAMPLE-STYLE-9", "copy-only");
    assert_eq!(reasons(&missing), ["缺少图片准备任务", "文案准备尚未完成"]);
    assert_eq!(missing["joins"][0]["blockers"][0]["state"], "missing");
    assert_eq!(missing["joins"][0]["blockers"][0]["taskId"], Value::Null);

    let ids = submit(&mut conn, finalized("A")).created;
    let (images, copy) = (&ids[0], &ids[1]);
    act(&mut conn, images, Action::Pause).unwrap();
    act(&mut conn, copy, Action::Cancel).unwrap();
    let held = flow(&conn, "SAMPLE-STYLE-9", "A");
    assert_eq!(reasons(&held), ["图片准备已暂停", "文案准备已取消"]);
    assert_eq!(held["joins"][0]["blockers"][0]["state"], "paused");
    assert_eq!(held["joins"][0]["blockers"][1]["state"], "cancelled");
    assert_eq!(held["joins"][0]["blockers"][1]["taskId"], json!(copy));

    act(&mut conn, images, Action::Resume).unwrap();
    for note in [" ", &"长".repeat(501), "Authorization: Bearer abc"] {
        assert!(fail(&mut conn, images, note).is_err());
    }
    let failed = fail(&mut conn, images, " 缺少白底主图 ").unwrap();
    assert_eq!(failed.hold, Some(Hold::Exception));
    let run = tasks::list_runs(&conn, images).unwrap().remove(0);
    assert_eq!(
        (run.outcome.as_str(), run.runner.as_str()),
        ("failed", "human:local")
    );
    assert_eq!(run.error.as_deref(), Some("缺少白底主图"));
    let blocked = flow(&conn, "SAMPLE-STYLE-9", "A");
    assert_eq!(
        reasons(&blocked),
        ["图片准备失败：数据缺失，缺少白底主图", "文案准备已取消"]
    );
    assert_eq!(blocked["joins"][0]["blockers"][0]["state"], "failed");

    // 处理异常、重跑被取消的一项后各自完成，汇总只出现一次。
    act(&mut conn, images, Action::ResolveException).unwrap();
    assert!(complete(&mut conn, images).created.is_empty());
    assert_eq!(
        reasons(&flow(&conn, "SAMPLE-STYLE-9", "A")),
        ["文案准备已取消"]
    );
    act(&mut conn, copy, Action::Rerun).unwrap();
    assert_eq!(complete(&mut conn, copy).created.len(), 1);
    assert_eq!(summaries(&conn), 1);
    assert_eq!(flow(&conn, "SAMPLE-STYLE-9", "A")["joins"], json!([]));
}

// ---------- 中断与恢复 ----------

#[test]
fn a_failed_dispatch_keeps_the_event_and_recovers_without_loss_or_duplicates() {
    // 第二种情况只让两个任务中的后一个失败：前一个也必须回滚。
    for on in [
        "INSERT ON ops_task_origins",
        "INSERT ON ops_task_origins WHEN NEW.step = 'listing.copy'",
    ] {
        let mut conn = db();
        interrupt(&conn, on);
        let receipt = submit(&mut conn, finalized("A"));
        assert!(receipt.pending && !receipt.duplicate && receipt.created.is_empty());
        for table in ["ops_tasks", "ops_task_origins"] {
            assert_eq!(count(&conn, &format!("SELECT count(*) FROM {table}")), 0);
        }
        assert_eq!(flows(&conn)[0]["events"][0]["status"], "pending");
        let failed = workflow::recover(&mut conn).unwrap();
        assert_eq!((failed.processed, failed.remaining), (0, 1));

        reconnect(&conn);
        let recovered = workflow::recover(&mut conn).unwrap();
        assert_eq!((recovered.processed, recovered.remaining), (1, 0));
        let flow = &flows(&conn)[0];
        assert_eq!(flow["events"][0]["status"], "processed");
        assert_eq!(flow["tasks"].as_array().unwrap().len(), 2);
        let before = conn.total_changes();
        assert_eq!(workflow::recover(&mut conn).unwrap().processed, 0);
        assert!(submit(&mut conn, finalized("A")).duplicate);
        assert_eq!(conn.total_changes(), before);
    }
}

#[test]
fn redelivering_an_unfinished_event_also_creates_its_tasks() {
    let mut conn = db();
    interrupt(&conn, "INSERT ON ops_task_origins");
    let first = submit(&mut conn, finalized("A"));
    reconnect(&conn);
    let again = submit(&mut conn, finalized("A"));
    assert_eq!(again.event_id, first.event_id);
    assert!(again.duplicate && !again.pending);
    assert_eq!(again.created.len(), 2);
}

#[test]
fn completion_and_its_event_commit_together() {
    let mut conn = db();
    let ids = submit(&mut conn, finalized("A")).created;
    interrupt(&conn, "INSERT ON ops_events");
    assert!(workflow::complete(&mut conn, &human(), &ids[0], 1).is_err());
    let task = tasks::get(&conn, &ids[0]).unwrap();
    assert_eq!((task.status, task.version), (Stage::Pending, 1));
    assert!(tasks::list_runs(&conn, &ids[0]).unwrap().is_empty());
    reconnect(&conn);
    complete(&mut conn, &ids[0]);
    let run = tasks::list_runs(&conn, &ids[0]).unwrap().remove(0);
    assert_eq!(
        (run.outcome.as_str(), run.runner.as_str()),
        ("succeeded", "human:local")
    );
}

#[test]
fn one_unprocessable_event_does_not_block_the_rest() {
    const FUTURE_RULES: RuleSet = RuleSet {
        version: 9,
        ..OLD_RULES
    };
    let mut conn = db();
    interrupt(&conn, "INSERT ON ops_task_origins");
    workflow::submit_with(&mut conn, &human(), finalized("future"), &[FUTURE_RULES]).unwrap();
    submit(&mut conn, finalized("A"));
    reconnect(&conn);
    let recovery = workflow::recover(&mut conn).unwrap();
    assert_eq!((recovery.processed, recovery.remaining), (1, 1));
    // 没处理完的排在最前，不会被后来的流程挤到后面几页。
    let flows = flows(&conn);
    assert_eq!(flows[0]["scope"]["id"], "future");
    assert_eq!(flows[0]["events"][0]["status"], "pending");
    assert_eq!(
        (&flows[0]["tasks"], &flows[0]["joins"]),
        (&json!([]), &json!([]))
    );
    assert_eq!(flows[1]["events"][0]["status"], "processed");
}

// ---------- 与选品任务的边界 ----------

#[test]
fn workflow_tasks_stay_out_of_the_selection_board_and_mcp_claim() {
    let mut conn = db();
    let selection = task(&mut conn);
    let ids = submit(&mut conn, finalized("A")).created;
    complete(&mut conn, &ids[0]);
    let board = tasks::board(&conn).unwrap();
    assert_eq!(board.len(), 1);
    assert_eq!(board[0].task.id, selection);
    let listed = tasks::list(&conn).unwrap();
    assert_eq!(listed.len(), 3);
    assert!(listed
        .iter()
        .any(|task| task.module == Module::Workflow && task.status == Stage::Done));

    let claim = TOOLS.iter().find(|tool| tool.name == "task_claim").unwrap();
    let caller = Caller {
        id: "a1".into(),
        unique_name: None,
        can_submit: true,
    };
    let error = claim
        .call(&mut conn, &caller, json!({ "taskId": ids[1] }))
        .unwrap_err();
    assert_eq!(error.code, "no_task");
    let claimed = claim.call(&mut conn, &caller, json!({})).unwrap();
    assert_eq!(claimed["taskId"], selection);
}

#[test]
fn workflow_tasks_cannot_be_created_or_advanced_directly() {
    let mut conn = db();
    let selection = task(&mut conn);
    let id = submit(&mut conn, finalized("A")).created.remove(0);
    let before = conn.total_changes();
    let direct = NewTask {
        module: Module::Workflow,
        title: "手动建立".into(),
        input: json!({}),
        assignee: None,
        agent: None,
    };
    let error = tasks::create(&mut conn, &human(), direct).unwrap_err();
    assert_eq!(error, "流程任务只能由事件生成。");
    for to in [Stage::Screening, Stage::Done] {
        assert!(advance(&mut conn, &agent(), &id, to)
            .unwrap_err()
            .contains("流程任务"));
        assert_eq!(
            advance(&mut conn, &human(), &selection, to).is_ok(),
            to == Stage::Screening
        );
    }
    // 选品任务没有来源事件，不能从流程接口完成或报告失败。
    let version = tasks::get(&conn, &selection).unwrap().version;
    assert!(workflow::complete(&mut conn, &human(), &selection, version).is_err());
    assert!(fail(&mut conn, &selection, "说明").is_err());
    assert!(tasks::list_runs(&conn, &selection).unwrap().is_empty());
    assert_eq!(tasks::get(&conn, &id).unwrap().version, 1);
    // 只有选品任务推进到初筛这一次写入：任务一行，审计一行。
    assert_eq!(conn.total_changes(), before + 2);
}

#[test]
fn done_tasks_reject_every_board_action() {
    let mut conn = db();
    let id = submit(&mut conn, finalized("A")).created.remove(0);
    complete(&mut conn, &id);
    for action in [
        Action::Assign {
            assignee: Some("甲".into()),
            agent: None,
        },
        Action::Pause,
        Action::Resume,
        Action::Cancel,
        Action::Rerun,
        Action::ResolveException,
    ] {
        assert_eq!(
            act(&mut conn, &id, action).unwrap_err(),
            "任务已完成，不能修改。"
        );
    }
    assert!(workflow::complete(&mut conn, &human(), &id, 2).is_err());
    assert!(fail(&mut conn, &id, "说明").is_err());
    assert_eq!(tasks::get(&conn, &id).unwrap().version, 2);
}

#[test]
fn stale_completion_is_rejected() {
    let mut conn = db();
    let id = submit(&mut conn, finalized("A")).created.remove(0);
    let assign = Action::Assign {
        assignee: Some("甲".into()),
        agent: None,
    };
    act(&mut conn, &id, assign).unwrap();
    let error = workflow::complete(&mut conn, &human(), &id, 1).unwrap_err();
    assert_eq!(error.code, "OPS_WORKFLOW_FAILED");
    assert!(error.message.contains("刷新"));
    assert!(tasks::list_runs(&conn, &id).unwrap().is_empty());
    assert_eq!(count(&conn, "SELECT count(*) FROM ops_events"), 1);
}

#[test]
fn flows_are_paged_by_chain() {
    let mut conn = db();
    for index in 0..31 {
        submit(&mut conn, finalized(&format!("store-{index}")));
    }
    let page = |page| json!(workflow::flows(&conn, page).unwrap());
    let first = page(1);
    assert_eq!(
        (&first["total"], &first["page"], &first["pageSize"]),
        (&json!(31), &json!(1), &json!(30))
    );
    assert_eq!(first["entries"].as_array().unwrap().len(), 30);
    assert_eq!(first["entries"][0]["scope"]["id"], "store-30");
    let last = page(2);
    assert_eq!(last["entries"].as_array().unwrap().len(), 1);
    assert_eq!(last["entries"][0]["scope"]["id"], "store-0");
    assert_eq!(page(3)["entries"], json!([]));
    assert!(workflow::flows(&conn, 0).is_err());

    // 没处理完的排在第 1 页，每一页都给出全部未完成事件数。
    assert_eq!(last["pendingEvents"], 0);
    interrupt(&conn, "INSERT ON ops_task_origins");
    submit(&mut conn, finalized("store-31"));
    let last = json!(workflow::flows(&conn, 2).unwrap());
    assert_eq!(last["pendingEvents"], 1);
    let entries = last["entries"].as_array().unwrap();
    assert!(entries
        .iter()
        .all(|flow| flow["events"][0]["status"] == "processed"));
}

/// 版本和生效时间只增不减，触发时间才能唯一对应一个规则版本。
#[test]
fn published_rules_are_ordered_and_readable() {
    let published: Vec<(i64, chrono::DateTime<chrono::Utc>)> = BOOK
        .iter()
        .map(|rules| (rules.version, rules.effective_from.parse().unwrap()))
        .collect();
    assert!(published
        .windows(2)
        .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1));
}
