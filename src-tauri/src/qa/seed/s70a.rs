//! s70a：模型用量、单价和每月上限。
//!
//! 单价、上限和请求都由界面操作产生。这里只补界面做不到的：另一个进程、十几分钟前的请求、
//! 上个月的历史用量，以及只让「最近调用」读取失败。

use super::super::{connect, logged, StepError, DATABASES};
use crate::ai::ledger::{self, Policy};
use chrono::{Datelike, Local, SecondsFormat, TimeDelta, Utc};
use rusqlite::{params, Connection};
use std::{env, error::Error, path::Path, process::Command, thread, time::Duration};

type Outcome<T> = Result<T, Box<dyn Error>>;

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "模型用量数据准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    let open = || connect(dir, DATABASES[1]).map_err(|error| format!("{error:?}"));
    match step {
        // 占住接入记录库 4 秒，读取停在加载中；产品最多等 5 秒，之后照常读完。
        "busy" => {
            let db = open()?;
            db.execute_batch("BEGIN IMMEDIATE")?;
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(4));
                drop(db);
            });
        }
        // 用同一个程序和数据目录再启动一个进程，它保存上限后退出，不打开窗口。
        "another-process" => {
            let status = Command::new(env::current_exe()?)
                .env("TRADEQUILL_QA_PREPARE", "s70a-cap")
                .status()?;
            if !status.success() {
                return Err(format!("另一个进程没有保存成功（{status}）。").into());
            }
        }
        "cap" => {
            let policy = ledger::usage(dir).map_err(|error| error.message)?.policy;
            let cap = Policy {
                monthly_cap: Some("7".into()),
                ..policy
            };
            ledger::save_policy(dir, cap).map_err(|error| error.message)?;
        }
        // 相当于强制退出后已经过了 16 分钟。
        "overdue" => {
            let started = Utc::now() - TimeDelta::minutes(16);
            let changed = open()?.execute(
                "UPDATE model_requests SET started_at=?1 WHERE status='pending'",
                [started.to_rfc3339_opts(SecondsFormat::Millis, true)],
            )?;
            if changed != 1 {
                return Err(format!("应当只有一次进行中的请求，实际有 {changed} 次。").into());
            }
        }
        "history" => history(&open()?)?,
        // 「最近调用」要读这一列，本月合计不读。
        "hide-list" => open()?.execute_batch(
            "ALTER TABLE model_requests RENAME COLUMN reported_model TO qa_reported_model",
        )?,
        "show-list" => open()?.execute_batch(
            "ALTER TABLE model_requests RENAME COLUMN qa_reported_model TO reported_model",
        )?,
        _ => return Err("没有这个步骤。".into()),
    }
    Ok(None)
}

/// 上个月的 45 次请求，每 3 小时一次。五种情况轮流出现，最早的一次模型名有 200 个字符。
fn history(db: &Connection) -> Outcome<()> {
    let last = Local::now()
        .date_naive()
        .with_day(1)
        .and_then(|first| first.pred_opt())
        .and_then(|day| day.and_hms_opt(12, 0, 0))
        .ok_or("日期超出范围。")?
        .and_utc();
    let long = "sample-long-model-".repeat(12)[..200].to_owned();
    for index in 0..45 {
        let at = last - TimeDelta::hours(3 * index);
        let model = if index == 44 {
            long.as_str()
        } else {
            "qa-model"
        };
        // 用途、厂商、服务返回的模型、预留、结算、输入、输出、状态
        let (purpose, provider, reported, estimated, charged, input, output, status) =
            match index % 5 {
                0 => (
                    "chat",
                    "deepseek",
                    None,
                    Some(65_780),
                    Some(2_916),
                    Some(1_234),
                    Some(56),
                    "settled",
                ),
                1 => (
                    "generation",
                    "anthropic",
                    Some("qa-model-2026-11"),
                    Some(130_000),
                    Some(138),
                    Some(20),
                    Some(5),
                    "settled",
                ),
                2 => (
                    "chat",
                    "anthropic",
                    None,
                    Some(128_000),
                    None,
                    Some(12),
                    None,
                    "unknown",
                ),
                3 => ("test", "openai", None, None, None, None, None, "released"),
                _ => (
                    "chat",
                    "openai",
                    None,
                    None,
                    None,
                    Some(1_000),
                    Some(200),
                    "settled",
                ),
            };
        db.execute(
            "INSERT INTO model_requests(uid,purpose,provider,model,reported_model,started_at,
                local_date,estimated_micros,charged_micros,input_tokens,output_tokens,status)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                uuid::Uuid::now_v7().to_string(),
                purpose,
                provider,
                model,
                reported,
                at.to_rfc3339_opts(SecondsFormat::Millis, true),
                at.with_timezone(&Local).date_naive().to_string(),
                estimated,
                charged,
                input,
                output,
                status,
            ],
        )?;
    }
    Ok(())
}
