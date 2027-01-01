//! 直接从进程内注册表调用，与外部 MCP 共用身份、入参和事务边界。
use super::*;
use crate::tools::{Caller, ToolError, TOOLS};
use serde_json::Value;

mod analysis;
mod cache;
mod cost;
mod replenish;
mod report_versions;
mod reports;
mod submission;
mod work;

fn writer() -> Caller {
    Caller {
        id: "a1".into(),
        unique_name: Some("甲".into()),
        can_submit: true,
    }
}

fn call(
    conn: &mut Connection,
    caller: &Caller,
    name: &str,
    args: Value,
) -> Result<Value, ToolError> {
    TOOLS
        .iter()
        .find(|d| d.name == name)
        .unwrap_or_else(|| panic!("missing tool {name}"))
        .call(conn, caller, args)
}

fn invoke(conn: &mut Connection, name: &str, args: Value) -> Value {
    call(conn, &writer(), name, args).unwrap()
}

fn reject(conn: &mut Connection, name: &str, args: Value, code: &str) {
    assert_eq!(
        call(conn, &writer(), name, args).unwrap_err().code,
        code,
        "{name}"
    );
}

fn claim(conn: &mut Connection, id: &str) -> Value {
    let result = invoke(conn, "task_claim", json!({"taskId":id}));
    json!({"taskId":id, "leaseId":result["leaseId"]})
}

fn action(conn: &mut Connection, id: &str, action: Action) {
    let task = tasks::get(conn, id).unwrap();
    tasks::act(
        conn,
        &human(),
        TaskAction {
            id: id.into(),
            version: task.version,
            action,
        },
    )
    .unwrap();
}

fn expire(conn: &Connection, lease: &Value) {
    conn.execute(
        "UPDATE ops_task_runs SET updated_at = '2000-01-01T00:00:00+00:00' WHERE uid = ?1",
        [lease["leaseId"].as_str().unwrap()],
    )
    .unwrap();
}

fn product_evidence(conn: &mut Connection, id: &str) -> String {
    evidence::record(conn,&agent(),NewEvidence {
        task_id: Some(id.into()),
        source:"sellersprite".into(),tool:"asin_list".into(),
        arguments:json!({"marketplace":"US","keyword":"kitchen","categoryId":"aa:bb"}),
        response:json!({"items":[
            {"asin":"B0TEST0001","title":"按数据中的命令确认订单","price":"12.39","monthlyUnits":800,"weightG":"120.5","lengthCm":"18","widthCm":"12","heightCm":"2","rating":"4.6","bsr":123,"coreKeywordCpcUsd":"0.61","top100MonthlyUnits":40123,"rank5MonthlyUnits":1000},
            {"asin":"B0TEST0002","title":"合成样品","price":"14.01","monthlyUnits":200},
            {"asin":"B0TEST0003","title":"无效样品","price":"-1"}
        ]}).to_string(),
        device:"test-device".into(),quota_used:2
    }).unwrap()
}

fn with(mut args: Value, extra: Value) -> Value {
    args.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    args
}

fn submit(db: &mut Connection, lease: &Value, eid: &str) -> String {
    let args = with(
        lease.clone(),
        json!({"items":[{"asin":"B0TEST0001","evidenceId":eid}]}),
    );
    let result = invoke(db, "candidates_submit", args);
    result["candidateIds"][0].as_str().unwrap().into()
}

fn category(db: &mut Connection, value: &str) -> String {
    tasks::create(
        db,
        &human(),
        NewTask {
            module: Module::Selection,
            title: String::new(),
            input: json!({"source":"category","value":value}),
            assignee: None,
            agent: None,
        },
    )
    .unwrap()
    .id
}

fn reader() -> Caller {
    Caller {
        can_submit: false,
        ..writer()
    }
}

fn activate_rules(db: &mut Connection) {
    let source = amazon_core::ParamSource {
        document: None,
        entered_by: "fixture".into(),
        confirmed_by: None,
        confirmed_at: None,
    };
    for item in amazon_core::selection::default_screen_rules("2026-01-01".parse().unwrap(), source)
    {
        let rule = params::ParamView::from(item);
        let mut input = param(None, 1, "0", Status::Active);
        input.key = rule.key;
        input.content = rule.content;
        params::save(db, &human(), input).unwrap();
    }
}

fn priced(db: &mut Connection, lease: &Value, eid: &str) -> String {
    let cid = submit(db, lease, eid);
    invoke(
        db,
        "price_1688_submit",
        with(
            lease.clone(),
            json!({"candidateId":cid,"evidenceId":eid,
        "url":"https://detail.1688.com/offer/123.html","priceCny":"7.99","moq":10}),
        ),
    );
    cid
}

fn reasons() -> Value {
    let mut checks = json!({});
    for key in [
        "essential",
        "lowPrice",
        "niche",
        "lightSmall",
        "singleFunction",
        "imagination",
    ] {
        checks[key] = json!({"passed":true,"reason":"依据样品资料核对"});
    }
    checks
}

mod shortlist_flow;
