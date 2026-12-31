//! 只读分析。查询与汇总共用范围和指标出处，同一次调用只读一个 SQLite 快照。

use super::{
    cache, evidence_missing, invalid, page, replenish, text_ok, untrusted, Caller, Input, Result,
    ToolError,
};
use crate::params as records;
use amazon_core::selection::summarize;
use rusqlite::{params, Connection, Row, Transaction};
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Scope {
    task_id: Option<String>,
    /// 类目选品任务的完整类目路径。
    category: Option<String>,
    candidate_id: Option<String>,
}

// 多取的一行只用于判断是否有下一页。不能让下一页的损坏证据阻断当前页。
fn read_page<T>(
    rows: &mut rusqlite::Rows<'_>,
    size: u32,
    mut read: impl FnMut(&Row<'_>) -> Result<T>,
) -> Result<(Vec<T>, bool)> {
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        if items.len() == size as usize {
            return Ok((items, true));
        }
        items.push(read(row)?);
    }
    Ok((items, false))
}

impl Scope {
    fn fetch(
        &self,
        tx: &Transaction<'_>,
        size: u32,
        offset: u32,
        select: &str,
        read: impl FnMut(&Row<'_>) -> Result<Value>,
    ) -> Result<(Vec<Value>, bool)> {
        // select 由以下固定分支提供，调用方输入只通过占位符传递。
        let mut stmt = tx.prepare(&format!("{SCOPE} {select} LIMIT ?4 OFFSET ?5"))?;
        let mut rows = stmt.query(params![
            self.task_id,
            self.category,
            self.candidate_id,
            size + 1,
            offset
        ])?;
        read_page(&mut rows, size, read)
    }

    fn validate(&self) -> Result<()> {
        if self.task_id.is_none() && self.category.is_none() && self.candidate_id.is_none()
            || self.task_id.as_ref().is_some_and(|v| !text_ok(v, 64))
            || self.candidate_id.as_ref().is_some_and(|v| !text_ok(v, 64))
            || self.category.as_ref().is_some_and(|v| !text_ok(v, 256))
        {
            return Err(invalid(
                "scope 至少需要 taskId、category、candidateId 之一。",
            ));
        }
        Ok(())
    }

    fn cost_lines(
        &self,
        tx: &Transaction<'_>,
        id: &str,
        size: u32,
        offset: u32,
    ) -> Result<(Vec<Value>, bool)> {
        let mut stmt = tx.prepare(&format!(
            "{SCOPE} {COSTS}
             SELECT line.value FROM costs, json_each(costs.breakdown) line
             WHERE costs.uid=?4 ORDER BY line.key LIMIT ?5 OFFSET ?6"
        ))?;
        let mut rows = stmt.query(params![
            self.task_id,
            self.category,
            self.candidate_id,
            id,
            size + 1,
            offset
        ])?;
        read_page(&mut rows, size, |row| {
            let json = row.get::<_, String>(0)?;
            serde_json::from_str(&json).map_err(|_| ToolError::unavailable())
        })
    }
}

// scope 中的条件取交集；按任务查证据时也包括尚未产生候选的任务。
const SCOPE: &str = "WITH scoped AS (
    SELECT t.uid task_id, c.uid candidate_id, c.asin, c.title, c.marketplace, c.updated_at, c.updated_by
    FROM ops_tasks t LEFT JOIN ops_candidates c ON t.uid=c.task_id AND c.deleted=0
    WHERE t.module='selection' AND t.deleted=0
      AND (?1 IS NULL OR t.uid=?1)
      AND (?2 IS NULL OR (json_extract(t.input,'$.source')='category' AND json_extract(t.input,'$.value')=?2))
      AND (?3 IS NULL OR c.uid=?3)
)";

// 改价或更新商品后，旧出处仍须能从候选回查。仅历史查询扩展到旧指标，
// 不改变提交新价格和报告时的关联校验。
const HISTORY: &str = "e.task_id=c.task_id AND (
    (e.source='1688' AND e.tool='price_1688_submit'
        AND json_extract(e.arguments,'$.candidateId')=c.uid)
    OR EXISTS (
        SELECT 1 FROM ops_metrics m
        JOIN ops_audit_log a ON a.entity='ops_metrics' AND a.entity_id=m.uid
        WHERE m.candidate_id=c.uid AND m.deleted=0 AND a.action='update'
          AND json_extract(a.detail,'$.before.evidenceId')=e.uid
    )
)";

