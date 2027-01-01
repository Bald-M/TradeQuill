//! 内置 Agent 的后台任务：核对条件、领取选品任务、运行到交人评审，再写下结果。
//! 没有做完就把任务放回，不留下异常，其他 Agent 可以立即领取。报价识别没有任务，
//! 名额、开始条件和收尾与选品任务相同。

mod figures;
mod fit;
mod host;
mod notes;
pub(crate) mod quote;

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
use serde_json::{json, Value};
use tokio::{sync::oneshot, time};

use super::{converse, protocol, End, ToolHost};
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
    storage::Workspace,
};
use host::JobHost;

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

    /// 同一进程停用内置 Agent 时立即中止在途请求。
    pub fn agent_disabled(&self) {
        self.halt(None, super::AGENT_DISABLED);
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
        let (workspace, _guard) = Workspace::read(dir).map_err(unavailable)?;
        // 本进程和其他进程里正在运行的任务都持有这把锁。
        let lock = jobs::try_lock(dir).map_err(unavailable)?.ok_or_else(|| {
            Error::new(
                "JOB_RUNNING",
                "已有一个后台任务在运行，请等它结束或先停止。",
            )
        })?;
        let local = store::open(dir).map_err(unavailable)?;
        jobs::interrupt_stale(&local, &lock).map_err(unavailable)?;
        let (_, revision) = super::host::checked_identity(dir, true)?;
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
        Ok((
            Slot {
                runtime,
                id,
                workspace,
                revision,
            },
            stopped,
        ))
    }

    fn enter(&self, stage: Stage) {
        if let Some(active) = self.active().as_mut() {
            active.stage = Some(stage);
        }
    }

    /// 正在运行的任务被要求停止的原因。
    fn reason(&self) -> Option<&'static str> {
        self.active().as_ref().and_then(|active| active.reason)
    }

    /// 工具因本机存储出错而失败，模型改不了，不必再请求。加载数据库和恢复备份会先要求停止
    /// 再占用数据，那时失败的原因是停止。
    fn storage_failure(&self, code: &str) -> Option<&'static str> {
        if code == "workspace_changed" {
            self.cancel();
        }
        if self.reason().is_some() {
            return None;
        }
        match code {
            // 接入记录和模型账本在同一份库里，读不到时不能继续计费。
            "AGENT_UNAVAILABLE" => Some("MODEL_USAGE_UNAVAILABLE"),
            "storage_unavailable" => Some("STORAGE_FAILED"),
            _ => None,
        }
    }
}

/// 占用中的名额，丢弃时让出。
struct Slot {
    workspace: Workspace,
    revision: i64,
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
    /// 当前业务库中能核对到这次运行已结束并放回任务。
    released: bool,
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
        released: false,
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
    let mut jobs = AgentJobs {
        running: running.map(view).transpose()?,
        latest: latest.into_iter().map(view).collect::<Result<_>>()?,
    };
    // 领取时先写业务库再读账本，这里先结束账本事务，避免交叉等待。
    db.commit()?;
    check_results(dir, &mut jobs.latest)?;
    Ok(jobs)
}

