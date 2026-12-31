//! 后台任务的运行记录：写入、进度、结束、每个任务最近一次，以及重启后的中断。

use super::*;
use crate::agents::jobs::{self, JobRecord, NewJob};

fn started(db: &Connection, id: &str, task: Option<&str>) {
    let agent = registry::builtin(db).unwrap().id;
    let kind = match task {
        Some(_) => JobKind::Task,
        None => JobKind::Quote,
    };
    let job = NewJob {
        id,
        agent_id: &agent,
        kind,
        task_id: task,
        lease_id: task.map(|_| "lease"),
        provider: "deepseek",
        model: "sample-model",
    };
    jobs::insert(db, &job).unwrap();
}

fn read(db: &Connection, id: &str) -> JobRecord {
    jobs::get(db, id).unwrap().unwrap()
}

#[test]
fn a_run_is_recorded_from_start_to_end_and_an_ended_one_does_not_change() {
    let dir = tempfile::tempdir().unwrap();
    let db = store::open(dir.path()).unwrap();
    assert_eq!(jobs::get(&db, "missing").unwrap(), None);
    assert_eq!(jobs::running(&db).unwrap(), None);
    started(&db, "job-1", Some("task-1"));
    let job = read(&db, "job-1");
    assert_eq!(jobs::running(&db).unwrap(), Some(job.clone()));
    let started_at = job.started_at.clone();
    assert!(started_at.ends_with('Z'));
    // 字段名和取值就是界面读到的。
    assert_eq!(
        json!(job),
        json!({"id":"job-1","kind":"task","taskId":"task-1","provider":"deepseek",
            "model":"sample-model","status":"running","rounds":0,"lastTool":null,
            "errorCode":null,"startedAt":started_at,"finishedAt":null,"records":[]})
    );

    jobs::set_rounds(&db, "job-1", 2).unwrap();
    jobs::set_tool(&db, "job-1", "rules_get").unwrap();
    let job = read(&db, "job-1");
    assert_eq!(
        (job.rounds, job.last_tool.as_deref()),
        (2, Some("rules_get"))
    );

    jobs::finish(&db, "job-1", JobStatus::Failed, Some("ROUND_LIMIT"), 3).unwrap();
    let ended = read(&db, "job-1");
    assert_eq!((ended.status, ended.rounds), (JobStatus::Failed, 3));
    assert_eq!(ended.error_code.as_deref(), Some("ROUND_LIMIT"));
    assert!(ended.finished_at.as_ref().unwrap() >= &started_at);
    jobs::finish(&db, "job-1", JobStatus::Succeeded, None, 9).unwrap();
    assert_eq!(read(&db, "job-1"), ended);
    assert_eq!(jobs::running(&db).unwrap(), None);
}

#[test]
fn the_records_written_by_a_quote_are_kept_until_the_run_ends() {
    let dir = tempfile::tempdir().unwrap();
    let db = store::open(dir.path()).unwrap();
    started(&db, "job-1", None);
    let written = json!([{ "id": "SAMPLE-1", "version": 1 }]);
    jobs::set_records(&db, "job-1", &written).unwrap();
    assert_eq!(read(&db, "job-1").records, written);
    jobs::finish(&db, "job-1", JobStatus::Succeeded, None, 1).unwrap();
    // 已经结束的不再改。
    jobs::set_records(&db, "job-1", &json!([])).unwrap();
    assert_eq!(read(&db, "job-1").records, written);
}

#[test]
fn the_latest_run_of_each_requested_task_and_the_latest_quote_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let db = store::open(dir.path()).unwrap();
    let latest = |tasks: &[&str]| -> Vec<String> {
        let tasks: Vec<_> = tasks.iter().map(|task| task.to_string()).collect();
        let rows = jobs::latest(&db, &tasks).unwrap();
        rows.into_iter().map(|job| job.id).collect()
    };
    assert!(latest(&[]).is_empty() && latest(&["a"]).is_empty());
    for (id, task) in [("1", "a"), ("2", "b"), ("3", "a"), ("4", "c")] {
        started(&db, id, Some(task));
        jobs::finish(&db, id, JobStatus::Succeeded, None, 1).unwrap();
    }
    assert_eq!(latest(&["a", "b", "missing"]), ["3", "2"]);
    for id in ["5", "6"] {
        started(&db, id, None);
        jobs::finish(&db, id, JobStatus::Failed, Some("PROVIDER_ERROR"), 1).unwrap();
    }
    assert_eq!(latest(&["b"]), ["6", "2"]);
    assert_eq!(latest(&[]), ["6"]);
}

#[test]
fn a_run_left_by_an_exit_becomes_interrupted_unless_another_process_still_runs_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = store::open(dir.path()).unwrap();
    started(&db, "ended", Some("a"));
    jobs::finish(&db, "ended", JobStatus::Cancelled, Some("STOPPED"), 1).unwrap();
    let ended = read(&db, "ended");
    started(&db, "left", Some("a"));
    jobs::set_rounds(&db, "left", 4).unwrap();

    // 另一个进程持有锁：任务还在它那里运行。
    let other = jobs::try_lock(dir.path()).unwrap().unwrap();
    assert!(jobs::try_lock(dir.path()).unwrap().is_none());
    jobs::recover(dir.path()).unwrap();
    assert_eq!(read(&db, "left").status, JobStatus::Running);
    drop(other);

    jobs::recover(dir.path()).unwrap();
    let left = read(&db, "left");
    assert_eq!((left.status, left.rounds), (JobStatus::Interrupted, 4));
    // 不知道退出的准确时间，也没有原因码。
    assert_eq!((left.finished_at, left.error_code), (None, None));
    assert_eq!(read(&db, "ended"), ended);
    // 恢复之后锁已放开，可以开始新的。
    assert!(jobs::try_lock(dir.path()).unwrap().is_some());
}
