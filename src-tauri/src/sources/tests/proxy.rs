//! 真实回环 HTTP 和临时双库。上游只回放脱敏响应，不读取钥匙串或访问外网。
use super::*;
use crate::agents::{store, Client, NewAgentRow, Permission, Platform};
use amazon_ops::{
    tasks,
    tools::{Caller, ToolError, TOOLS},
    Actor,
};
use chrono::Utc;
use rusqlite::Connection;
use serde_json::{json, Value};

pub(super) fn replay(request: CallToolRequestParams) -> CallToolResult {
    let args = Value::Object(request.arguments.unwrap());
    let mut result = match request.name.as_ref() {
        "asin_detail" => {
            assert_eq!(args["asins"], json!(["B0TEST0001"]));
            assert!(args.get("asin").is_none());
            let raw = include_str!("../../../amazon-ops/src/tests/fixtures/source_detail.json");
            CallToolResult::structured(serde_json::from_str(raw).unwrap())
        }
        "asin_list" if args["keyword"] == "invalid" => {
            CallToolResult::structured(json!({"items":[null]}))
        }
        "asin_list" if args["keyword"] == "rejected" => {
            return CallToolResult::structured_error(json!({"message":KEY}));
        }
        "asin_list" if args["keyword"] == "echo" => {
            CallToolResult::structured(json!({"items":[{"title":KEY}]}))
        }
        "asin_review_list" => {
            assert_eq!(args["size"], 100);
            let review = json!({"asin":"B0TEST0001","title":"fixture","star":4});
            CallToolResult::structured(json!({"reviews":vec![review;21]}))
        }
        _ => CallToolResult::structured(json!({"items":[]})),
    };
    let bill = json!({"chargedUnits":if request.name=="asin_review_list"{2}else{1},"remainingUnits":42,"requestId":"private-id"});
    result.structured_content.as_mut().unwrap()["billing"] = bill.clone();
    result.content.push(rmcp::model::ContentBlock::text(
        json!({"billing":bill}).to_string(),
    ));
    result
}

struct Fixture {
    dir: tempfile::TempDir,
    db: Connection,
    local: Connection,
    caller: Caller,
    task: String,
    lease: Value,
    endpoint: String,
    counts: Arc<Counts>,
}

impl Fixture {
    async fn create(daily: u32, monthly: u32) -> Self {
        let (endpoint, counts) = fake_server(Mode::Normal).await;
        let dir = tempfile::tempdir().unwrap();
        let mut db = crate::storage::open(dir.path().to_owned()).unwrap();
        let mut local = store::open(dir.path()).unwrap();
        let caller = Caller {
            id: "qa".into(),
            unique_name: None,
            can_submit: false,
        };
        store::insert_agent(
            &local,
            &NewAgentRow {
                id: caller.id.clone(),
                name: "fixture".into(),
                client: Client::Codex,
                platform: Platform::current(),
                permission: Permission::Read,
                token_ref: "fixture".into(),
                token_hash: "version".into(),
            },
        )
        .unwrap();
        budget::save(
            &mut local,
            budget::Policy {
                daily_limit: daily,
                monthly_limit: monthly,
                enabled: true,
                revision: 1,
            },
        )
        .unwrap();
        let task = tasks::create(
            &mut db,
            &Actor::local_human(),
            tasks::NewTask {
                module: tasks::Module::Selection,
                title: String::new(),
                input: json!({"source":"keyword","value":"test"}),
                assignee: None,
                agent: None,
            },
        )
        .unwrap()
        .id;
        let claim = TOOLS
            .iter()
            .find(|t| t.name == "task_claim")
            .unwrap()
            .call(&mut db, &caller, json!({"taskId":task}))
            .unwrap();
        Self {
            dir,
            db,
            local,
            caller,
            task,
            lease: claim["leaseId"].clone(),
            endpoint,
            counts,
        }
    }

