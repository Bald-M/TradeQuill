//! General-purpose AI chat: local sessions and messages, streamed replies.
//!
//! A request carries only what the user typed in this session and the session's earlier
//! messages; no customer, quote or knowledge data is attached. In a session that carries a
//! task or candidate, the model can also read that record's data through read-only platform
//! tools (`agent`). Sessions and messages live in the local SQLite database and are never
//! synced; the messages a user attaches to a task are copied (`context`). Keys are read from
//! the credential store per request and never written to the database.

use super::*;
use amazon_ops::conversations::Error;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

pub mod context;
pub(crate) mod exchange;
pub(crate) use super::agent::Event;

pub const DEFAULT_TITLE: &str = "新对话";
const MAX_TITLE: usize = 80;
const AUTO_TITLE: usize = 30;
const MAX_MESSAGE: usize = 20_000;
/// The history sent with each message is cut to the newest turns within this many
/// characters, so long sessions do not grow every request without bound.
const MAX_HISTORY: usize = 60_000;
/// A reply longer than this stops reading and is kept as truncated.
const MAX_REPLY_BYTES: usize = 512 * 1024;
/// Sent with every request, so its highest possible cost is known beforehand.
pub(super) const MAX_OUTPUT_TOKENS: u32 = 8192;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);
/// Reasoning models can stay silent for a while before the first visible text.
const IDLE_TIMEOUT: Duration = Duration::from_secs(180);

pub fn migrate(transaction: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "CREATE TABLE chat_sessions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            provider TEXT NOT NULL CHECK (provider IN ('deepseek', 'openai', 'anthropic')),
            model TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
         );
         CREATE TABLE chat_messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id INTEGER NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE,
            role TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
            content TEXT NOT NULL,
            status TEXT NOT NULL CHECK (status IN ('complete', 'interrupted', 'truncated')),
            provider TEXT CHECK (provider IN ('deepseek', 'openai', 'anthropic')),
            model TEXT,
            reported_model TEXT,
            input_tokens INTEGER,
            output_tokens INTEGER,
            created_at TEXT NOT NULL
         );
         CREATE INDEX chat_messages_by_session ON chat_messages(session_id, id);",
    )
}

/// The vendor and model a message is sent with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    pub provider: Provider,
    pub model: String,
}

impl ModelChoice {
    fn normalized(self) -> Result<Self, String> {
        let settings = normalize(AiSettings {
            enabled: true,
            provider: self.provider,
            model: self.model,
        })?;
        Ok(Self {
            provider: settings.provider,
            model: settings.model,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: i64,
    pub title: String,
    pub provider: Provider,
    pub model: String,
    /// The task whose data goes with new messages, or one candidate of it. Names are read
    /// from the current records.
    pub task_id: Option<String>,
    pub task_title: Option<String>,
    pub candidate_id: Option<String>,
    pub candidate_asin: Option<String>,
    pub candidate_title: Option<String>,
    /// The task or candidate is gone. The session still opens, but nothing can be sent until
    /// it is replaced or removed.
    pub context_missing: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Complete,
    /// Stopped by the user or cut off by a network error; the text received is kept.
    Interrupted,
    /// The vendor's or the app's output limit was reached.
    Truncated,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Complete => "complete",
            Status::Interrupted => "interrupted",
            Status::Truncated => "truncated",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "interrupted" => Status::Interrupted,
            "truncated" => Status::Truncated,
            _ => Status::Complete,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: i64,
    pub session_id: i64,
    pub role: String,
    pub content: String,
    pub status: Status,
    pub provider: Option<Provider>,
    pub model: Option<String>,
    pub reported_model: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    /// Estimated cost in US dollars from this device's ledger: null when no price had been
    /// entered, absent when the ledger has no entry or the vendor returned no usage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<Option<String>>,
    /// Where the numbers in the reply come from, as checked when it was saved.
    pub citations: Vec<serde_json::Value>,
    pub tools: Vec<ToolCall>,
    pub created_at: String,
}

/// One platform tool call made for a reply. Arguments and results are never kept here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub tool: String,
    pub ok: bool,
    pub error_code: Option<String>,
    #[serde(skip)]
    pub called_at: String,
}

/// What is stored with a reply besides its text; empty for a plain chat.
#[derive(Debug, Default)]
pub struct Trail {
    pub citations: Vec<serde_json::Value>,
    /// In the order they ran.
    pub tools: Vec<ToolCall>,
}

/// What the command reports once the user message is stored: the saved reply, if any
/// text arrived or any tool ran, and the error that ended the request, if one did.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    pub message: Option<Message>,
    pub error: Option<String>,
}

fn provider_text(provider: Provider) -> &'static str {
    provider.account()
}