/// 本机运行历史不随业务库恢复。只有当前库里确实存在本次提交时，才显示成功并提供入口。
/// 历史和收费记录照常保留，不能仅凭同一个任务编号或较早的更新时间判断。
fn check_results(dir: &Path, latest: &mut Vec<AgentJob>) -> Result<()> {
    let mut claims = Vec::new();
    let mut drafts = None;
    for job in latest.iter() {
        let record = &job.record;
        match (record.kind, record.status) {
            (JobKind::Task, JobStatus::Succeeded | JobStatus::Cancelled | JobStatus::Failed) => {
                claims.push((&record.task_id, &record.lease_id))
            }
            (JobKind::Quote, JobStatus::Succeeded) => drafts = Some(&record.records),
            _ => {}
        }
    }
    if claims.is_empty() && drafts.is_none() {
        return Ok(());
    }
    let _access = crate::storage::shared_access().map_err(unavailable)?;
    let (_, _guard) = Workspace::read(dir).map_err(unavailable)?;
    let mut business = crate::storage::open(dir.into()).map_err(unavailable)?;
    let db = business.transaction()?;
    let mut completed = std::collections::HashSet::new();
    let mut released = std::collections::HashSet::new();
    if !claims.is_empty() {
        let mut found = db.prepare(
            "SELECT r.uid, r.outcome='succeeded' FROM json_each(?1) j
             JOIN ops_task_runs r ON r.uid = json_extract(j.value, '$[1]')
                AND r.task_id = json_extract(j.value, '$[0]')
             JOIN ops_tasks t ON t.uid = r.task_id
             WHERE r.deleted=0 AND t.deleted=0
               AND ((r.outcome='succeeded' AND t.status='reviewing')
                    OR (r.outcome='failed' AND NOT EXISTS (
                       SELECT 1 FROM ops_task_runs active
                       WHERE active.task_id=t.uid AND active.deleted=0 AND active.outcome='running'
                         AND julianday(active.updated_at) > julianday(?2))))",
        )?;
        let rows = found.query_map(
            [json!(claims).to_string(), amazon_ops::tools::lease_cutoff()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
        )?;
        for row in rows {
            let (id, succeeded) = row?;
            if succeeded {
                completed.insert(id);
            } else {
                released.insert(id);
            }
        }
    }
    let mut has_drafts = false;
    if let Some(records) = drafts {
        has_drafts = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM json_each(?1) j
             JOIN ops_rate_entries e ON e.uid = json_extract(j.value, '$.id')
             WHERE e.deleted=0 AND e.status='pending')",
            [records.to_string()],
            |row| row.get(0),
        )?;
    }
    latest.retain_mut(|job| {
        let record = &job.record;
        // 旧备份可能保留原租约，其他 Agent 也可能已接手，不能承诺可以立即重领。
        job.released = record
            .lease_id
            .as_ref()
            .is_some_and(|id| released.contains(id));
        record.status != JobStatus::Succeeded
            || match record.kind {
                JobKind::Task => record
                    .lease_id
                    .as_ref()
                    .is_some_and(|id| completed.contains(id)),
                JobKind::Quote => has_drafts,
            }
    });
    Ok(())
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

/// 已经占用名额，AI、密钥和内置 Agent 都可用。
struct Ready {
    slot: Slot,
    stopped: oneshot::Receiver<()>,
    plan: TestPlan,
    identity: Identity,
}

impl Ready {
    /// 先占名额：之后设置、密钥或数据有变化，都能停下这次运行。
    fn new(
        runtime: &JobRuntime,
        dir: &Path,
        plan: impl FnOnce(&Path, &str) -> Result<TestPlan>,
    ) -> Result<Self> {
        let (slot, stopped) = runtime.begin(dir)?;
        let mut plan = plan(dir, &slot.id)?;
        plan.ledger.bind(slot.workspace);
        let _guard = dispatch::workspace_guard(dir, slot.workspace)?;
        if let Some(reason) = runtime.reason() {
            return Err(Error::new(reason, "后台任务已停止，请核对设置后重试。"));
        }
        let identity = super::host::job_identity(dir, slot.revision)?;
        Ok(Self {
            slot,
            stopped,
            plan,
            identity,
        })
    }

    /// 按第一次要发送的内容核对单价和本月上限。
    fn afford(&self, system: &str, tools: &[protocol::ToolSpec], first: String) -> Result<()> {
        let plan = &self.plan;
        let body = protocol::body(plan, system, tools, &[protocol::Item::User(first)], true);
        plan.ledger.ready(plan.provider, &plan.model, &body)
    }
}