// 成本列表与逐行明细只允许查询相同范围的试算，不能用一条计算编号跨任务读明细。
// 首批方案只开放明细，不混进成本列表。
const COSTS: &str = ", costs AS (
    SELECT a.uid, a.kind, a.updated_at, a.breakdown FROM ops_calculations a
    WHERE a.deleted=0 AND a.task_id IN (SELECT task_id FROM scoped)
      AND (a.kind IN ('cost','cost_estimate','replenish.firstBatch') OR a.kind LIKE 'cost.%')
      AND (?3 IS NULL OR json_extract(a.input,'$.candidateId')=?3 OR EXISTS
        (SELECT 1 FROM ops_metrics m WHERE m.calculation_id=a.uid
           AND m.candidate_id=?3 AND m.deleted=0))
)";

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Snapshots,
    Metrics,
    Evidence,
    Costs,
    CostLines,
    Reports,
    Usage,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Query {
    scope: Scope,
    kind: Kind,
    /// 仅 costLines 必填。用成本试算或首批方案返回的 calculationId 分页读取计算明细。
    calculation_id: Option<String>,
    /// 从 1 开始。
    page: Option<u32>,
    /// costs 默认 1，其他默认 20，最多 50。
    page_size: Option<u32>,
}

impl Input for Query {
    fn run(self, tx: &Transaction<'_>, _: &Caller) -> Result<Value> {
        let size = self
            .page_size
            .or(matches!(self.kind, Kind::Costs).then_some(1));
        let (page, size) = page(self.page, size)?;
        let offset = (page - 1) * size;
        let scope = &self.scope;
        scope.validate()?;
        let (items, more) = match (self.kind, self.calculation_id.as_deref()) {
            (Kind::CostLines, Some(id)) if text_ok(id, 64) => {
                scope.cost_lines(tx, id, size, offset)?
            }
            (Kind::CostLines, _) | (_, Some(_)) => {
                return Err(invalid("只有 costLines 需要并接受 calculationId。"))
            }
            (Kind::Metrics, None) => {
                let (rows, more) = metrics(tx, scope, None, size, offset)?;
                (rows.into_iter().map(|m| m.data).collect(), more)
            }
            (Kind::Snapshots, None) => scope.fetch(
                tx, size, offset,
                "SELECT * FROM scoped WHERE candidate_id IS NOT NULL ORDER BY candidate_id",
                |row| snapshot(tx, row),
            )?,
            (Kind::Evidence, None) => scope.fetch(
                tx, size, offset,
                &format!(
                    "SELECT e.task_id,e.uid FROM ops_evidence e
                     WHERE e.deleted=0 AND e.task_id IN (SELECT task_id FROM scoped)
                       AND (?3 IS NULL OR EXISTS (
                         SELECT 1 FROM ops_candidates c WHERE c.uid=?3 AND ({} OR {HISTORY})))
                     ORDER BY julianday(e.fetched_at) DESC,e.uid DESC", cache::RELATED
                ),
                |row| {
                    let task = row.get::<_, String>(0)?;
                    let id = row.get::<_, String>(1)?;
                    Ok(cache::view(&cache::verified(tx, &task, &id)?))
                },
            )?,
            (Kind::Usage, None) => scope.fetch(
                tx, size, offset,
                &format!(
                    "SELECT u.task_id,u.uid,u.source,u.tool,u.used_by,u.quota_used,u.cached,
                            u.updated_at,u.evidence_id FROM ops_usage u
                     WHERE u.deleted=0 AND u.task_id IN (SELECT task_id FROM scoped)
                       AND (?3 IS NULL OR EXISTS (
                         SELECT 1 FROM ops_candidates c JOIN ops_evidence e ON ({} OR {HISTORY})
                         WHERE c.uid=?3 AND e.uid=u.evidence_id AND e.deleted=0))
                     ORDER BY u.uid DESC", cache::RELATED
                ),
                usage,
            )?,
            (Kind::Reports, None) => scope.fetch(
                tx, size, offset,
                "SELECT d.uid FROM ops_suggestions d
                 WHERE d.deleted=0 AND d.kind='selection.reportSection'
                   AND d.task_id IN (SELECT task_id FROM scoped)
                   AND (?3 IS NULL OR json_extract(d.params,'$.candidateId')=?3)
                 ORDER BY d.uid DESC",
                |row| {
                    let d = crate::suggestions::get(tx, &row.get::<_, String>(0)?)?;
                    let mut item = json!({
                        "taskId": d.task_id, "draftId": d.id, "status": d.status, "basis": d.basis,
                        "draft": untrusted(&d.params), "updatedBy": d.updated_by, "updatedAt": d.updated_at
                    });
                    // 成本段附一行平台算出的首批方案，和 Agent 写的文字分开。
                    let candidate = d.params["candidateId"].as_str();
                    if let (Some(task), Some(candidate)) = (&d.task_id, candidate) {
                        if d.params["section"] == "cost" {
                            item["firstBatch"] = replenish::report_row(tx, task, candidate)?;
                        }
                    }
                    Ok(item)
                },
            )?,
            (Kind::Costs, None) => scope.fetch(
                tx, size, offset,
                &format!(
                    "{COSTS} SELECT uid FROM costs WHERE kind<>'replenish.firstBatch'
                     ORDER BY julianday(updated_at) DESC,uid DESC"
                ),
                |row| calculation(tx, &row.get::<_, String>(0)?),
            )?,
        };
        let mut result = json!({"items":items,"page":page,"pageSize":size,"hasMore":more});
        if let Some(id) = self.calculation_id {
            result["calculationId"] = json!(id);
        }
        Ok(result)
    }
}

