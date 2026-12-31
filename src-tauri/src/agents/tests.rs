mod migration;

use super::store::{self, append_audit};
use super::*;
use rusqlite::Connection;

fn row(id: &str) -> NewAgentRow {
    NewAgentRow {
        id: id.into(),
        name: format!("agent-{id}"),
        client: Client::ClaudeCode,
        platform: Platform::Macos,
        permission: Permission::Read,
        token_ref: format!("agent-{id}"),
        token_hash: format!("hash-{id}"),
    }
}

fn version(conn: &Connection, id: &str) -> i64 {
    conn.query_row("SELECT version FROM ops_agents WHERE uid = ?1", [id], |r| {
        r.get(0)
    })
    .unwrap()
}

#[test]
fn store_creates_and_reopens_keeping_rows() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    store::insert_agent(&conn, &row("a1")).unwrap();
    drop(conn);
    let conn = store::open(dir.path()).unwrap();
    let agents = store::list_agents(&conn).unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].client, Client::ClaudeCode);
    assert_eq!(agents[0].status, AgentStatus::Active);
    let v: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(v, store::SCHEMA_VERSION);
}

#[test]
fn store_refuses_newer_schema() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    conn.pragma_update(None, "user_version", store::SCHEMA_VERSION + 1)
        .unwrap();
    drop(conn);
    let path = dir.path().join("agent-access.sqlite3");
    let before = std::fs::read(&path).unwrap();
    let err = store::open(dir.path()).unwrap_err();
    assert_eq!(std::fs::read(path).unwrap(), before);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    assert!(err.contains("无法降级"), "{err}");
}

#[test]
fn audit_is_append_only() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    store::insert_agent(&conn, &row("a1")).unwrap();
    append_audit(
        &conn,
        &AuditEntry {
            agent_id: Some("a1".into()),
            tool: "tools/list".into(),
            result: AuditResult::Denied,
            reason: Some("permission"),
            duration_ms: 3,
        },
    )
    .unwrap();
    for sql in [
        "UPDATE ops_audit_log SET tool='x'",
        "DELETE FROM ops_audit_log",
        "INSERT OR REPLACE INTO ops_audit_log
            SELECT NULL,uid,at,agent_id,'x',result,reason,duration_ms FROM ops_audit_log",
        "INSERT OR REPLACE INTO ops_audit_log
            SELECT id,'other',at,agent_id,'x',result,reason,duration_ms FROM ops_audit_log",
    ] {
        let error = conn.execute(sql, []).unwrap_err().to_string();
        assert!(error.contains("append-only"), "{sql}: {error}");
    }
    let rows = store::recent_audit(&conn, 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tool, "tools/list");
    assert_eq!(rows[0].agent_name.as_deref(), Some("agent-a1"));
    assert_eq!(rows[0].result, AuditResult::Denied);
    assert_eq!(rows[0].reason.as_deref(), Some("permission"));
    assert_eq!(rows[0].duration_ms, 3);
}

#[test]
fn touch_last_call_keeps_version() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    store::insert_agent(&conn, &row("a1")).unwrap();
    let v0 = version(&conn, "a1");
    store::touch_last_call(&conn, "a1").unwrap();
    assert_eq!(version(&conn, "a1"), v0);
    assert!(store::list_agents(&conn).unwrap()[0].last_call_at.is_some());
    store::set_status(&conn, "a1", AgentStatus::Disabled).unwrap();
    assert_eq!(version(&conn, "a1"), v0 + 1);
    store::set_token_hash(&conn, "a1", "new").unwrap();
    assert_eq!(version(&conn, "a1"), v0 + 2);
}

#[test]
fn agent_hashes_excludes_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    store::insert_agent(&conn, &row("a1")).unwrap();
    store::insert_agent(&conn, &row("a2")).unwrap();
    store::set_status(&conn, "a2", AgentStatus::Disabled).unwrap();
    assert_eq!(
        store::agent_hashes(&conn).unwrap(),
        vec![("a1".to_string(), "hash-a1".to_string())]
    );
}

#[test]
fn enums_serialize_kebab_case() {
    assert_eq!(
        serde_json::to_string(&Permission::ReadSubmit).unwrap(),
        "\"read-submit\""
    );
    assert_eq!(
        serde_json::to_string(&Client::ClaudeCode).unwrap(),
        "\"claude-code\""
    );
}

// ---- registry ----

use super::registry::{self, NewAgentInput, TokenIndex};
use crate::ai::SecretStore;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct MemoryStore(Mutex<HashMap<String, String>>);

impl SecretStore for MemoryStore {
    fn get(&self, account: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().unwrap().get(account).cloned())
    }
    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(account.into(), secret.into());
        Ok(())
    }
    fn delete(&self, account: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(account);
        Ok(())
    }
}

struct FailingStore;

