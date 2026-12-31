//! 附到任务的对话（#70）。成员从自己的「AI 对话」里选定几条消息，确认后把副本附到任务。
//!
//! - 只存副本，不引用私有的 `chat_*` 表。会话以后改名、删除或重新生成都不影响它。
//! - 只能由人附上和撤回，都写审计。撤回是带版本检查的软删除。

use rusqlite::{params, types::Type, Connection, Row, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    audit, new_id, now,
    tools::{contains_credential, ToolError},
    Actor,
};

/// 一次附上的总量，按存入的 JSON 计。
const MAX_BYTES: usize = 256 * 1024;

/// 一段可以有 256 KiB，不一次读出全部。
const PAGE_SIZE: i64 = 10;
/// 只为避免换算成偏移量时溢出。
const MAX_PAGE: i64 = 1_000_000;

const TABLE: &str = "ops_task_conversations";
const COLUMNS: &str = "uid, task_id, title, messages, version, updated_by, updated_at, created_at";

#[derive(Debug, Serialize)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// 读写失败。具体原因可能带 SQL 或路径，不外传。
    pub fn storage() -> Self {
        Self::new("CONVERSATION_STORAGE", "对话读取或写入失败，请重试。")
    }
}

impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::storage()
    }
}

impl From<ToolError> for Error {
    fn from(error: ToolError) -> Self {
        Self::new(error.code, error.message)
    }
}

type Result<T> = std::result::Result<T, Error>;

fn require_human(actor: &Actor, action: &str) -> Result<()> {
    actor
        .require_human(action)
        .map_err(|message| Error::new("HUMAN_REQUIRED", message))
}

/// 附上时的一条消息。`citations` 是回复里各个数字的核对结果，原样保存。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachedMessage {
    pub role: String,
    pub content: String,
    pub status: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub created_at: String,
    pub citations: Vec<Value>,
}

pub struct NewConversation {
    pub task_id: String,
    pub title: String,
    pub messages: Vec<AttachedMessage>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskConversation {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub messages: Vec<AttachedMessage>,
    pub version: i64,
    pub updated_by: String,
    pub updated_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationPage {
    pub entries: Vec<TaskConversation>,
    pub page: i64,
    pub page_size: i64,
    pub total: i64,
}

fn conversation_row(row: &Row<'_>) -> rusqlite::Result<TaskConversation> {
    let messages: String = row.get(3)?;
    Ok(TaskConversation {
        id: row.get(0)?,
        task_id: row.get(1)?,
        title: row.get(2)?,
        messages: serde_json::from_str(&messages)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(3, Type::Text, e.into()))?,
        version: row.get(4)?,
        updated_by: row.get(5)?,
        updated_at: row.get(6)?,
        created_at: row.get(7)?,
    })
}

/// 把选定的消息附到选品任务，流程任务（#168）不收对话。正文由调用方在同一事务里从会话读出，
/// 不接收界面传来的内容。
pub fn attach(
    tx: &Transaction<'_>,
    actor: &Actor,
    input: NewConversation,
) -> Result<TaskConversation> {
    require_human(actor, "把对话附到任务")?;
    let found: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM ops_tasks
            WHERE uid = ?1 AND module = 'selection' AND deleted = 0)",
        [&input.task_id],
        |row| row.get(0),
    )?;
    if !found {
        return Err(Error::new(
            "CONTEXT_NOT_FOUND",
            "所选任务不存在或已删除，请刷新后重新选择。",
        ));
    }
    if input.messages.is_empty() {
        return Err(Error::new("ATTACH_EMPTY", "请至少选择一条消息。"));
    }
    let messages = serde_json::to_string(&input.messages).map_err(|_| Error::storage())?;
    if messages.len() > MAX_BYTES {
        return Err(Error::new(
            "ATTACH_TOO_LARGE",
            "所选内容超过 256 KiB，请减少消息后重试。",
        ));
    }
    // 正文逐条检查，贴在里面的 JSON 也会展开。整段再查一遍，包括模型名等其余字段。
    let mut texts = input.messages.iter().map(|message| &message.content);
    if texts.any(|text| contains_credential(text))
        || contains_credential(&input.title)
        || contains_credential(&messages)
    {
        return Err(Error::new(
            "ATTACH_CREDENTIAL",
            "所选内容或会话名称里有疑似密钥、令牌的文字，没有附上。请去掉后重试。",
        ));
    }
    let id = new_id();
    tx.execute(
        "INSERT INTO ops_task_conversations
            (uid, task_id, title, messages, created_at, updated_by, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?5)",
        params![
            id,
            input.task_id,
            input.title,
            messages,
            now(),
            actor.to_string()
        ],
    )?;
    audit::created(tx, actor, TABLE, &id, 1).map_err(|_| Error::storage())?;
    Ok(tx.query_row(
        &format!("SELECT {COLUMNS} FROM ops_task_conversations WHERE uid = ?1"),
        [&id],
        conversation_row,
    )?)
}

/// 任务的已附对话，每页 10 段，新附的在前，不含已撤回的。
pub fn list(conn: &mut Connection, task_id: &str, page: i64) -> Result<ConversationPage> {
    if !(1..=MAX_PAGE).contains(&page) {
        return Err(Error::new(
            "CONVERSATION_PAGE_INVALID",
            format!("页码须为 1 至 {MAX_PAGE} 的整数。"),
        ));
    }
    // 总数和这一页在同一个读事务里取，不会互相矛盾。
    let tx = conn.transaction()?;
    let kept = "FROM ops_task_conversations WHERE task_id = ?1 AND deleted = 0";
    let total = tx.query_row(&format!("SELECT count(*) {kept}"), [task_id], |r| r.get(0))?;
    let entries = tx
        .prepare(&format!(
            "SELECT {COLUMNS} {kept} ORDER BY uid DESC LIMIT ?2 OFFSET ?3"
        ))?
        .query_map(
            params![task_id, PAGE_SIZE, (page - 1) * PAGE_SIZE],
            conversation_row,
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ConversationPage {
        entries,
        page,
        page_size: PAGE_SIZE,
        total,
    })
}

/// 撤回一段已附对话。`version` 是读取时的版本，已撤回或版本不符时拒绝。
pub fn detach(conn: &mut Connection, actor: &Actor, id: &str, version: i64) -> Result<()> {
    require_human(actor, "撤回已附对话")?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = tx.execute(
        "UPDATE ops_task_conversations SET deleted = 1, version = version + 1,
            updated_by = ?3, updated_at = ?4
         WHERE uid = ?1 AND version = ?2 AND deleted = 0",
        params![id, version, actor.to_string(), now()],
    )?;
    if changed != 1 {
        return Err(Error::new(
            "CONVERSATION_CHANGED",
            "这段对话已撤回或已被更新，请刷新后重试。",
        ));
    }
    let deleted = |deleted: bool| json!({ "deleted": deleted });
    let entity = (TABLE, id, version + 1);
    audit::updated(&tx, actor, entity, &deleted(false), &deleted(true))
        .map_err(|_| Error::storage())?;
    tx.commit()?;
    Ok(())
}