fn provider_from(text: &str) -> rusqlite::Result<Provider> {
    Provider::ALL
        .into_iter()
        .find(|provider| provider.account() == text)
        .ok_or_else(|| {
            rusqlite::Error::InvalidColumnType(0, text.into(), rusqlite::types::Type::Text)
        })
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// The page shows this as it is, so the database's own words stay out.
fn db_error(_: rusqlite::Error) -> String {
    context::unavailable().message
}

fn session_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        id: row.get(0)?,
        title: row.get(1)?,
        provider: provider_from(&row.get::<_, String>(2)?)?,
        model: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        task_id: row.get(6)?,
        task_title: row.get(7)?,
        candidate_id: row.get(8)?,
        candidate_asin: row.get(9)?,
        candidate_title: row.get(10)?,
        context_missing: row.get(11)?,
    })
}

/// Only selection tasks carry data for a chat; a flow task (#168) counts as missing.
const SESSIONS: &str = "SELECT s.id, s.title, s.provider, s.model, s.created_at, s.updated_at,
        s.task_id, t.title, s.candidate_id, c.asin, c.title,
        (s.task_id IS NOT NULL AND t.deleted IS NOT 0) OR (s.candidate_id IS NOT NULL
            AND (c.deleted IS NOT 0 OR c.task_id IS NOT s.task_id))
     FROM chat_sessions s
     LEFT JOIN ops_tasks t ON t.uid = s.task_id AND t.module = 'selection'
     LEFT JOIN ops_candidates c ON c.uid = s.candidate_id";
const MESSAGE_COLUMNS: &str = "id, session_id, role, content, status, provider, model, \
     reported_model, input_tokens, output_tokens, created_at, citations";

fn tool_calls(connection: &Connection, message_id: i64) -> rusqlite::Result<Vec<ToolCall>> {
    let mut statement = connection.prepare_cached(
        "SELECT tool, ok, error_code, called_at FROM chat_tool_calls
         WHERE message_id = ?1 ORDER BY position",
    )?;
    let rows = statement.query_map([message_id], |row| {
        Ok(ToolCall {
            tool: row.get(0)?,
            ok: row.get(1)?,
            error_code: row.get(2)?,
            called_at: row.get(3)?,
        })
    })?;
    rows.collect()
}

fn message_row(connection: &Connection, row: &rusqlite::Row<'_>) -> rusqlite::Result<Message> {
    let id = row.get(0)?;
    let citations: String = row.get(11)?;
    let mut citations: Vec<serde_json::Value> =
        serde_json::from_str(&citations).map_err(|error| {
            let kind = rusqlite::types::Type::Text;
            rusqlite::Error::FromSqlConversionFailure(11, kind, error.into())
        })?;
    // 历史核对用的私有范围不进入界面或任务副本。
    for citation in &mut citations {
        if let Some(fields) = citation.as_object_mut() {
            fields.remove("scope");
        }
    }
    Ok(Message {
        id,
        session_id: row.get(1)?,
        role: row.get(2)?,
        content: row.get(3)?,
        status: Status::parse(&row.get::<_, String>(4)?),
        provider: row
            .get::<_, Option<String>>(5)?
            .map(|text| provider_from(&text))
            .transpose()?,
        model: row.get(6)?,
        reported_model: row.get(7)?,
        input_tokens: row.get(8)?,
        output_tokens: row.get(9)?,
        cost_usd: None,
        citations,
        tools: tool_calls(connection, id)?,
        created_at: row.get(10)?,
    })
}

fn find(connection: &Connection, id: i64) -> rusqlite::Result<Option<Session>> {
    connection
        .query_row(&format!("{SESSIONS} WHERE s.id = ?1"), [id], session_row)
        .optional()
}

fn session(connection: &Connection, id: i64) -> Result<Session, String> {
    find(connection, id)
        .map_err(db_error)?
        .ok_or_else(|| "该会话不存在或已删除，请刷新会话列表。".to_string())
}

pub fn list_sessions(connection: &Connection) -> Result<Vec<Session>, String> {
    let mut statement = connection
        .prepare(&format!("{SESSIONS} ORDER BY s.updated_at DESC, s.id DESC"))
        .map_err(db_error)?;
    let rows = statement.query_map([], session_row).map_err(db_error)?;
    rows.collect::<Result<_, _>>().map_err(db_error)
}