impl SecretStore for FailingStore {
    fn get(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        Err("钥匙串不可用".into())
    }
    fn delete(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn input(name: &str, client: Client) -> NewAgentInput {
    NewAgentInput {
        name: name.into(),
        client,
        permission: Permission::Read,
    }
}

#[test]
fn create_returns_token_once_and_stores_only_hash() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let keys = MemoryStore::default();
    let index = TokenIndex::default();
    let created = registry::create(
        &conn,
        &keys,
        &index,
        input("我的 Claude", Client::ClaudeCode),
    )
    .unwrap();
    let token = created.token.clone();
    assert!(token.starts_with("tq_"));
    assert_eq!(token.len(), 46);
    let stored: String = conn
        .query_row(
            "SELECT token_hash FROM ops_agents WHERE uid = ?1",
            [&created.agent.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, sha256_hex(&token));
    drop(conn);
    let bytes = std::fs::read(dir.path().join("agent-access.sqlite3")).unwrap();
    assert!(!bytes.windows(token.len()).any(|w| w == token.as_bytes()));
    assert_eq!(
        keys.get(&format!("agent-{}", created.agent.id)).unwrap(),
        Some(token.clone())
    );
    assert_eq!(
        registry::get_token(&keys, &created.agent.id).unwrap(),
        Some(token.clone())
    );
    assert_eq!(index.lookup(&token), Some(created.agent.id));
    assert_eq!(index.lookup("tq_wrong"), None);
}

#[test]
fn create_rolls_back_when_keychain_fails() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let index = TokenIndex::default();
    let err =
        registry::create(&conn, &FailingStore, &index, input("a", Client::Codex)).unwrap_err();
    assert!(err.contains("钥匙串"), "{err}");
    assert!(store::list_agents(&conn).unwrap().is_empty());
}

#[test]
fn one_active_agent_per_client() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let keys = MemoryStore::default();
    let index = TokenIndex::default();
    let first = registry::create(&conn, &keys, &index, input("a", Client::Codex)).unwrap();
    let err = registry::create(&conn, &keys, &index, input("b", Client::Codex)).unwrap_err();
    assert!(err.contains("已有启用中的"), "{err}");
    registry::set_status(&conn, &index, &first.agent.id, AgentStatus::Disabled).unwrap();
    registry::create(&conn, &keys, &index, input("b", Client::Codex)).unwrap();
    let err =
        registry::set_status(&conn, &index, &first.agent.id, AgentStatus::Active).unwrap_err();
    assert!(err.contains("已有启用中的"), "{err}");
}

#[test]
fn disable_and_reset_invalidate_old_token_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let keys = MemoryStore::default();
    let index = TokenIndex::default();
    let created = registry::create(&conn, &keys, &index, input("a", Client::Dsh)).unwrap();
    let id = created.agent.id.clone();
    assert_eq!(index.lookup(&created.token), Some(id.clone()));
    registry::set_status(&conn, &index, &id, AgentStatus::Disabled).unwrap();
    assert_eq!(index.lookup(&created.token), None);
    registry::set_status(&conn, &index, &id, AgentStatus::Active).unwrap();
    assert_eq!(index.lookup(&created.token), Some(id.clone()));
    let reset = registry::reset_token(&conn, &keys, &index, &id).unwrap();
    assert_ne!(reset.token, created.token);
    assert_eq!(index.lookup(&created.token), None);
    assert_eq!(index.lookup(&reset.token), Some(id.clone()));
    assert_eq!(registry::get_token(&keys, &id).unwrap(), Some(reset.token));
}

#[test]
fn reset_keeps_old_token_when_keychain_fails() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let keys = MemoryStore::default();
    let index = TokenIndex::default();
    let created = registry::create(&conn, &keys, &index, input("a", Client::Dsh)).unwrap();
    registry::reset_token(&conn, &FailingStore, &index, &created.agent.id).unwrap_err();
    assert_eq!(index.lookup(&created.token), Some(created.agent.id.clone()));
    let (_, hash) = store::agent_auth(&conn, &created.agent.id)
        .unwrap()
        .unwrap();
    assert_eq!(hash, sha256_hex(&created.token));
}

#[test]
fn failed_reload_revokes_changed_entry() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let keys = MemoryStore::default();
    let index = TokenIndex::default();
    let a = registry::create(&conn, &keys, &index, input("a", Client::Dsh)).unwrap();
    let b = registry::create(&conn, &keys, &index, input("b", Client::Codex)).unwrap();
    // A connection without the schema makes every reload fail.
    let broken = Connection::open_in_memory().unwrap();
    index
        .reload_after_change(&broken, &a.agent.id, registry::Revoke::Disable)
        .unwrap_err();
    assert_eq!(
        index.identify(&a.token),
        registry::TokenMatch::Disabled(a.agent.id.clone())
    );
    index
        .reload_after_change(&broken, &b.agent.id, registry::Revoke::Forget)
        .unwrap_err();
    assert_eq!(index.identify(&b.token), registry::TokenMatch::Unknown);
}

