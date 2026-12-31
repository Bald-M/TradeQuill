//! 亚马逊运营的业务 IPC（#61、#62、#66、#67、#168）。界面只能读取，以及以本机操作人身份新建任务、在看板上
//! 指派/暂停/继续/取消/重跑/处理异常、保存参数和处理建议，以及在选品简化表上放行门槛、
//! 判定 P2 风险、载入默认规则，测算并保存首批方案，以及完成流程任务或报告失败、继续未处理完的
//! 事件、回放合成样例；事件与流程任务的生成、状态推进、证据、指标、六项打勾、风险标记、
//! 计算记录、用量和审计只由 Rust 端写入。

use crate::{app_data_dir, storage, storage_task};
use amazon_ops::{
    audit, candidates, evidence, params, replenish, shortlist, suggestions, tasks, workflow, Actor,
};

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

// 与系统通知等业务 IPC 一致，成功直接返回业务数据，失败通过 Tauri 的错误分支返回稳定错误码。
#[derive(Debug, serde::Serialize)]
pub(crate) struct OpsError {
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

fn failure(code: &'static str) -> impl FnOnce(String) -> OpsError {
    move |message| OpsError { code, message }
}

impl From<OpsError> for amazon_ops::reports::Error {
    fn from(error: OpsError) -> Self {
        Self::new(error.code, error.message)
    }
}

pub(crate) fn check_id(id: &str) -> Result<(), OpsError> {
    if id.len() != 36 || uuid::Uuid::try_parse(id).is_err() {
        return Err(failure("OPS_INVALID_ID")("请刷新后选择有效的记录。".into()));
    }
    Ok(())
}

// 数字出处只需要定位来源的字段，不把数据源参数、原始响应或计算输入带进 WebView。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EvidenceSource {
    id: String,
    source: String,
    tool: String,
    fetched_at: String,
    device: String,
    requested_by: String,
    quota_used: i64,
}

