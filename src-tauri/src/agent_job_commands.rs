//! 内置 Agent 后台任务的界面命令。

use std::path::{Path, PathBuf};

use crate::{
    agents::JobKind,
    ai::{
        self,
        chat::ModelChoice,
        job::{self, AgentJob, AgentJobs, JobRuntime, TaskInput},
    },
    rate_commands::{Original, Previews},
};

type Result<T> = std::result::Result<T, ai::ledger::Error>;

fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf> {
    crate::app_data_dir(app)
        .map_err(|_| job::unavailable("无法读取应用数据目录，请重启应用后重试。"))
}

/// 核对条件并领取任务，返回时已经在后台运行。
#[tauri::command]
pub(crate) async fn start_agent_task(
    app: tauri::AppHandle,
    jobs: tauri::State<'_, JobRuntime>,
    task_id: String,
    choice: ModelChoice,
    allow_source: bool,
    notes: String,
) -> Result<AgentJob> {
    let input = TaskInput {
        task_id,
        allow_source,
        notes,
    };
    let plan = |dir: &Path, id: &str| job::plan(dir, &ai::KeyringStore, choice, JobKind::Task, id);
    let (job, run) = job::start(&jobs, data_dir(&app)?, input, plan).await?;
    tauri::async_runtime::spawn(run.execute());
    Ok(job)
}

/// 核对条件后识别一份报价，返回时已经在后台运行。写入草稿后才用掉原件预览。
#[tauri::command]
pub(crate) async fn start_agent_quote(
    app: tauri::AppHandle,
    jobs: tauri::State<'_, JobRuntime>,
    previews: tauri::State<'_, Previews>,
    original: Original,
    choice: ModelChoice,
) -> Result<AgentJob> {
    let plan = |dir: &Path, id: &str| job::plan(dir, &ai::KeyringStore, choice, JobKind::Quote, id);
    let started = job::quote::start(&jobs, data_dir(&app)?, &previews, original, plan);
    let (job, run) = started.await?;
    tauri::async_runtime::spawn(run.execute());
    Ok(job)
}

#[tauri::command]
pub(crate) async fn stop_agent_job(
    app: tauri::AppHandle,
    jobs: tauri::State<'_, JobRuntime>,
    id: String,
) -> Result<()> {
    let (dir, jobs) = (data_dir(&app)?, jobs.inner().clone());
    job::blocking(move || job::stop(&jobs, &dir, &id)).await
}

#[tauri::command]
pub(crate) async fn list_agent_jobs(
    app: tauri::AppHandle,
    jobs: tauri::State<'_, JobRuntime>,
    task_ids: Vec<String>,
) -> Result<AgentJobs> {
    let (dir, jobs) = (data_dir(&app)?, jobs.inner().clone());
    job::blocking(move || job::list(&jobs, &dir, &task_ids)).await
}