    fn run(&mut self, tool: &str, mut args: Value) -> Result<Value, ToolError> {
        args["marketplace"] = json!("US");
        let request = json!({"tool":tool,"taskId":self.task,"leaseId":self.lease,"arguments":args});
        let proxy = query::Proxy {
            dir: self.dir.path(),
            caller: &self.caller,
            token_hash: "version",
            store: &stored(),
            endpoint: &self.endpoint,
        };
        tokio::task::block_in_place(|| {
            TOOLS
                .iter()
                .find(|t| t.uses_source())
                .unwrap()
                .call_with_source(&mut self.db, &self.caller, request, |db, q| {
                    proxy.send(db, q)
                })
        })
    }
    fn calls(&self) -> usize {
        self.counts.calls.load(Ordering::SeqCst)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_proxy_uses_the_receipt_and_records_one_charge_before_monthly_pause() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(10, 1).await;
    let first = f.run("asin_detail", json!({"asin":"b0test0001"})).unwrap();
    assert_eq!(first["quotaUsed"], 1);
    assert_eq!(first["response"]["trust"], "untrusted");
    assert!(!first.to_string().contains("private-id"));
    assert!(!first.to_string().contains(KEY));
    let cached = f
        .run("asin_detail", json!({"asins":["B0TEST0001"]}))
        .unwrap();
    assert_eq!(cached["evidenceId"], first["evidenceId"]);
    assert_eq!(cached["quotaUsed"], 0);
    let summary = budget::usage(&f.local, Utc::now()).unwrap();
    assert_eq!((summary.used, summary.pending, summary.inferred), (1, 0, 0));
    assert_eq!(summary.agents[0].used, 1);
    assert_eq!(summary.balance.unwrap().remaining, 42);
    assert!(!first.to_string().contains("remainingUnits"));
    let e = amazon_ops::evidence::get(&f.db, first["evidenceId"].as_str().unwrap()).unwrap();
    assert_eq!(e.requested_by, "agent:qa");
    assert_eq!(e.quota_used, 1);
    assert!(!e.device.is_empty());
    assert_eq!(e.response, first["response"]["data"]);
    assert_eq!(
        f.run("asin_list", json!({"keyword":"another"}))
            .unwrap_err()
            .code,
        "quota_exhausted"
    );
    assert_eq!(
        tasks::get(&f.db, &f.task).unwrap().exception,
        Some(tasks::ExceptionKind::QuotaExhausted)
    );
    assert_eq!(tasks::list_runs(&f.db, &f.task).unwrap()[0].quota_used, 1);
    assert_eq!(f.calls(), 1);
    budget::disable(&f.local).unwrap();
    let cleared = budget::usage(&f.local, Utc::now()).unwrap();
    assert!(cleared.balance.is_none());
    assert_eq!(cleared.used, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_reserves_five_but_a_smaller_receipt_releases_the_remainder() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(5, 20).await;
    assert_eq!(
        f.run("asin_review_list", json!({"asin":"B0TEST0001"}))
            .unwrap()["quotaUsed"],
        2
    );
    assert_eq!(
        f.run("asin_detail", json!({"asin":"B0TEST0001"})).unwrap()["quotaUsed"],
        1
    );
    let summary = budget::usage(&f.local, Utc::now()).unwrap();
    assert_eq!((summary.today, summary.pending, summary.used), (3, 0, 3));
    assert_eq!(
        f.run("asin_review_list", json!({"asin":"B0TEST0002"}))
            .unwrap_err()
            .code,
        "quota_exhausted"
    );
    assert_eq!(f.calls(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_business_body_does_not_discard_a_valid_charge_or_expose_a_secret() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(10, 20).await;
    for term in ["invalid", "echo", "rejected"] {
        let err = f.run("asin_list", json!({"keyword":term})).unwrap_err();
        assert!(!err.message.contains(KEY));
    }
    let summary = budget::usage(&f.local, Utc::now()).unwrap();
    assert_eq!((summary.used, summary.pending, summary.inferred), (2, 1, 0));
    assert_eq!(
        f.db.query_row("SELECT count(*) FROM ops_evidence", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        f.run("asin_list", json!({"keyword":"rejected"}))
            .unwrap_err()
            .code,
        "query_pending"
    );
    assert_eq!(
        f.db.query_row(
            "SELECT sum(quota_used) FROM ops_usage WHERE evidence_id IS NULL",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    assert_eq!(f.calls(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_requests_for_a_disabled_agent_or_a_credential_pasted_as_a_keyword() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(10, 20).await;
    assert_eq!(
        f.run("asin_list", json!({"keyword":KEY})).unwrap_err().code,
        "invalid_arguments"
    );
    f.local
        .execute("UPDATE ops_agents SET status='disabled'", [])
        .unwrap();
    assert_eq!(
        f.run("asin_detail", json!({"asin":"B0TEST0001"}))
            .unwrap_err()
            .code,
        "permission_denied"
    );
    assert_eq!(f.counts.requests.load(Ordering::SeqCst), 0);
}
