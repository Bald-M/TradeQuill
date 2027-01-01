//! 选品报告的业务 IPC（#68）。界面读取报告、版本差异和定款条件，并以本机操作人身份生成新版本、
//! 评分、评审、给结论、更新排雷清单和定款。规则和负责人身份由 amazon-ops 在事务里核对。

use crate::{
    amazon_ops_commands::{check_id, ship_date},
    app_data_dir,
    rate_commands::OWNER,
    storage,
};
use amazon_ops::{
    reports::{self, Error},
    Actor,
};
use serde::Deserialize;

type Response<T> = Result<T, Error>;

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

// 打开数据库的原始错误可能带路径，不传给界面。
fn unavailable() -> Error {
    Error::new("OPS_REPORT_UNAVAILABLE", "暂时不能访问选品报告，请重试。")
}

async fn task<T: Send + 'static>(
    app: tauri::AppHandle,
    operation: impl FnOnce(&mut rusqlite::Connection) -> Response<T> + Send + 'static,
) -> Response<T> {
    let data_dir = app_data_dir(&app).map_err(|_| unavailable())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _access = storage::shared_access().map_err(|_| unavailable())?;
        operation(&mut storage::open(data_dir).map_err(|_| unavailable())?)
    })
    .await
    .map_err(|_| unavailable())?
}

#[tauri::command]
pub(crate) async fn get_ops_report_overview(
    app: tauri::AppHandle,
    task_id: String,
) -> Response<reports::ReportOverview> {
    check_id(&task_id)?;
    task(app, move |conn| {
        reports::overview(conn, &OWNER, &task_id, today())
    })
    .await
}

#[tauri::command]
pub(crate) async fn get_ops_report(
    app: tauri::AppHandle,
    report_id: String,
) -> Response<reports::ReportView> {
    check_id(&report_id)?;
    task(app, move |conn| {
        reports::get(conn, &OWNER, &report_id, today())
    })
    .await
}

#[tauri::command]
pub(crate) async fn compare_ops_reports(
    app: tauri::AppHandle,
    base_id: String,
    target_id: String,
) -> Response<reports::ReportDiff> {
    check_id(&base_id)?;
    check_id(&target_id)?;
    task(app, move |conn| {
        reports::compare(conn, &base_id, &target_id)
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Options {
    ship_on: String,
    channel: Option<String>,
    daily_sales: Option<String>,
    peak_start_on: Option<String>,
}

impl Options {
    fn parse(self) -> Response<reports::ReportOptions> {
        let ship_on = ship_date(&self.ship_on)?;
        let peak_start_on = self
            .peak_start_on
            .map(|day| {
                ship_date(&day).map_err(|_| {
                    Error::new(
                        "OPS_INVALID_SHIP_DATE",
                        "旺季开始日期应为有效日期，格式为 YYYY-MM-DD。",
                    )
                })
            })
            .transpose()?;
        Ok(reports::ReportOptions {
            ship_on,
            channel: self.channel,
            daily_sales: self.daily_sales,
            peak_start_on,
        })
    }
}

#[tauri::command]
pub(crate) async fn generate_ops_report(
    app: tauri::AppHandle,
    candidate_id: String,
    options: Options,
) -> Response<reports::Generated> {
    check_id(&candidate_id)?;
    let options = options.parse()?;
    task(app, move |conn| {
        reports::generate(conn, &Actor::local_human(), &candidate_id, &options)
    })
    .await
}

#[tauri::command]
pub(crate) async fn score_ops_report(
    app: tauri::AppHandle,
    input: reports::ScoreInput,
) -> Response<()> {
    check_id(&input.report_id)?;
    if let Some(id) = &input.calculation_id {
        check_id(id)?;
    }
    task(app, move |conn| {
        reports::score(conn, &Actor::local_human(), &input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn review_ops_report(
    app: tauri::AppHandle,
    input: reports::ReviewInput,
) -> Response<()> {
    check_id(&input.report_id)?;
    task(app, move |conn| {
        reports::review(conn, &Actor::local_human(), &input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn conclude_ops_report(
    app: tauri::AppHandle,
    input: reports::ConcludeInput,
) -> Response<()> {
    check_id(&input.report_id)?;
    if let Some(id) = &input.decision_id {
        check_id(id)?;
    }
    task(app, move |conn| {
        reports::conclude(conn, &OWNER, &Actor::local_human(), &input, today())
    })
    .await
}

#[tauri::command]
pub(crate) async fn update_ops_vetting_item(
    app: tauri::AppHandle,
    input: reports::VettingInput,
) -> Response<()> {
    check_id(&input.id)?;
    task(app, move |conn| {
        reports::update_vetting(conn, &Actor::local_human(), &input)
    })
    .await
}

#[tauri::command]
pub(crate) async fn finalize_ops_candidate(
    app: tauri::AppHandle,
    input: reports::FinalizeInput,
) -> Response<()> {
    check_id(&input.report_id)?;
    task(app, move |conn| {
        reports::finalize(conn, &OWNER, &Actor::local_human(), &input, today)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn options_need_full_calendar_dates_and_known_fields() {
        let parse = |value: Value| {
            serde_json::from_value::<Options>(value)
                .map_err(|_| "shape")
                .and_then(|options| options.parse().map_err(|error| error.code))
        };
        let valid = json!({"shipOn":"2026-05-01","channel":"air","dailySales":"3",
            "peakStartOn":"2026-10-15"});
        let options = parse(valid).unwrap();
        assert_eq!(options.ship_on.to_string(), "2026-05-01");
        assert_eq!(options.peak_start_on.unwrap().to_string(), "2026-10-15");
        for ship_on in ["2026-02-30", "2026-5-1", "", "2026-05-01T00:00"] {
            let result = parse(json!({"shipOn":ship_on}));
            assert_eq!(result, Err("OPS_INVALID_SHIP_DATE"), "{ship_on}");
        }
        let peak = json!({"shipOn":"2026-05-01","peakStartOn":"10-15"});
        assert_eq!(parse(peak), Err("OPS_INVALID_SHIP_DATE"));
        let extra = json!({"shipOn":"2026-05-01","sql":"select 1"});
        assert_eq!(parse(extra), Err("shape"));
    }

    #[test]
    fn invalid_ids_use_the_shared_error_code_and_unknown_choices_are_refused() {
        let error: Error = check_id("1").unwrap_err().into();
        assert_eq!(
            json!(error),
            json!({"code":"OPS_INVALID_ID","message":"请刷新后选择有效的记录。"})
        );
        let verdict = |decision: &str| {
            serde_json::from_value::<reports::ConcludeInput>(json!({
                "reportId":"r","decision":decision,"reason":"理由","taskVersion":1,
                "decisionId":"d","ownerConfirmed":true
            }))
        };
        assert_eq!(verdict("keep").unwrap().decision_id.as_deref(), Some("d"));
        assert!(verdict("approve").is_err());
        let score = json!({"reportId":"r","calculationId":"c","scores":[]});
        let score = serde_json::from_value::<reports::ScoreInput>(score).unwrap();
        assert_eq!(score.calculation_id.as_deref(), Some("c"));
        let rating = json!({"reportId":"r","reviewer":"甲","rating":4.5,"comment":"",
            "version":null});
        assert!(serde_json::from_value::<reports::ReviewInput>(rating).is_err());
    }
}
