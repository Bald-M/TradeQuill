//! 会话附带的任务资料，以及把选定的消息附到任务（#70）。
//!
//! `chat_*` 三张表是私有的，只留在本机：运营表（`ops_*`）不得引用它们，团队同步（#71）的
//! 清单也不得列入。对话内容只有经 [`attach`] 由成员选定、确认后，才以副本进入运营表。

use super::*;
use crate::{ai::agent::host::identity, storage};
use amazon_ops::{
    conversations::{self, AttachedMessage, Error, NewConversation, TaskConversation},
    Actor,
};
use std::collections::HashSet;

type Result<T> = std::result::Result<T, Error>;

/// schema 24：会话附带的任务和候选，回复里数字的核对结果，以及工具调用记录。
pub fn migrate(transaction: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "ALTER TABLE chat_sessions ADD COLUMN task_id TEXT;
         ALTER TABLE chat_sessions ADD COLUMN candidate_id TEXT
            CHECK (candidate_id IS NULL OR task_id IS NOT NULL);
         CREATE INDEX chat_sessions_task_idx ON chat_sessions(task_id);
         CREATE INDEX chat_sessions_candidate_idx ON chat_sessions(candidate_id);
         ALTER TABLE chat_messages ADD COLUMN citations TEXT NOT NULL DEFAULT '[]'
            CHECK (json_valid(citations) AND json_type(citations) = 'array');
         CREATE TABLE chat_tool_calls (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            message_id INTEGER NOT NULL,
            position INTEGER NOT NULL CHECK (position >= 0),
            tool TEXT NOT NULL,
            ok INTEGER NOT NULL CHECK (ok IN (0, 1)),
            error_code TEXT,
            called_at TEXT NOT NULL,
            CHECK (ok = 0 OR error_code IS NULL),
            UNIQUE (message_id, position)
         );",
    )
}

pub(crate) fn unavailable() -> Error {
    Error::new(
        "CHAT_UNAVAILABLE",
        "无法访问本地对话数据，请重试。仍然失败时请重启应用。",
    )
}

/// 在阻塞线程里打开业务库并执行 `operation`。
pub(crate) async fn access<T: Send + 'static>(
    dir: PathBuf,
    operation: impl FnOnce(&Path, &mut Connection, storage::Workspace) -> Result<T> + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(move || {
        // 正在备份、恢复或需要重启时，原因可以直接告诉用户。
        let _access =
            storage::shared_access().map_err(|reason| Error::new("CHAT_UNAVAILABLE", reason))?;
        let (workspace, _guard) = storage::Workspace::read(&dir).map_err(|_| unavailable())?;
        let mut db = storage::open(dir.clone()).map_err(|_| unavailable())?;
        operation(&dir, &mut db, workspace)
    })
    .await
    .map_err(|_| unavailable())?
}

fn missing() -> Error {
    Error::new(
        "CONTEXT_NOT_FOUND",
        "附带的任务或候选不存在、已删除，或候选不属于该任务。请重新选择，或移除附带的资料。",
    )
}

fn found(connection: &Connection, id: i64) -> Result<Session> {
    find(connection, id)?.ok_or_else(|| {
        Error::new(
            "CHAT_SESSION_NOT_FOUND",
            "该会话不存在或已删除，请刷新会话列表。",
        )
    })
}

/// 更换会话附带的任务或候选，都为空表示移除。只影响之后的消息，生成回复期间拒绝。
pub fn set(
    runtime: &AiRuntime,
    data_dir: &Path,
    connection: &mut Connection,
    session_id: i64,
    task_id: Option<&str>,
    candidate_id: Option<&str>,
) -> Result<Session> {
    // 占住请求槽，保存完之前不会开始新的回复。
    let (run, _cancelled) = runtime.begin().map_err(|_| {
        Error::new(
            "CHAT_REPLY_RUNNING",
            "正在生成回复，请等待完成或停止后再更改附带的资料。",
        )
    })?;
    let saved = save(data_dir, connection, session_id, task_id, candidate_id);
    runtime.finish(run);
    saved
}

fn save(
    data_dir: &Path,
    connection: &mut Connection,
    session_id: i64,
    task_id: Option<&str>,
    candidate_id: Option<&str>,
) -> Result<Session> {
    if task_id.is_some() {
        identity(data_dir, false)?;
    } else if candidate_id.is_some() {
        return Err(missing());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute(
        "UPDATE chat_sessions SET task_id = ?2, candidate_id = ?3 WHERE id = ?1",
        params![session_id, task_id, candidate_id],
    )?;
    // 是否有效与读取会话时用同一个判断。
    let session = found(&transaction, session_id)?;
    if session.context_missing {
        return Err(missing());
    }
    transaction.commit()?;
    Ok(session)
}

/// 发送前的检查：附带的资料仍然有效，内置 Agent 没有停用。没有附带资料时与 Agent 无关。
pub fn ready(data_dir: &Path, connection: &Connection, session_id: i64) -> Result<Session> {
    let session = found(connection, session_id)?;
    if session.context_missing {
        return Err(missing());
    }
    if session.task_id.is_some() {
        identity(data_dir, false)?;
    }
    Ok(session)
}

/// 把选定的消息附到任务。正文按编号从会话重新读取，不接收界面传来的内容。
pub fn attach(
    connection: &mut Connection,
    session_id: i64,
    task_id: &str,
    message_ids: &[i64],
    shown_title: &str,
) -> Result<TaskConversation> {
    // 在取得写锁前限制 IPC 数组大小。最终副本另有 256 KiB 上限。
    if message_ids.len() > 2048 {
        return Err(Error::new(
            "ATTACH_TOO_MANY",
            "一次最多选择 2048 条消息，请减少后重试。",
        ));
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let title = found(&transaction, session_id)?.title;
    if title != shown_title {
        return Err(Error::new(
            "ATTACH_TITLE_CHANGED",
            "会话标题已变化，请刷新后重新确认要附上的内容。",
        ));
    }
    let ids: HashSet<i64> = message_ids.iter().copied().collect();
    let chosen = {
        let mut statement = transaction.prepare(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM chat_messages
             WHERE session_id = ?1 AND id IN (SELECT value FROM json_each(?2)) ORDER BY id"
        ))?;
        let selected = serde_json::to_string(message_ids).map_err(|_| Error::storage())?;
        let rows = statement.query_map(params![session_id, selected], |row| {
            message_row(&transaction, row)
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    if chosen.len() != ids.len() {
        return Err(Error::new(
            "ATTACH_MESSAGE_NOT_FOUND",
            "所选消息已被删除或不属于该会话，请刷新后重新选择。",
        ));
    }
    let input = NewConversation {
        task_id: task_id.into(),
        title,
        messages: chosen.into_iter().map(copy).collect(),
    };
    let saved = conversations::attach(&transaction, &Actor::local_human(), input)?;
    transaction.commit()?;
    Ok(saved)
}

fn copy(message: Message) -> AttachedMessage {
    AttachedMessage {
        role: message.role,
        content: message.content,
        status: message.status.as_str().into(),
        provider: message.provider.map(|p| provider_text(p).into()),
        model: message.model,
        created_at: message.created_at,
        citations: message.citations,
    }
}

#[cfg(test)]
mod tests;