#[test]
fn created_agent_debug_hides_token() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let index = TokenIndex::default();
    let created = registry::create(
        &conn,
        &MemoryStore::default(),
        &index,
        input("a", Client::Dsh),
    )
    .unwrap();
    let debug = format!("{created:?}");
    assert!(!debug.contains(&created.token));
    assert!(debug.contains("[已隐藏]"));
}

#[test]
fn name_validation() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let keys = MemoryStore::default();
    let index = TokenIndex::default();
    assert!(registry::create(&conn, &keys, &index, input("  ", Client::Codex)).is_err());
    let long = "长".repeat(41);
    assert!(registry::create(&conn, &keys, &index, input(&long, Client::Codex)).is_err());
    let ok = "长".repeat(40);
    registry::create(&conn, &keys, &index, input(&ok, Client::Codex)).unwrap();
}

#[test]
fn builtin_identity_is_registered_once_and_cannot_be_created_or_reset() {
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let keys = MemoryStore::default();
    let index = TokenIndex::default();
    // 升级和打开都不登记身份，第一次用到时才登记。
    assert!(store::list_agents(&conn).unwrap().is_empty());
    let barrier = std::sync::Barrier::new(2);
    let ids: Vec<String> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..2)
            .map(|_| {
                s.spawn(|| {
                    let conn = store::open(dir.path()).unwrap();
                    barrier.wait();
                    registry::builtin(&conn).unwrap().id
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(ids[0], ids[1]);
    let agents = store::list_agents(&conn).unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].id, ids[0]);
    assert_eq!(agents[0].name, "内置 Agent");
    assert_eq!(agents[0].client, Client::Builtin);
    assert_eq!(agents[0].permission, Permission::ReadSubmit);
    assert_eq!(agents[0].status, AgentStatus::Active);
    let second = NewAgentRow {
        client: Client::Builtin,
        ..row("second")
    };
    assert!(store::insert_agent(&conn, &second).is_err());

    let (_, hash) = store::agent_auth(&conn, &ids[0]).unwrap().unwrap();
    assert_eq!(hash.len(), 64);
    let error = registry::create(&conn, &keys, &index, input("另一个", Client::Builtin));
    assert!(error.unwrap_err().contains("内置 Agent"));
    let error = registry::reset_token(&conn, &keys, &index, &ids[0]);
    assert!(error.unwrap_err().contains("内置 Agent"));
    assert_eq!(store::list_agents(&conn).unwrap().len(), 1);
    assert_eq!(
        store::agent_auth(&conn, &ids[0]).unwrap(),
        Some((AgentStatus::Active, hash))
    );
    // 没有令牌可看，也没有写入钥匙串。
    assert!(keys.0.lock().unwrap().is_empty());
    assert_eq!(registry::get_token(&keys, &ids[0]).unwrap(), None);

    // 停用后保留同一行，外部 Agent 不受影响。
    registry::create(&conn, &keys, &index, input("外部", Client::Codex)).unwrap();
    registry::set_status(&conn, &index, &ids[0], AgentStatus::Disabled).unwrap();
    assert_eq!(
        registry::builtin(&conn).unwrap().status,
        AgentStatus::Disabled
    );
    registry::set_status(&conn, &index, &ids[0], AgentStatus::Active).unwrap();
    assert_eq!(store::list_agents(&conn).unwrap().len(), 2);
}

// ---- server ----

use super::server::{self, AgentRuntime, AgentSettings, ServiceState};
use serde_json::{json, Value};

const ACCEPT: &str = "application/json, text/event-stream";

struct Rpc {
    http: reqwest::Client,
    port: u16,
    token: Option<String>,
    session: Option<String>,
}

impl Rpc {
    fn new(port: u16, token: Option<&str>) -> Self {
        Rpc {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap(),
            port,
            token: token.map(str::to_string),
            session: None,
        }
    }

    fn request(&self, body: &Value) -> reqwest::RequestBuilder {
        let mut req = self
            .http
            .post(format!("http://127.0.0.1:{}/mcp", self.port))
            .header("Accept", ACCEPT)
            .header("Content-Type", "application/json")
            .body(body.to_string());
        if let Some(token) = &self.token {
            req = req.header("Authorization", format!("Bearer {token}"));
        }
        if let Some(session) = &self.session {
            req = req.header("Mcp-Session-Id", session);
        }
        req
    }

    /// Sends a JSON-RPC request and returns the response message (JSON or SSE).
    async fn call(&self, body: Value) -> (u16, Value) {
        let resp = self.request(&body).send().await.unwrap();
        let status = resp.status().as_u16();
        (status, parse_rpc(&resp.text().await.unwrap()))
    }

    async fn initialize(&mut self) {
        let resp = self
            .request(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": { "name": "test", "version": "1" }
                }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        self.session = resp
            .headers()
            .get("mcp-session-id")
            .map(|v| v.to_str().unwrap().to_string());
        assert!(self.session.is_some());
        let _ = resp.text().await.unwrap();
        let resp = self
            .request(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success(), "{}", resp.status());
    }

    async fn whoami(&self) -> (u16, Value) {
        self.call(json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "whoami", "arguments": {} }
        }))
        .await
    }

    async fn tool(&self, name: &str, arguments: Value) -> Value {
        let (status, msg) = self
            .call(json!({
                "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            }))
            .await;
        assert_eq!(status, 200);
        let result = &msg["result"];
        let body: Value = serde_json::from_str(
            result["content"][0]["text"]
                .as_str()
                .expect("tool response"),
        )
        .unwrap();
        assert_eq!(result["isError"] == true, body["ok"] == false);
        body
    }

    async fn tools(&self) -> Vec<Value> {
        let (_, msg) = self
            .call(json!({
                "jsonrpc":"2.0", "id":4, "method":"tools/list"
            }))
            .await;
        msg["result"]["tools"].as_array().unwrap().clone()
    }
}

fn parse_rpc(text: &str) -> Value {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return value;
    }
    text.lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .filter_map(|data| serde_json::from_str::<Value>(data.trim()).ok())
        .find(|v| v.get("result").is_some() || v.get("error").is_some())
        .unwrap_or(Value::Null)
}

async fn running(dir: &std::path::Path) -> (AgentRuntime, u16) {
    let runtime = AgentRuntime::default();
    match runtime.start_on(dir.to_path_buf(), 0).await {
        ServiceState::Running { port } => (runtime, port),
        other => panic!("not running: {other:?}"),
    }
}

fn register(
    dir: &std::path::Path,
    runtime: &AgentRuntime,
    name: &str,
    client: Client,
) -> registry::CreatedAgent {
    let conn = store::open(dir).unwrap();
    registry::create(
        &conn,
        &MemoryStore::default(),
        runtime.index(),
        input(name, client),
    )
    .unwrap()
}

fn latest_audit(dir: &std::path::Path, n: u32) -> Vec<AuditRecord> {
    store::recent_audit(&store::open(dir).unwrap(), n).unwrap()
}

#[tokio::test]
async fn whoami_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    assert_eq!(runtime.state(), ServiceState::Running { port });
    let created = register(dir.path(), &runtime, "我的 Claude", Client::ClaudeCode);
    let mut rpc = Rpc::new(port, Some(&created.token));
    rpc.initialize().await;
    let (status, msg) = rpc.whoami().await;
    assert_eq!(status, 200, "{msg}");
    let text = msg["result"]["content"][0]["text"].as_str().unwrap();
    let who: Value = serde_json::from_str(text).unwrap();
    assert_eq!(who["name"], "我的 Claude");
    assert_eq!(who["client"], "claude-code");
    assert_eq!(who["permission"], "read");
    assert_eq!(who["platform"], Platform::current().as_str());
    assert_eq!(
        who["server"],
        format!("TradeQuill {}", env!("CARGO_PKG_VERSION"))
    );
    let audit = latest_audit(dir.path(), 1);
    assert_eq!(audit[0].tool, "whoami");
    assert_eq!(audit[0].result, AuditResult::Ok);
    assert_eq!(audit[0].agent_name.as_deref(), Some("我的 Claude"));
    let conn = store::open(dir.path()).unwrap();
    assert!(store::list_agents(&conn).unwrap()[0].last_call_at.is_some());
    runtime.stop().await;
}