fn snapshot(tx: &Transaction<'_>, row: &Row<'_>) -> Result<Value> {
    let text = |i| row.get::<_, String>(i);
    let id = text(1)?;
    let metrics = for_candidate(tx, &id)?
        .into_iter()
        .map(|m| m.data)
        .collect::<Vec<_>>();
    Ok(json!({
        "taskId": text(0)?, "candidateId": id, "asin": text(2)?, "title": untrusted(text(3)?),
        "marketplace": text(4)?, "updatedAt": text(5)?, "updatedBy": text(6)?, "metrics": metrics
    }))
}

fn usage(row: &Row<'_>) -> Result<Value> {
    let text = |i| row.get::<_, String>(i);
    Ok(json!({
        "taskId": text(0)?, "usageId": text(1)?, "source": text(2)?, "tool": text(3)?,
        "usedBy": text(4)?, "quotaUsed": row.get::<_, i64>(5)?, "cached": row.get::<_, bool>(6)?,
        "usedAt": text(7)?, "evidenceId": row.get::<_, Option<String>>(8)?
    }))
}

pub(crate) struct Metric {
    pub name: String,
    pub value: Decimal,
    pub unit: String,
    pub data: Value,
}

fn read_metric(row: &Row<'_>) -> Result<Metric> {
    let text = |i| row.get::<_, String>(i);
    let name = text(3)?;
    let unit = text(5)?;
    let value = Decimal::from_str_exact(&text(4)?).map_err(|_| evidence_missing())?;
    let origin = if let Some(id) = row.get::<_, Option<String>>(6)? {
        json!({"evidenceId":id,"source":text(7)?,"tool":text(8)?,"fetchedAt":text(9)?,"requestedBy":text(10)?})
    } else if let Some(id) = row.get::<_, Option<String>>(11)? {
        json!({"calculationId":id,"kind":text(12)?,"calculatedAt":text(13)?,"calculatedBy":text(14)?,
            "paramRefs": serde_json::from_str::<Value>(&text(15)?).map_err(|_|evidence_missing())?})
    } else {
        return Err(evidence_missing());
    };
    let data = json!({"taskId":text(0)?,"candidateId":text(1)?,"metricId":text(2)?,"name":name,
        "value":value.normalize().to_string(),"unit":unit,"origin":origin});
    Ok(Metric {
        name,
        value,
        unit,
        data,
    })
}

