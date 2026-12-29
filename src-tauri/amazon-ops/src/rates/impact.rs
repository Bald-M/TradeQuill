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

const PERIODS: [(&str, &str); 2] = [("offPeak", "off_peak"), ("peak", "peak")];

fn covers(key: &ParamKey, channel: &str, suffix: &str) -> bool {
    match key.table.as_str() {
        "freight_quote" => key.key == format!("{channel}/{suffix}"),
        "fba_fulfillment_fee" => key.key.ends_with(&format!("/{suffix}_usd")),
        "storage_monthly" => true,
        _ => false,
    }
}

// 一张试算矩阵可能只有部分渠道或时段成功。仅当相关格子仍在且全部失败时才回溯。
// 已撤掉渠道、已切换费组或已成功采用新价时，不能借旧记录把产品带回清单。
fn missing(output: &Value, key: &ParamKey) -> bool {
    let mut failed = false;
    for row in output["rows"].as_array().into_iter().flatten() {
        let Some(channel) = row["channel"].as_str() else {
            continue;
        };
        for (period, suffix) in PERIODS {
            if covers(key, channel, suffix) {
                if row[period].get("error").is_none() {
                    return false;
                }
                failed = true;
            }
        }
    }
    failed
}

struct Previous {
    id: String,
    day: String,
    output: Value,
    keys: Vec<ParamKey>,
    revisions: Vec<Revision>,
}

fn collect_previous(
    row: &rusqlite::Row<'_>,
    history: &[ParamRecord],
    unresolved: &mut Vec<&ParamRecord>,
    found: &mut Vec<Previous>,
) -> Result<()> {
    let used: Vec<Value> = serde_json::from_str(&row.get::<_, String>(2)?)?;
    let output = serde_json::from_str(&row.get::<_, String>(3)?)?;
    let mut keys = Vec::new();
    let mut revisions = Vec::new();
    unresolved.retain(|target| {
        let Some(reference) = used
            .iter()
            .find(|v| v["table"] == target.key.table && v["key"] == target.key.key)
        else {
            return missing(&output, &target.key);
        };
        if let Some(old) = history.iter().find(|p| {
            reference["id"] == p.id
                && reference["version"] == p.version
                && p.key == target.key
                && p.effective_from <= target.effective_from
                && (p.id != target.id || p.version != target.version)
        }) {
            keys.push(old.key.clone());
            revisions.push(Revision {
                id: old.id.clone(),
                version: old.version,
            });
        }
        false
    });
    if !keys.is_empty() {
        found.push(Previous {
            id: row.get(0)?,
            day: row.get(1)?,
            output,
            keys,
            revisions,
        });
    }
    Ok(())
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
        for (period, suffix) in PERIODS {
            if !keys.iter().any(|key| covers(key, channel, suffix)) {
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
      SELECT c.id,c.as_of,c.param_refs,c.output,p.id,p.asin,p.title,c.task_id,c.rowid
      FROM latest JOIN ops_calculations c ON c.rowid=latest.last_id
      JOIN ops_candidates p ON p.id=json_extract(c.input,'$.candidateId') AND p.task_id=c.task_id
      WHERE p.deleted=0 ORDER BY c.rowid DESC")?;
    let mut prior = tx.prepare(
        "SELECT id,as_of,param_refs,output FROM ops_calculations
      WHERE kind='cost.estimate' AND deleted=0 AND task_id=?1
        AND json_extract(input,'$.candidateId')=?2 AND rowid<?3 ORDER BY rowid DESC",
    )?;
    let mut rows = stmt.query([])?;
    let mut ranked = Vec::new();
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(request)?);
    while let Some(row) = rows.next()? {
        let candidate: String = row.get(4)?;
        let mut previous = Vec::new();
        let mut unresolved = targets.clone();
        collect_previous(row, &history, &mut unresolved, &mut previous)?;
        if !unresolved.is_empty() {
            let mut older = prior.query(params![
                row.get::<_, String>(7)?,
                candidate,
                row.get::<_, i64>(8)?
            ])?;
            while !unresolved.is_empty() {
                let Some(old) = older.next()? else { break };
                collect_previous(old, &history, &mut unresolved, &mut previous)?;
            }
        }
        let Some(mut base) = previous.first() else {
            continue;
        };
        digest.update(row.get::<_, String>(0)?);
        let mut magnitude = None;
        let mut change = None;
        let mut reason = None;
        let trial = match estimate(tx, &candidate, &snapshot) {
            Err(e) => {
                reason = Some(e.message);
                None
            }
            Ok(trial) => {
                for old in &previous {
                    let applied: Vec<_> = old
                        .keys
                        .iter()
                        .filter(|key| {
                            trial
                                .calculation
                                .breakdown
                                .lines
                                .iter()
                                .flat_map(|l| &l.params)
                                .any(|p| p.key == **key)
                        })
                        .cloned()
                        .collect();
                    if let Some((size, diff)) =
                        compare(&old.output, &trial.calculation.result, &applied)
                    {
                        if magnitude.is_none_or(|best| size > best) {
                            base = old;
                            magnitude = Some(size);
                            change = Some(diff);
                        }
                    }
                }
                if change.is_some() {
                    Some(trial)
                } else {
                    reason = Some("缺少可对比的渠道或时段，请检查当前装箱方案和费率。");
                    None
                }
            }
        };
        let item = Impact {
            asin: row.get(5)?,
            title: row.get(6)?,
            previous_id: base.id.clone(),
            previous_on: base.day.clone(),
            previous_params: base.revisions.clone(),
            change,
            reason,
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
