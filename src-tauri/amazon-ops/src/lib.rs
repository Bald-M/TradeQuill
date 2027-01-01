//! 亚马逊运营模块的本机存储（技术方案第 5.1 节，#62）。
//!
//! - 本地自增主键为 id，跨表引用和对外业务编号为 UUIDv7（uid）。每行带 `version`、`updated_by`、`updated_at`、`deleted`。
//! - 每次写入都在同一事务里追加一条审计，写入失败则审计一并回滚。
//! - 只读写 `ops_` 表，不引用客户、询盘、报价等个人业务表。
//!
//! 数据库由应用的存储层打开，在同一个事务内逐级迁移并校验逻辑关联。

pub mod audit;
pub mod candidates;
pub mod conversations;
pub mod evidence;
pub mod model_prices;
pub mod params;
pub mod products;
pub mod rates;
pub mod replenish;
pub mod reports;
pub mod shortlist;
pub mod suggestions;
pub mod tasks;
pub mod tools;
pub mod workflow;

use std::fmt;

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, ErrorCode, Transaction, TransactionBehavior};

/// schema 20 把运营业务编号从 id 改为 uid。旧备份按其原版本校验。
pub const UID_SCHEMA: i64 = 20;

/// schema 12 起的逻辑关联，依次为子表、关联字段、父表、被引用字段。
pub const LOGICAL_RELATIONS: &[(&str, &str, &str, &str)] = &[
    ("ops_task_runs", "task_id", "ops_tasks", "uid"),
    ("ops_evidence", "task_id", "ops_tasks", "uid"),
    ("ops_usage", "task_id", "ops_tasks", "uid"),
    ("ops_usage", "evidence_id", "ops_evidence", "uid"),
    ("ops_calculations", "task_id", "ops_tasks", "uid"),
    ("ops_candidates", "task_id", "ops_tasks", "uid"),
    ("ops_metrics", "candidate_id", "ops_candidates", "uid"),
    ("ops_metrics", "evidence_id", "ops_evidence", "uid"),
    ("ops_metrics", "calculation_id", "ops_calculations", "uid"),
    ("ops_suggestions", "task_id", "ops_tasks", "uid"),
];

/// schema 18 新增的关联。单独登记，升级前的备份无需包含简化表。
pub const SHORTLIST_RELATIONS: &[(&str, &str, &str, &str)] = &[
    (
        "ops_candidate_checks",
        "candidate_id",
        "ops_candidates",
        "uid",
    ),
    (
        "ops_candidate_risks",
        "candidate_id",
        "ops_candidates",
        "uid",
    ),
    ("ops_candidate_risks", "evidence_id", "ops_evidence", "uid"),
    (
        "ops_candidate_risks",
        "suggestion_id",
        "ops_suggestions",
        "uid",
    ),
    (
        "ops_rule_overrides",
        "candidate_id",
        "ops_candidates",
        "uid",
    ),
];

/// schema 22 新增的关联。
pub const WORKFLOW_RELATIONS: &[(&str, &str, &str, &str)] = &[
    ("ops_events", "cause_task_id", "ops_tasks", "uid"),
    ("ops_task_origins", "task_id", "ops_tasks", "uid"),
    ("ops_task_origins", "event_id", "ops_events", "uid"),
];

/// schema 23 新增的关联：商品档案（#170）。
pub const PRODUCT_RELATIONS: &[(&str, &str, &str, &str)] = &[
    ("ops_variants", "style_id", "ops_styles", "uid"),
    ("ops_factory_codes", "factory_id", "ops_factories", "uid"),
    ("ops_factory_codes", "variant_id", "ops_variants", "uid"),
    (
        "ops_factory_codes",
        "replaces_id",
        "ops_factory_codes",
        "uid",
    ),
    ("ops_store_skus", "store_id", "ops_stores", "uid"),
    ("ops_store_skus", "variant_id", "ops_variants", "uid"),
    ("ops_store_skus", "replaces_id", "ops_store_skus", "uid"),
];

/// schema 24 新增的关联：附到任务的对话（#70）。
pub const CONVERSATION_RELATIONS: &[(&str, &str, &str, &str)] =
    &[("ops_task_conversations", "task_id", "ops_tasks", "uid")];

/// schema 25 新增的关联：选品报告、评审、排雷清单与定款（#68）。
pub const REPORT_RELATIONS: &[(&str, &str, &str, &str)] = &[
    ("ops_reports", "candidate_id", "ops_candidates", "uid"),
    (
        "ops_reports",
        "cost_calculation_id",
        "ops_calculations",
        "uid",
    ),
    (
        "ops_reports",
        "scenario_calculation_id",
        "ops_calculations",
        "uid",
    ),
    ("ops_report_reviews", "report_id", "ops_reports", "uid"),
    (
        "ops_report_decisions",
        "candidate_id",
        "ops_candidates",
        "uid",
    ),
    ("ops_report_decisions", "report_id", "ops_reports", "uid"),
    (
        "ops_vetting_items",
        "decision_id",
        "ops_report_decisions",
        "uid",
    ),
    ("ops_finalizations", "candidate_id", "ops_candidates", "uid"),
    ("ops_finalizations", "report_id", "ops_reports", "uid"),
    (
        "ops_finalizations",
        "plan_calculation_id",
        "ops_calculations",
        "uid",
    ),
];