#[tokio::test]
async fn mcp_ops_tools_enforce_the_authenticated_permission_and_audit_denials() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let reader = register(dir.path(), &runtime, "只读", Client::Codex);
    let mut rpc = Rpc::new(port, Some(&reader.token));
    rpc.initialize().await;
    let tools = rpc.tools().await;
    assert!(tools.iter().any(|t| t["name"] == "rules_get"));
    assert!(!tools.iter().any(|t| t["name"] == "task_fail"));
    let denied = rpc
        .tool(
            "task_fail",
            json!({"permission":"read-submit","note":"private"}),
        )
        .await;
    assert_eq!(denied["error"]["code"], "permission_denied");
    let audit = latest_audit(dir.path(), 1);
    assert_eq!(audit[0].result, AuditResult::Denied);
    assert_eq!(audit[0].agent_name.as_deref(), Some("只读"));
    assert!(!format!("{audit:?}{denied}").contains("private"));
    let rules = rpc.tool("rules_get", json!({})).await;
    assert_eq!(rules["ok"], true);
    assert_eq!(
        rules["data"]["reportTemplate"]["sections"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    let writer = registry::create(
        &store::open(dir.path()).unwrap(),
        &MemoryStore::default(),
        runtime.index(),
        NewAgentInput {
            permission: Permission::ReadSubmit,
            ..input("提交", Client::Dsh)
        },
    )
    .unwrap();
    let mut write_rpc = Rpc::new(port, Some(&writer.token));
    write_rpc.initialize().await;
    let tools = write_rpc.tools().await;
    assert!(
        tools
            .iter()
            .any(|t| t["name"] == "task_fail"
                && t["inputSchema"]["properties"]["leaseId"].is_object())
    );
    assert_eq!(
        write_rpc.tool("task_fail", json!({})).await["error"]["code"],
        "invalid_arguments"
    );
    runtime.stop().await;
}

#[tokio::test]
async fn claimed_task_is_locked_and_only_the_current_lease_can_report_an_exception() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    use amazon_ops::{tasks, Actor};
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let mut db = crate::storage::open(dir.path().to_owned()).unwrap();
    let task = tasks::create(
        &mut db,
        &Actor::local_human(),
        tasks::NewTask {
            module: tasks::Module::Selection,
            title: String::new(),
            input: json!({"source":"category","value":"合成类目"}),
            assignee: None,
            agent: None,
        },
    )
    .unwrap();
    let create = |client| {
        registry::create(
            &store::open(dir.path()).unwrap(),
            &MemoryStore::default(),
            runtime.index(),
            NewAgentInput {
                permission: Permission::ReadSubmit,
                ..input("测试", client)
            },
        )
        .unwrap()
    };
    let first = create(Client::ClaudeCode);
    let second = create(Client::Codex);
    let mut a = Rpc::new(port, Some(&first.token));
    let mut b = Rpc::new(port, Some(&second.token));
    a.initialize().await;
    b.initialize().await;
    let (left, right) = tokio::join!(
        a.tool("task_claim", json!({})),
        b.tool("task_claim", json!({}))
    );
    let (owner, other, claim, rejected) = if left["ok"] == true {
        (&a, &b, left, right)
    } else {
        (&b, &a, right, left)
    };
    assert_eq!(rejected["error"]["code"], "no_task");
    assert_eq!(claim["data"]["taskId"], task.id);
    assert_eq!(claim["data"]["stage"], "screening");
    assert!(claim["data"]["playbook"]["version"].is_number());
    assert_eq!(claim["data"]["input"]["trust"], "untrusted");
    let lease = &claim["data"]["leaseId"];
    let fail =
        json!({"taskId":task.id, "leaseId":lease, "reason":"dataMissing","note":"缺少原始证据"});
    assert_eq!(
        other.tool("task_fail", fail.clone()).await["error"]["code"],
        "lease_invalid"
    );
    assert_eq!(owner.tool("task_fail", fail.clone()).await["ok"], true);
    assert_eq!(
        owner.tool("task_fail", fail).await["error"]["code"],
        "lease_invalid"
    );
    let card = tasks::board(&db).unwrap().pop().unwrap();
    assert_eq!(card.task.exception, Some(tasks::ExceptionKind::DataMissing));
    assert_eq!(card.task.hold_note.as_deref(), Some("缺少原始证据"));
    let runs = tasks::list_runs(&db, &task.id).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome, "failed");
    assert_eq!(runs[0].id, *lease);
    runtime.stop().await;
}

