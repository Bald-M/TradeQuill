//! 开始前的条件。缺哪项返回哪项的错误码，不发送、不领取，也不留记录。

use super::*;
use crate::agents::{Client, NewAgentRow, Permission, Platform};

/// 没有开始：任务没有动，名额已经让出。返回错误码和说明。
#[track_caller]
fn refused(desk: &Desk, model: &str, input: TaskInput) -> (&'static str, String) {
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let before = (desk.task(), desk.runs());
    let started = desk.start_with(&desk.runtime, Deepseek, model, &vendor.url, input);
    let error = started.err().unwrap();
    assert!(vendor.requests.lock().unwrap().is_empty());
    assert_eq!((desk.task(), desk.runs()), before);
    assert!(desk.runtime.active().is_none());
    let count = "SELECT count(*) FROM agent_jobs";
    let jobs: u32 = desk.local().query_row(count, [], |r| r.get(0)).unwrap();
    assert_eq!(jobs, 0);
    (error.code, error.message)
}

#[track_caller]
fn missing(code: &str, change: impl FnOnce(&Desk, &mut TaskInput, &mut String)) {
    let desk = Desk::new();
    let (mut input, mut model) = (desk.input(), MODEL.to_owned());
    change(&desk, &mut input, &mut model);
    assert_eq!(refused(&desk, &model, input).0, code);
}

#[test]
fn a_missing_condition_is_reported_before_the_task_is_claimed() {
    missing("AI_DISABLED", |desk, _, _| {
        let settings = AiSettings {
            enabled: false,
            provider: Deepseek,
            model: MODEL.into(),
        };
        save_settings(desk.path(), settings).unwrap();
    });
    missing("KEY_MISSING", |desk, _, _| {
        desk.keys.delete(Deepseek.account()).unwrap();
    });
    missing("AGENT_DISABLED", |desk, _, _| disable(desk.path()));
    missing("MODEL_CAP_REQUIRED", |desk, _, _| {
        set_cap(desk.path(), None)
    });
    missing("MODEL_BUDGET_EXCEEDED", |desk, _, _| {
        set_cap(desk.path(), Some("0.01"))
    });
    missing("MODEL_PRICE_MISSING", |_, _, model| {
        *model = "unpriced".into()
    });
    missing("MODEL_INVALID", |_, _, model| model.clear());
    missing("SOURCE_NOT_ENABLED", |_, input, _| {
        input.allow_source = true
    });
    missing("NOTES_TOO_LONG", |_, input, _| {
        input.notes = "价".repeat(20_001)
    });
    missing("AGENT_UNAVAILABLE", |desk, _, _| {
        std::fs::write(desk.path().join(SETTINGS_FILE), "{").unwrap();
    });
}

#[test]
fn the_first_request_must_fit_including_the_task_input_and_playbook() {
    let desk = Desk::new();
    let choice = ModelChoice {
        provider: Deepseek,
        model: MODEL.into(),
    };
    let plan = plan(desk.path(), &*desk.keys, choice, JobKind::Task, "dry").unwrap();
    let input = desk.input();
    // 恰好够提示词、工具和补充资料，没有给任务输入和说明书留钱。
    let first = protocol::Item::User(input.notes.clone());
    let body = protocol::body(
        &plan,
        host::PROMPT,
        &host::declarations(false),
        &[first],
        true,
    );
    let micros = body.to_string().len() as u64 * 3 + body["max_tokens"].as_u64().unwrap() * 15;
    set_cap(
        desk.path(),
        Some(&format!("{}.{:06}", micros / 1_000_000, micros % 1_000_000)),
    );
    assert_eq!(refused(&desk, MODEL, input).0, "MODEL_BUDGET_EXCEEDED");
}

/// 系统钥匙串打不开。
struct Locked;

impl SecretStore for Locked {
    fn get(&self, _: &str) -> std::result::Result<Option<String>, String> {
        Err("读取系统钥匙串失败，请检查系统凭据服务后重试。".into())
    }
    fn set(&self, _: &str, _: &str) -> std::result::Result<(), String> {
        unreachable!()
    }
    fn delete(&self, _: &str) -> std::result::Result<(), String> {
        unreachable!()
    }
}

