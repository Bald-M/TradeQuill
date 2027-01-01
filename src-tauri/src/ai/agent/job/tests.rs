//! 后台任务的完整过程：业务库、接入记录库和账本都是真的，只有模型换成本机的假厂商。

use super::*;
use crate::{
    agents::{registry, tests::selection, AgentStatus, AuditRecord},
    ai::{
        agent::{
            protocol::tests::{call_chunk, calls_tools, chunk, ending, finished, sse},
            ToolHost,
        },
        ledger::{save_policy, save_price, usage, Policy, PriceInput},
        save_settings, set_credential,
        tests::{http, receive, MemoryStore},
        KeyringStore, Provider, SETTINGS_FILE,
    },
    storage,
};
use amazon_ops::{
    candidates, params, suggestions,
    tasks::{self, Action, ExceptionKind, Hold, TaskAction},
    tools::{Caller, TOOLS},
    Actor,
};
use chrono::TimeDelta;
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::TcpListener,
    thread,
};
use tauri::async_runtime::block_on;
use Provider::{Anthropic, Deepseek};

mod contract;
mod ends;
mod oversized;
mod quotes;
mod replaceable;
mod scope;
mod starts;

const MODEL: &str = "test-model";
/// 这款合成样品的采购资料。`SAMPLE-NOTES` 用来确认没有保存下来。
const NOTES: &str =
    "SAMPLE-NOTES 合成样品 https://detail.1688.com/offer/123.html 起订 10 件，单价 7 元";
/// 模型说的话，同样不保存。
const WORDS: &str = "SAMPLE-WORDS 好的，继续。";

// ---- 假厂商 ----