pub fn create_session(connection: &Connection, choice: ModelChoice) -> Result<Session, String> {
    let choice = choice.normalized()?;
    let at = now();
    connection
        .execute(
            "INSERT INTO chat_sessions(title, provider, model, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![
                DEFAULT_TITLE,
                provider_text(choice.provider),
                choice.model,
                at
            ],
        )
        .map_err(db_error)?;
    session(connection, connection.last_insert_rowid())
}

pub fn rename_session(connection: &Connection, id: i64, title: &str) -> Result<Session, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("会话名称不能为空。".into());
    }
    if title.chars().count() > MAX_TITLE || title.chars().any(char::is_control) {
        return Err(format!(
            "会话名称不能超过 {MAX_TITLE} 个字符，且不能包含换行等控制字符。"
        ));
    }
    let changed = connection
        .execute(
            "UPDATE chat_sessions SET title = ?2 WHERE id = ?1",
            params![id, title],
        )
        .map_err(db_error)?;
    if changed == 0 {
        return Err("该会话不存在或已删除，请刷新会话列表。".into());
    }
    session(connection, id)
}

/// Deleting a session removes its messages and their tool records with it. Copies attached
/// to a task stay.
pub fn delete_session(connection: &mut Connection, id: i64) -> Result<(), String> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    transaction
        .execute(
            "DELETE FROM chat_tool_calls WHERE message_id IN
                (SELECT id FROM chat_messages WHERE session_id = ?1)",
            [id],
        )
        .map_err(db_error)?;
    transaction
        .execute("DELETE FROM chat_messages WHERE session_id = ?1", [id])
        .map_err(db_error)?;
    transaction
        .execute("DELETE FROM chat_sessions WHERE id = ?1", [id])
        .map_err(db_error)?;
    transaction.commit().map_err(db_error)
}

/// Changes the model used for later messages; earlier messages keep their own record.
pub fn set_session_model(
    connection: &Connection,
    id: i64,
    choice: ModelChoice,
) -> Result<Session, String> {
    let choice = choice.normalized()?;
    let changed = connection
        .execute(
            "UPDATE chat_sessions SET provider = ?2, model = ?3 WHERE id = ?1",
            params![id, provider_text(choice.provider), choice.model],
        )
        .map_err(db_error)?;
    if changed == 0 {
        return Err("该会话不存在或已删除，请刷新会话列表。".into());
    }
    session(connection, id)
}

pub fn messages(connection: &Connection, session_id: i64) -> Result<Vec<Message>, String> {
    session(connection, session_id)?;
    let mut statement = connection
        .prepare(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM chat_messages WHERE session_id = ?1 ORDER BY id"
        ))
        .map_err(db_error)?;
    let rows = statement
        .query_map([session_id], |row| message_row(connection, row))
        .map_err(db_error)?;
    rows.collect::<Result<_, _>>().map_err(db_error)
}

fn auto_title(content: &str) -> String {
    let line = content.lines().map(str::trim).find(|line| !line.is_empty());
    let line = line.unwrap_or(DEFAULT_TITLE);
    let mut title: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(AUTO_TITLE)
        .collect();
    if line.chars().count() > AUTO_TITLE {
        title.push('…');
    }
    title
}

/// Stores the user's message and makes `choice` the session's model for what follows.
/// A session still carrying the default name is named after its first message.
pub fn add_user_message(
    connection: &mut Connection,
    session_id: i64,
    content: &str,
    choice: &ModelChoice,
) -> Result<Message, String> {
    if content.trim().is_empty() {
        return Err("请输入消息内容。".into());
    }
    if content.chars().count() > MAX_MESSAGE {
        return Err(format!("单条消息不能超过 {MAX_MESSAGE} 个字符。"));
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    let current = session(&transaction, session_id)?;
    let first: bool = transaction
        .query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM chat_messages WHERE session_id = ?1)",
            [session_id],
            |row| row.get(0),
        )
        .map_err(db_error)?;
    let title = if first && current.title == DEFAULT_TITLE {
        auto_title(content)
    } else {
        current.title
    };
    let at = now();
    transaction
        .execute(
            "INSERT INTO chat_messages(session_id, role, content, status, created_at)
             VALUES (?1, 'user', ?2, 'complete', ?3)",
            params![session_id, content, at],
        )
        .map_err(db_error)?;
    let id = transaction.last_insert_rowid();
    transaction
        .execute(
            "UPDATE chat_sessions SET title = ?2, provider = ?3, model = ?4, updated_at = ?5
             WHERE id = ?1",
            params![
                session_id,
                title,
                provider_text(choice.provider),
                choice.model,
                at
            ],
        )
        .map_err(db_error)?;
    transaction.commit().map_err(db_error)?;
    message(connection, id)
}

