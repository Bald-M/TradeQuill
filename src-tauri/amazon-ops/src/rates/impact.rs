//! 按计划发货日与最新证据试算。历史试算和引用保持不变，确认重算才追加新记录。
use super::*;
use crate::tools::{estimate, Trial};
use amazon_core::ParamKey;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImpactRequest {
    pub rate_id: String,
    pub ship_on: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub channel: String,
    pub period: &'static str,
    pub before_usd: String,
    pub after_usd: String,
    pub delta_usd: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Impact {
    pub asin: String,
    pub title: String,
    pub previous_id: String,
    pub previous_on: String,
    pub previous_params: Vec<Revision>,
    pub change: Option<Change>,
    pub reason: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub items: Vec<Impact>,
    pub token: String,
}

// 列表展示到百万分之一美元；排序和落库仍用引擎的完整精度。
fn display_usd(value: Decimal) -> String {
    value.round_dp(6).normalize().to_string()
}

fn amount(cell: &Value) -> Option<Decimal> {
    let money = &cell["complete"];
    if money["currency"] != "USD" {
        return None;
    }
    Decimal::from_str_exact(money["amount"].as_str()?).ok()
}

/// 只比较新旧矩阵中可配对且引用目标费率的格子。每个产品展示绝对变化最大的那一格。
fn compare(before: &Value, after: &Value, keys: &[ParamKey]) -> Option<(Decimal, Change)> {
    let mut best = None;
    for row in before["rows"].as_array()? {
        let channel = row["channel"].as_str()?;
        let Some(next) = after["rows"]
            .as_array()?
            .iter()
            .find(|r| r["channel"] == channel)
        else {
            continue;
        };
        for (period, suffix) in [("offPeak", "off_peak"), ("peak", "peak")] {
            if !keys.iter().any(|k| match k.table.as_str() {
                "freight_quote" => k.key == format!("{channel}/{suffix}"),
                "fba_fulfillment_fee" => k.key.ends_with(&format!("/{suffix}_usd")),
                "storage_monthly" => true,
                _ => false,
            }) {
                continue;
            }
            let (Some(a), Some(b)) = (amount(&row[period]), amount(&next[period])) else {
                continue;
            };
            let delta = b.checked_sub(a)?;
            let magnitude = delta.abs();
            if best.as_ref().is_some_and(|(v, _)| *v >= magnitude) {
                continue;
            }
            best = Some((
                magnitude,
                Change {
                    channel: channel.to_owned(),
                    period,
                    before_usd: display_usd(a),
                    after_usd: display_usd(b),
                    delta_usd: display_usd(delta),
                },
            ));
        }
    }
    best
}

struct Row {
    magnitude: Option<Decimal>,
    item: Impact,
    trial: Option<Trial>,
}

fn preview(tx: &Transaction<'_>, request: &ImpactRequest) -> Result<(Preview, Vec<Trial>)> {
    let day = date(&request.ship_on)?;
    if request.rate_id.len() != 36 {
        return Err(invalid("报价编号无效。"));
    }
    let refs: String = tx
        .query_row(
            "SELECT param_refs FROM ops_rate_entries WHERE uid=?1 AND status='confirmed'
        AND effective_from<=?2 AND effective_to>?2 AND deleted=0",
            params![request.rate_id, request.ship_on],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| invalid("请选择在该报价或费率生效期内的发货日期。"))?;
    let refs: Vec<Revision> = serde_json::from_str(&refs)?;
    let history = records(tx)?;
    let snapshot = ParamSnapshot::resolve(&history, day);
    let mut targets = Vec::new();
    for r in refs {
        let record = history
            .iter()
            .find(|p| p.id == r.id && p.version == r.version)
            .ok_or_else(stale)?;
        if snapshot.get(&record.key).map_err(|_| stale())? != record {
            return Err(stale());
        }
        targets.push(record);
    }
    // 先取每个候选最新的试算，再检查参数。已换渠道的产品不能被更早的引用带回清单。
    let mut stmt=tx.prepare("WITH latest AS (
        SELECT max(rowid) AS last_id FROM ops_calculations
        WHERE kind='cost.estimate' AND deleted=0 GROUP BY task_id,json_extract(input,'$.candidateId')
      )
      SELECT c.id,p.id,p.asin,p.title,c.as_of,c.param_refs,c.output
      FROM latest JOIN ops_calculations c ON c.rowid=latest.last_id
      JOIN ops_candidates p ON p.id=json_extract(c.input,'$.candidateId') AND p.task_id=c.task_id
      WHERE p.deleted=0 ORDER BY c.rowid DESC")?;
    let mut rows = stmt.query([])?;
    let mut ranked = Vec::new();
    while let Some(row) = rows.next()? {
        let candidate: String = row.get(1)?;
        let used: Vec<Value> = serde_json::from_str(&row.get::<_, String>(5)?)?;
        let mut keys = Vec::new();
        let mut previous = Vec::new();
        for target in &targets {
            let Some(reference) = used
                .iter()
                .find(|v| v["table"] == target.key.table && v["key"] == target.key.key)
            else {
                continue;
            };
            if reference["id"] == target.id && reference["version"] == target.version {
                continue;
            }
            let Some(id) = reference["id"].as_str() else {
                continue;
            };
            let Some(version) = reference["version"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
            else {
                continue;
            };
            if !history.iter().any(|p| {
                p.id == id
                    && p.version == version
                    && p.key == target.key
                    && p.effective_from <= target.effective_from
            }) {
                continue;
            }
            keys.push(target.key.clone());
            previous.push(Revision {
                id: id.to_owned(),
                version,
            });
        }
        if previous.is_empty() {
            continue;
        }
        let mut item = Impact {
            asin: row.get(2)?,
            title: row.get(3)?,
            previous_id: row.get(0)?,
            previous_on: row.get(4)?,
            previous_params: previous,
            change: None,
            reason: None,
        };
        let old = serde_json::from_str(&row.get::<_, String>(6)?)?;
        let mut magnitude = None;
        let trial = match estimate(tx, &candidate, &snapshot) {
            Err(e) => {
                item.reason = Some(e.message);
                None
            }
            Ok(trial) => {
                let applied = trial
                    .calculation
                    .breakdown
                    .lines
                    .iter()
                    .flat_map(|l| &l.params)
                    .any(|p| keys.contains(&p.key));
                if let Some((size, change)) =
                    compare(&old, &trial.calculation.result, &keys).filter(|_| applied)
                {
                    magnitude = Some(size);
                    item.change = Some(change);
                    Some(trial)
                } else {
                    item.reason = Some("缺少可对比的渠道或时段，请检查当前装箱方案和费率。");
                    None
                }
            }
        };
        ranked.push(Row {
            magnitude,
            item,
            trial,
        });
    }
    ranked.sort_by_key(|row| std::cmp::Reverse(row.magnitude));
    let mut items = Vec::new();
    let mut trials = Vec::new();
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(request)?);
    for row in ranked {
        if let Some(trial) = row.trial {
            // 即使金额不变，证据编号、来源或时间变化也需要重新核对预览。
            digest.update(serde_json::to_vec(&trial.input)?);
            digest.update(serde_json::to_vec(&trial.calculation.result)?);
            digest.update(serde_json::to_vec(&params::lines(
                &trial.calculation.breakdown,
            ))?);
            trials.push(trial);
        }
        items.push(row.item);
    }
    digest.update(serde_json::to_vec(&items)?);
    Ok((
        Preview {
            items,
            token: format!("{:x}", digest.finalize()),
        },
        trials,
    ))
}

pub fn impact(conn: &mut Connection, request: &ImpactRequest) -> Result<Preview> {
    let tx = conn.transaction()?;
    Ok(preview(&tx, request)?.0)
}

pub fn recalculate(
    conn: &mut Connection,
    actor: &Actor,
    request: &ImpactRequest,
    token: &str,
) -> Result<Vec<String>> {
    actor.require_human("批量重算").map_err(|_| denied())?;
    transact(conn, |tx| {
        let (result, trials) = preview(tx, request)?;
        if result.token != token || trials.is_empty() {
            return Err(Error::new(
                "impact_changed",
                "影响清单已变化或没有可重算的产品，请刷新预览。",
            ));
        }
        trials
            .iter()
            .map(|trial| trial.save(tx, actor).map_err(|_| storage_error()))
            .collect()
    })
}