type Call = (&'static str, Value);

/// 对一次请求的回复。
enum Say {
    /// 说一句话，再调用这些工具。
    Calls(Vec<Call>),
    /// 只说话，不再调用工具。
    Done,
    /// 原样返回。
    Raw(String),
    /// 收下请求，一直不回复。
    Silent,
}

/// 模型从请求里看到的内容。
struct Seen {
    /// 第一条用户消息。
    briefing: Value,
    /// 到目前为止每次调用的工具名和结果。
    results: Vec<(String, Value)>,
}

impl Seen {
    fn read(provider: Provider, body: &Value) -> Self {
        let messages = body["messages"].as_array().unwrap();
        let first = messages.iter().find(|message| message["role"] == "user");
        let briefing = first.unwrap()["content"].as_str().unwrap();
        let mut names = HashMap::new();
        let mut results = Vec::new();
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        for message in messages {
            // 每家给出调用和结果的位置不同：编号、名称或内容。
            let (calls, answers): (Vec<_>, Vec<_>) = match provider {
                Anthropic => {
                    let blocks = list(&message["content"]);
                    let of = |kind: &str| {
                        let found = blocks.iter().filter(|block| block["type"] == kind);
                        found.cloned().collect::<Vec<_>>()
                    };
                    let calls = of("tool_use").into_iter();
                    let answers = of("tool_result").into_iter();
                    (
                        calls
                            .map(|c| (c["id"].clone(), c["name"].clone()))
                            .collect(),
                        answers
                            .map(|a| (a["tool_use_id"].clone(), a["content"].clone()))
                            .collect(),
                    )
                }
                _ => {
                    let calls = list(&message["tool_calls"]).into_iter();
                    let answer = (message["role"] == "tool")
                        .then(|| (message["tool_call_id"].clone(), message["content"].clone()));
                    (
                        calls
                            .map(|c| (c["id"].clone(), c["function"]["name"].clone()))
                            .collect(),
                        answer.into_iter().collect(),
                    )
                }
            };
            let text = |value: Value| value.as_str().unwrap().to_owned();
            names.extend(calls.into_iter().map(|(id, name)| (text(id), text(name))));
            results.extend(answers.into_iter().map(|(id, content)| {
                let content = serde_json::from_str(&text(content)).unwrap();
                (names[&text(id)].clone(), content)
            }));
        }
        Self {
            briefing: serde_json::from_str(briefing).unwrap(),
            results,
        }
    }

    /// 某个工具最近一次成功的结果。
    fn data(&self, tool: &str) -> &Value {
        let mut found = self.results.iter().rev();
        let found = found.find(|(name, result)| name == tool && result["ok"] == true);
        &found.unwrap_or_else(|| panic!("{tool} 还没有成功的结果")).1["data"]
    }

    /// 最近一次调用的错误码，成功时为空。
    fn error(&self) -> &str {
        let last = self.results.last();
        last.and_then(|(_, result)| result["error"]["code"].as_str())
            .unwrap_or("")
    }

    fn candidate(&self) -> Value {
        self.data("candidates_submit")["candidateIds"][0].clone()
    }

    fn evidence(&self) -> Value {
        self.data("cache_lookup")["items"][0]["evidenceId"].clone()
    }
}

/// 一轮流式回复：一句话，再是若干调用。
fn speak(provider: Provider, round: usize, calls: Vec<Call>) -> String {
    let id = |index: usize| format!("call_{round}_{index}");
    let calls = calls.into_iter().enumerate();
    let mut events;
    match provider {
        Anthropic => {
            events = vec![
                json!({ "type": "message_start", "message": { "model": "reported-model",
                    "usage": { "input_tokens": 123, "output_tokens": 1 } } }),
                json!({ "type": "content_block_start", "index": 0,
                    "content_block": { "type": "text", "text": "" } }),
                json!({ "type": "content_block_delta", "index": 0,
                    "delta": { "type": "text_delta", "text": WORDS } }),
                json!({ "type": "content_block_stop", "index": 0 }),
            ];
            events.extend(calls.flat_map(|(index, (name, arguments))| {
                let block = index + 1;
                [
                    json!({ "type": "content_block_start", "index": block, "content_block": {
                        "type": "tool_use", "id": id(index), "name": name, "input": {} } }),
                    json!({ "type": "content_block_delta", "index": block, "delta": {
                        "type": "input_json_delta", "partial_json": arguments.to_string() } }),
                    json!({ "type": "content_block_stop", "index": block }),
                ]
            }));
        }
        _ => {
            events = vec![chunk(json!({ "content": WORDS }))];
            events.extend(calls.map(|(index, (name, arguments))| {
                call_chunk(index as u64, &id(index), name, &arguments.to_string())
            }));
        }
    }
    let stream = sse(&events) + &ending(provider, calls_tools(provider));
    http("200 OK", &stream)
}

struct Vendor {
    url: String,
    /// 收到的请求体。
    requests: Arc<Mutex<Vec<Value>>>,
}

/// 每次请求由 `answer` 决定怎么回复，它也可以趁机改动本机的状态。第一个参数是第几次请求。
fn vendor(
    provider: Provider,
    mut answer: impl FnMut(usize, &Seen) -> Say + Send + 'static,
) -> Vendor {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let requests = Arc::<Mutex<Vec<Value>>>::default();
    let log = requests.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let request = receive(&mut stream);
            let body = request.split_once("\r\n\r\n").unwrap().1;
            let body: Value = serde_json::from_str(body).unwrap();
            let seen = Seen::read(provider, &body);
            log.lock().unwrap().push(body);
            let round = log.lock().unwrap().len();
            let reply = match answer(round, &seen) {
                Say::Calls(calls) => speak(provider, round, calls),
                Say::Done => http("200 OK", &finished(provider, WORDS)),
                Say::Raw(reply) => reply,
                Say::Silent => {
                    let _ = stream.read(&mut [0]);
                    continue;
                }
            };
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    Vendor { url, requests }
}

// ---- 模型会做的动作 ----

fn cached() -> Call {
    let arguments = json!({ "source": "category", "value": "100:200:300" });
    ("cache_lookup", arguments)
}

fn submit(seen: &Seen) -> Call {
    let item = json!({ "asin": "B0TEST0001", "evidenceId": seen.evidence() });
    ("candidates_submit", json!({ "items": [item] }))
}

fn price(seen: &Seen) -> Call {
    let arguments = json!({ "candidateId": seen.candidate(), "evidenceId": seen.evidence(),
        "url": "https://detail.1688.com/offer/123.html", "moq": 10, "priceCny": "7" });
    ("price_1688_submit", arguments)
}

fn advance(to: &str) -> Call {
    ("task_progress", json!({ "to": to }))
}

/// 不经过模型，直接代它调用一次工具。
fn ask(run: &Run, (name, arguments): Call) -> std::result::Result<Value, ToolError> {
    let Value::Object(arguments) = arguments else {
        panic!("参数必须是对象")
    };
    block_on(run.host.call(name, arguments))
}

/// 前两轮提交候选并进入补价阶段，之后由 `then` 接着做。
fn after_screening(
    mut then: impl FnMut(usize, &Seen) -> Say + Send + 'static,
) -> impl FnMut(usize, &Seen) -> Say + Send + 'static {
    move |round, seen| match round {
        1 => Say::Calls(vec![cached()]),
        2 => Say::Calls(vec![submit(seen), advance("pricing")]),
        _ => then(round, seen),
    }
}