#[test]
fn an_unreadable_keychain_or_job_store_is_not_reported_as_a_missing_setting() {
    let desk = Desk::new();
    let choice = ModelChoice {
        provider: Deepseek,
        model: MODEL.into(),
    };
    let error = plan(desk.path(), &Locked, choice, JobKind::Task, "job");
    let error = error.err().unwrap();
    assert_eq!(error.code, "AGENT_UNAVAILABLE");
    assert!(error.message.contains("钥匙串"), "{}", error.message);

    let local = desk.local();
    local.pragma_update(None, "user_version", 99).unwrap();
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let error = desk
        .start(Deepseek, &vendor.url, desk.input())
        .err()
        .unwrap();
    assert_eq!(error.code, "AGENT_UNAVAILABLE");
    assert!(desk.runtime.active().is_none() && desk.runs().is_empty());
    let error = list(&desk.runtime, desk.path(), &[]).err().unwrap();
    assert_eq!(error.code, "AGENT_UNAVAILABLE");
}

#[test]
fn a_task_that_cannot_be_claimed_returns_the_platforms_own_reason() {
    let assign = |agent: &str| Action::Assign {
        assignee: None,
        agent: Some(agent.into()),
    };
    let taken = ("no_task", "暂无可领取的选品任务。".to_owned());
    for action in [Action::Pause, Action::Cancel, assign("another-agent")] {
        let desk = Desk::new();
        act(desk.path(), &desk.task, action);
        assert_eq!(refused(&desk, MODEL, desk.input()), taken);
    }
    // 别的 Agent 正在做，或者任务不存在。
    let mut desk = Desk::new();
    desk.claim_elsewhere().unwrap();
    assert_eq!(refused(&desk, MODEL, desk.input()), taken);
    let input = TaskInput {
        task_id: "SAMPLE-1".into(),
        ..desk.input()
    };
    assert_eq!(refused(&desk, MODEL, input), taken);
}

#[test]
fn a_task_assigned_to_the_built_in_agent_by_name_can_be_claimed() {
    let desk = Desk::new();
    let assign = Action::Assign {
        assignee: None,
        agent: Some("内置 Agent".into()),
    };
    act(desk.path(), &desk.task, assign);
    // 有同名的外部 Agent 时分不清指派给谁，不能领取。
    let namesake = NewAgentRow {
        id: "namesake".into(),
        name: "内置 Agent".into(),
        client: Client::ClaudeCode,
        platform: Platform::Macos,
        permission: Permission::ReadSubmit,
        token_ref: "namesake".into(),
        token_hash: "hash".into(),
    };
    store::insert_agent(&desk.local(), &namesake).unwrap();
    assert_eq!(refused(&desk, MODEL, desk.input()).0, "no_task");
    let remove = "UPDATE ops_agents SET deleted=1 WHERE uid='namesake'";
    desk.local().execute(remove, []).unwrap();

    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let notes = "价".repeat(20_000);
    let input = TaskInput {
        notes,
        ..desk.input()
    };
    let (job, _) = desk.start(Deepseek, &vendor.url, input).unwrap();
    // 领取之后马上返回，还没有请求模型。
    let job = json!(job);
    let runs = tasks::list_runs(&desk.db, &desk.task).unwrap();
    let agent = registry::builtin(&desk.local()).unwrap().id;
    assert_eq!(runs[0].runner, format!("agent:{agent}"));
    assert_eq!(
        job,
        json!({ "id": job["id"], "kind": "task", "taskId": desk.task, "provider": "deepseek",
            "model": MODEL, "status": "running", "stage": "screening", "rounds": 0,
            "lastTool": "task_claim", "costUsd": "0", "errorCode": null,
            "startedAt": job["startedAt"], "finishedAt": null, "records": [], "released": false })
    );
    assert!(vendor.requests.lock().unwrap().is_empty());
}

#[test]
fn only_one_job_runs_at_a_time_even_across_processes() {
    let desk = Desk::new();
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let (job, run) = desk.start(Deepseek, &vendor.url, desk.input()).unwrap();
    let id = &job.record.id;
    // 另一个进程有自己的内存，靠文件锁得知。
    let elsewhere = JobRuntime::default();
    for runtime in [&desk.runtime, &elsewhere] {
        let input = desk.input();
        let started = desk.start_with(runtime, Deepseek, MODEL, &vendor.url, input);
        assert_eq!(started.err().unwrap().code, "JOB_RUNNING");
    }
    let error = stop(&elsewhere, desk.path(), id).unwrap_err();
    assert_eq!(error.code, "JOB_RUNNING");
    // 另一个进程启动时，不能把正在运行的改成中断。
    jobs::recover(desk.path()).unwrap();
    assert_eq!(desk.jobs()["running"]["id"], **id);

    block_on(run.execute());
    assert_eq!(desk.latest()["status"], "failed");
    let started = desk.start_with(&elsewhere, Deepseek, MODEL, &vendor.url, desk.input());
    assert!(started.is_ok());
}

