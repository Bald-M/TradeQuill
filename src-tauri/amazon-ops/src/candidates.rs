//! 候选产品与指标值。

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use rust_decimal::Decimal;
use serde::Serialize;

use crate::{audit, db_error, new_id, now, required, write, Actor};

pub struct NewCandidate {
    pub task_id: String,
    pub marketplace: String,
    pub asin: String,
    pub title: String,
}

/// 指标的出处：平台从证据里解析，或由平台计算。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provenance {
    Evidence(String),
    Calculation(String),
}

pub struct MetricInput {
    pub candidate_id: String,
    pub name: String,
    pub value: Decimal,
    pub unit: String,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metric {
    pub id: String,
    pub name: String,
    /// 十进制文本，不经过浮点。
    pub value: String,
    pub unit: String,
    pub evidence_id: Option<String>,
    pub calculation_id: Option<String>,
    pub version: i64,
    pub updated_by: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub task_id: String,
    pub marketplace: String,
    pub asin: String,
    pub title: String,
    pub version: i64,
    pub updated_by: String,
    pub updated_at: String,
    pub metrics: Vec<Metric>,
}

const METRIC_COLUMNS: &str =
    "uid, name, value, unit, evidence_id, calculation_id, version, updated_by, updated_at";

fn metric_row(r: &Row<'_>) -> rusqlite::Result<Metric> {
    Ok(Metric {
        id: r.get(0)?,
        name: r.get(1)?,
        value: r.get(2)?,
        unit: r.get(3)?,
        evidence_id: r.get(4)?,
        calculation_id: r.get(5)?,
        version: r.get(6)?,
        updated_by: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

pub fn create(conn: &mut Connection, actor: &Actor, input: NewCandidate) -> Result<String, String> {
    write(conn, |tx| create_in(tx, actor, input))
}

pub(crate) fn create_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    input: NewCandidate,
) -> Result<String, String> {
    crate::require_reference(tx, "ops_tasks", Some(&input.task_id))?;
    let id = new_id();
    tx.execute(
        "INSERT INTO ops_candidates
                (uid, task_id, marketplace, asin, title, updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            input.task_id,
            required(&input.marketplace, "站点")?,
            required(&input.asin, "ASIN")?,
            required(&input.title, "品名")?,
            actor.to_string(),
            now()
        ],
    )
    .map_err(db_error)?;
    audit::created(tx, actor, "ops_candidates", &id, 1)?;
    Ok(id)
}

/// 按同一任务、站点和 ASIN 刷新商品。不因相同内容重试而增加版本或审计记录。
pub(crate) fn upsert_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    input: NewCandidate,
) -> Result<String, String> {
    let current = tx
        .query_row(
            "SELECT uid, title, version FROM ops_candidates
         WHERE task_id=?1 AND marketplace=?2 AND asin=?3 AND deleted=0",
            params![input.task_id, input.marketplace, input.asin],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()
        .map_err(db_error)?;
    let Some((id, before, version)) = current else {
        return create_in(tx, actor, input);
    };
    let title = required(&input.title, "品名")?;
    if before != title {
        let changed = tx.execute(
            "UPDATE ops_candidates SET title=?1, updated_by=?2, updated_at=?3, version=version+1
             WHERE uid=?4 AND version=?5 AND deleted=0",
            params![title, actor.to_string(), now(), id, version],
        ).map_err(db_error)?;
        crate::expect_current(changed)?;
        audit::updated(
            tx,
            actor,
            ("ops_candidates", &id, version + 1),
            &serde_json::json!({"title": before}),
            &serde_json::json!({"title":title}),
        )?;
    }
    Ok(id)
}

pub fn list(conn: &Connection, task_id: &str) -> Result<Vec<Candidate>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT uid, task_id, marketplace, asin, title, version, updated_by, updated_at
             FROM ops_candidates WHERE task_id = ?1 AND deleted = 0 ORDER BY uid",
        )
        .map_err(db_error)?;
    let rows = stmt
        .query_map([task_id], |r| {
            Ok(Candidate {
                id: r.get(0)?,
                task_id: r.get(1)?,
                marketplace: r.get(2)?,
                asin: r.get(3)?,
                title: r.get(4)?,
                version: r.get(5)?,
                updated_by: r.get(6)?,
                updated_at: r.get(7)?,
                metrics: Vec::new(),
            })
        })
        .map_err(db_error)?;
    rows.map(|row| {
        let mut candidate = row.map_err(db_error)?;
        candidate.metrics = metrics(conn, &candidate.id)?;
        Ok(candidate)
    })
    .collect()
}

fn metrics(conn: &Connection, candidate_id: &str) -> Result<Vec<Metric>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {METRIC_COLUMNS} FROM ops_metrics
             WHERE candidate_id = ?1 AND deleted = 0 ORDER BY name"
        ))
        .map_err(db_error)?;
    let rows = stmt
        .query_map([candidate_id], metric_row)
        .map_err(db_error)?;
    rows.collect::<Result<_, _>>().map_err(db_error)
}

