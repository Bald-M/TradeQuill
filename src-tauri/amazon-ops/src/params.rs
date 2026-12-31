//! 带生效期的参数表与计算记录。规则校验由 `amazon-core` 完成。

use std::collections::BTreeMap;

use amazon_core::{
    validate_save, Calculation, ParamKey, ParamRecord, ParamRef, ParamSource, ParamStatus,
    ParamValue,
};
use chrono::{NaiveDate, NaiveDateTime, SecondsFormat, Timelike, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{audit, db_error, json_error, new_id, now, required, write, Actor};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Draft,
    Pending,
    Active,
    Voided,
}

impl From<Status> for ParamStatus {
    fn from(status: Status) -> Self {
        match status {
            Status::Draft => Self::Draft,
            Status::Pending => Self::PendingConfirmation,
            Status::Active => Self::Active,
            Status::Voided => Self::Voided,
        }
    }
}

fn status_text(status: ParamStatus) -> &'static str {
    match status {
        ParamStatus::Draft => "draft",
        ParamStatus::PendingConfirmation => "pending",
        ParamStatus::Active => "active",
        ParamStatus::Voided => "voided",
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum Content {
    /// 十进制文本，不经过浮点。
    Number(String),
    Json(Value),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamInput {
    /// 修改已有参数时填写；新参数为空。
    pub id: Option<String>,
    /// 新参数为 1，修改时为读到的版本加一。
    pub version: u32,
    pub table: String,
    pub key: String,
    pub content: Content,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub status: Status,
    pub document: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamView {
    pub id: String,
    pub version: u32,
    pub table: String,
    pub key: String,
    pub content: Content,
    pub effective_from: String,
    pub effective_to: Option<String>,
    pub status: &'static str,
    pub document: Option<String>,
    pub entered_by: String,
    pub confirmed_by: Option<String>,
    pub confirmed_at: Option<String>,
}

impl From<ParamRecord> for ParamView {
    fn from(record: ParamRecord) -> Self {
        Self {
            id: record.id,
            version: record.version,
            table: record.key.table,
            key: record.key.key,
            content: match record.value {
                ParamValue::Number(value) => Content::Number(value.to_string()),
                ParamValue::Json(value) => Content::Json(value),
            },
            effective_from: record.effective_from.to_string(),
            effective_to: record.effective_to.map(|date| date.to_string()),
            status: status_text(record.status),
            document: record.source.document,
            entered_by: record.source.entered_by,
            confirmed_by: record.source.confirmed_by,
            confirmed_at: record
                .source
                .confirmed_at
                .map(|at| at.and_utc().to_rfc3339_opts(SecondsFormat::Millis, true)),
        }
    }
}

fn invalid<E>(_: E) -> String {
    "参数表包含无法识别的内容。".into()
}

/// 全部参数的全部版本，供 [`amazon_core::ParamSnapshot::resolve`] 取快照。
pub fn records(conn: &Connection) -> Result<Vec<ParamRecord>, String> {
    read_records(conn, "uid", "ORDER BY uid,version")
}

const POLICY_SCOPE: &str = "AND table_name='logistics_policy' ORDER BY 1,version";

pub(crate) fn policy_records(conn: &Connection) -> Result<Vec<ParamRecord>, String> {
    read_records(conn, "uid", POLICY_SCOPE)
}

pub(crate) fn model_price_records(conn: &Connection) -> Result<Vec<ParamRecord>, String> {
    read_records(
        conn,
        "uid",
        "AND table_name='model.price' ORDER BY uid,version",
    )
}

/// 升级前的只读快照仍按原来的参数编号校验报价。标识符仅由本机版本决定。
pub(crate) fn rate_integrity_records(
    conn: &Connection,
    schema: i64,
) -> Result<(Vec<ParamRecord>, Vec<ParamRecord>), String> {
    let key = if schema < crate::UID_SCHEMA {
        "id"
    } else {
        "uid"
    };
    let policy = read_records(conn, key, POLICY_SCOPE)?;
    let rates = read_records(conn, key,
        "AND table_name IN ('freight_quote','fba_fulfillment_fee','storage_monthly') AND document LIKE 'ops-rate:%'")?;
    Ok((policy, rates))
}

/// 仅取未由费率库管理的旧参数，避免打开列表时把已发布的全部价格历史反序列化一遍。
pub(crate) fn legacy_rates(conn: &Connection) -> Result<Vec<ParamRecord>, String> {
    read_records(
        conn,
        "uid",
        "AND table_name IN ('freight_quote','fba_fulfillment_fee','storage_monthly')
        AND version=(SELECT max(version) FROM ops_params p WHERE p.uid=ops_params.uid AND p.deleted=0)
        AND status!='voided' AND (document IS NULL OR document NOT LIKE 'ops-rate:%')
        AND uid NOT IN (SELECT json_extract(r.value,'$.id') FROM ops_rate_entries e,
                       json_each(e.param_refs) r WHERE json_type(r.value,'$.id')='text')
        ORDER BY table_name,param_key,effective_from,uid",
    )
}

// 查询范围由本模块固定，不接受前端、文件或工具提供的 SQL 片段。
fn read_records(
    conn: &Connection,
    key: &'static str,
    scope: &'static str,
) -> Result<Vec<ParamRecord>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {key}, version, table_name, param_key, value_kind, value, effective_from,
                effective_to, status, document, entered_by, confirmed_by, confirmed_at
             FROM ops_params WHERE deleted = 0 {scope}",
        ))
        .map_err(db_error)?;
    let mut rows = stmt.query([]).map_err(db_error)?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().map_err(db_error)? {
        let text = |index: usize| r.get::<_, String>(index).map_err(db_error);
        let optional = |index: usize| r.get::<_, Option<String>>(index).map_err(db_error);
        let date = |value: String| value.parse::<NaiveDate>().map_err(invalid);
        out.push(ParamRecord {
            id: text(0)?,
            version: r.get(1).map_err(db_error)?,
            key: ParamKey::new(text(2)?, text(3)?),
            value: match text(4)?.as_str() {
                "number" => ParamValue::Number(text(5)?.parse().map_err(invalid)?),
                _ => ParamValue::Json(serde_json::from_str(&text(5)?).map_err(invalid)?),
            },
            effective_from: date(text(6)?)?,
            effective_to: optional(7)?.map(date).transpose()?,
            status: match text(8)?.as_str() {
                "draft" => ParamStatus::Draft,
                "pending" => ParamStatus::PendingConfirmation,
                "active" => ParamStatus::Active,
                _ => ParamStatus::Voided,
            },
            source: ParamSource {
                document: optional(9)?,
                entered_by: text(10)?,
                confirmed_by: optional(11)?,
                confirmed_at: optional(12)?
                    .map(|at| at.parse::<NaiveDateTime>().map_err(invalid))
                    .transpose()?,
            },
        });
    }
    Ok(out)
}

