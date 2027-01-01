//! 平台工具的唯一调用入口。权限检查、数据源排队与预算、业务库共享访问和审计都在这里，
//! 接入层只负责核实身份和包装结果。

use super::store;
use super::*;
use amazon_ops::tools::{self, ToolError};
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

pub(super) const UNKNOWN_TOOL: &str = "unknown";

/// 已核实的调用方。令牌哈希用于在联网前后复核授权。
#[derive(Clone)]
pub(crate) struct Identity {
    pub ops: tools::Caller,
    pub token_hash: String,
    /// 后台任务启动时的授权版本。等待查询锁或钥匙串期间停用再启用也要拒绝。
    pub job_revision: Option<i64>,
}

/// 按身份权限执行一个平台工具，成功和失败都写审计。
pub(crate) async fn call(
    dir: Arc<PathBuf>,
    id: &Identity,
    name: &str,
    args: Map<String, Value>,
) -> Result<Value, ToolError> {
    // 进入数据源队列之前记下本次工作区。排队时让出读锁，执行时再次核对。
    let expected = match crate::storage::Workspace::read(&dir) {
        Ok((workspace, _)) => workspace,
        Err(_) => {
            let error = ToolError::unavailable();
            audit(dir, id.ops.id.clone(), name, Instant::now(), Some(&error)).await;
            return Err(error);
        }
    };
    call_in(dir, id, name, args, expected, None).await
}

/// 多轮对话在最初选定的业务库中执行，防止等待模型期间换库后读写新数据。
pub(crate) async fn call_in(
    dir: Arc<PathBuf>,
    id: &Identity,
    name: &str,
    args: Map<String, Value>,
    workspace: crate::storage::Workspace,
    read_lease: Option<(String, String)>,
) -> Result<Value, ToolError> {
    let started = Instant::now();
    let outcome = execute(dir.clone(), id.clone(), name, args, workspace, read_lease).await;
    audit(
        dir,
        id.ops.id.clone(),
        name,
        started,
        outcome.as_ref().err(),
    )
    .await;
    outcome
}

async fn execute(
    dir: Arc<PathBuf>,
    id: Identity,
    name: &str,
    args: Map<String, Value>,
    workspace: crate::storage::Workspace,
    read_lease: Option<(String, String)>,
) -> Result<Value, ToolError> {
    let tool = tools::TOOLS
        .iter()
        .find(|t| t.name == name)
        .ok_or_else(|| ToolError::new("unknown_tool", "工具不存在。"))?;
    let Identity {
        ops: caller,
        token_hash,
        job_revision,
    } = id;
    if !tool.allowed(&caller) {
        return Err(ToolError::new(
            "permission_denied",
            "当前 Agent 无权调用此工具。",
        ));
    }
    // 同机排队后重新读缓存。即使客户端断开，已发出的请求也要完成记账。
    static SOURCE_QUEUE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let slot = if tool.uses_source() {
        Some(SOURCE_QUEUE.lock().await)
    } else {
        None
    };
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let _query_lock = tool
            .uses_source()
            .then(|| crate::sources::access::query_lock(&dir))
            .transpose()?;
        let auth = if tool.uses_source() || job_revision.is_some() {
            let local = store::open(&dir)?;
            crate::sources::budget::authorize(&local, &caller.id, &token_hash, job_revision)?;
            Some(local)
        } else {
            None
        };
        let _access = crate::storage::shared_access()?;
        let _guard = workspace_guard(&dir, workspace)?;
        let mut db = crate::storage::open((*dir).clone())?;
        if let Some((task, lease)) = read_lease {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tools::check_lease(&tx, &caller, &task, &lease)?;
            let value = tool.call_in_transaction(&tx, &caller, Value::Object(args))?;
            tx.commit()?;
            return Ok(value);
        }
        let result = tool.call_with_source(&mut db, &caller, Value::Object(args), |conn, query| {
            crate::sources::query::Proxy {
                dir: &dir,
                caller: &caller,
                token_hash: &token_hash,
                job_revision,
                store: &crate::source_keys(),
                endpoint: crate::sources::ENDPOINT,
            }
            .send(conn, query)
        });
        if let Some(local) = auth.filter(|_| tool.uses_source()) {
            crate::sources::budget::authorize(&local, &caller.id, &token_hash, job_revision)?;
        }
        result
    })
    .await
    .map_err(|_| ToolError::unavailable())?
}