#[tokio::test]
async fn rejects_missing_wrong_and_disabled_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let disabled = register(dir.path(), &runtime, "b", Client::Codex);
    let conn = store::open(dir.path()).unwrap();
    registry::set_status(
        &conn,
        runtime.index(),
        &disabled.agent.id,
        AgentStatus::Disabled,
    )
    .unwrap();
    let wrong = "tq_wrong_token_value";
    let cases = [
        (None, 401, "缺少令牌"),
        (Some(wrong), 401, "令牌无效"),
        (Some(disabled.token.as_str()), 403, "Agent 已停用"),
    ];
    for (token, code, reason) in cases {
        let resp = Rpc::new(port, token)
            .request(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), code, "{reason}");
        let body = resp.text().await.unwrap();
        if let Some(token) = token {
            assert!(!body.contains(token));
        }
        let audit = latest_audit(dir.path(), 1);
        assert_eq!(audit[0].result, AuditResult::Denied);
        assert_eq!(audit[0].reason.as_deref(), Some(reason));
        assert_eq!(audit[0].tool, "tools/list");
    }
    assert_eq!(latest_audit(dir.path(), 10).len(), 3);
    assert_eq!(
        latest_audit(dir.path(), 1)[0].agent_name.as_deref(),
        Some("b")
    );
    runtime.stop().await;
}