pub fn list(conn: &Connection) -> Result<Vec<ParamView>, String> {
    Ok(records(conn)?.into_iter().map(ParamView::from).collect())
}

/// 旧的通用 IPC 不能绕过费率库的原件、权限和生效期检查。
pub fn save_from_desktop(
    conn: &mut Connection,
    input: ParamInput,
) -> Result<ParamView, crate::rates::Error> {
    if matches!(
        input.table.trim(),
        "freight_quote" | "fba_fulfillment_fee" | "storage_monthly" | "logistics_policy"
    ) {
        return Err(crate::rates::Error::new(
            "rate_review_required",
            "请在物流费率库提交并确认。",
        ));
    }
    if input.table.trim() == crate::model_prices::TABLE {
        return Err(crate::rates::Error::new(
            "model_price_form_required",
            "请在设置页的「模型用量与费用」填写模型单价。",
        ));
    }
    save(conn, &Actor::local_human(), input).map_err(|_| {
        crate::rates::Error::new(
            "param_save_failed",
            "保存参数失败，请核对内容、生效期和版本后重试。",
        )
    })
}

/// 保存一个新版本。生效和作废只能由人操作；Agent 只能存草稿或待确认。
pub fn save(conn: &mut Connection, actor: &Actor, input: ParamInput) -> Result<ParamView, String> {
    if matches!(input.status, Status::Active | Status::Voided) {
        actor.require_human("参数生效或作废")?;
    }
    let date = |value: &str| {
        value
            .parse::<NaiveDate>()
            .map_err(|_| "生效日期格式应为 YYYY-MM-DD。".to_string())
    };
    let value = match input.content {
        Content::Number(text) => ParamValue::Number(
            text.trim()
                .parse::<Decimal>()
                .map_err(|_| "参数值不是有效数字。".to_string())?,
        ),
        Content::Json(value) => ParamValue::Json(value),
    };
    let confirmed = input.status == Status::Active;
    let input_id_given = input.id.is_some();
    let record = ParamRecord {
        id: input.id.unwrap_or_else(new_id),
        version: input.version,
        key: ParamKey::new(
            required(&input.table, "参数表名")?,
            required(&input.key, "参数键")?,
        ),
        value,
        effective_from: date(&input.effective_from)?,
        effective_to: input.effective_to.as_deref().map(date).transpose()?,
        status: input.status.into(),
        source: ParamSource {
            document: input.document,
            entered_by: actor.to_string(),
            confirmed_by: confirmed.then(|| actor.to_string()),
            confirmed_at: confirmed.then(confirmed_now),
        },
    };
    write(conn, |tx| insert_version(tx, actor, record, input_id_given))
}