#[test]
fn a_job_cut_off_by_quitting_is_marked_interrupted_on_the_next_launch() {
    let mut desk = Desk::new();
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let (_, run) = desk.start(Deepseek, &vendor.url, desk.input()).unwrap();
    // 进程消失：没有收尾，文件锁由操作系统释放。
    drop(run);
    assert_eq!(desk.jobs()["running"]["status"], "running");
    jobs::recover(desk.path()).unwrap();
    let job = desk.latest();
    assert_eq!(job["status"], "interrupted");
    for field in ["errorCode", "finishedAt", "stage"] {
        assert_eq!(job[field], Value::Null, "{field}");
    }
    // 任务还占着，租约到期后才能重新领取。
    assert_eq!(desk.claim_elsewhere().unwrap_err().code, "no_task");
    expire(&desk.db);
    desk.claim_elsewhere().unwrap();
}

#[test]
fn stopping_a_job_that_no_process_is_running_clears_it() {
    let desk = Desk::new();
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let (job, run) = desk.start(Deepseek, &vendor.url, desk.input()).unwrap();
    // 结果没能写下来，例如磁盘已满：名额让出了，记录还写着运行中。
    drop(run);
    assert_eq!(desk.jobs()["running"]["status"], "running");
    stop(&desk.runtime, desk.path(), &job.record.id).unwrap();
    assert_eq!(desk.latest()["status"], "interrupted");
}

#[test]
fn reading_progress_does_not_hold_up_a_start() {
    let desk = Desk::new();
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let (_, run) = desk.start(Deepseek, &vendor.url, desk.input()).unwrap();
    // 上次退出时留下的记录，开始时要改成中断。
    drop(run);
    let mut local = desk.local();
    let reading = local.transaction().unwrap();
    let record = jobs::running(&reading).unwrap().unwrap();
    let left = record.id.clone();
    let (runtime, dir) = (desk.runtime.clone(), desk.path().to_owned());
    let starting = thread::spawn(move || runtime.begin(&dir).map(|_| ()));
    // 等到开始的一方在等这次读取结束。读取的一方不能反过来等它。
    thread::sleep(Duration::from_millis(500));
    view(&desk.runtime, &reading, record).unwrap();
    drop(reading);
    starting.join().unwrap().unwrap();
    let left = jobs::get(&desk.local(), &left).unwrap().unwrap();
    assert_eq!(left.status, JobStatus::Interrupted);
}

#[test]
fn a_job_that_cannot_be_recorded_puts_the_task_back_without_running() {
    let mut desk = Desk::new();
    let full = "CREATE TRIGGER full BEFORE INSERT ON agent_jobs
        BEGIN SELECT RAISE(ABORT,'full'); END";
    desk.local().execute(full, []).unwrap();
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let started = desk.start(Deepseek, &vendor.url, desk.input());
    assert_eq!(started.err().unwrap().code, "AGENT_UNAVAILABLE");
    assert!(vendor.requests.lock().unwrap().is_empty());
    assert!(desk.runtime.active().is_none());
    assert_eq!(desk.runs(), ["failed 后台任务没有开始"]);
    assert_eq!(desk.task().exception, None);
    desk.claim_elsewhere().unwrap();
}

#[test]
fn a_failed_initial_progress_write_leaves_no_running_job() {
    let desk = Desk::new();
    desk.local()
        .execute(
            "CREATE TRIGGER full BEFORE UPDATE OF last_tool ON agent_jobs
         BEGIN SELECT RAISE(ABORT,'full'); END",
            [],
        )
        .unwrap();
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let started = desk.start(Deepseek, &vendor.url, desk.input());
    assert_eq!(started.err().unwrap().code, "AGENT_UNAVAILABLE");
    assert!(vendor.requests.lock().unwrap().is_empty());
    assert!(jobs::running(&desk.local()).unwrap().is_none());
    assert_eq!(desk.runs(), ["failed 后台任务没有开始"]);
}

#[test]
fn asking_about_too_many_tasks_at_once_is_refused() {
    let desk = Desk::new();
    let ask = |count| list(&desk.runtime, desk.path(), &vec![String::new(); count]);
    assert!(ask(10_000).is_ok());
    assert_eq!(ask(10_001).err().unwrap().code, "TOO_MANY_TASKS");
}