#[tauri::command]
pub(crate) async fn get_ops_evidence(
    app: tauri::AppHandle,
    evidence_id: String,
) -> Result<EvidenceSource, OpsError> {
    check_id(&evidence_id)?;
    ops_task(app, move |conn| {
        let e = evidence::get(conn, &evidence_id)?;
        Ok(EvidenceSource {
            id: e.id,
            source: e.source,
            tool: e.tool,
            fetched_at: e.fetched_at,
            device: e.device,
            requested_by: e.requested_by,
            quota_used: e.quota_used,
        })
    })
    .await
    .map_err(failure("OPS_EVIDENCE_UNAVAILABLE"))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CalculationSource {
    id: String,
    kind: String,
    as_of: String,
    param_refs: Vec<shortlist::ParamRefView>,
    calculated_by: String,
    calculated_at: String,
}

fn calculation_source(db: &rusqlite::Connection, id: &str) -> Result<CalculationSource, String> {
    let c = params::get_calculation(db, id)?;
    Ok(CalculationSource {
        id: c.id,
        kind: c.kind,
        as_of: c.as_of,
        param_refs: serde_json::from_value(c.param_refs)
            .map_err(|_| "计算记录的参数引用格式无效，请核对来源后重试。".to_string())?,
        calculated_by: c.calculated_by,
        calculated_at: c.calculated_at,
    })
}

#[tauri::command]
pub(crate) async fn get_ops_calculation_source(
    app: tauri::AppHandle,
    calculation_id: String,
) -> Result<CalculationSource, OpsError> {
    check_id(&calculation_id)?;
    ops_task(app, move |conn| calculation_source(conn, &calculation_id))
        .await
        .map_err(failure("OPS_CALCULATION_UNAVAILABLE"))
}

// 物流费率库要对照原试算与重算的输入、明细和矩阵，首批方案要能核对每一步。其他计算只提供出处摘要。
fn calculation_details(
    db: &rusqlite::Connection,
    id: &str,
) -> Result<params::CalculationRecord, String> {
    let record = params::get_calculation(db, id)?;
    if !matches!(
        record.kind.as_str(),
        "cost.estimate" | "replenish.firstBatch"
    ) {
        return Err("找不到该成本试算或首批方案。".into());
    }
    Ok(record)
}

#[tauri::command]
pub(crate) async fn get_ops_calculation(
    app: tauri::AppHandle,
    calculation_id: String,
) -> Result<params::CalculationRecord, OpsError> {
    check_id(&calculation_id)?;
    ops_task(app, move |conn| calculation_details(conn, &calculation_id))
        .await
        .map_err(failure("OPS_CALCULATION_UNAVAILABLE"))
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
) -> Result<params::ParamView, amazon_ops::rates::Error> {
    crate::rate_commands::task(app, move |conn| params::save_from_desktop(conn, input)).await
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
    options: shortlist::Options,
) -> Result<shortlist::ShortlistView, OpsError> {
    check_id(&task_id)?;
    let as_of = ship_date(&as_of)?;
    ops_task(app, move |conn| {
        // 同一轮读取中，Agent 可以继续写入；所有行必须来自同一份数据库快照。
        let tx = conn
            .transaction()
            .map_err(|_| "暂时不能读取运营数据，请重试。".to_string())?;
        shortlist::view_with_options(&tx, &task_id, as_of, &options)
    })
    .await
    .map_err(failure("OPS_SHORTLIST_UNAVAILABLE"))
}

pub(crate) fn ship_date(value: &str) -> Result<chrono::NaiveDate, OpsError> {
    value
        .parse::<chrono::NaiveDate>()
        .ok()
        .filter(|date| value.len() == 10 && !value.starts_with("0000") && date.to_string() == value)
        .ok_or_else(|| {
            failure("OPS_INVALID_SHIP_DATE")("计划发货日期应为有效日期，格式为 YYYY-MM-DD。".into())
        })
}

#[tauri::command]
pub(crate) async fn load_ops_default_rules(app: tauri::AppHandle) -> Result<usize, OpsError> {
    let today = chrono::Local::now().date_naive();
    ops_task(app, move |conn| {
        shortlist::load_default_rules(conn, &Actor::local_human(), today)
    })
    .await
    .map_err(failure("OPS_RULES_LOAD_FAILED"))
}

#[tauri::command]
pub(crate) async fn override_ops_rule(
    app: tauri::AppHandle,
    input: shortlist::OverrideInput,
    as_of: String,
    options: shortlist::Options,
) -> Result<shortlist::Override, OpsError> {
    check_id(&input.candidate_id)?;
    let as_of = ship_date(&as_of)?;
    if input.rule.len() > 32
        || input.review_key.len() != 64
        || !input.review_key.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(failure("OPS_INVALID_REVIEW")(
            "请刷新后选择要放行的门槛。".into(),
        ));
    }
    ops_task(app, move |conn| {
        shortlist::override_with_options(conn, &Actor::local_human(), input, as_of, &options)
    })
    .await
    .map_err(failure("OPS_OVERRIDE_REJECTED"))
}

#[tauri::command]
pub(crate) async fn revoke_ops_override(
    app: tauri::AppHandle,
    input: shortlist::RevokeInput,
) -> Result<(), OpsError> {
    check_id(&input.id)?;
    ops_task(app, move |conn| {
        shortlist::revoke_override(conn, &Actor::local_human(), input)
    })
    .await
    .map_err(failure("OPS_REVOKE_REJECTED"))
}

#[tauri::command]
pub(crate) async fn decide_ops_p2(
    app: tauri::AppHandle,
    input: shortlist::P2DecisionInput,
    as_of: String,
    legacy_candidate_id: Option<String>,
) -> Result<(), OpsError> {
    check_id(&input.risk_id)?;
    let as_of = ship_date(&as_of)?;
    if let Some(id) = &legacy_candidate_id {
        check_id(id)?;
    }
    ops_task(app, move |conn| {
        let actor = Actor::local_human();
        match legacy_candidate_id {
            Some(id) => shortlist::decide_legacy_p2(conn, &actor, input, &id),
            None => shortlist::decide_p2(conn, &actor, input, as_of),
        }
        .map(|_| ())
    })
    .await
    .map_err(failure("OPS_P2_REJECTED"))
}

impl From<workflow::Error> for OpsError {
    fn from(error: workflow::Error) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}

fn flow_unavailable() -> OpsError {
    failure("OPS_WORKFLOW_FAILED")("暂时无法读写本机数据，请稍后重试。".into())
}

/// 打开失败的原文可能是 SQLite 的英文说明或本机路径，不交给界面。
fn flow_in<T>(
    data_dir: std::path::PathBuf,
    operation: impl FnOnce(&mut rusqlite::Connection) -> Result<T, workflow::Error>,
) -> Result<T, OpsError> {
    let mut conn = storage::open(data_dir).map_err(|_| flow_unavailable())?;
    operation(&mut conn).map_err(OpsError::from)
}