// ---- 本机 ----

/// 一个待领取的合成选品任务，AI、密钥、单价和每月上限都已备好。单价为每百万 token 输入
/// 3 美元、输出 15 美元；假厂商每次都报 123/42，合 0.000999 美元。
struct Desk {
    dir: tempfile::TempDir,
    db: Connection,
    task: String,
    runtime: JobRuntime,
    keys: Arc<MemoryStore>,
    _serial: Option<tokio::sync::MutexGuard<'static, ()>>,
}

fn set_cap(dir: &Path, cap: Option<&str>) {
    let policy = Policy {
        monthly_cap: cap.map(Into::into),
        revision: usage(dir).unwrap().policy.revision,
    };
    save_policy(dir, policy).unwrap();
}

/// 让正在持有的租约过期。
fn expire(db: &Connection) {
    let sql = "UPDATE ops_task_runs SET updated_at='2026-01-01T00:00:00.000Z'
        WHERE outcome='running'";
    assert_eq!(db.execute(sql, []).unwrap(), 1);
}

/// 把「含液体」列为这一级的风险，返回参数编号。给出编号时改写它的第一版。
fn rank_liquid(db: &mut Connection, level: &str, saved: Option<String>) -> String {
    let mut levels = json!({ "P0": [], "P1": [], "P2": [], "P3": [] });
    levels[level] = json!(["liquid_paste_powder"]);
    let input = params::ParamInput {
        version: if saved.is_some() { 2 } else { 1 },
        id: saved,
        table: "screen_rule".into(),
        key: "risk_levels".into(),
        content: params::Content::Json(levels),
        effective_from: "2026-01-01".into(),
        effective_to: None,
        status: params::Status::Active,
        document: Some("合成样本".into()),
    };
    let saved = params::save(db, &Actor::local_human(), input);
    saved.unwrap().id
}

/// 停用内置 Agent。
fn disable(dir: &Path) {
    let local = store::open(dir).unwrap();
    let agent = registry::builtin(&local).unwrap();
    store::set_status(&local, &agent.id, AgentStatus::Disabled).unwrap();
}

/// 负责人在看板上操作这个任务。
fn act(dir: &Path, task: &str, action: Action) {
    let mut db = storage::open(dir.into()).unwrap();
    let action = TaskAction {
        id: task.into(),
        version: tasks::get(&db, task).unwrap().version,
        action,
    };
    tasks::act(&mut db, &Actor::local_human(), action).unwrap();
}

impl Desk {
    fn new() -> Self {
        let serial = storage::TEST_DATA_GATE.blocking_lock();
        let dir = tempfile::tempdir().unwrap();
        let mut db = storage::open(dir.path().into()).unwrap();
        let task = selection::seed(&mut db);
        for provider in [Anthropic, Deepseek] {
            let price = PriceInput {
                provider,
                model: MODEL.into(),
                input: "3".into(),
                output: "15".into(),
                effective_from: "2020-01-01".into(),
            };
            save_price(dir.path(), price).unwrap();
        }
        Self::equip(dir, db, task, Some(serial))
    }