fn message(connection: &Connection, id: i64) -> Result<Message, String> {
    connection
        .query_row(
            &format!("SELECT {MESSAGE_COLUMNS} FROM chat_messages WHERE id = ?1"),
            [id],
            |row| message_row(connection, row),
        )
        .map_err(db_error)
}

/// One turn of the request. Consecutive turns of the same role are merged, since a
/// send that failed leaves a user message without a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub role: &'static str,
    pub content: String,
}

/// The history to send. When regenerating, a trailing assistant reply is left out and
/// its id returned so the new reply can replace it.
pub fn history(
    connection: &Connection,
    session_id: i64,
    regenerate: bool,
) -> Result<(Vec<Turn>, Target), String> {
    let created_at = session(connection, session_id)?.created_at;
    // 从最新一条向前选，连相邻同角色消息间的换行也计入。只取本次请求需要的正文
    // 和出处，避免加载整段对话的逐条工具轨迹。
    let mut query = connection
        .prepare(
            "SELECT id, role, content, citations FROM chat_messages
                  WHERE session_id = ?1 ORDER BY id DESC",
        )
        .map_err(db_error)?;
    let mut rows = query.query([session_id]).map_err(db_error)?;
    let mut replace = None;
    let mut selected = Vec::new();
    let mut remaining = MAX_HISTORY;
    let mut previous = None;
    while let Some(row) = rows.next().map_err(db_error)? {
        let role = match row.get::<_, String>(1).map_err(db_error)?.as_str() {
            "user" => "user",
            _ => "assistant",
        };
        if previous.is_none() && role == "assistant" {
            if regenerate && replace.is_none() {
                replace = Some(row.get(0).map_err(db_error)?);
                continue;
            }
            break;
        }
        let content: String = row.get(2).map_err(db_error)?;
        if content.trim().is_empty() {
            continue;
        }
        let separator = if previous == Some(role) { 2 } else { 0 };
        let Some(left) = remaining.checked_sub(content.chars().count() + separator) else {
            break;
        };
        remaining = left;
        previous = Some(role);
        let citations: String = row.get(3).map_err(db_error)?;
        selected.push((role, content, citations));
    }
    if selected.is_empty() {
        return Err("没有等待回复的消息。".into());
    }
    let mut turns: Vec<Turn> = Vec::new();
    let mut earlier = Vec::new();
    for (role, content, citations) in selected.into_iter().rev().skip_while(|m| m.0 != "user") {
        if role == "assistant" {
            // 旧记录即使认不出出处，正文仍可使用。
            if let Ok(values) = serde_json::from_str::<Vec<serde_json::Value>>(&citations) {
                earlier.extend(values);
            }
        }
        match turns.last_mut() {
            Some(last) if last.role == role => {
                last.content.push_str("\n\n");
                last.content.push_str(&content);
            }
            _ => turns.push(Turn { role, content }),
        }
    }
    Ok((
        turns,
        Target {
            session_id,
            created_at,
            replace,
            earlier,
        },
    ))
}

/// Where a reply goes: the session as it was when the request started (so a database
/// replaced meanwhile cannot receive it) and the reply it replaces, if regenerating.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub session_id: i64,
    pub created_at: String,
    pub replace: Option<i64>,
    /// 只取实际发给模型的历史里已记录的出处，不包括正在重新生成的回复。
    earlier: Vec<serde_json::Value>,
}

/// A reply as received, before it is stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub provider: Provider,
    pub model: String,
    pub text: String,
    pub status: Status,
    pub reported_model: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

