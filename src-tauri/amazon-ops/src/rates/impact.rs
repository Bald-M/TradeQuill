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

// 同一个配送费或仓储费可由多条渠道共用。逐格回溯，不能让海运的成功记录覆盖空派的缺价。
#[derive(Clone)]
struct Slot<'a> {
    target: &'a ParamRecord,
    channel: String,
    period: &'static str,
    used_elsewhere: bool,
}

fn slots<'a>(output: &Value, targets: &[&'a ParamRecord]) -> Vec<Slot<'a>> {
    let mut slots = Vec::new();
    for row in output["rows"].as_array().into_iter().flatten() {
        let Some(channel) = row["channel"].as_str() else {
            continue;
        };
        for (period, suffix) in PERIODS {
            for target in targets {
                if covers(&target.key, channel, suffix) {
                    slots.push(Slot {
                        target,
                        channel: channel.to_owned(),
                        period,
                        used_elsewhere: false,
                    });
                }
            }
        }
    }
    slots
}

struct Previous<'a> {
    id: String,
    day: String,
    cells: Vec<(Slot<'a>, Decimal)>,
    revisions: Vec<Revision>,
}

fn collect_previous<'a>(
    row: &rusqlite::Row<'_>,
    output: &Value,
    history: &[ParamRecord],
    unresolved: &mut Vec<Slot<'a>>,
    found: &mut Vec<Previous<'a>>,
) -> Result<()> {
    let used: Vec<Value> = serde_json::from_str(&row.get::<_, String>(2)?)?;
    let mut cells = Vec::new();
    let mut revisions = Vec::new();
    unresolved.retain_mut(|slot| {
        let target = slot.target;
        let Some(route) = output["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["channel"] == slot.channel)
        else {
            return false; // 渠道已移除，不能跨过这一期查更早的记录。
        };
        let reference = used
            .iter()
            .find(|v| v["table"] == target.key.table && v["key"] == target.key.key);
        let current =
            reference.is_some_and(|r| r["id"] == target.id && r["version"] == target.version);
        let cell = &route[slot.period];
        if cell.get("error").is_some() {
            // 共享参数可能仅用于另一格。保留本格最后成功的旧值，补价后才能比较。
            slot.used_elsewhere |= current;
            return true;
        }
        if current {
            return false;
        }
        let (Some(reference), Some(price)) = (reference, amount(cell)) else {
            return false;
        };
        if let Some(old) = history.iter().find(|p| {
            reference["id"] == p.id
                && reference["version"] == p.version
                && p.key == target.key
                && p.effective_from <= target.effective_from
        }) {
            cells.push((slot.clone(), price));
            if !revisions
                .iter()
                .any(|r: &Revision| r.id == old.id && r.version == old.version)
            {
                revisions.push(Revision {
                    id: old.id.clone(),
                    version: old.version,
                });
            }
        }
        false
    });
    if !cells.is_empty() {
        found.push(Previous {
            id: row.get(0)?,
            day: row.get(1)?,
            cells,
            revisions,
        });
    }
    Ok(())
}

/// 对同一试算中可配对且新旧两次均引用目标费率的格子，取绝对变化最大者。
fn compare(before: &Previous<'_>, trial: &Trial) -> Option<(Decimal, Change)> {
    let mut best = None;
    let rows = trial.calculation.result["rows"].as_array()?;
    for (slot, price) in &before.cells {
        if !trial
            .calculation
            .breakdown
            .lines
            .iter()
            .flat_map(|l| &l.params)
            .any(|p| p.key == slot.target.key)
        {
            continue;
        }
        let Some(next) = rows
            .iter()
            .find(|r| r["channel"] == slot.channel)
            .and_then(|row| amount(&row[slot.period]))
        else {
            continue;
        };
        let delta = next.checked_sub(*price)?;
        let magnitude = delta.abs();
        if best.as_ref().is_none_or(|(v, _)| *v < magnitude) {
            best = Some((
                magnitude,
                Change {
                    channel: slot.channel.clone(),
                    period: slot.period,
                    before_usd: display_usd(*price),
                    after_usd: display_usd(next),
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
      SELECT c.uid,c.as_of,c.param_refs,c.output,p.uid,p.asin,p.title,c.task_id,c.rowid
      FROM latest JOIN ops_calculations c ON c.rowid=latest.last_id
      JOIN ops_candidates p ON p.uid=json_extract(c.input,'$.candidateId') AND p.task_id=c.task_id
      WHERE p.deleted=0 ORDER BY c.rowid DESC")?;
    let mut prior = tx.prepare(
        "SELECT uid,as_of,param_refs,output FROM ops_calculations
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
        let output = serde_json::from_str(&row.get::<_, String>(3)?)?;
        let mut unresolved = slots(&output, &targets);
        collect_previous(row, &output, &history, &mut unresolved, &mut previous)?;
        if !unresolved.is_empty() {
            let mut older = prior.query(params![
                row.get::<_, String>(7)?,
                candidate,
                row.get::<_, i64>(8)?
            ])?;
            while !unresolved.is_empty() {
                let Some(old) = older.next()? else { break };
                let output = serde_json::from_str(&old.get::<_, String>(3)?)?;
                collect_previous(old, &output, &history, &mut unresolved, &mut previous)?;
            }
        }
        let Some(mut base) = previous.first() else {
            continue;
        };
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
                    if let Some((size, diff)) = compare(old, &trial) {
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
        // 其他格已用新费率，本次仍全部缺价时，不能重复提交同一份部分成功的试算。
        if change.is_none()
            && previous
                .iter()
                .flat_map(|old| &old.cells)
                .all(|(slot, _)| slot.used_elsewhere)
        {
            continue;
        }
        digest.update(row.get::<_, String>(0)?);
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
        let saved = trials
            .iter()
            .map(|trial| trial.save(tx, actor).map_err(|_| storage_error()))
            .collect::<Result<Vec<_>>>()?;
        // 已有报告的产品在同一事务里另存一版，旧版不变。
        let candidates: Vec<&str> = trials
            .iter()
            .filter_map(|trial| trial.input["candidateId"].as_str())
            .collect();
        crate::reports::generate_for_rates(tx, actor, &candidates, date(&request.ship_on)?)
            .map_err(|_| storage_error())?;
        Ok(saved)
    })
}