/// 领取工具会开始租约，还可能推进阶段。调用方根据实际返回的说明书核对预算，
/// 检查不通过时回滚全部变化。这里在阻塞线程执行，调用方随后记录本次审计。
pub(crate) fn claim<T, E: From<ToolError>>(
    dir: &std::path::Path,
    caller: &tools::Caller,
    task: &str,
    workspace: crate::storage::Workspace,
    approve: impl FnOnce(&rusqlite::Transaction<'_>, &Value) -> Result<T, E>,
) -> Result<(Value, T), E> {
    let tool = tools::TOOLS
        .iter()
        .find(|tool| tool.name == "task_claim")
        .ok_or_else(ToolError::unavailable)?;
    let _access = crate::storage::shared_access().map_err(ToolError::from)?;
    let _guard = workspace_guard(dir, workspace)?;
    let mut db = crate::storage::open(dir.to_owned()).map_err(ToolError::from)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(ToolError::from)?;
    let claim = tool.call_in_transaction(&tx, caller, serde_json::json!({"taskId": task}))?;
    let checked = approve(&tx, &claim)?;
    tx.commit().map_err(ToolError::from)?;
    Ok((claim, checked))
}

/// 打开业务库前取得共享锁，并保持到本次调用完成。
pub(crate) fn workspace_guard(
    dir: &std::path::Path,
    expected: crate::storage::Workspace,
) -> Result<std::fs::File, ToolError> {
    let (current, guard) = crate::storage::Workspace::read(dir)?;
    if expected != current {
        return Err(ToolError::new(
            "workspace_changed",
            "本地数据已被替换，请重新选择资料。",
        ));
    }
    Ok(guard)
}

/// 按结果写一条审计。成功的调用同时更新该 Agent 的最近调用时间。
pub(crate) async fn audit(
    dir: Arc<PathBuf>,
    agent_id: String,
    name: &str,
    started: Instant,
    error: Option<&ToolError>,
) {
    let reason = error.map(|e| e.code);
    let result = match reason {
        None => AuditResult::Ok,
        Some("permission_denied" | "lease_invalid" | "scope_denied" | "AGENT_DISABLED") => {
            AuditResult::Denied
        }
        Some(_) => AuditResult::Error,
    };
    let entry = AuditEntry {
        agent_id: Some(agent_id.clone()),
        tool: audit_label(name),
        result,
        reason,
        duration_ms: started.elapsed().as_millis() as u64,
    };
    record(dir, entry, reason.is_none().then_some(agent_id)).await;
}

/// 只记录已知方法和工具名，避免把误填在方法名里的令牌或业务数据写入日志。
pub(super) fn audit_label(name: &str) -> String {
    if matches!(
        name,
        "initialize"
            | "notifications/initialized"
            | "ping"
            | "tools/list"
            | "tools/call"
            | "whoami"
    ) || tools::TOOLS.iter().any(|t| t.name == name)
    {
        name.to_string()
    } else {
        UNKNOWN_TOOL.into()
    }
}

/// Appends an audit row (and touches `last_call_at` for `touch`) off the
/// async runtime. Failures are swallowed: audit must not break the call.
pub(super) async fn record(dir: Arc<PathBuf>, entry: AuditEntry, touch: Option<String>) {
    let _ = tokio::task::spawn_blocking(move || -> Result<(), String> {
        let conn = store::open(&dir)?;
        store::append_audit(&conn, &entry)?;
        if let Some(id) = touch {
            store::touch_last_call(&conn, &id)?;
        }
        Ok(())
    })
    .await;
}