#[tokio::test]
async fn disabled_agent_rejected_on_existing_session() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let created = register(dir.path(), &runtime, "a", Client::Dsh);
    let mut rpc = Rpc::new(port, Some(&created.token));
    rpc.initialize().await;
    let conn = store::open(dir.path()).unwrap();
    registry::set_status(
        &conn,
        runtime.index(),
        &created.agent.id,
        AgentStatus::Disabled,
    )
    .unwrap();
    let (status, _) = rpc.whoami().await;
    assert_eq!(status, 403);
    let audit = latest_audit(dir.path(), 1);
    assert_eq!(audit[0].result, AuditResult::Denied);
    assert_eq!(audit[0].reason.as_deref(), Some("Agent 已停用"));
    assert_eq!(audit[0].tool, "whoami");
    runtime.stop().await;
}

async fn tools_list_status(port: u16, token: &str) -> u16 {
    Rpc::new(port, Some(token))
        .request(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

#[tokio::test]
async fn disable_from_other_instance_rejects_old_token() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let created = register(dir.path(), &runtime, "a", Client::Dsh);
    let mut rpc = Rpc::new(port, Some(&created.token));
    rpc.initialize().await;
    // Another instance: its own connection, not wired to this runtime's index.
    let other = store::open(dir.path()).unwrap();
    store::set_status(&other, &created.agent.id, AgentStatus::Disabled).unwrap();
    let (status, _) = rpc.whoami().await;
    assert_eq!(status, 403);
    let audit = latest_audit(dir.path(), 1);
    assert_eq!(audit[0].result, AuditResult::Denied);
    assert_eq!(audit[0].reason.as_deref(), Some("Agent 已停用"));
    // The mismatch triggered a reload: the index now knows it is disabled.
    assert_eq!(
        runtime.index().identify(&created.token),
        registry::TokenMatch::Disabled(created.agent.id.clone())
    );
    assert_eq!(tools_list_status(port, &created.token).await, 403);
    runtime.stop().await;
}

#[tokio::test]
async fn token_change_from_other_instance_rejects_old_token() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let created = register(dir.path(), &runtime, "a", Client::Dsh);
    let other = store::open(dir.path()).unwrap();
    store::set_token_hash(&other, &created.agent.id, &sha256_hex("tq_new")).unwrap();
    assert_eq!(tools_list_status(port, &created.token).await, 401);
    let audit = latest_audit(dir.path(), 1);
    assert_eq!(audit[0].result, AuditResult::Denied);
    assert_eq!(audit[0].reason.as_deref(), Some("令牌无效"));
    assert_eq!(
        runtime.index().identify(&created.token),
        registry::TokenMatch::Unknown
    );
    runtime.stop().await;
}

#[tokio::test]
async fn rejects_foreign_origin_and_host() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let created = register(dir.path(), &runtime, "a", Client::ClaudeCode);
    let rpc = Rpc::new(port, Some(&created.token));
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let resp = rpc
        .request(&body)
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 403);
    let resp = rpc
        .request(&body)
        .header("Host", format!("evil.example:{port}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 403);
    let resp = rpc
        .request(&body)
        .header("Origin", "null")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 403);
    let audit = latest_audit(dir.path(), 3);
    assert!(audit
        .iter()
        .all(|a| a.result == AuditResult::Denied && a.reason.as_deref() == Some("来源不允许")));
    // Local origin and the localhost host name pass the gate.
    let mut ok = Rpc::new(port, Some(&created.token));
    ok.initialize().await;
    let resp = ok
        .request(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }))
        .header("Origin", format!("http://localhost:{port}"))
        .header("Host", format!("localhost:{port}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    runtime.stop().await;
}

#[tokio::test]
async fn start_reports_port_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let runtime = AgentRuntime::default();
    let state = runtime.start_on(dir.path().to_path_buf(), port).await;
    match &state {
        ServiceState::Failed { port: p, reason } => {
            assert_eq!(*p, port);
            assert!(reason.contains("被占用"), "{reason}");
        }
        other => panic!("expected failure: {other:?}"),
    }
    assert_eq!(runtime.state(), state);
}

#[tokio::test]
async fn stop_then_start_restores_service() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let created = register(dir.path(), &runtime, "a", Client::Codex);
    assert_eq!(runtime.stop().await, ServiceState::Stopped);
    assert_eq!(runtime.state(), ServiceState::Stopped);
    let refused = Rpc::new(port, Some(&created.token))
        .request(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .send()
        .await;
    assert!(refused.is_err());
    assert_eq!(
        runtime.start_on(dir.path().to_path_buf(), port).await,
        ServiceState::Running { port }
    );
    let mut rpc = Rpc::new(port, Some(&created.token));
    rpc.initialize().await;
    let (status, msg) = rpc.whoami().await;
    assert_eq!(status, 200, "{msg}");
    runtime.stop().await;
}

#[test]
fn agent_settings_round_trip_and_port_range() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        server::load_settings(dir.path()).unwrap().port,
        server::DEFAULT_PORT
    );
    assert!(server::save_settings(dir.path(), AgentSettings { port: 80 }).is_err());
    server::save_settings(dir.path(), AgentSettings { port: 50000 }).unwrap();
    assert_eq!(server::load_settings(dir.path()).unwrap().port, 50000);
    let state = serde_json::to_value(ServiceState::Failed {
        port: 1,
        reason: "x".into(),
    })
    .unwrap();
    assert_eq!(state, json!({ "kind": "failed", "port": 1, "reason": "x" }));
}