    /// 另一个独立的数据目录，业务库的内容完全相同。
    fn twin(&self) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("tradequill.sqlite3");
        let copy = copy.to_str().unwrap();
        self.db.execute("VACUUM INTO ?1", [copy]).unwrap();
        let db = storage::open(dir.path().into()).unwrap();
        Self::equip(dir, db, self.task.clone(), None)
    }

    fn equip(
        dir: tempfile::TempDir,
        db: Connection,
        task: String,
        _serial: Option<tokio::sync::MutexGuard<'static, ()>>,
    ) -> Self {
        let keys = MemoryStore::default();
        for provider in [Anthropic, Deepseek] {
            set_credential(&keys, provider, "sk-synthetic").unwrap();
        }
        let settings = AiSettings {
            enabled: true,
            provider: Deepseek,
            model: MODEL.into(),
        };
        save_settings(dir.path(), settings).unwrap();
        set_cap(dir.path(), Some("5"));
        Self {
            dir,
            db,
            task,
            runtime: JobRuntime::default(),
            keys: Arc::new(keys),
            _serial,
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn local(&self) -> Connection {
        store::open(self.path()).unwrap()
    }

    /// 本机数据被独占时执行 `work`，这时读写都会失败。备份、加载数据库和恢复备份都会独占。
    fn while_exclusive<T>(&self, work: impl FnOnce() -> T) -> T {
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("sample.zip");
        // 备份要等现有的读取结束，但从它开始等待起，新的读取都会被拒绝。
        let reading = storage::shared_access().unwrap();
        let dir = self.path().to_owned();
        let backup = thread::spawn(move || storage::backup::create_backup(&dir, &target));
        while storage::shared_access().is_ok() {
            thread::yield_now();
        }
        let done = work();
        drop(reading);
        backup.join().unwrap().unwrap();
        done
    }

    /// 启用卖家精灵联网，但本月次数已经用完：缓存照常命中，没有缓存的查询一律被拒绝。
    /// 平台工具用的是系统钥匙串和真实地址，所以先核对额度确实用完，测试才不会联网。
    fn enable_source(&self) {
        let local = self.local();
        let policy = "UPDATE source_policy SET enabled=1,daily_limit=1,monthly_limit=1";
        local.execute(policy, []).unwrap();
        let spent = "INSERT INTO source_requests(agent_id,usage_hash,task_hash,query_hash,tool,
                started_at,local_date,estimated_units,charged_units)
            VALUES(?1,'-','-','-','asin_list','2026-01-01T00:00:00Z',?2,1,1)";
        let agent = registry::builtin(&local).unwrap().id;
        let today = Local::now().date_naive().to_string();
        local.execute(spent, [agent, today]).unwrap();
        let usage = budget::usage(&local, Utc::now()).unwrap();
        assert_eq!((usage.today, usage.used), (1, 1));
    }

    fn input(&self) -> TaskInput {
        TaskInput {
            task_id: self.task.clone(),
            allow_source: false,
            notes: NOTES.into(),
        }
    }

    fn start(&self, provider: Provider, url: &str, input: TaskInput) -> Result<(AgentJob, Run)> {
        self.start_with(&self.runtime, provider, MODEL, url, input)
    }

    fn start_with(
        &self,
        runtime: &JobRuntime,
        provider: Provider,
        model: &str,
        url: &str,
        input: TaskInput,
    ) -> Result<(AgentJob, Run)> {
        let (keys, endpoint) = (self.keys.clone(), url.to_owned());
        let choice = ModelChoice {
            provider,
            model: model.into(),
        };
        let prepare = move |dir: &Path, id: &str| {
            let plan = plan(dir, &*keys, choice, JobKind::Task, id)?;
            Ok(TestPlan { endpoint, ..plan })
        };
        block_on(start(runtime, self.path().into(), input, prepare))
    }

    /// 从开始跑到结束，返回结束后的记录和收到的请求。
    fn run(
        &self,
        provider: Provider,
        input: TaskInput,
        answer: impl FnMut(usize, &Seen) -> Say + Send + 'static,
    ) -> Done {
        let vendor = vendor(provider, answer);
        let (_, run) = self.start(provider, &vendor.url, input).unwrap();
        block_on(run.execute());
        let requests = vendor.requests.lock().unwrap().clone();
        Done {
            job: self.latest(),
            requests,
        }
    }

    /// 界面读到的状态。
    fn jobs(&self) -> Value {
        let tasks = [self.task.clone()];
        json!(list(&self.runtime, self.path(), &tasks).unwrap())
    }

    /// 已经结束的最近一次运行。
    fn latest(&self) -> Value {
        let mut jobs = self.jobs();
        assert_eq!(jobs["running"], Value::Null);
        assert!(self.runtime.active().is_none());
        jobs["latest"][0].take()
    }

    fn task(&self) -> tasks::Task {
        tasks::get(&self.db, &self.task).unwrap()
    }

    /// 每次领取的结果和说明，如 `failed 租约已过期`。
    fn runs(&self) -> Vec<String> {
        let runs = tasks::list_runs(&self.db, &self.task).unwrap().into_iter();
        let line = |run: tasks::TaskRun| {
            let error = run.error.map(|error| format!(" {error}"));
            format!("{}{}", run.outcome, error.unwrap_or_default())
        };
        runs.map(line).collect()
    }

    /// 另一个 Agent 现在能不能领取。
    fn claim_elsewhere(&mut self) -> std::result::Result<Value, ToolError> {
        let caller = Caller {
            id: "another-agent".into(),
            unique_name: None,
            can_submit: true,
        };
        let tool = TOOLS.iter().find(|tool| tool.name == "task_claim").unwrap();
        tool.call(&mut self.db, &caller, json!({ "taskId": self.task }))
    }

    /// 已经放回：没有异常，说明里有停止原因，其他 Agent 可以立即领取。
    #[track_caller]
    fn assert_put_back(&mut self, reason: &str) {
        let task = self.task();
        assert_eq!((task.hold, task.exception), (None, None));
        let note = format!("failed 内置 Agent 后台任务已停止：{reason}");
        assert_eq!(self.runs(), [note]);
        self.claim_elsewhere().unwrap();
    }

    /// 内置 Agent 的全部审计，按发生的顺序，如 `rules_get ok`。
    fn audit(&self) -> Vec<String> {
        let line = |row: AuditRecord| {
            assert_eq!(row.agent_name.as_deref(), Some("内置 Agent"));
            let reason = row.reason.map(|reason| format!(" {reason}"));
            let result = row.result.as_str();
            format!("{} {result}{}", row.tool, reason.unwrap_or_default())
        };
        let rows = store::recent_audit(&self.local(), 99).unwrap();
        rows.into_iter().rev().map(line).collect()
    }
}