/// Stores how a reply ended: one with text replaces `replace` (the previous last reply when
/// regenerating) together with its trail. One without text is stored only for the tools it
/// ran, and never in place of an old reply, so a failed regenerate keeps that one.
pub fn save_outcome(
    connection: &mut Connection,
    target: Target,
    outcome: Outcome,
) -> Result<SendResult, String> {
    let Target {
        session_id,
        created_at,
        replace,
        ..
    } = target;
    let ran_tools = replace.is_none() && !outcome.trail.tools.is_empty();
    let kept = |reply: &Reply| !reply.text.is_empty() || ran_tools;
    let Some(reply) = outcome.reply.filter(kept) else {
        return Ok(SendResult {
            message: None,
            error: outcome.error,
        });
    };
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    if session(&transaction, session_id)?.created_at != created_at {
        return Err("本地数据已被替换，这条回复未保存。".into());
    }
    if let Some(id) = replace {
        transaction
            .execute(
                "DELETE FROM chat_tool_calls WHERE message_id IN (SELECT id FROM chat_messages
                 WHERE id = ?1 AND session_id = ?2 AND role = 'assistant')",
                params![id, session_id],
            )
            .map_err(db_error)?;
        transaction
            .execute(
                "DELETE FROM chat_messages WHERE id = ?1 AND session_id = ?2 AND role = 'assistant'",
                params![id, session_id],
            )
            .map_err(db_error)?;
    }
    let at = now();
    let tokens = |value: Option<u64>| value.and_then(|v| i64::try_from(v).ok());
    transaction
        .execute(
            "INSERT INTO chat_messages(session_id, role, content, status, provider, model,
                reported_model, input_tokens, output_tokens, created_at, citations)
             VALUES (?1, 'assistant', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                session_id,
                reply.text,
                reply.status.as_str(),
                provider_text(reply.provider),
                reply.model,
                reply.reported_model,
                tokens(reply.input_tokens),
                tokens(reply.output_tokens),
                at,
                serde_json::Value::Array(outcome.trail.citations).to_string()
            ],
        )
        .map_err(db_error)?;
    let id = transaction.last_insert_rowid();
    for (position, call) in (0_i64..).zip(&outcome.trail.tools) {
        transaction
            .execute(
                "INSERT INTO chat_tool_calls(message_id, position, tool, ok, error_code, called_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    id,
                    position,
                    call.tool,
                    call.ok,
                    call.error_code,
                    call.called_at
                ],
            )
            .map_err(db_error)?;
    }
    transaction
        .execute(
            "UPDATE chat_sessions SET updated_at = ?2 WHERE id = ?1",
            params![session_id, at],
        )
        .map_err(db_error)?;
    transaction.commit().map_err(db_error)?;
    Ok(SendResult {
        message: Some(message(connection, id)?),
        error: outcome.error,
    })
}

/// Stores the reply and records in the ledger which requests it came from.
pub fn save_reply(
    data_dir: &Path,
    connection: &mut Connection,
    target: Target,
    mut outcome: Outcome,
) -> Result<SendResult, String> {
    let requests = std::mem::take(&mut outcome.requests);
    let saved = save_outcome(connection, target, outcome)?;
    if let Some(message) = &saved.message {
        // The reply is stored; without this record only its own cost stays unknown.
        let _ = ledger::link(data_dir, &requests, message);
    }
    Ok(saved)
}

/// Resolves the vendor, model and key before any network use. AI must be enabled and
/// the chosen vendor's key saved; nothing is sent otherwise.
pub fn plan(
    data_dir: &Path,
    store: &dyn SecretStore,
    choice: ModelChoice,
) -> Result<TestPlan, String> {
    let settings = load_settings(data_dir)?;
    let choice = choice.normalized()?;
    plan_request(
        AiSettings {
            enabled: settings.enabled,
            provider: choice.provider,
            model: choice.model,
        },
        store,
        Ledger::new(data_dir, Purpose::Chat),
    )
}

fn request_body(plan: &TestPlan, turns: &[Turn]) -> serde_json::Value {
    let messages: Vec<_> = turns
        .iter()
        .map(|turn| serde_json::json!({ "role": turn.role, "content": turn.content }))
        .collect();
    match plan.provider {
        Provider::Anthropic => serde_json::json!({
            "model": plan.model,
            "max_tokens": MAX_OUTPUT_TOKENS,
            "stream": true,
            "messages": messages,
        }),
        Provider::Openai | Provider::Deepseek => {
            // Newer OpenAI models reject `max_tokens` and take `max_completion_tokens`.
            let limit = if plan.provider == Provider::Openai {
                "max_completion_tokens"
            } else {
                "max_tokens"
            };
            serde_json::json!({
                "model": plan.model,
                limit: MAX_OUTPUT_TOKENS,
                "stream": true,
                "stream_options": { "include_usage": true },
                "messages": messages,
            })
        }
    }
}

/// How a reply ended: the text received so far, if any, and the error that ended it.
#[derive(Debug, Default)]
pub struct Outcome {
    pub reply: Option<Reply>,
    pub error: Option<String>,
    /// The ledger entries of the requests the vendor may have processed.
    pub requests: Vec<String>,
    pub trail: Trail,
}

