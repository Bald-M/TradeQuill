//! 亚马逊运营的业务 IPC（#62、#66）。界面只能读取，以及以本机操作人身份新建任务、在看板上
//! 指派/暂停/继续/取消/重跑/处理异常、保存参数和处理建议，以及在选品简化表上放行门槛、
//! 判定 P2 风险、载入默认规则；状态推进、证据、指标、六项打勾、风险标记、计算记录、
//! 用量和审计只由 Rust 端写入。

use crate::{app_data_dir, storage, storage_task};
use amazon_ops::{audit, candidates, evidence, params, shortlist, suggestions, tasks, Actor};

async fn ops_task<T: Send + 'static>(
    app: tauri::AppHandle,
    operation: impl FnOnce(&mut rusqlite::Connection) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let data_dir = app_data_dir(&app)?;
    storage_task(move || operation(&mut storage::open(data_dir)?))
        .await
        .map_err(|_| "运营数据任务未完成，请重试。".to_string())?
}

#[tauri::command]
pub(crate) async fn list_ops_tasks(app: tauri::AppHandle) -> Result<Vec<tasks::Task>, String> {
    ops_task(app, |conn| tasks::list(conn)).await
}

#[tauri::command]
pub(crate) async fn create_ops_task(
    app: tauri::AppHandle,
    input: tasks::NewTask,
) -> Result<tasks::Task, String> {
    ops_task(app, |conn| {
        tasks::create(conn, &Actor::local_human(), input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn update_ops_task(
    app: tauri::AppHandle,
    input: tasks::TaskAction,
) -> Result<tasks::Task, String> {
    ops_task(app, |conn| tasks::act(conn, &Actor::local_human(), input)).await
}

#[tauri::command]
pub(crate) async fn list_ops_board(app: tauri::AppHandle) -> Result<Vec<tasks::BoardCard>, String> {
    ops_task(app, |conn| tasks::board(conn)).await
}

#[tauri::command]
pub(crate) async fn estimate_ops_task_quota(
    app: tauri::AppHandle,
    source: tasks::Source,
) -> Result<tasks::QuotaEstimate, String> {
    let today = chrono::Local::now().date_naive();
    ops_task(app, move |conn| tasks::estimate_quota(conn, source, today)).await
}

#[tauri::command]
pub(crate) async fn list_ops_task_runs(
    app: tauri::AppHandle,
    task_id: String,
) -> Result<Vec<tasks::TaskRun>, String> {
    ops_task(app, move |conn| tasks::list_runs(conn, &task_id)).await
}

#[tauri::command]
pub(crate) async fn list_ops_candidates(
    app: tauri::AppHandle,
    task_id: String,
) -> Result<Vec<candidates::Candidate>, String> {
    ops_task(app, move |conn| candidates::list(conn, &task_id)).await
}

#[tauri::command]
pub(crate) async fn get_ops_evidence(
    app: tauri::AppHandle,
    evidence_id: String,
) -> Result<evidence::Evidence, String> {
    ops_task(app, move |conn| evidence::get(conn, &evidence_id)).await
}

#[tauri::command]
pub(crate) async fn get_ops_calculation(
    app: tauri::AppHandle,
    calculation_id: String,
) -> Result<params::CalculationRecord, String> {
    ops_task(app, move |conn| {
        params::get_calculation(conn, &calculation_id)
    })
    .await
}

#[tauri::command]
pub(crate) async fn list_ops_params(
    app: tauri::AppHandle,
) -> Result<Vec<params::ParamView>, String> {
    ops_task(app, |conn| params::list(conn)).await
}

#[tauri::command]
pub(crate) async fn save_ops_param(
    app: tauri::AppHandle,
    input: params::ParamInput,
) -> Result<params::ParamView, String> {
    ops_task(app, |conn| params::save(conn, &Actor::local_human(), input)).await
}

#[tauri::command]
pub(crate) async fn list_ops_suggestions(
    app: tauri::AppHandle,
) -> Result<Vec<suggestions::Suggestion>, String> {
    ops_task(app, |conn| suggestions::list(conn)).await
}

#[tauri::command]
pub(crate) async fn decide_ops_suggestion(
    app: tauri::AppHandle,
    input: suggestions::DecisionInput,
) -> Result<suggestions::Suggestion, String> {
    ops_task(app, |conn| {
        suggestions::decide(conn, &Actor::local_human(), input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn list_ops_audit(
    app: tauri::AppHandle,
) -> Result<Vec<audit::AuditEntry>, String> {
    ops_task(app, |conn| audit::list(conn)).await
}

#[tauri::command]
pub(crate) async fn get_ops_shortlist(
    app: tauri::AppHandle,
    task_id: String,
    as_of: String,
) -> Result<shortlist::ShortlistView, String> {
    let as_of = ship_date(&as_of)?;
    ops_task(app, move |conn| shortlist::view(conn, &task_id, as_of)).await
}

fn ship_date(value: &str) -> Result<chrono::NaiveDate, String> {
    value
        .parse()
        .map_err(|_| "计划发货日期格式应为 YYYY-MM-DD。".to_string())
}

#[tauri::command]
pub(crate) async fn load_ops_default_rules(app: tauri::AppHandle) -> Result<usize, String> {
    let today = chrono::Local::now().date_naive();
    ops_task(app, move |conn| {
        shortlist::load_default_rules(conn, &Actor::local_human(), today)
    })
    .await
}

#[tauri::command]
pub(crate) async fn override_ops_rule(
    app: tauri::AppHandle,
    input: shortlist::OverrideInput,
    as_of: String,
) -> Result<shortlist::Override, String> {
    let as_of = ship_date(&as_of)?;
    ops_task(app, move |conn| {
        shortlist::override_rule(conn, &Actor::local_human(), input, as_of)
    })
    .await
}

#[tauri::command]
pub(crate) async fn revoke_ops_override(
    app: tauri::AppHandle,
    input: shortlist::RevokeInput,
) -> Result<(), String> {
    ops_task(app, move |conn| {
        shortlist::revoke_override(conn, &Actor::local_human(), input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn decide_ops_p2(
    app: tauri::AppHandle,
    input: shortlist::P2DecisionInput,
    as_of: String,
) -> Result<suggestions::Suggestion, String> {
    let as_of = ship_date(&as_of)?;
    ops_task(app, move |conn| {
        shortlist::decide_p2(conn, &Actor::local_human(), input, as_of)
    })
    .await
}
