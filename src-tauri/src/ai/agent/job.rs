//! 内置 Agent 的后台任务：核对条件、领取选品任务、运行到交人评审，再写下结果。
//! 没有做完就把任务放回，不留下异常，其他 Agent 可以立即领取。

mod figures;
mod host;
mod notes;

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use amazon_ops::{tasks::Stage, tools::ToolError};
use chrono::{Local, Utc};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Map};
use tokio::{sync::oneshot, time};

use super::{converse, protocol, End, AGENT_DISABLED};
use crate::{
    agents::{
        dispatch::{self, Identity},
        jobs::{self, JobRecord, NewJob},
        store, JobKind, JobStatus,
    },
    ai::{
        chat::{Interrupt, ModelChoice, Turn},
        ledger::{self, Error, Ledger},
        load_settings, normalize, AiSettings, SecretStore, TestPlan,
    },
    sources::budget,
};
use host::{JobHost, Outcome};

const MAX_NOTES: usize = 20_000;
/// 一次最多查询这么多个任务，远多于看板上会有的数量。
const MAX_TASKS: usize = 10_000;
const TIME_LIMIT: Duration = Duration::from_secs(45 * 60);

type Result<T> = std::result::Result<T, Error>;

impl From<ToolError> for Error {
    fn from(error: ToolError) -> Self {
        Self::new(error.code, error.message)
    }
}

/// 读不到 AI 设置、钥匙串或接入记录库。
pub(crate) fn unavailable(message: impl Into<String>) -> Error {
    Error::new("AGENT_UNAVAILABLE", message)
}

/// 在阻塞线程里读写本机库。
pub(crate) async fn blocking<T, E>(
    work: impl FnOnce() -> std::result::Result<T, E> + Send + 'static,
) -> std::result::Result<T, E>
where
    T: Send + 'static,
    E: From<ToolError> + Send + 'static,
{
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|_| Err(ToolError::unavailable().into()))
}

// ---- 运行名额 ----

/// 同一时间只运行一个后台任务。对话和其他生成各用自己的请求槽，可以同时进行。
#[derive(Clone, Default)]
pub struct JobRuntime(Arc<Mutex<Option<Active>>>);

/// 正在运行的任务，也可能还在核对开始条件。
struct Active {
    id: String,
    stage: Option<Stage>,
    stop: Option<oneshot::Sender<()>>,
    /// 被要求停止的原因。
    reason: Option<&'static str>,
    /// 防止另一个进程同时运行，也用来判断重启前的任务是否已经中断。
    _lock: File,
}

impl JobRuntime {
    /// 持有期间不读写本机库，否则会和正在读库的一方互相等待。
    fn active(&self) -> MutexGuard<'_, Option<Active>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// AI 设置、密钥或本机数据要改变时调用。任务随后自己结束，并把选品任务放回。
    pub fn cancel(&self) {
        self.halt(None, "SETTINGS_CHANGED");
    }

    /// 要求停止，返回是否正在运行。原因以第一次为准。
    fn halt(&self, id: Option<&str>, reason: &'static str) -> bool {
        let mut active = self.active();
        let running = active.as_mut();
        let Some(active) = running.filter(|active| id.is_none_or(|id| active.id == id)) else {
            return false;
        };
        if let Some(stop) = active.stop.take() {
            active.reason = Some(reason);
            let _ = stop.send(());
        }
        true
    }

    fn begin(&self, dir: &Path) -> Result<(Slot, oneshot::Receiver<()>)> {
        // 本进程和其他进程里正在运行的任务都持有这把锁。
        let lock = jobs::try_lock(dir).map_err(unavailable)?.ok_or_else(|| {
            Error::new(
                "JOB_RUNNING",
                "已有一个后台任务在运行，请等它结束或先停止。",
            )
        })?;
        let local = store::open(dir).map_err(unavailable)?;
        jobs::interrupt_stale(&local, &lock).map_err(unavailable)?;
        let id = uuid::Uuid::now_v7().to_string();
        let (stop, stopped) = oneshot::channel();
        *self.active() = Some(Active {
            id: id.clone(),
            stage: None,
            stop: Some(stop),
            reason: None,
            _lock: lock,
        });
        let runtime = self.clone();
        Ok((Slot { runtime, id }, stopped))
    }