/// 确认时间，与存储精度（毫秒）一致，保存后和重新读取时返回同一个值。
pub(crate) fn confirmed_now() -> NaiveDateTime {
    let at = Utc::now().naive_utc();
    at.with_nanosecond(at.nanosecond() / 1_000_000 * 1_000_000)
        .unwrap_or(at)
}

/// 在调用方的事务里校验并写入一个参数版本。`input_id_given` 表示编号来自调用方而不是平台新生成。
pub(crate) fn insert_version(
    tx: &Transaction<'_>,
    actor: &Actor,
    mut record: ParamRecord,
    input_id_given: bool,
) -> Result<ParamView, String> {
    let existing = records(tx)?;
    let previous = existing
        .iter()
        .filter(|other| other.id == record.id)
        .max_by_key(|other| other.version);
    match previous {
        // 前端或 Agent 自带的编号必须是已有参数，新参数一律由平台生成 UUIDv7。
        None if input_id_given => return Err("参数不存在，请刷新后重试。".into()),
        // 已生效参数的新版本会让旧版本退出计算，等同作废，只能由人操作。
        Some(previous) if previous.status == ParamStatus::Active => {
            actor.require_human("修改已生效的参数")?;
        }
        _ => {}
    }
    validate_save(&existing, &record).map_err(|error| error.to_string())?;
    // 只改状态（如确认草稿）时，录入人仍是原来的人。
    if let Some(previous) = previous {
        if previous.value == record.value {
            record.source.entered_by = previous.source.entered_by.clone();
        }
    }
    insert(tx, actor, &record)?;
    // 风险分级换版后原放行失效，评审中的任务要跟着核对阶段。Agent 存的草稿不参与计算。
    if matches!(actor, Actor::Human(_)) && record.key == ParamKey::new("screen_rule", "risk_levels")
    {
        for task in crate::tasks::list(tx)? {
            crate::reports::recheck_stage(tx, actor, &task.id)?;
        }
    }
    Ok(ParamView::from(record))
}