/// Parses one streamed reply as it arrives. Chat and the tool loop use different
/// protocols but share the sending and reading below.
pub(super) trait Reader {
    /// Feeds complete lines from `buffer`, leaving any partial line in place.
    fn feed(&mut self, buffer: &mut Vec<u8>, on_text: &mut impl FnMut(&str));
    /// Whether the reply ended, so nothing more needs to be read.
    fn finished(&self) -> bool;
    /// What the vendor has reported so far, to settle the request with.
    fn reported(&self) -> Reported;
}

/// Accumulates one streamed reply from server-sent event lines.
struct Stream {
    key: String,
    reply: Reply,
    finished: bool,
    error: Option<String>,
}

impl Stream {
    fn new(plan: &TestPlan) -> Self {
        Self {
            key: plan.key.clone(),
            reply: Reply {
                provider: plan.provider,
                model: plan.model.clone(),
                text: String::new(),
                status: Status::Interrupted,
                reported_model: None,
                input_tokens: None,
                output_tokens: None,
            },
            finished: false,
            error: None,
        }
    }

    /// Applies one `data:` payload and returns the new visible text, if any.
    fn apply(&mut self, data: &str) -> Option<String> {
        if data == "[DONE]" {
            self.finished = true;
            return None;
        }
        let value: serde_json::Value = serde_json::from_str(data).ok()?;
        if let Some(error) = value.get("error").filter(|e| !e.is_null()) {
            let detail = error
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("未知错误");
            self.error = Some(format!(
                "服务在生成中途返回错误：{}",
                super::redact(detail, Some(&self.key))
            ));
            self.finished = true;
            return None;
        }
        let text = match self.reply.provider {
            Provider::Anthropic => self.apply_anthropic(&value),
            Provider::Openai | Provider::Deepseek => self.apply_openai(&value),
        };
        text.filter(|text| !text.is_empty())
    }

    fn apply_anthropic(&mut self, value: &serde_json::Value) -> Option<String> {
        match value["type"].as_str()? {
            "message_start" => {
                let message = &value["message"];
                self.set_model(message["model"].as_str());
                self.reply.input_tokens = usage_tokens(Provider::Anthropic, &message["usage"]).0;
                None
            }
            // Thinking blocks are not part of the answer.
            "content_block_delta" if value["delta"]["type"] == "text_delta" => {
                value["delta"]["text"].as_str().map(str::to_string)
            }
            "message_delta" => {
                let (input, output) = usage_tokens(Provider::Anthropic, &value["usage"]);
                self.reply.input_tokens = input.or(self.reply.input_tokens);
                self.reply.output_tokens = output.or(self.reply.output_tokens);
                self.reply.status = match value["delta"]["stop_reason"].as_str() {
                    Some("max_tokens") => Status::Truncated,
                    _ => Status::Complete,
                };
                None
            }
            "message_stop" => {
                self.finished = true;
                None
            }
            _ => None,
        }
    }

    fn apply_openai(&mut self, value: &serde_json::Value) -> Option<String> {
        self.set_model(value["model"].as_str());
        let usage = &value["usage"];
        if usage.is_object() {
            (self.reply.input_tokens, self.reply.output_tokens) =
                usage_tokens(self.reply.provider, usage);
        }
        let choice = &value["choices"][0];
        match choice["finish_reason"].as_str() {
            Some("length") => self.reply.status = Status::Truncated,
            Some(_) => self.reply.status = Status::Complete,
            None => {}
        }
        // DeepSeek's reasoning text (`reasoning_content`) is not part of the answer.
        choice["delta"]["content"].as_str().map(str::to_string)
    }

    fn set_model(&mut self, model: Option<&str>) {
        if let Some(model) = model.filter(|m| {
            !m.is_empty() && m.chars().count() <= MAX_MODEL_LEN && !m.chars().any(char::is_control)
        }) {
            self.reply.reported_model = Some(model.to_string());
        }
    }
}

impl Reader for Stream {
    fn feed(&mut self, buffer: &mut Vec<u8>, on_text: &mut impl FnMut(&str)) {
        while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            if let Some(text) = self.apply(data.trim()) {
                if self.reply.text.len() + text.len() > MAX_REPLY_BYTES {
                    self.reply.status = Status::Truncated;
                    self.error = Some("回复超过应用的长度上限，已停止接收。".into());
                    self.finished = true;
                    return;
                }
                self.reply.text.push_str(&text);
                on_text(&text);
            }
            if self.finished {
                return;
            }
        }
    }

    fn finished(&self) -> bool {
        self.finished
    }

    fn reported(&self) -> Reported {
        Reported {
            model: self.reply.reported_model.clone(),
            input: self.reply.input_tokens,
            output: self.reply.output_tokens,
        }
    }
}