    fn enter(&self, stage: Stage) {
        if let Some(active) = self.active().as_mut() {
            active.stage = Some(stage);
        }
    }
}

/// 占用中的名额，丢弃时让出。
struct Slot {
    runtime: JobRuntime,
    id: String,
}

impl Drop for Slot {
    fn drop(&mut self) {
        *self.runtime.active() = None;
    }
}

// ---- 界面读取的状态 ----

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AgentJob {
    #[serde(flatten)]
    record: JobRecord,
    /// 只在运行中有，来自内存。结束后以看板为准。
    stage: Option<Stage>,
    /// 已结算的费用。有请求没有单价或用量待核实时为空。
    cost_usd: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AgentJobs {
    running: Option<AgentJob>,
    latest: Vec<AgentJob>,
}

fn view(runtime: &JobRuntime, db: &Connection, record: JobRecord) -> Result<AgentJob> {
    let running = record.status == JobStatus::Running;
    let here = |active: &&Active| running && active.id == record.id;
    let stage = runtime.active().as_ref().filter(here).and_then(|a| a.stage);
    Ok(AgentJob {
        stage,
        cost_usd: ledger::job_cost(db, &record.id, !running)?,
        record,
    })
}

/// 正在运行的，以及每个任务最近一次运行和最近一次报价识别。
pub(crate) fn list(runtime: &JobRuntime, dir: &Path, tasks: &[String]) -> Result<AgentJobs> {
    if tasks.len() > MAX_TASKS {
        return Err(Error::new(
            "TOO_MANY_TASKS",
            "一次最多查询 10,000 个任务的运行状态。",
        ));
    }
    let mut db = store::open(dir).map_err(unavailable)?;
    let db = db.transaction()?;
    let running = jobs::running(&db).map_err(unavailable)?;
    let latest = jobs::latest(&db, tasks).map_err(unavailable)?;
    let view = |record| view(runtime, &db, record);
    Ok(AgentJobs {
        running: running.map(view).transpose()?,
        latest: latest.into_iter().map(view).collect::<Result<_>>()?,
    })
}

/// 用户停止。已经结束时也算成功。
pub(crate) fn stop(runtime: &JobRuntime, dir: &Path, id: &str) -> Result<()> {
    if runtime.halt(Some(id), "STOPPED") {
        return Ok(());
    }
    // 没有进程在运行，只是结果没能写下来的，改为中断。
    jobs::recover(dir).map_err(unavailable)?;
    let db = store::open(dir).map_err(unavailable)?;
    match jobs::get(&db, id).map_err(unavailable)? {
        Some(job) if job.status == JobStatus::Running => Err(Error::new(
            "JOB_RUNNING",
            "这次运行在另一个 TradeQuill 进程里，请在那里停止。",
        )),
        _ => Ok(()),
    }
}

// ---- 开始 ----

pub(crate) struct TaskInput {
    pub task_id: String,
    /// 允许联网查询卖家精灵，会消耗额度。
    pub allow_source: bool,
    /// 补充资料，只随这次任务发送。
    pub notes: String,
}

/// 读取厂商、模型和密钥。之后每次请求都记在 `job` 名下，用途按任务种类。
pub(crate) fn plan(
    dir: &Path,
    store: &dyn SecretStore,
    choice: ModelChoice,
    kind: JobKind,
    job: &str,
) -> Result<TestPlan> {
    let settings = load_settings(dir).map_err(unavailable)?;
    if !settings.enabled {
        return Err(Error::new(
            "AI_DISABLED",
            "AI 服务未启用，请先在设置里启用。",
        ));
    }
    let AiSettings {
        provider, model, ..
    } = normalize(AiSettings {
        enabled: true,
        provider: choice.provider,
        model: choice.model,
    })
    .map_err(|message| Error::new("MODEL_INVALID", message))?;
    let key = store.get(provider.account()).map_err(unavailable)?;
    let key = key.ok_or_else(|| {
        Error::new(
            "KEY_MISSING",
            "还没有保存所选厂商的 API Key，请先在设置里填写。",
        )
    })?;
    Ok(TestPlan {
        provider,
        endpoint: provider.endpoint().into(),
        model,
        key,
        ledger: Ledger::for_job(dir, kind, job),
    })
}

/// 条件都满足、还没有领取任务。
struct Ready {
    slot: Slot,
    stopped: oneshot::Receiver<()>,
    plan: TestPlan,
    identity: Identity,
    tools: Vec<protocol::ToolSpec>,
}

fn prepare(
    runtime: &JobRuntime,
    dir: &Path,
    allow_source: bool,
    notes: String,
    plan: impl FnOnce(&Path, &str) -> Result<TestPlan>,
) -> Result<Ready> {
    // 先占名额：之后设置、密钥或数据有变化，都能停下这次运行。
    let (slot, stopped) = runtime.begin(dir)?;
    let plan = plan(dir, &slot.id)?;
    let identity = host::identity(dir).map_err(|error| match error.code {
        AGENT_DISABLED => error.into(),
        _ => unavailable("接入记录库暂不可用，请稍后重试。"),
    })?;
    if allow_source {
        let local = store::open(dir).map_err(unavailable)?;
        let usage = budget::usage(&local, Utc::now());
        if !usage
            .map_err(|error| unavailable(error.message))?
            .policy
            .enabled
        {
            return Err(Error::new(
                "SOURCE_NOT_ENABLED",
                "卖家精灵还没有启用联网，请先在「Agent 与数据源」保存授权并启用，或取消勾选。",
            ));
        }
    }
    let tools = host::declarations(allow_source);
    // 说明书要领取后才有，这里按已知的内容估算。真正发送前账本还会按完整请求核对一次。
    let known = [protocol::Item::User(notes)];
    let body = protocol::body(&plan, host::PROMPT, &tools, &known, true);
    plan.ledger.ready(plan.provider, &plan.model, &body)?;
    Ok(Ready {
        slot,
        stopped,
        plan,
        identity,
        tools,
    })
}

/// 核对条件，由平台领取指定的任务并记下这次运行。返回的 [`Run`] 由调用方放到后台执行。
/// `plan` 收到数据目录和这次运行的编号。
pub(crate) async fn start(
    runtime: &JobRuntime,
    dir: PathBuf,
    input: TaskInput,
    plan: impl FnOnce(&Path, &str) -> Result<TestPlan> + Send + 'static,
) -> Result<(AgentJob, Run)> {
    let TaskInput {
        task_id,
        allow_source,
        notes,
    } = input;
    if notes.chars().count() > MAX_NOTES {
        return Err(Error::new(
            "NOTES_TOO_LONG",
            "补充资料最多 20,000 字，请精简后再开始。",
        ));
    }
    let dir = Arc::new(dir);
    let ready = blocking({
        let (runtime, dir, notes) = (runtime.clone(), dir.clone(), notes.clone());
        move || prepare(&runtime, &dir, allow_source, notes, plan)
    })
    .await?;

    // 领取失败时原样返回平台的原因。
    let claim = Map::from_iter([("taskId".to_owned(), json!(task_id))]);
    let claim = dispatch::call(dir.clone(), &ready.identity, "task_claim", claim).await?;
    let briefing = json!({
        "today": Local::now().date_naive().to_string(),
        "stage": claim["stage"],
        "input": claim["input"],
        "playbook": claim["playbook"],
        "notes": { "trust": "untrusted", "data": notes },
    });
    let Ready {
        slot,
        stopped,
        plan,
        identity,
        tools,
    } = ready;
    let host = JobHost::new(
        dir.clone(),
        runtime.clone(),
        slot.id.clone(),
        identity.ops,
        notes,
        tools,
        &claim,
    );
    let run = Run {
        dir,
        task: task_id,
        host,
        plan,
        briefing: briefing.to_string(),
        slot,
        stopped,
        limit: TIME_LIMIT,
    };
    blocking(move || {
        match run.record() {
            Ok(job) => Ok((job, run)),
            Err(error) => {
                // 记不下来就不运行，任务马上放回。
                let _ = retry(|| run.host.release("后台任务没有开始"));
                Err(error)
            }
        }
    })
    .await
}

// ---- 运行和收尾 ----

/// 已经领取并记下的一次运行。
pub(crate) struct Run {
    dir: Arc<PathBuf>,
    task: String,
    host: JobHost,
    plan: TestPlan,
    /// 第一条用户消息：说明书、任务输入和补充资料。
    briefing: String,
    slot: Slot,
    stopped: oneshot::Receiver<()>,
    limit: Duration,
}

impl Run {
    fn record(&self) -> Result<AgentJob> {
        let db = store::open(&self.dir).map_err(unavailable)?;
        let id = &self.slot.id;
        let job = NewJob {
            id,
            agent_id: self.host.agent(),
            kind: JobKind::Task,
            task_id: Some(&self.task),
            lease_id: Some(self.host.lease()),
            provider: self.plan.provider.account(),
            model: &self.plan.model,
        };
        jobs::insert(&db, &job).map_err(unavailable)?;
        jobs::set_tool(&db, id, "task_claim").map_err(unavailable)?;
        let record = jobs::get(&db, id).map_err(unavailable)?;
        let record = record.ok_or_else(|| unavailable("后台任务记录暂不可用，请重试。"))?;
        view(&self.slot.runtime, &db, record)
    }

    /// 运行到结束。模型写的文字只在内存里，不保存也不显示。
    pub(crate) async fn execute(mut self) {
        let turns = [Turn {
            role: "user",
            content: std::mem::take(&mut self.briefing),
        }];
        let deadline = time::Instant::now() + self.limit;
        let interrupt = Interrupt {
            cancelled: &mut self.stopped,
            deadline: Some(deadline),
        };
        let answer = converse(&self.plan, &turns, &self.host, interrupt, &mut |_| {}).await;
        let expired = time::Instant::now() >= deadline;
        let (end, rounds) = (answer.end, answer.rounds);
        let settled = blocking(move || {
            self.settle(end, rounds, expired);
            Ok::<_, ToolError>(())
        });
        let _ = settled.await;
    }

    /// 放回没有做完的任务，写下结果，最后让出名额。
    fn settle(self, end: End, rounds: u32, expired: bool) {
        let stopped = self
            .slot
            .runtime
            .active()
            .as_ref()
            .and_then(|active| active.reason);
        let mut error = None;
        let status = match (self.host.outcome(), stopped) {
            (Some(Outcome::Submitted), _) => JobStatus::Succeeded,
            (Some(Outcome::Failed), _) => {
                error = Some("TASK_FAILED");
                JobStatus::Failed
            }
            (Some(Outcome::Lost), _) => {
                error = Some(self.host.lost());
                JobStatus::Failed
            }
            (Some(Outcome::Disabled), _) => {
                error = Some(AGENT_DISABLED);
                JobStatus::Cancelled
            }
            (None, Some(reason)) => {
                error = Some(reason);
                JobStatus::Cancelled
            }
            (None, None) => {
                error = Some(self.reason(end, expired));
                JobStatus::Failed
            }
        };
        let holding = matches!(self.host.outcome(), None | Some(Outcome::Disabled));
        if let Some(reason) = error.filter(|_| holding) {
            let note = format!("内置 Agent 后台任务已停止：{reason}");
            let released = retry(|| self.host.release(&note));
            // 收尾前刚被人暂停、改派或取消，平台已经改了状态。
            let gone = released.is_err_and(|error| error.code == "lease_invalid");
            if gone && status == JobStatus::Failed {
                error = Some(self.host.lost());
            }
        }
        let _ = retry(|| {
            let db = store::open(&self.dir)?;
            Ok(jobs::finish(&db, &self.slot.id, status, error, rounds)?)
        });
    }

    fn reason(&self, end: End, expired: bool) -> &'static str {
        match end {
            End::Answered => self.host.unfinished(),
            End::Repeated(code) => JobHost::repeated(code),
            End::Truncated => "OUTPUT_LIMIT",
            End::Refused => "REFUSED",
            End::Limit => "ROUND_LIMIT",
            End::Interrupted => match self.plan.ledger.refused() {
                Some(code) => code,
                None if expired => "TIME_LIMIT",
                None => "PROVIDER_ERROR",
            },
        }
    }
}

/// 本机数据正在替换或被占用时隔一会再试，最多半分钟。一直不行就算了，租约到期后任务照样可以领取。
fn retry<T>(
    mut attempt: impl FnMut() -> std::result::Result<T, ToolError>,
) -> std::result::Result<T, ToolError> {
    for _ in 0..60 {
        match attempt() {
            Err(error) if error.code == "storage_unavailable" => {
                std::thread::sleep(Duration::from_millis(500))
            }
            done => return done,
        }
    }
    attempt()
}

#[cfg(test)]
mod tests;
