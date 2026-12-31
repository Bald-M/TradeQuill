//! 事件与流程任务（#168）：把定时、外部消息、人工操作和上游完成四类事件变成可追溯的任务链。
//!
//! - 先落库再派发：事件以 pending 提交，任务在下一个事务里生成。两次提交之间中断时由 [`recover`]
//!   继续，一个事件的任务要么全部生成，要么一个也没有。
//! - 两级去重：`ops_events` 的唯一键识别重复投递；`ops_task_origins` 的唯一键保证同一对象版本的
//!   同一步骤只有一个任务，不论事件来自哪里。
//! - 生成哪些任务由 [`rules`] 决定。任务的状态、挂起、版本和运行记录沿用 [`tasks`]。

pub(crate) mod rules;
mod samples;
mod view;

pub use samples::{replay_sample, SampleInput};
pub use view::{flows, FlowPage};

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{
    params, Connection, OptionalExtension, Row, ToSql, Transaction, TransactionBehavior,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::tasks::{self, ExceptionKind, Module, NewTask, Task};
use crate::{
    audit, db_error, expect_current, json_error, new_id, now, require_reference, required, tools,
    Actor,
};
use rules::{RuleSet, Step, BOOK};
use view::{blockers, chain_tasks};

/// #71 团队登录之前的固定团队编号，由平台写入，不接受界面传入。
const LOCAL_TEAM: &str = "local";
const PAYLOAD_LIMIT: usize = 16 * 1024;

#[derive(Debug)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// 任务、运行记录和审计接口返回的文字错误。
impl From<String> for Error {
    fn from(message: String) -> Self {
        Self::new("OPS_WORKFLOW_FAILED", message)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        db_error(error).into()
    }
}

type Result<T> = std::result::Result<T, Error>;

fn invalid(message: impl Into<String>) -> Error {
    Error::new("OPS_EVENT_INVALID", message)
}

fn transact<T>(
    conn: &mut Connection,
    operation: impl FnOnce(&Transaction<'_>) -> Result<T>,
) -> Result<T> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let value = operation(&tx)?;
    tx.commit()?;
    Ok(value)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScopeKind {
    /// 店铺
    Store,
    /// 上新池
    LaunchPool,
}

impl ToSql for ScopeKind {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        Ok(match self {
            Self::Store => "store".into(),
            Self::LaunchPool => "launchPool".into(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    /// 定时
    Schedule,
    /// 外部消息
    ExternalMessage,
    /// 人工操作
    Manual,
    /// 上游完成，只由 [`complete`] 产生
    UpstreamCompleted,
}

impl ToSql for SourceKind {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        Ok(match self {
            Self::Schedule => "schedule".into(),
            Self::ExternalMessage => "externalMessage".into(),
            Self::Manual => "manual".into(),
            Self::UpstreamCompleted => "upstreamCompleted".into(),
        })
    }
}

/// 事件归属的店铺或上新池，编号是不透明文本。
#[derive(Debug, Clone, Serialize)]
pub struct Scope {
    pub kind: ScopeKind,
    pub id: String,
}

/// 事件涉及的业务对象。内容变化时换新版本，重复投递才能与新版本区分开。
#[derive(Debug, Clone, Serialize)]
pub struct BusinessObject {
    pub kind: String,
    pub id: String,
    pub version: String,
}

pub struct NewEvent {
    pub scope: Scope,
    pub source: SourceKind,
    /// 来源方的唯一键：计划时点、消息编号或一次人工操作的请求编号。
    pub source_key: String,
    pub event_type: String,
    pub object: BusinessObject,
    /// 只放编号和引用，原样成为所生成任务的参数。
    pub payload: Value,
    /// 触发时间（RFC 3339），决定采用哪个规则版本。
    pub occurred_at: String,
}

/// 提交事件或完成任务的结果。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub event_id: String,
    /// 此前已经收到过同一事件。
    pub duplicate: bool,
    /// 事件已保存，但任务还没有生成，等待 [`recover`]。
    pub pending: bool,
    /// 本次生成的任务。
    pub created: Vec<String>,
    /// 沿用的已有任务。
    pub existing: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Recovery {
    pub processed: u32,
    pub remaining: u32,
}

/// 一条任务链：同一团队、店铺或上新池、对象版本和规则版本。
struct Chain {
    team: String,
    scope: Scope,
    object: BusinessObject,
    rule_version: i64,
}

const CHAIN_COLUMNS: &str =
    "team_id, scope_kind, scope_id, object_type, object_id, object_version, rule_version";
const CHAIN_MATCH: &str =
    "team_id = ?1 AND scope_kind = ?2 AND scope_id = ?3 AND object_type = ?4 \
     AND object_id = ?5 AND object_version = ?6 AND rule_version = ?7";

impl Chain {
    /// 读取以 [`CHAIN_COLUMNS`] 开头的行。
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            team: r.get(0)?,
            scope: Scope {
                // 表上的 CHECK 只允许两种取值。
                kind: match r.get_ref(1)?.as_str()? {
                    "store" => ScopeKind::Store,
                    _ => ScopeKind::LaunchPool,
                },
                id: r.get(2)?,
            },
            object: BusinessObject {
                kind: r.get(3)?,
                id: r.get(4)?,
                version: r.get(5)?,
            },
            rule_version: r.get(6)?,
        })
    }

    /// 占用 ?1–?7，`rest` 从 ?8 起。
    fn params<'a>(&'a self, rest: &[&'a dyn ToSql]) -> Vec<&'a dyn ToSql> {
        let key: [&dyn ToSql; 7] = [
            &self.team,
            &self.scope.kind,
            &self.scope.id,
            &self.object.kind,
            &self.object.id,
            &self.object.version,
            &self.rule_version,
        ];
        [&key[..], rest].concat()
    }
}

/// 已校验并确定规则版本、可以落库的事件。
struct Event {
    chain: Chain,
    source: SourceKind,
    source_key: String,
    event_type: String,
    payload: Value,
    occurred_at: String,
    cause: Option<String>,
}

/// 派发结果，存入 `ops_events.outcome`。
#[derive(Debug, Default, Serialize, Deserialize)]
struct Outcome {
    created: Vec<String>,
    existing: Vec<String>,
}

fn identifier(value: &str, label: &str, limit: usize) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > limit || value.chars().any(char::is_control) {
        return Err(invalid(format!(
            "{label}应为 1–{limit} 个字符，不能含控制字符。"
        )));
    }
    Ok(value.to_owned())
}

impl NewEvent {
    fn resolve(self, conn: &Connection, book: &[RuleSet]) -> Result<Event> {
        if self.source == SourceKind::UpstreamCompleted {
            return Err(invalid("上游完成事件由完成任务产生，不能直接提交。"));
        }
        let occurred_at = DateTime::parse_from_rfc3339(&self.occurred_at)
            .map_err(|_| invalid("触发时间应为带时区的完整时间。"))?
            .with_timezone(&Utc);
        if !self.payload.is_object() || self.payload.to_string().len() > PAYLOAD_LIMIT {
            return Err(invalid("事件内容应为 16 KiB 以内的 JSON 对象。"));
        }
        let scope = Scope {
            kind: self.scope.kind,
            id: identifier(&self.scope.id, "店铺或上新池编号", 64)?,
        };
        let object = BusinessObject {
            kind: identifier(&self.object.kind, "对象类型", 64)?,
            id: identifier(&self.object.id, "对象编号", 64)?,
            version: identifier(&self.object.version, "对象版本", 64)?,
        };
        let source_key = identifier(&self.source_key, "来源键", 128)?;
        // 保存过的事件沿用当时的规则版本，应用升级后重投也认得出来；新事件才按触发时间选择。
        let stored = conn
            .query_row(
                "SELECT rule_version FROM ops_events
                 WHERE team_id = ?1 AND scope_kind = ?2 AND scope_id = ?3 AND object_type = ?4
                   AND object_id = ?5 AND object_version = ?6 AND source_kind = ?7
                   AND source_key = ?8 AND event_type = ?9",
                params![
                    LOCAL_TEAM,
                    scope.kind,
                    scope.id,
                    object.kind,
                    object.id,
                    object.version,
                    self.source,
                    source_key,
                    self.event_type
                ],
                |r| r.get(0),
            )
            .optional()?;
        let rule_version = match stored {
            Some(version) => version,
            None => {
                let rules = rules::effective(book, occurred_at)
                    .ok_or_else(|| invalid("触发时间早于第一版流程规则的生效时间。"))?;
                if rules.steps(&self.event_type).is_none() {
                    return Err(Error::new(
                        "OPS_EVENT_UNSUPPORTED",
                        "触发时生效的流程规则不处理这类事件。",
                    ));
                }
                rules.version
            }
        };
        Ok(Event {
            chain: Chain {
                team: LOCAL_TEAM.into(),
                scope,
                object,
                rule_version,
            },
            source: self.source,
            source_key,
            event_type: self.event_type,
            payload: self.payload,
            occurred_at: occurred_at.to_rfc3339_opts(SecondsFormat::Millis, true),
            cause: None,
        })
    }
}

/// 保存一个事件并生成任务。重复投递返回原事件，内容不同则拒绝。
pub fn submit(conn: &mut Connection, actor: &Actor, input: NewEvent) -> Result<Receipt> {
    submit_with(conn, actor, input, BOOK)
}

pub(crate) fn submit_with(
    conn: &mut Connection,
    actor: &Actor,
    input: NewEvent,
    book: &[RuleSet],
) -> Result<Receipt> {
    let (id, duplicate) = transact(conn, |tx| {
        let event = input.resolve(tx, book)?;
        record_in(tx, actor, &event)
    })?;
    Ok(dispatch(conn, id, duplicate, book))
}

/// 完成一个流程任务。完成与它的事件在同一事务提交，随后生成后续任务。
pub fn complete(
    conn: &mut Connection,
    actor: &Actor,
    task_id: &str,
    version: i64,
) -> Result<Receipt> {
    let (id, duplicate) = transact(conn, |tx| {
        let chain = chain_of(tx, task_id)?;
        let run = tasks::start_run_in(tx, actor, task_id)?;
        let task = tasks::complete_in(tx, actor, task_id, version)?;
        tasks::end_run(tx, &run, actor, None)?;
        record_in(tx, actor, &completion(chain, &task))
    })?;
    Ok(dispatch(conn, id, duplicate, BOOK))
}

/// 报告失败：任务进入异常，由人处理后回到原状态。阻塞原因读取时现算，不另发事件。
pub fn fail(
    conn: &mut Connection,
    actor: &Actor,
    task_id: &str,
    version: i64,
    kind: ExceptionKind,
    note: &str,
) -> Result<Task> {
    let note = required(note, "失败说明")?;
    if !tools::text_ok(&note, 500) {
        return Err("失败说明不能超过 500 字或包含凭据。".to_string().into());
    }
    transact(conn, |tx| {
        chain_of(tx, task_id)?;
        let run = tasks::start_run_in(tx, actor, task_id)?;
        tasks::end_run(tx, &run, actor, Some(&note))?;
        Ok(tasks::report_exception_in(
            tx,
            actor,
            task_id,
            version,
            kind,
            Some(note),
        )?)
    })
}

/// 按落库顺序继续处理中断的事件。单个事件失败不影响其余，仍留待下次。
pub fn recover(conn: &mut Connection) -> Result<Recovery> {
    let pending: Vec<String> = conn
        .prepare("SELECT uid FROM ops_events WHERE status = 'pending' AND deleted = 0 ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut recovery = Recovery::default();
    for id in pending {
        match transact(conn, |tx| dispatch_in(tx, &id, BOOK)) {
            Ok(_) => recovery.processed += 1,
            Err(_) => recovery.remaining += 1,
        }
    }
    Ok(recovery)
}

/// 任务所属的任务链。没有来源记录的不是流程任务。
fn chain_of(conn: &Connection, task_id: &str) -> Result<Chain> {
    conn.query_row(
        &format!("SELECT {CHAIN_COLUMNS} FROM ops_task_origins WHERE task_id = ?1"),
        [task_id],
        Chain::from_row,
    )
    .optional()?
    .ok_or_else(|| "找不到该流程任务，请刷新后重试。".to_string().into())
}

/// 任务完成后不再变化，所以每次由它得到的事件都相同，重投时能识别为重复。
fn completion(chain: Chain, task: &Task) -> Event {
    Event {
        chain,
        source: SourceKind::UpstreamCompleted,
        source_key: task.id.clone(),
        event_type: "task.completed".into(),
        payload: json!({}),
        occurred_at: task.updated_at.clone(),
        cause: Some(task.id.clone()),
    }
}

/// 同一事件只落库一次。返回事件编号，以及是否为重复投递。
fn record_in(tx: &Transaction<'_>, actor: &Actor, event: &Event) -> Result<(String, bool)> {
    let stored: Option<(String, String)> = tx
        .query_row(
            &format!(
                "SELECT uid, payload FROM ops_events
                 WHERE {CHAIN_MATCH} AND source_kind = ?8 AND source_key = ?9 AND event_type = ?10"
            ),
            &*event
                .chain
                .params(&[&event.source, &event.source_key, &event.event_type]),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((id, payload)) = stored {
        let payload: Value = serde_json::from_str(&payload).map_err(json_error)?;
        if payload != event.payload {
            return Err(Error::new(
                "OPS_EVENT_CONFLICT",
                "同一事件已按不同内容保存。内容有变化时请使用新的对象版本。",
            ));
        }
        return Ok((id, true));
    }
    require_reference(tx, "ops_tasks", event.cause.as_deref())?;
    let (id, at) = (new_id(), now());
    tx.execute(
        &format!(
            "INSERT INTO ops_events
                ({CHAIN_COLUMNS}, source_kind, source_key, event_type, uid, payload, occurred_at,
                 cause_task_id, received_at, updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?15)"
        ),
        &*event.chain.params(&[
            &event.source,
            &event.source_key,
            &event.event_type,
            &id,
            &event.payload.to_string(),
            &event.occurred_at,
            &event.cause,
            &at,
            &actor.to_string(),
        ]),
    )?;
    audit::created(tx, actor, "ops_events", &id, 1)?;
    Ok((id, false))
}

/// 事件已经保存，派发失败时不报错：返回 pending，避免被当成没保存而重复操作。
fn dispatch(conn: &mut Connection, event_id: String, duplicate: bool, book: &[RuleSet]) -> Receipt {
    let outcome = transact(conn, |tx| dispatch_in(tx, &event_id, book));
    let pending = outcome.is_err();
    let Outcome { created, existing } = outcome.unwrap_or_default();
    Receipt {
        event_id,
        duplicate,
        pending,
        created,
        existing,
    }
}

/// 按事件保存时的规则版本生成任务，并在同一事务里标记事件已处理。
fn dispatch_in(tx: &Transaction<'_>, event_id: &str, book: &[RuleSet]) -> Result<Outcome> {
    let (chain, event_type, payload, cause, version, outcome) = tx.query_row(
        &format!(
            "SELECT {CHAIN_COLUMNS}, event_type, payload, cause_task_id, version, outcome
             FROM ops_events WHERE uid = ?1"
        ),
        [event_id],
        |r| {
            Ok((
                Chain::from_row(r)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, Option<String>>(11)?,
            ))
        },
    )?;
    if let Some(outcome) = outcome {
        // 重复投递，或另一个连接已经先处理。
        let first: Outcome = serde_json::from_str(&outcome).map_err(json_error)?;
        return Ok(Outcome {
            created: vec![],
            existing: [first.created, first.existing].concat(),
        });
    }
    let unavailable = || {
        Error::new(
            "OPS_RULE_UNAVAILABLE",
            "当前版本的应用没有该事件的规则，请升级后继续处理。",
        )
    };
    let rules = rules::find(book, chain.rule_version).ok_or_else(unavailable)?;
    let mut outcome = Outcome::default();
    match cause {
        None => {
            let input: Value = serde_json::from_str(&payload).map_err(json_error)?;
            for step in rules.steps(&event_type).ok_or_else(unavailable)? {
                ensure_task(tx, event_id, &chain, step, &input, &mut outcome)?;
            }
        }
        Some(cause) => {
            let tasks = chain_tasks(tx, &chain, Some(rules))?;
            let done = tasks.iter().find(|task| task.id == cause);
            for join in rules.joins {
                let needed = |need: &Step| done.is_some_and(|task| task.step == need.code);
                if !join.needs.iter().any(needed) || !blockers(join, &tasks).is_empty() {
                    continue;
                }
                // 固定汇总所依据的任务和版本。
                let upstream: Vec<Value> = join
                    .needs
                    .iter()
                    .filter_map(|need| tasks.iter().find(|task| task.step == need.code))
                    .map(|task| {
                        json!({ "step": task.step, "taskId": task.id, "taskVersion": task.version })
                    })
                    .collect();
                let input = json!({ "upstream": upstream });
                ensure_task(tx, event_id, &chain, &join.step, &input, &mut outcome)?;
            }
        }
    }
    let changed = tx.execute(
        "UPDATE ops_events SET status = 'processed', outcome = ?3, version = version + 1,
                updated_by = ?4, updated_at = ?5
             WHERE uid = ?1 AND version = ?2 AND deleted = 0",
        params![
            event_id,
            version,
            serde_json::to_string(&outcome).map_err(json_error)?,
            Actor::Platform.to_string(),
            now()
        ],
    )?;
    expect_current(changed)?;
    audit::updated(
        tx,
        &Actor::Platform,
        ("ops_events", event_id, version + 1),
        &json!({ "status": "pending" }),
        &json!({ "status": "processed", "outcome": outcome }),
    )?;
    Ok(outcome)
}

/// 任务链中每个步骤只有一个任务：已有就沿用，没有才生成。
fn ensure_task(
    tx: &Transaction<'_>,
    event_id: &str,
    chain: &Chain,
    step: &Step,
    input: &Value,
    outcome: &mut Outcome,
) -> Result<()> {
    let existing: Option<String> = tx
        .query_row(
            &format!("SELECT task_id FROM ops_task_origins WHERE {CHAIN_MATCH} AND step = ?8"),
            &*chain.params(&[&step.code]),
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        outcome.existing.push(id);
        return Ok(());
    }
    let actor = &Actor::Platform;
    let task = NewTask {
        module: Module::Workflow,
        title: format!(
            "{}：{} · {}",
            step.label, chain.object.id, chain.object.version
        ),
        input: input.clone(),
        assignee: None,
        agent: None,
    };
    let task = tasks::insert_in(tx, actor, task)?;
    // 任务刚插入，事件在本事务里读到过，两处关联都已成立。
    let id = new_id();
    tx.execute(
        &format!(
            "INSERT INTO ops_task_origins
                ({CHAIN_COLUMNS}, step, uid, task_id, event_id, updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"
        ),
        &*chain.params(&[
            &step.code,
            &id,
            &task.id,
            &event_id,
            &actor.to_string(),
            &now(),
        ]),
    )?;
    audit::created(tx, actor, "ops_task_origins", &id, 1)?;
    outcome.created.push(task.id);
    Ok(())
}