impl Stream {
    fn end(mut self, error: Option<String>) -> Outcome {
        let error = error.or(self.error.take());
        if !self.finished && error.is_none() {
            return self.end(Some("连接中断，回复不完整。".into()));
        }
        if error.is_none() && self.reply.text.is_empty() {
            return Outcome {
                error: Some(EMPTY.into()),
                ..Outcome::default()
            };
        }
        if error.is_some() && self.reply.status == Status::Complete {
            self.reply.status = Status::Interrupted;
        }
        // The stream ended normally without naming a stop reason.
        if error.is_none() && self.reply.status == Status::Interrupted {
            self.reply.status = Status::Complete;
        }
        Outcome {
            reply: (!self.reply.text.is_empty()).then_some(self.reply),
            error,
            ..Outcome::default()
        }
    }
}

pub(super) const STOPPED: &str = "已停止生成（手动停止，或 AI 设置、API Key、本地数据已更改）。";
pub(super) const EMPTY: &str = "模型没有返回可显示的内容（可能输出额度用在了推理上，或被服务过滤），可重新生成或换用其他模型。";

/// What ends a reply early: a stop request, and a time limit if there is one.
pub(super) struct Interrupt<'a> {
    pub cancelled: &'a mut oneshot::Receiver<()>,
    pub deadline: Option<tokio::time::Instant>,
}

impl Interrupt<'_> {
    const EXPIRED: &'static str = "已达到单次回复的时间上限，已收到的内容已保留。";

    /// The reason to end the reply now, if there is one.
    pub fn check(&mut self) -> Option<&'static str> {
        if self.cancelled.try_recv().is_ok() {
            return Some(STOPPED);
        }
        let now = tokio::time::Instant::now();
        self.deadline
            .is_some_and(|deadline| deadline <= now)
            .then_some(Self::EXPIRED)
    }

    /// Waits for a reason to end the reply. Must not be awaited again once it returned.
    async fn wait(&mut self) -> &'static str {
        let expired = async {
            match self.deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            _ = &mut *self.cancelled => STOPPED,
            _ = expired => Self::EXPIRED,
        }
    }
}

/// Sends the request and streams the reply, keeping whatever text arrived when the user
/// stops, the connection drops or a limit is reached.
async fn stream(
    plan: &TestPlan,
    turns: &[Turn],
    cancelled: &mut oneshot::Receiver<()>,
    on_text: &mut impl FnMut(&str),
) -> Outcome {
    let mut state = Stream::new(plan);
    let body = request_body(plan, turns);
    let path = match plan.provider {
        Provider::Anthropic => "/v1/messages",
        Provider::Openai | Provider::Deepseek => "/chat/completions",
    };
    let mut interrupt = Interrupt {
        cancelled,
        deadline: None,
    };
    let (request, error) = send(plan, path, &body, &mut state, &mut interrupt, on_text).await;
    Outcome {
        requests: request.into_iter().collect(),
        ..state.end(error)
    }
}

/// Sends one request and feeds the streamed reply to `reader`. Returns its ledger entry,
/// unless it was not sent or was refused, and the error that ended it, if one did. The
/// highest possible cost is reserved first, so a request over the monthly cap is never sent.
pub(super) async fn send(
    plan: &TestPlan,
    path: &str,
    body: &serde_json::Value,
    reader: &mut impl Reader,
    interrupt: &mut Interrupt<'_>,
    on_text: &mut impl FnMut(&str),
) -> (Option<String>, Option<String>) {
    let client = match client() {
        Ok(client) => client,
        Err(error) => return (None, Some(error)),
    };
    let request = authorize(
        client.post(format!("{}{path}", plan.endpoint)),
        plan.provider,
        &plan.key,
    )
    .header("content-type", "application/json")
    .header("accept", "text/event-stream");

    let reserved = plan.ledger.reserve(plan.provider, &plan.model, body).await;
    // A stop requested while preparing takes effect here, before anything is sent.
    if let Some(reason) = interrupt.check() {
        if let Ok(reservation) = reserved {
            reservation.settle(Reported::default()).await;
        }
        return (None, Some(reason.into()));
    }
    let mut reservation = match reserved {
        Ok(reservation) => reservation,
        Err(error) => return (None, Some(error.message)),
    };
    let request = request.body(reservation.body(body));
    let sent = tokio::select! {
        biased;
        reason = interrupt.wait() => Err(reason),
        sent = tokio::time::timeout(RESPONSE_TIMEOUT, request.send()) => Ok(sent),
    };
    let error = match sent {
        Err(reason) => Some(reason.into()),
        Ok(Err(_)) => Some("等待服务响应超时，请稍后重试。".into()),
        Ok(Ok(Err(error))) => Some(classify_transport(&error)),
        Ok(Ok(Ok(response))) => {
            receive(plan, response, &mut reservation, reader, interrupt, on_text).await
        }
    };
    let reported = reader.reported();
    let request = reservation.settle(Reported {
        model: reported.model.map(|model| redact(&model, Some(&plan.key))),
        ..reported
    });
    (request.await, error)
}