/// 写操作的发起者，存入 `updated_by` 并进审计日志。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Actor {
    Human(String),
    Agent(String),
    /// 平台自身的定时任务。
    Platform,
}

impl Actor {
    /// #71 团队登录之前，本机操作人没有账号。
    pub fn local_human() -> Self {
        Self::Human("local".into())
    }

    fn require_human(&self, action: &str) -> Result<(), String> {
        match self {
            Self::Human(_) => Ok(()),
            _ => Err(format!("{action}需要人确认。")),
        }
    }
}

impl fmt::Display for Actor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Human(id) => write!(f, "human:{id}"),
            Self::Agent(id) => write!(f, "agent:{id}"),
            Self::Platform => f.write_str("platform"),
        }
    }
}

/// schema 12。由调用方的迁移事务执行。
pub fn migrate(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(include_str!("schema.sql"))
}

/// schema 16：选品任务看板的挂起与指定 Agent（#66）。在 [`migrate`] 之后执行。
pub fn migrate_board(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(include_str!("board.sql"))
}

/// schema 17：物流报价原件、待确认记录及本机负责人。
pub fn migrate_rates(transaction: &Transaction<'_>) -> Result<(), String> {
    transaction
        .execute_batch(include_str!("rates/schema.sql"))
        .map_err(db_error)?;
    let id = new_id();
    if transaction
        .execute(include_str!("rates/policy.sql"), [&id])
        .map_err(db_error)?
        == 1
    {
        // 升级到 17 时审计表仍使用原来的文本 id。
        transaction.execute(
            "INSERT INTO ops_audit_log (id,action,entity,entity_id,entity_version,updated_by,updated_at)
             VALUES (?1,'create','ops_params',?2,1,'platform',?3)",
            [new_id(), id, now()],
        ).map_err(db_error)?;
    }
    Ok(())
}

/// schema 18：选品简化表的六项打勾、风险标记与人工放行（#67）。在 [`migrate_rates`] 之后执行。
pub fn migrate_shortlist(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(include_str!("shortlist.sql"))
}

/// schema 20：分离本机主键和业务编号，原有引用值保持不变。
pub fn migrate_uids(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(include_str!("schema_20.sql"))
}

/// schema 21：按请求发起时的运行编号结算。旧记录保留原值，不推测所属运行。
pub fn migrate_usage_runs(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(include_str!("schema_21.sql"))
}

/// schema 22：事件与流程任务（#168）。在 [`migrate_usage_runs`] 之后执行。
pub fn migrate_workflow(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(include_str!("workflow/schema.sql"))
}

/// schema 23：商品档案的款式、子款、店铺、厂家与编码映射（#170）。在 [`migrate_workflow`] 之后执行。
pub fn migrate_products(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(include_str!("products/schema.sql"))
}

/// schema 24：附到任务的对话（#70）。在 [`migrate_products`] 之后执行。
pub fn migrate_conversations(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(include_str!("conversations.sql"))
}

/// schema 25：选品报告、评审、排雷清单与定款（#68）。在 [`migrate_conversations`] 之后执行。
pub fn migrate_reports(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute_batch(include_str!("reports/schema.sql"))
}

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

const CONSTRAINT_ERROR: &str = "关联的记录不存在，或内容不符合要求。";

fn db_error(error: rusqlite::Error) -> String {
    match error.sqlite_error_code() {
        Some(ErrorCode::ConstraintViolation) => CONSTRAINT_ERROR.into(),
        _ => "运营数据操作失败，请重试。".into(),
    }
}

/// 在写事务内检查关联。与原外键一致，可空字段允许 NULL，软删除不移除父记录。
fn require_reference(
    tx: &Transaction<'_>,
    table: &'static str,
    id: Option<&str>,
) -> Result<(), String> {
    let Some(id) = id else { return Ok(()) };
    let exists: bool = tx
        .query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE uid = ?1)"),
            [id],
            |row| row.get(0),
        )
        .map_err(db_error)?;
    if !exists {
        return Err(CONSTRAINT_ERROR.into());
    }
    Ok(())
}

fn json_error(_: serde_json::Error) -> String {
    "运营数据格式无效。".into()
}

fn write<T>(
    conn: &mut Connection,
    operation: impl FnOnce(&Transaction<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    let value = operation(&tx)?;
    tx.commit().map_err(db_error)?;
    Ok(value)
}

fn required(value: &str, label: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("请填写{label}。"));
    }
    Ok(value.to_string())
}

/// 乐观锁：没有更新到任何行说明版本已变。
fn expect_current(changed: usize) -> Result<(), String> {
    if changed == 1 {
        Ok(())
    } else {
        Err("记录不存在或已被更新，请刷新后重试。".into())
    }
}

#[cfg(test)]
mod tests;
