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
    job_revision: Option<i64>,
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
            job_revision: None,
            task,
            lease: claim["leaseId"].clone(),
            endpoint,
            counts,
        }
    }

    fn run(&mut self, tool: &str, args: Value) -> Result<Value, ToolError> {
        self.run_with(tool, args, &stored())
    }

    fn run_with(
        &mut self,
        tool: &str,
        mut args: Value,
        keys: &dyn SecretStore,
    ) -> Result<Value, ToolError> {
        args["marketplace"] = json!("US");
        let request = json!({"tool":tool,"taskId":self.task,"leaseId":self.lease,"arguments":args});
        let proxy = query::Proxy {
            dir: self.dir.path(),
            caller: &self.caller,
            token_hash: "version",
            job_revision: self.job_revision,
            store: keys,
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

fn set_limit(f: &mut Fixture, table: &str, key: &str, content: amazon_ops::params::Content) {
    use amazon_ops::params::{self, ParamInput, Status};
    params::save(
        &mut f.db,
        &Actor::local_human(),
        ParamInput {
            id: None,
            version: 1,
            table: table.into(),
            key: key.into(),
            content,
            effective_from: "2020-01-01".into(),
            effective_to: None,
            status: Status::Active,
            document: None,
        },
    )
    .unwrap();
}

fn task_budget(f: &mut Fixture, limit: u32) {
    set_limit(
        f,
        "selection.playbook",
        "screening",
        amazon_ops::params::Content::Json(
            json!({"goal":"测试","steps":["查缓存"],"quotaBudget":limit,"outputRequirements":"记录"}),
        ),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_uncached_request_checks_the_effective_estimate_before_any_http() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(2, 20).await;
    set_limit(
        &mut f,
        tasks::QUOTA_ESTIMATE_TABLE,
        "keyword",
        amazon_ops::params::Content::Number("15".into()),
    );
    assert_eq!(
        f.run("asin_list", json!({"keyword":"test"}))
            .unwrap_err()
            .code,
        "quota_exhausted"
    );
    assert_eq!(f.counts.requests.load(Ordering::SeqCst), 0);
    assert_eq!(
        tasks::get(&f.db, &f.task).unwrap().exception,
        Some(tasks::ExceptionKind::QuotaExhausted)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_limit_counts_imported_charges_plus_uncertain_local_calls() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(10, 20).await;
    task_budget(&mut f, 2);
    amazon_ops::evidence::record_usage(
        &mut f.db,
        &Actor::Agent("other".into()),
        amazon_ops::evidence::NewUsage {
            task_id: Some(f.task.clone()),
            evidence_id: None,
            source: "sellersprite".into(),
            tool: "asin_detail".into(),
            quota_used: 1,
            cached: false,
        },
    )
    .unwrap();
    assert_eq!(
        f.run("asin_list", json!({"keyword":"rejected"}))
            .unwrap_err()
            .code,
        "source_rejected"
    );
    assert_eq!(
        f.run("asin_list", json!({"keyword":"new"}))
            .unwrap_err()
            .code,
        "quota_exhausted"
    );
    assert_eq!(f.calls(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_confirmed_call_in_both_ledgers_is_charged_only_once() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(10, 20).await;
    task_budget(&mut f, 2);
    for keyword in ["one", "two"] {
        assert_eq!(
            f.run("asin_list", json!({"keyword":keyword})).unwrap()["quotaUsed"],
            1
        );
    }
    assert_eq!(
        f.run("asin_list", json!({"keyword":"three"}))
            .unwrap_err()
            .code,
        "quota_exhausted"
    );
    assert_eq!(f.calls(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_re_enabled_job_cannot_spend_quota_after_waiting_for_a_credential() {
    use crate::agents::AgentStatus;

    struct Toggle(std::path::PathBuf, String);
    impl SecretStore for Toggle {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            let local = store::open(&self.0)?;
            store::set_status(&local, &self.1, AgentStatus::Disabled)?;
            store::set_status(&local, &self.1, AgentStatus::Active)?;
            Ok(Some(KEY.into()))
        }
        fn set(&self, _: &str, _: &str) -> Result<(), String> {
            unreachable!()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
    }
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(10, 20).await;
    let (_, _, revision) = store::agent_auth_version(&f.local, &f.caller.id)
        .unwrap()
        .unwrap();
    f.job_revision = Some(revision);
    let keys = Toggle(f.dir.path().to_path_buf(), f.caller.id.clone());
    let error = f
        .run_with("asin_list", json!({"keyword":"test"}), &keys)
        .unwrap_err();
    assert_eq!(error.code, "AGENT_DISABLED");
    assert_eq!(f.counts.requests.load(Ordering::SeqCst), 0);
    let usage = budget::usage(&f.local, Utc::now()).unwrap();
    assert_eq!((usage.used, usage.pending), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn revoking_access_while_the_keychain_is_open_sends_no_http() {
    struct Revoke(std::path::PathBuf);
    impl SecretStore for Revoke {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            budget::disable(&store::open(&self.0)?).unwrap();
            Ok(Some(KEY.into()))
        }
        fn set(&self, _: &str, _: &str) -> Result<(), String> {
            unreachable!()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
    }
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(10, 20).await;
    let keys = Revoke(f.dir.path().to_path_buf());
    assert_eq!(
        f.run_with("asin_list", json!({"keyword":"test"}), &keys)
            .unwrap_err()
            .code,
        "source_disabled"
    );
    assert_eq!(f.counts.requests.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_estimate_neither_blocks_free_cache_hits_nor_reserves_the_whole_task() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(2, 20).await;
    let args = json!({"asin":"B0TEST0001"});
    f.run("asin_detail", args.clone()).unwrap();
    set_limit(
        &mut f,
        tasks::QUOTA_ESTIMATE_TABLE,
        "keyword",
        amazon_ops::params::Content::Number("2".into()),
    );
    // 第二个任务先复用上一个任务的证据，再按整单预估检查第一笔联网请求。
    f.task = tasks::create(
        &mut f.db,
        &Actor::local_human(),
        tasks::NewTask {
            module: tasks::Module::Selection,
            title: String::new(),
            input: json!({"source":"keyword","value":"test2"}),
            assignee: None,
            agent: None,
        },
    )
    .unwrap()
    .id;
    f.lease = TOOLS
        .iter()
        .find(|t| t.name == "task_claim")
        .unwrap()
        .call(&mut f.db, &f.caller, json!({"taskId":f.task}))
        .unwrap()["leaseId"]
        .clone();
    assert_eq!(f.run("asin_detail", args).unwrap()["cached"], true);
    assert_eq!(
        f.run("asin_list", json!({"keyword":"new"}))
            .unwrap_err()
            .code,
        "quota_exhausted"
    );
    assert_eq!(f.calls(), 1);

    let mut f = Fixture::create(2, 20).await;
    set_limit(
        &mut f,
        tasks::QUOTA_ESTIMATE_TABLE,
        "keyword",
        amazon_ops::params::Content::Number("2".into()),
    );
    for keyword in ["one", "two"] {
        f.run("asin_list", json!({"keyword":keyword})).unwrap();
    }
    assert_eq!(budget::usage(&f.local, Utc::now()).unwrap().used, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restored_workspace_does_not_erase_a_confirmed_local_charge() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let mut f = Fixture::create(10, 20).await;
    task_budget(&mut f, 2);
    f.run("asin_list", json!({"keyword":"first"})).unwrap();
    // 模拟交接回来的旧业务库，里面只有另一台电脑的扣次。
    f.db.execute("DELETE FROM ops_usage", []).unwrap();
    amazon_ops::evidence::record_usage(
        &mut f.db,
        &Actor::Agent("other".into()),
        amazon_ops::evidence::NewUsage {
            task_id: Some(f.task.clone()),
            evidence_id: None,
            source: "sellersprite".into(),
            tool: "asin_detail".into(),
            quota_used: 1,
            cached: false,
        },
    )
    .unwrap();
    assert_eq!(
        f.run("asin_list", json!({"keyword":"second"}))
            .unwrap_err()
            .code,
        "quota_exhausted"
    );
    assert_eq!(f.calls(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pending_or_restored_first_request_does_not_restart_the_whole_estimate() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    for (interrupted, limited) in [(false, true), (true, true), (true, false)] {
        let mut f = Fixture::create(2, 2).await;
        if limited {
            task_budget(&mut f, 2);
        }
        set_limit(
            &mut f,
            tasks::QUOTA_ESTIMATE_TABLE,
            "keyword",
            amazon_ops::params::Content::Number("2".into()),
        );
        if interrupted {
            assert_eq!(
                f.run("asin_list", json!({"keyword":"rejected"}))
                    .unwrap_err()
                    .code,
                "source_rejected"
            );
        } else {
            f.run("asin_list", json!({"keyword":"one"})).unwrap();
            f.db.execute("DELETE FROM ops_usage", []).unwrap();
        }
        assert_eq!(
            f.run("asin_list", json!({"keyword":"second"})).unwrap()["quotaUsed"],
            1
        );
        assert_eq!(
            f.run("asin_list", json!({"keyword":"third"}))
                .unwrap_err()
                .code,
            "quota_exhausted"
        );
        assert_eq!(f.calls(), 2);
        let summary = budget::usage(&f.local, Utc::now()).unwrap();
        assert_eq!(summary.used + summary.pending, 2);
    }
}