/// Reads the reply into `reader` and tells `reservation` how the vendor answered. Returns
/// the error that ended it, if one did.
async fn receive(
    plan: &TestPlan,
    mut response: reqwest::Response,
    reservation: &mut Reservation,
    reader: &mut impl Reader,
    interrupt: &mut Interrupt<'_>,
    on_text: &mut impl FnMut(&str),
) -> Option<String> {
    let status = response.status();
    reservation.answered(status, None);
    if status.is_redirection() {
        return Some("服务要求重定向，为避免凭据被转发已停止请求。".into());
    }
    if !status.is_success() {
        let mut body = Vec::new();
        let complete = loop {
            let chunk = tokio::select! {
                biased;
                reason = interrupt.wait() => return Some(reason.into()),
                chunk = tokio::time::timeout(IDLE_TIMEOUT, response.chunk()) => chunk,
            };
            match chunk {
                Ok(Ok(Some(chunk))) if body.len() + chunk.len() <= MAX_RESPONSE_BYTES => {
                    body.extend_from_slice(&chunk);
                }
                end => break matches!(end, Ok(Ok(None))),
            }
        };
        let body = String::from_utf8_lossy(&body);
        if complete {
            reservation.answered(status, Some(&body));
        }
        return Some(classify_status(status.as_u16(), &body, Some(&plan.key)));
    }

    let mut buffer = Vec::new();
    loop {
        let chunk = tokio::select! {
            biased;
            reason = interrupt.wait() => return Some(reason.into()),
            chunk = tokio::time::timeout(IDLE_TIMEOUT, response.chunk()) => chunk,
        };
        match chunk {
            Err(_) => return Some("等待服务响应超时，已收到的内容已保留。".into()),
            Ok(Err(error)) => return Some(classify_transport(&error)),
            Ok(Ok(None)) => {
                buffer.push(b'\n');
                reader.feed(&mut buffer, on_text);
                return None;
            }
            Ok(Ok(Some(chunk))) => {
                buffer.extend_from_slice(&chunk);
                reader.feed(&mut buffer, on_text);
                if reader.finished() {
                    return None;
                }
            }
        }
    }
}

/// Why a message was not sent, or its reply not stored. The text is shown as it is.
fn failed(message: impl Into<String>) -> Error {
    Error::new("CHAT_REQUEST_FAILED", message)
}

/// Generates one reply through the chat slot. `prepare` stores the user's message and reads
/// the history and the material the session carries; its errors mean nothing was stored or
/// sent. It is short and runs to completion even if stopped meanwhile, so a stored message is
/// never reported as unsent; the stop then takes effect before anything is sent. `on_event`
/// receives each piece of visible text as it arrives and, with material, each tool call.
pub async fn run<C>(
    runtime: &AiRuntime,
    prepare: impl std::future::Future<
        Output = Result<(TestPlan, Vec<Turn>, Option<exchange::Material>, C), Error>,
    >,
    mut on_event: impl FnMut(Event),
) -> Result<(Outcome, C), Error> {
    let (id, mut cancelled) = runtime.begin().map_err(failed)?;
    let result = async {
        let (plan, turns, material, context) = prepare.await?;
        let outcome = match material {
            Some(material) => {
                let on_event = &mut on_event;
                let reply = material.reply(&plan, &turns, &mut cancelled, on_event);
                reply.await
            }
            None => {
                let mut on_text = |text: &str| on_event(Event::Text { text: text.into() });
                stream(&plan, &turns, &mut cancelled, &mut on_text).await
            }
        };
        Ok((outcome, context))
    }
    .await;
    runtime.finish(id);
    result
}

#[cfg(test)]
mod tests;
