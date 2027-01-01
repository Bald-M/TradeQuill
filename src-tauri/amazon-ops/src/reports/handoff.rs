//! 把补货模块（#61）保存的首批方案整理成报告和交接记录的内容。
//! 方案能不能用、为什么不能用，只由 [`replenish::standing`] 判断，这里不另立规则。

use chrono::NaiveDate;
use rusqlite::Connection;
use serde_json::{json, Value};

use super::verdict::Blocker;
use super::{Error, Result};
use crate::params as param_store;
use crate::replenish::{self, Amount, Standing};
use crate::tasks::Task;

impl From<replenish::Error> for Error {
    fn from(error: replenish::Error) -> Self {
        let message = error.message;
        match error.code {
            // 按当天重算后不能用，原因不带句号。
            "first_batch_blocked" => {
                Self::new("OPS_FINALIZE_BLOCKED", format!("还不能定款：{message}。"))
            }
            "first_batch_changed" => Self::new("OPS_REPORT_CHANGED", message),
            _ => Self::new("OPS_REPORT_UNAVAILABLE", message),
        }
    }
}

fn figure(money: &Amount) -> Value {
    json!({ "value": money.amount, "unit": money.currency })
}

/// 最近一次由人保存的方案，以及它现在不能用于定款的原因。
/// 界面类型是 `src/lib/amazon-reports.ts` 的 `ReportFirstBatch`。
pub(super) fn first_batch(
    conn: &Connection,
    task: &Task,
    candidate_id: &str,
    today: NaiveDate,
) -> Result<(Option<Value>, Option<Blocker>)> {
    let Some(standing) = replenish::standing(conn, &task.id, candidate_id, today)? else {
        // 任务结束后不能再保存方案，不要求补上。
        let missing = (!task.status.closed()).then(|| Blocker {
            code: "planMissing",
            message: format!("{}。", replenish::MISSING),
        });
        return Ok((None, missing));
    };
    let blocker = standing.refusal().map(|reason| Blocker {
        code: if standing.stale {
            "planStale"
        } else {
            "planNotFinalizable"
        },
        message: format!("{reason}。"),
    });
    let Standing {
        saved,
        stale,
        reasons,
    } = standing;
    let plan = &saved.outcome.plan;
    let view = json!({
        "calculationId": saved.id,
        "savedAt": saved.at,
        "savedBy": saved.by,
        "units": plan.units,
        "batches": plan.batches.len(),
        "shipments": plan.batches.iter().map(|batch| json!({
            "number": batch.number,
            "units": batch.units,
            "channel": batch.channel,
            "shipOn": batch.ship_on,
        })).collect::<Vec<_>>(),
        "peak": figure(&plan.peak),
        "cap": figure(&saved.outcome.cap),
        "completePerUnit": figure(&plan.complete_per_unit),
        "finalizable": saved.outcome.finalizable,
        "stale": stale,
        "reasons": reasons,
        "lines": param_store::get_calculation(conn, &saved.id)?.breakdown,
    });
    Ok((Some(view), blocker))
}