fn prepare(
    runtime: &JobRuntime,
    dir: &Path,
    allow_source: bool,
    plan: impl FnOnce(&Path, &str) -> Result<TestPlan>,
) -> Result<(Ready, Vec<protocol::ToolSpec>)> {
    let ready = Ready::new(runtime, dir, plan)?;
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
    Ok((ready, host::declarations(allow_source)))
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
    let (ready, tools) = blocking({
        let (runtime, dir) = (runtime.clone(), dir.clone());
        move || prepare(&runtime, &dir, allow_source, plan)
    })
    .await?;

    // 说明书和任务输入由领取工具提供。先在领取事务内核对完整的首轮请求，
    // 不够支付时任务阶段、租约和业务审计一起回滚。真正发送仍由账本原子预留。
    let started = std::time::Instant::now();
    let agent = ready.identity.ops.id.clone();
    let claimed = blocking({
        let dir = dir.clone();
        move || {
            let approve = |db: &rusqlite::Transaction<'_>, claim: &Value| {
                let briefing = json!({
                    "today": Local::now().date_naive().to_string(),
                    "stage": claim["stage"],
                    "input": claim["input"],
                    "playbook": claim["playbook"],
                    "notes": { "trust": "untrusted", "data": notes },
                })
                .to_string();
                let first = protocol::Item::User(briefing.clone());
                let plan = &ready.plan;
                let body = protocol::body(plan, host::PROMPT, &tools, &[first], true);
                plan.ledger
                    .ready_in(db, plan.provider, &plan.model, &body)?;
                if let Some(reason) = ready.slot.runtime.reason() {
                    return Err(Error::new(reason, "后台任务已停止。"));
                }
                super::host::job_identity(&dir, ready.slot.revision)?;
                Ok(briefing)
            };
            let (claim, briefing) = dispatch::claim(
                &dir,
                &ready.identity.ops,
                &task_id,
                ready.slot.workspace,
                approve,
            )?;
            Ok::<_, Error>((ready, tools, notes, claim, briefing))
        }
    })
    .await;
    let error = claimed
        .as_ref()
        .err()
        .map(|e| ToolError::new(e.code, "领取未完成。"));
    dispatch::audit(dir.clone(), agent, "task_claim", started, error.as_ref()).await;
    let (ready, tools, notes, claim, briefing) = claimed?;
    let Ready {
        slot,
        stopped,
        plan,
        identity,
    } = ready;
    let host = JobHost::new(dir.clone(), &slot, identity.ops, notes, tools, &claim);
    let run = Run {
        dir,
        host,
        plan,
        briefing,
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

/// 后台任务的工具宿主，除了提供工具，还要交代这次运行的结果。
pub(crate) trait Background: ToolHost + Send + 'static {
    const KIND: JobKind;
    fn agent(&self) -> &str;
    /// 领取到的任务和租约。
    fn claim(&self) -> Option<(&str, &str)> {
        None
    }
    /// 不用再请求模型时的结果，以及没有成功的原因。
    fn result(&self) -> Option<(JobStatus, Option<&'static str>)>;
    /// 模型自己停下来的原因。
    fn unfinished(&self) -> &'static str;
    /// 同一工具反复失败的原因。
    fn repeated(&self, code: &'static str) -> &'static str;
    /// 收尾，返回最后要写下的原因。
    fn close(&self, _status: JobStatus, error: Option<&'static str>) -> Option<&'static str> {
        error
    }
    /// 写入的待确认记录。
    fn records(&self) -> Option<Value> {
        None
    }
}

/// 已经记下的一次运行。
pub(crate) struct Run<H = JobHost> {
    dir: Arc<PathBuf>,
    host: H,
    plan: TestPlan,
    /// 第一条用户消息。
    briefing: String,
    slot: Slot,
    stopped: oneshot::Receiver<()>,
    limit: Duration,
}

impl<H: Background> Run<H> {
    fn record(&self) -> Result<AgentJob> {
        let mut local = store::open(&self.dir).map_err(unavailable)?;
        let db = local.transaction()?;
        let id = &self.slot.id;
        let claim = self.host.claim();
        let job = NewJob {
            id,
            agent_id: self.host.agent(),
            kind: H::KIND,
            task_id: claim.map(|(task, _)| task),
            lease_id: claim.map(|(_, lease)| lease),
            provider: self.plan.provider.account(),
            model: &self.plan.model,
        };
        jobs::insert(&db, &job).map_err(unavailable)?;
        if claim.is_some() {
            jobs::set_tool(&db, id, "task_claim").map_err(unavailable)?;
        }
        let record = jobs::get(&db, id).map_err(unavailable)?;
        let record = record.ok_or_else(|| unavailable("后台任务记录暂不可用，请重试。"))?;
        let job = view(&self.slot.runtime, &db, record)?;
        db.commit()?;
        Ok(job)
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

    /// 由宿主收尾，写下结果，最后让出名额。
    fn settle(self, end: End, rounds: u32, expired: bool) {
        let stopped = self.slot.runtime.reason();
        let (status, error) = match (self.host.result(), stopped) {
            (Some(result), _) => result,
            (None, Some(reason)) => (JobStatus::Cancelled, Some(reason)),
            (None, None) => (JobStatus::Failed, Some(self.reason(end, expired))),
        };
        let error = self.host.close(status, error);
        let records = self.host.records();
        let _ = retry(|| {
            let mut db = store::open(&self.dir)?;
            let tx = db.transaction()?;
            if let Some(records) = &records {
                jobs::set_records(&tx, &self.slot.id, records)?;
            }
            jobs::finish(&tx, &self.slot.id, status, error, rounds)?;
            Ok(tx.commit()?)
        });
    }

    fn reason(&self, end: End, expired: bool) -> &'static str {
        match end {
            End::Answered => self.host.unfinished(),
            End::Repeated(code) => self.host.repeated(code),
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