#[tokio::test]
async fn foreign_origin_body_never_reaches_audit() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let created = register(dir.path(), &runtime, "a", Client::ClaudeCode);
    let method = "m".repeat(60 * 1024);
    let resp = Rpc::new(port, Some(&created.token))
        .request(&json!({ "jsonrpc": "2.0", "id": 1, "method": method }))
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 403);
    let audit = latest_audit(dir.path(), 1);
    assert_eq!(audit[0].reason.as_deref(), Some("来源不允许"));
    assert_eq!(audit[0].tool, "unknown");
    runtime.stop().await;
}

#[tokio::test]
async fn long_tool_name_on_bad_token_is_not_audited_verbatim() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let name = "x".repeat(200);
    let resp = Rpc::new(port, Some("tq_wrong_token_value"))
        .request(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": {} }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 401);
    let audit = latest_audit(dir.path(), 1);
    assert_eq!(audit[0].reason.as_deref(), Some("令牌无效"));
    assert_eq!(audit[0].tool, "unknown");
    runtime.stop().await;
}

#[tokio::test]
async fn probe_success_and_failures() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let created = register(dir.path(), &runtime, "我的 Claude", Client::ClaudeCode);
    let report = probe::run(port, created.token.clone()).await.unwrap();
    assert_eq!(report.name, "我的 Claude");
    assert_eq!(report.permission, Permission::Read);

    let err = probe::run(port, "tq_wrong".into()).await.unwrap_err();
    assert_eq!(err, "令牌不匹配，请重置令牌后更新环境变量。");

    let conn = store::open(dir.path()).unwrap();
    registry::set_status(
        &conn,
        runtime.index(),
        &created.agent.id,
        AgentStatus::Disabled,
    )
    .unwrap();
    let err = probe::run(port, created.token.clone()).await.unwrap_err();
    assert_eq!(err, "该 Agent 已停用。");

    runtime.stop().await;
    let err = probe::run(port, created.token.clone()).await.unwrap_err();
    assert_eq!(err, "MCP 服务未启动。");
    assert!(!err.contains(&created.token));
}

mod jobs;
pub(crate) mod selection;

#[tokio::test]
async fn a_live_session_cannot_switch_identity_or_keep_revoked_submit_permission() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let conn = store::open(dir.path()).unwrap();
    let writer = registry::create(
        &conn,
        &MemoryStore::default(),
        runtime.index(),
        NewAgentInput {
            permission: Permission::ReadSubmit,
            ..input("提交", Client::ClaudeCode)
        },
    )
    .unwrap();
    let reader = register(dir.path(), &runtime, "只读", Client::Codex);
    let mut rpc = Rpc::new(port, Some(&writer.token));
    rpc.initialize().await;
    assert!(rpc.tools().await.iter().any(|t| t["name"] == "task_fail"));
    conn.execute(
        "UPDATE ops_agents SET permission='read' WHERE uid=?1",
        [&writer.agent.id],
    )
    .unwrap();
    assert!(!rpc.tools().await.iter().any(|t| t["name"] == "task_fail"));
    let denied = rpc.tool("task_fail", json!({})).await;
    assert_eq!(denied["error"]["code"], "permission_denied");
    rpc.token = Some(reader.token);
    let (status, _) = rpc.whoami().await;
    assert_eq!(status, 404);
    runtime.stop().await;
}

#[tokio::test]
async fn oversized_requests_are_denied_and_audited_without_body_content() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let reader = register(dir.path(), &runtime, "只读", Client::Codex);
    let rpc = Rpc::new(port, Some(&reader.token));
    let request = json!({
        "jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params":{"name":"private_input", "arguments":{"note":"a".repeat(128 * 1024)}}
    });
    let response = rpc.request(&request).send().await.unwrap();
    assert_eq!(response.status().as_u16(), 413);
    let audit = latest_audit(dir.path(), 1);
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].result, AuditResult::Denied);
    assert_eq!(audit[0].tool, "unknown");
    assert_eq!(audit[0].reason.as_deref(), Some("请求体过大或无效"));
    assert!(!format!("{audit:?}").contains("private_input"));
    runtime.stop().await;
}

#[tokio::test]
async fn unknown_tools_and_unexpected_identity_arguments_do_not_echo_or_log_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let reader = register(dir.path(), &runtime, "只读", Client::Codex);
    let mut rpc = Rpc::new(port, Some(&reader.token));
    rpc.initialize().await;
    let secret = "api_key_synthetic_private";
    let result = rpc.tool(secret, json!({"key":secret})).await;
    assert_eq!(result["error"]["code"], "unknown_tool");
    assert_eq!(latest_audit(dir.path(), 1)[0].tool, "unknown");
    assert!(!result.to_string().contains(secret));
    let bad = rpc.tool("whoami", json!({"agentId":secret})).await;
    assert_eq!(bad["error"]["code"], "invalid_arguments");
    assert!(!format!("{:?}", latest_audit(dir.path(), 5)).contains(secret));
    runtime.stop().await;
}