/// 写入或更新一个指标；旧值与旧出处保留在审计日志里。
pub fn set_metric(
    conn: &mut Connection,
    actor: &Actor,
    input: MetricInput,
) -> Result<Metric, String> {
    write(conn, |tx| set_metric_in(tx, actor, input))
}

pub(crate) fn metric(
    conn: &Connection,
    candidate_id: &str,
    name: &str,
) -> Result<Option<Metric>, String> {
    conn.query_row(
        &format!(
            "SELECT {METRIC_COLUMNS} FROM ops_metrics
             WHERE candidate_id = ?1 AND name = ?2 AND deleted = 0"
        ),
        params![candidate_id, name],
        metric_row,
    )
    .optional()
    .map_err(db_error)
}

pub(crate) fn set_metric_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    input: MetricInput,
) -> Result<Metric, String> {
    let name = required(&input.name, "指标名")?;
    let (evidence_id, calculation_id) = match &input.provenance {
        Provenance::Evidence(id) => (Some(id), None),
        Provenance::Calculation(id) => (None, Some(id)),
    };
    crate::require_reference(tx, "ops_candidates", Some(&input.candidate_id))?;
    crate::require_reference(tx, "ops_evidence", evidence_id.map(String::as_str))?;
    crate::require_reference(tx, "ops_calculations", calculation_id.map(String::as_str))?;
    let read = || metric(tx, &input.candidate_id, &name);
    let before = read()?;
    if let Some(current) = &before {
        if current.value == input.value.to_string()
            && current.unit == input.unit.trim()
            && current.evidence_id.as_ref() == evidence_id
            && current.calculation_id.as_ref() == calculation_id
        {
            return Ok(current.clone());
        }
    }
    tx.execute(
        "INSERT INTO ops_metrics
                (uid, candidate_id, name, value, unit, evidence_id, calculation_id,
                 updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (candidate_id, name) DO UPDATE SET
                value = excluded.value, unit = excluded.unit,
                evidence_id = excluded.evidence_id, calculation_id = excluded.calculation_id,
                version = version + 1, updated_by = excluded.updated_by,
                updated_at = excluded.updated_at, deleted = 0",
        params![
            new_id(),
            input.candidate_id,
            name,
            input.value.to_string(),
            input.unit.trim(),
            evidence_id,
            calculation_id,
            actor.to_string(),
            now()
        ],
    )
    .map_err(db_error)?;
    let after = read()?.ok_or("运营数据操作失败，请重试。")?;
    match before {
        None => audit::created(tx, actor, "ops_metrics", &after.id, after.version)?,
        Some(before) => {
            let entity = ("ops_metrics", after.id.as_str(), after.version);
            audit::updated(tx, actor, entity, &before, &after)?;
        }
    }
    Ok(after)
}