/// 手动验收用的真实模型，写成 `厂商/模型=输入单价/输出单价`。登记单价，每月上限设为 2 美元。
fn real_model(desk: &Desk, model: &str) -> ModelChoice {
    let (model, prices) = model.split_once('=').expect("厂商/模型=输入单价/输出单价");
    let (provider, model) = model.split_once('/').expect("厂商/模型");
    let (input, output) = prices.split_once('/').expect("输入单价/输出单价");
    let provider: Provider = serde_json::from_value(json!(provider)).unwrap();
    let price = PriceInput {
        provider,
        model: model.into(),
        input: input.into(),
        output: output.into(),
        effective_from: "2020-01-01".into(),
    };
    save_price(desk.path(), price).unwrap();
    set_cap(desk.path(), Some("2"));
    ModelChoice {
        provider,
        model: model.into(),
    }
}

struct Done {
    job: Value,
    requests: Vec<Value>,
}

impl Done {
    /// 结束状态和原因，如 `failed ROUND_LIMIT`。
    fn end(&self) -> String {
        let text = |name: &str| self.job[name].as_str().unwrap_or("-").to_owned();
        format!("{} {}", text("status"), text("errorCode"))
    }
}

/// 数据目录里所有文件的内容。
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push((path.clone(), std::fs::read(path).unwrap()));
        }
    }
    found
}