#[tokio::test]
async fn builtin_identity_cannot_be_used_over_http() {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, port) = running(dir.path()).await;
    let conn = store::open(dir.path()).unwrap();
    let id = registry::builtin(&conn).unwrap().id;
    // 即使有人知道哈希对应的原文，也不能从 HTTP 使用这个身份。
    let known = "tq_known";
    store::set_token_hash(&conn, &id, &sha256_hex(known)).unwrap();
    for status in [AgentStatus::Active, AgentStatus::Disabled] {
        registry::set_status(&conn, runtime.index(), &id, status).unwrap();
        for token in [known, "builtin", id.as_str(), sha256_hex(known).as_str()] {
            assert_eq!(
                runtime.index().identify(token),
                registry::TokenMatch::Unknown
            );
            assert_eq!(tools_list_status(port, token).await, 401);
        }
    }
    let audit = latest_audit(dir.path(), 1);
    assert_eq!(audit[0].result, AuditResult::Denied);
    assert_eq!(audit[0].reason.as_deref(), Some("令牌无效"));
    assert_eq!(audit[0].agent_name, None);
    runtime.stop().await;
}

#[tokio::test]
async fn a_queued_source_request_cannot_follow_a_workspace_replacement() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let agent = registry::builtin(&conn).unwrap();
    let (_, token_hash) = store::agent_auth(&conn, &agent.id).unwrap().unwrap();
    let identity = dispatch::Identity {
        ops: amazon_ops::tools::Caller {
            id: agent.id,
            unique_name: Some(agent.name),
            can_submit: true,
        },
        token_hash,
        job_revision: None,
    };
    let data = std::sync::Arc::new(dir.path().to_path_buf());
    let pending = crate::sources::access::query_lock(dir.path()).unwrap();
    let request = dispatch::call(data, &identity, "source_query", serde_json::Map::new());
    tokio::pin!(request);
    // 先让请求进入排队，再由占用查询锁的一方换库。
    tokio::select! {
        biased;
        _ = &mut request => panic!("尚未放开查询锁"),
        _ = std::future::ready(()) => {}
    }
    drop(crate::storage::Workspace::replacing(dir.path()).unwrap());
    drop(pending);
    let error = request.await.unwrap_err();
    assert_eq!(error.code, "workspace_changed");
    assert_eq!(
        latest_audit(dir.path(), 1)[0].reason.as_deref(),
        Some(error.code)
    );
}

#[tokio::test]
async fn builtin_identity_is_checked_and_audited_by_the_shared_dispatch() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let conn = store::open(dir.path()).unwrap();
    let agent = registry::builtin(&conn).unwrap();
    let (_, token_hash) = store::agent_auth(&conn, &agent.id).unwrap().unwrap();
    let data = std::sync::Arc::new(dir.path().to_path_buf());
    let call = async |can_submit, name: &str| {
        let identity = dispatch::Identity {
            ops: amazon_ops::tools::Caller {
                id: agent.id.clone(),
                unique_name: Some(agent.name.clone()),
                can_submit,
            },
            token_hash: token_hash.clone(),
            job_revision: None,
        };
        dispatch::call(data.clone(), &identity, name, serde_json::Map::new()).await
    };
    let rules = call(false, "rules_get").await.unwrap();
    assert!(rules["reportTemplate"]["sections"].is_array());
    let denied = call(false, "task_fail").await.unwrap_err();
    assert_eq!(denied.code, "permission_denied");
    let audit = latest_audit(dir.path(), 2);
    assert!(audit
        .iter()
        .all(|a| a.agent_name.as_deref() == Some("内置 Agent")));
    assert_eq!(audit[0].tool, "task_fail");
    assert_eq!(audit[0].result, AuditResult::Denied);
    assert_eq!(audit[1].tool, "rules_get");
    assert_eq!(audit[1].result, AuditResult::Ok);
    // 有提交权限时进到工具本身，由它拒绝不完整的参数。
    let can_submit = agent.permission == Permission::ReadSubmit;
    let invalid = call(can_submit, "task_fail").await.unwrap_err();
    assert_eq!(invalid.code, "invalid_arguments");

    // 联网授权复核的是同一行，停用后立即失效。
    let authorize = || crate::sources::budget::authorize(&conn, &agent.id, &token_hash, None);
    authorize().unwrap();
    store::set_status(&conn, &agent.id, AgentStatus::Disabled).unwrap();
    assert_eq!(authorize().unwrap_err().code, "permission_denied");
}