/// 调用方已在同一个写事务里执行 validate_save。
pub(crate) fn insert(
    tx: &rusqlite::Transaction<'_>,
    actor: &Actor,
    record: &ParamRecord,
) -> Result<(), String> {
    let (kind, text) = match &record.value {
        ParamValue::Number(value) => ("number", value.to_string()),
        ParamValue::Json(value) => ("json", value.to_string()),
    };
    tx.execute(
        "INSERT INTO ops_params
                (uid, version, table_name, param_key, value_kind, value, effective_from,
                 effective_to, status, document, entered_by, confirmed_by, confirmed_at,
                 updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            record.id,
            record.version,
            record.key.table,
            record.key.key,
            kind,
            text,
            record.effective_from.to_string(),
            record.effective_to.map(|to| to.to_string()),
            status_text(record.status),
            record.source.document,
            record.source.entered_by,
            record.source.confirmed_by,
            record
                .source
                .confirmed_at
                .map(|at| at.format("%Y-%m-%dT%H:%M:%S%.3f").to_string()),
            actor.to_string(),
            now()
        ],
    )
    .map_err(db_error)?;
    audit::created(
        tx,
        actor,
        "ops_params",
        &record.id,
        i64::from(record.version),
    )
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalculationRecord {
    pub id: String,
    pub task_id: Option<String>,
    pub kind: String,
    pub input: Value,
    pub as_of: String,
    /// 用到的参数及版本。
    pub param_refs: Value,
    pub output: Value,
    pub breakdown: Value,
    pub calculated_by: String,
    pub calculated_at: String,
}

pub(crate) fn reference(param: &ParamRef) -> Value {
    json!({
        "id": param.id,
        "version": param.version,
        "table": param.key.table,
        "key": param.key.key,
        "effectiveFrom": param.effective_from.to_string(),
        "effectiveTo": param.effective_to.map(|to| to.to_string()),
    })
}

pub(crate) fn lines(breakdown: &amazon_core::Breakdown) -> Vec<Value> {
    breakdown
        .lines
        .iter()
        .map(|line| {
            json!({
                "item": line.item,
                "value": line.value.to_string(),
                "unit": line.unit,
                "params": line.params.iter().map(reference).collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// 保存平台计算的输入、参数版本、输出和明细。引用的参数版本必须是该参数的最新版本、已生效且覆盖计算日期。
/// 头程报价按发货那天选，可以在计算日期之后才生效。
pub fn record_calculation<T: Serialize>(
    conn: &mut Connection,
    actor: &Actor,
    task_id: Option<String>,
    kind: &str,
    input: &impl Serialize,
    calculation: &Calculation<T>,
) -> Result<String, String> {
    write(conn, |tx| {
        record_calculation_in(tx, actor, task_id, kind, input, calculation)
    })
}

pub(crate) fn record_calculation_in<T: Serialize>(
    tx: &Transaction<'_>,
    actor: &Actor,
    task_id: Option<String>,
    kind: &str,
    input: &impl Serialize,
    calculation: &Calculation<T>,
) -> Result<String, String> {
    let id = new_id();
    let breakdown = &calculation.breakdown;
    let refs: BTreeMap<(&str, u32), &ParamRef> = breakdown
        .lines
        .iter()
        .flat_map(|line| &line.params)
        .map(|param| ((param.id.as_str(), param.version), param))
        .collect();
    for (param_id, version) in refs.keys() {
        let found: bool = tx
            .query_row(
                // 与 ParamSnapshot::resolve 一致：只认每个参数的最新版本。之后被作废或
                // 替换的旧版本仍标为 active，不能再进入新的计算记录。
                "SELECT EXISTS (SELECT 1 FROM ops_params p
                        WHERE uid = ?1 AND version = ?2 AND deleted = 0 AND status = 'active'
                          AND (effective_from <= ?3 OR table_name = 'freight_quote')
                          AND (effective_to IS NULL OR ?3 < effective_to)
                          AND version = (SELECT max(version) FROM ops_params
                                         WHERE uid = p.uid AND deleted = 0))",
                params![param_id, version, breakdown.as_of.to_string()],
                |r| r.get(0),
            )
            .map_err(db_error)?;
        if !found {
            return Err(format!(
                    "计算引用的参数 {param_id} 第 {version} 版不在参数表里、在计算日期未生效或已被新版本取代，请重新计算。"
                ));
        }
    }
    crate::require_reference(tx, "ops_tasks", task_id.as_deref())?;
    tx.execute(
        "INSERT INTO ops_calculations
                (uid, task_id, kind, input, as_of, param_refs, output, breakdown,
                 updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id,
            task_id,
            required(kind, "计算类型")?,
            serde_json::to_string(input).map_err(json_error)?,
            breakdown.as_of.to_string(),
            Value::from_iter(refs.values().map(|param| reference(param))).to_string(),
            serde_json::to_string(&calculation.result).map_err(json_error)?,
            Value::from(lines(breakdown)).to_string(),
            actor.to_string(),
            now()
        ],
    )
    .map_err(db_error)?;
    audit::created(tx, actor, "ops_calculations", &id, 1)?;
    Ok(id)
}

/// 同一任务已有输入、明细和结果都相同的记录时直接引用，生成报告不重复留底。
pub(crate) fn record_once_in<T: Serialize>(
    tx: &Transaction<'_>,
    actor: &Actor,
    task_id: &str,
    kind: &str,
    input: &impl Serialize,
    calculation: &Calculation<T>,
) -> Result<String, String> {
    let known: Option<String> = tx
        .query_row(
            "SELECT uid FROM ops_calculations
             WHERE task_id = ?1 AND kind = ?2 AND as_of = ?3 AND input = ?4 AND output = ?5
               AND breakdown = ?6 AND deleted = 0 ORDER BY id DESC LIMIT 1",
            params![
                task_id,
                kind,
                calculation.breakdown.as_of.to_string(),
                serde_json::to_string(input).map_err(json_error)?,
                serde_json::to_string(&calculation.result).map_err(json_error)?,
                Value::from(lines(&calculation.breakdown)).to_string(),
            ],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_error)?;
    match known {
        Some(id) => Ok(id),
        None => record_calculation_in(tx, actor, Some(task_id.into()), kind, input, calculation),
    }
}

pub fn get_calculation(conn: &Connection, id: &str) -> Result<CalculationRecord, String> {
    let (mut record, [input, refs, output, breakdown]) = conn
        .query_row(
            "SELECT uid, task_id, kind, as_of, updated_by, updated_at, input, param_refs, output,
                breakdown
             FROM ops_calculations WHERE uid = ?1 AND deleted = 0",
            [id],
            |r| {
                Ok((
                    CalculationRecord {
                        id: r.get(0)?,
                        task_id: r.get(1)?,
                        kind: r.get(2)?,
                        as_of: r.get(3)?,
                        calculated_by: r.get(4)?,
                        calculated_at: r.get(5)?,
                        input: Value::Null,
                        param_refs: Value::Null,
                        output: Value::Null,
                        breakdown: Value::Null,
                    },
                    [r.get::<_, String>(6)?, r.get(7)?, r.get(8)?, r.get(9)?],
                ))
            },
        )
        .optional()
        .map_err(db_error)?
        .ok_or_else(|| "找不到该计算记录。".to_string())?;
    record.input = serde_json::from_str(&input).map_err(json_error)?;
    record.param_refs = serde_json::from_str(&refs).map_err(json_error)?;
    record.output = serde_json::from_str(&output).map_err(json_error)?;
    record.breakdown = serde_json::from_str(&breakdown).map_err(json_error)?;
    Ok(record)
}
