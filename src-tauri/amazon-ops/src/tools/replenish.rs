//! 首批备货分批方案的两个工具。Agent 只指定候选和可调项，件数、日期和金额都由平台计算。

use super::{
    cost::bad_plan, evidence_missing, invalid, parse, text_ok, Caller, Input, Result, ToolError,
};
use crate::replenish::{self, FirstBatch, Options};
use chrono::Local;
use rusqlite::{Connection, Transaction};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Simulate {
    candidate_id: String,
    /// 可选调整项。省略的由平台按证据和参数取值。
    options: Option<Options>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Latest {
    candidate_id: String,
}

fn check_id(id: &str) -> Result<()> {
    if !text_ok(id, 64) {
        return Err(invalid("请填写有效的 candidateId。"));
    }
    Ok(())
}

/// 明细可能有上百行，和 cost_estimate 一样只给行数，逐行用 data_query 的 costLines 分页读。
fn view(plan: FirstBatch) -> Result<Value> {
    let count = plan.lines.len();
    let mut value = serde_json::to_value(plan).map_err(|_| ToolError::unavailable())?;
    if let Some(fields) = value.as_object_mut() {
        fields.remove("lines");
        fields.insert("breakdownCount".into(), json!(count));
    }
    Ok(value)
}

fn tool_error(error: replenish::Error) -> ToolError {
    match error.code {
        "candidate_missing" | "evidence_missing" => evidence_missing(),
        "cost_plan_unavailable" => bad_plan(),
        "rules_unavailable" => ToolError::new(
            "rules_unavailable",
            "请负责人载入或核对当天生效的首批补货、选品和淡旺季参数。",
        ),
        "rate_unavailable" => {
            ToolError::new("rate_unavailable", "请核对头程报价、费率、汇率及其生效期。")
        }
        "first_batch_invalid" => invalid(
            "按这些输入排不出方案，请核对件数、起订量、生产天数、定金比例、广告费和日销的范围。",
        ),
        "first_batch_changed" => ToolError::new(
            "first_batch_changed",
            "测算期间证据或参数有更新，没有保存，请重试。",
        ),
        "task_closed" => ToolError::new(
            "task_closed",
            "该产品已定款，或任务已定款、已淘汰，不能再测算首批方案。",
        ),
        _ => ToolError::unavailable(),
    }
}

/// 计算可能要几秒，由服务层分段开事务，不在计算时占着写锁。
pub(super) fn simulate(conn: &mut Connection, caller: &Caller, args: Value) -> Result<Value> {
    let input: Simulate = parse(args)?;
    check_id(&input.candidate_id)?;
    let options = input.options.unwrap_or_default();
    let today = Local::now().date_naive();
    replenish::record(conn, &caller.actor(), &input.candidate_id, &options, today)
        .map_err(tool_error)
        .and_then(view)
}

impl Input for Latest {
    fn run(self, tx: &Transaction<'_>, _: &Caller) -> Result<Value> {
        check_id(&self.candidate_id)?;
        let today = Local::now().date_naive();
        let plan = replenish::latest(tx, &self.candidate_id, today).map_err(tool_error)?;
        let mut plan = view(plan.ok_or_else(|| {
            ToolError::new("plan_unavailable", "该候选还没有由人保存的首批方案。")
        })?)?;
        // 已经结束的方案不再判断过期，要写明只供查看，免得转述成还可以定款。
        let closed = replenish::closed_reason(tx, &self.candidate_id).map_err(tool_error)?;
        plan["closedReason"] = json!(closed);
        Ok(plan)
    }
}

/// 报告「成本结构」里的首批方案一行。没有保存过时写明尚未测算，不给 0。
pub(super) fn report_row(tx: &Transaction<'_>, task_id: &str, candidate_id: &str) -> Result<Value> {
    let records = crate::params::records(tx)?;
    let today = Local::now().date_naive();
    let brief = replenish::brief(tx, task_id, candidate_id, &records, today).map_err(tool_error)?;
    let label = "首批方案单件完整成本（含预计在库仓储费）";
    Ok(match brief {
        Some(plan) => {
            let closed = replenish::closed_reason(tx, candidate_id).map_err(tool_error)?;
            json!({"label":label,"status":"ready","plan":plan,"closedReason":closed})
        }
        None => json!({"label":label,"status":"missing","message":"尚未测算首批方案"}),
    })
}