async fn flow_task<T: Send + 'static>(
    app: tauri::AppHandle,
    operation: impl FnOnce(&mut rusqlite::Connection) -> Result<T, workflow::Error> + Send + 'static,
) -> Result<T, OpsError> {
    let data_dir = app_data_dir(&app).map_err(|_| flow_unavailable())?;
    storage_task(move || Ok(flow_in(data_dir, operation)))
        .await
        .map_err(|_| flow_unavailable())?
        .map_err(failure("OPS_WORKFLOW_FAILED"))?
}

#[tauri::command]
pub(crate) async fn list_ops_flows(
    app: tauri::AppHandle,
    page: u32,
) -> Result<workflow::FlowPage, OpsError> {
    flow_task(app, move |conn| {
        // 同一页的事件、任务和阻塞原因来自同一份快照。
        let tx = conn.transaction()?;
        workflow::flows(&tx, page)
    })
    .await
}

#[tauri::command]
pub(crate) async fn complete_ops_flow_task(
    app: tauri::AppHandle,
    id: String,
    version: i64,
) -> Result<workflow::Receipt, OpsError> {
    check_id(&id)?;
    flow_task(app, move |conn| {
        workflow::complete(conn, &Actor::local_human(), &id, version)
    })
    .await
}

#[tauri::command]
pub(crate) async fn fail_ops_flow_task(
    app: tauri::AppHandle,
    id: String,
    version: i64,
    reason: tasks::ExceptionKind,
    note: String,
) -> Result<tasks::Task, OpsError> {
    check_id(&id)?;
    flow_task(app, move |conn| {
        workflow::fail(conn, &Actor::local_human(), &id, version, reason, &note)
    })
    .await
}

#[tauri::command]
pub(crate) async fn resume_ops_events(
    app: tauri::AppHandle,
) -> Result<workflow::Recovery, OpsError> {
    flow_task(app, workflow::recover).await
}

#[tauri::command]
pub(crate) async fn replay_ops_event_sample(
    app: tauri::AppHandle,
    input: workflow::SampleInput,
) -> Result<workflow::Receipt, OpsError> {
    flow_task(app, move |conn| {
        workflow::replay_sample(conn, &Actor::local_human(), input)
    })
    .await
}

/// 测算可能要几秒，放在阻塞线程里；服务层只在取数和保存时各开一个短事务，其他页面照常读写。
async fn first_batch_task<T: Send + 'static>(
    app: tauri::AppHandle,
    operation: impl FnOnce(&mut rusqlite::Connection, chrono::NaiveDate) -> Result<T, replenish::Error>
        + Send
        + 'static,
) -> Result<T, replenish::Error> {
    let today = chrono::Local::now().date_naive();
    // 打开数据库的错误可能带路径，转换时只留「暂不可用」。
    ops_task(app, move |conn| Ok(operation(conn, today))).await?
}

#[tauri::command]
pub(crate) async fn list_ops_first_batches(
    app: tauri::AppHandle,
    page: u32,
) -> Result<replenish::Page, replenish::Error> {
    first_batch_task(app, move |conn, today| replenish::list(conn, page, today)).await
}

#[tauri::command]
pub(crate) async fn get_ops_first_batch(
    app: tauri::AppHandle,
    candidate_id: String,
) -> Result<replenish::Detail, replenish::Error> {
    first_batch_task(app, move |conn, today| {
        replenish::detail(conn, &candidate_id, today)
    })
    .await
}