fn metrics(
    tx: &Connection,
    s: &Scope,
    name: Option<&str>,
    limit: u32,
    offset: u32,
) -> Result<(Vec<Metric>, bool)> {
    let mut stmt = tx.prepare(&format!(
        "{SCOPE}
      SELECT s.task_id,s.candidate_id,m.uid,m.name,m.value,m.unit,
             e.uid,e.source,e.tool,e.fetched_at,e.requested_by,
             a.uid,a.kind,a.updated_at,a.updated_by,a.param_refs
      FROM scoped s JOIN ops_metrics m ON m.candidate_id=s.candidate_id
      LEFT JOIN ops_evidence e ON e.uid=m.evidence_id AND e.task_id=s.task_id AND e.deleted=0
      LEFT JOIN ops_calculations a ON a.uid=m.calculation_id AND a.task_id=s.task_id AND a.deleted=0
      WHERE m.deleted=0 AND (?4 IS NULL OR m.name=?4)
      ORDER BY s.candidate_id,m.name LIMIT ?5 OFFSET ?6"
    ))?;
    let mut rows = stmt.query(params![
        s.task_id,
        s.category,
        s.candidate_id,
        name,
        i64::from(limit) + 1,
        offset
    ])?;
    let mut checked = std::collections::BTreeSet::new();
    read_page(&mut rows, limit, |row| {
        if let Some(eid) = row.get::<_, Option<String>>(6)? {
            if checked.insert(eid.clone()) {
                cache::verified(tx, &row.get::<_, String>(0)?, &eid)?;
            }
        }
        read_metric(row)
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Summary {
    scope: Scope,
    /// 使用 data_query 返回的指标名，例如 price。最多汇总 2000 条同单位指标。
    metric: String,
    /// 仅分布与排名分页。总数和均值始终覆盖完整范围。
    page: Option<u32>,
    page_size: Option<u32>,
}

impl Input for Summary {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        self.scope.validate()?;
        let (page, size) = page(self.page, self.page_size)?;
        let offset = ((page - 1) * size) as usize;
        if !text_ok(&self.metric, 64) {
            return Err(invalid("metric 无效。"));
        }
        let (rows, more) = metrics(tx, &self.scope, Some(&self.metric), 2000, 0)?;
        if more {
            return Err(ToolError::new(
                "scope_too_large",
                "汇总超过 2000 个值，请缩小查询范围。",
            ));
        }
        let unit = rows.first().map(|r| &r.unit);
        if rows.iter().any(|r| Some(&r.unit) != unit) {
            return Err(ToolError::new("unit_mismatch", "不能合并不同单位的指标。"));
        }
        let values = rows.iter().map(|r| r.value).collect::<Vec<_>>();
        let result = summarize(&values)
            .map_err(|_| ToolError::new("numeric_overflow", "汇总超出计算范围。"))?;
        let distribution = result
            .distribution
            .into_iter()
            .skip(offset)
            .take(size as usize)
            .map(|(value, count)| json!({"value":value.normalize().to_string(),"count":count}))
            .collect::<Vec<_>>();
        let ranking = result
            .ranking
            .into_iter()
            .skip(offset)
            .take(size as usize)
            .map(|(index, rank)| {
                let mut row = rows[index].data.clone();
                row["rank"] = json!(rank);
                row
            })
            .collect::<Vec<_>>();
        Ok(json!({"metric":self.metric,"count":rows.len(),"unit":unit,
            "tool":"metrics_summary","calculatedAt":crate::now(),"calculatedBy":caller.actor().to_string(),
            "page":page,"pageSize":size,"hasMore":offset + (size as usize) < rows.len(),
            "mean":result.mean.map(|v|v.normalize().to_string()),"distribution":distribution,"ranking":ranking}))
    }
}

/// 候选的全部有效指标及出处，读取时逐份校验证据。
pub(crate) fn for_candidate(tx: &Connection, id: &str) -> Result<Vec<Metric>> {
    let scope = Scope {
        task_id: None,
        category: None,
        candidate_id: Some(id.to_string()),
    };
    scope.validate()?;
    metrics(tx, &scope, None, u32::MAX, 0).map(|(rows, _)| rows)
}

pub(super) fn calculation(tx: &Transaction<'_>, id: &str) -> Result<Value> {
    let c = records::get_calculation(tx, id)?;
    Ok(
        json!({"taskId":c.task_id,"calculationId":c.id,"kind":c.kind,"asOf":c.as_of,
        "candidateId":c.input["candidateId"],"inputs":c.input["metrics"],
        "output":c.output,"breakdownCount":c.breakdown.as_array().map(Vec::len),"paramRefs":c.param_refs,
        "calculatedAt":c.calculated_at,"calculatedBy":c.calculated_by}),
    )
}