/// 只试算，不写入记录。
#[tauri::command]
pub(crate) async fn preview_ops_first_batch(
    app: tauri::AppHandle,
    candidate_id: String,
    options: replenish::Options,
) -> Result<replenish::FirstBatch, replenish::Error> {
    first_batch_task(app, move |conn, today| {
        replenish::preview(conn, &candidate_id, &options, today)
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_ops_first_batch(
    app: tauri::AppHandle,
    candidate_id: String,
    options: replenish::Options,
) -> Result<replenish::FirstBatch, replenish::Error> {
    first_batch_task(app, move |conn, today| {
        replenish::record(conn, &Actor::local_human(), &candidate_id, &options, today)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_valid_record_identifiers_are_accepted() {
        assert!(check_id(&uuid::Uuid::now_v7().to_string()).is_ok());
        assert_eq!(check_id("invalid").unwrap_err().code, "OPS_INVALID_ID");
    }

    #[test]
    fn a_library_that_cannot_be_opened_does_not_leak_its_path_or_sqlite_text() {
        let dir = std::env::temp_dir().join(format!("tq-flow-{}", uuid::Uuid::now_v7()));
        // 数据库文件的位置是一个目录，SQLite 打不开。
        std::fs::create_dir_all(dir.join("tradequill.sqlite3")).unwrap();
        let raw = storage::open(dir.clone()).err().unwrap();
        let error = flow_in(dir.clone(), workflow::recover).err().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            raw.contains("tradequill.sqlite3") || raw.contains("unable to open"),
            "{raw}"
        );
        assert_eq!(error.code, "OPS_WORKFLOW_FAILED");
        assert_eq!(error.message, "暂时无法读写本机数据，请稍后重试。");
    }

    #[test]
    fn cost_estimates_and_first_batches_can_be_read_in_full_but_not_other_calculations() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        let tx = db.transaction().unwrap();
        amazon_ops::migrate(&tx).unwrap();
        amazon_ops::migrate_board(&tx).unwrap();
        amazon_ops::migrate_shortlist(&tx).unwrap();
        let id = uuid::Uuid::now_v7().to_string();
        tx.execute(
            r#"INSERT INTO ops_calculations
                (id, kind, input, as_of, param_refs, output, breakdown, updated_by, updated_at)
               VALUES (?1, 'cost.estimate', '{"candidateId":"sample"}', '2026-12-29',
                 '[{"id":"p1","table":"freight_quote","key":"air/peak","version":3,
                    "effectiveFrom":"2026-01-01","effectiveTo":null,"extra":"internal"}]',
                 '{"rows":[{"channel":"air"}]}', '[{"item":"头程"}]',
                 'platform','2026-12-29T00:00:00Z')"#,
            [&id],
        )
        .unwrap();
        amazon_ops::migrate_uids(&tx).unwrap();
        amazon_ops::migrate_usage_runs(&tx).unwrap();
        amazon_ops::migrate_workflow(&tx).unwrap();
        amazon_ops::migrate_products(&tx).unwrap();
        amazon_ops::migrate_conversations(&tx).unwrap();
        amazon_ops::migrate_reports(&tx).unwrap();
        let detail = serde_json::json!(calculation_details(&tx, &id).unwrap());
        assert_eq!(detail["input"]["candidateId"], "sample");
        assert_eq!(detail["paramRefs"][0]["version"], 3);
        assert_eq!(detail["output"]["rows"][0]["channel"], "air");
        assert_eq!(detail["breakdown"][0]["item"], "头程");

        let source = serde_json::json!(calculation_source(&tx, &id).unwrap());
        assert_eq!(
            source["paramRefs"],
            serde_json::json!([{
                "id":"p1", "table":"freight_quote", "key":"air/peak", "version":3,
                "effectiveFrom":"2026-01-01", "effectiveTo":null
            }])
        );
        assert_eq!(source["asOf"], "2026-12-29");
        for field in ["input", "output", "breakdown", "taskId"] {
            assert!(source.get(field).is_none(), "摘要不应包含 {field}");
        }

        tx.execute(
            "UPDATE ops_calculations SET kind='replenish.firstBatch'",
            [],
        )
        .unwrap();
        assert_eq!(
            calculation_details(&tx, &id).unwrap().breakdown[0]["item"],
            "头程"
        );
        tx.execute("UPDATE ops_calculations SET kind='selection.screen'", [])
            .unwrap();
        assert!(calculation_details(&tx, &id).is_err());
        assert_eq!(
            calculation_source(&tx, &id).unwrap().kind,
            "selection.screen"
        );
        for malformed in ["{}", "[null]", r#"[{"version":3}]"#] {
            tx.execute("UPDATE ops_calculations SET param_refs=?1", [malformed])
                .unwrap();
            assert!(calculation_source(&tx, &id).is_err());
        }
    }

    #[test]
    fn planned_date_requires_a_complete_calendar_date() {
        assert!(ship_date("2026-02-28").is_ok());
        for date in [
            "0000-01-01",
            "2026-02-29",
            "2026-2-1",
            " 2026-05-10",
            "2026-06-02T00:00",
        ] {
            assert_eq!(
                ship_date(date).unwrap_err().code,
                "OPS_INVALID_SHIP_DATE",
                "{date}"
            );
        }
    }
}
