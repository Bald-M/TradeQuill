//! 每一种结束：状态、原因、发了几次请求，以及任务有没有放回。

use super::*;

/// 没有做完就停下。任务已放回，其他 Agent 可以立即领取。
#[track_caller]
fn stops(
    mut desk: Desk,
    provider: Provider,
    (end, requests): (&str, usize),
    answer: impl FnMut(usize, &Seen) -> Say + Send + 'static,
) -> Value {
    let done = desk.run(provider, desk.input(), answer);
    assert_eq!((done.end().as_str(), done.requests.len()), (end, requests));
    assert!(done.job["finishedAt"].is_string() && done.job["stage"].is_null());
    desk.assert_put_back(end.split(' ').nth(1).unwrap());
    done.job
}

fn rules() -> Say {
    Say::Calls(vec![("rules_get", json!({}))])
}

/// 做一次改动，之后照常回复。
fn first(
    mut change: impl FnMut() + Send + 'static,
    then: fn() -> Say,
) -> impl FnMut(usize, &Seen) -> Say + Send + 'static {
    move |round, _| {
        if round == 1 {
            change();
        }
        then()
    }
}

#[test]
fn a_model_that_never_finishes_stops_after_sixty_rounds() {
    let job = stops(Desk::new(), Deepseek, ("failed ROUND_LIMIT", 60), |_, _| {
        rules()
    });
    assert_eq!(
        (&job["rounds"], &job["lastTool"]),
        (&json!(60), &json!("rules_get"))
    );
    assert_eq!(job["costUsd"], "0.05994");
}

#[test]
fn a_model_that_does_not_answer_in_time_is_stopped() {
    let mut desk = Desk::new();
    let vendor = vendor(Deepseek, |_, _| Say::Silent);
    let (_, mut run) = desk.start(Deepseek, &vendor.url, desk.input()).unwrap();
    assert_eq!(run.limit, Duration::from_secs(45 * 60));
    run.limit = Duration::from_millis(300);
    block_on(run.execute());
    let job = desk.latest();
    assert_eq!(
        (&job["status"], &job["errorCode"]),
        (&json!("failed"), &json!("TIME_LIMIT"))
    );
    // 请求已经发出，没有收到用量，费用不能当作 0。
    assert_eq!((&job["rounds"], &job["costUsd"]), (&json!(0), &Value::Null));
    desk.assert_put_back("TIME_LIMIT");
}

#[test]
fn vendor_errors_refusals_and_cut_off_output_have_their_own_reasons() {
    let raw = |stream: String| move |_: usize, _: &Seen| Say::Raw(http("200 OK", &stream));
    let error = |_: usize, _: &Seen| Say::Raw(http("500 Internal Server Error", "{}"));
    let job = stops(Desk::new(), Anthropic, ("failed PROVIDER_ERROR", 1), error);
    assert_eq!(job["rounds"], 0);
    for (provider, refused, cut) in [
        (Anthropic, "refusal", "max_tokens"),
        (Deepseek, "content_filter", "length"),
    ] {
        let end = ("failed REFUSED", 1);
        stops(Desk::new(), provider, end, raw(ending(provider, refused)));
        let end = ("failed OUTPUT_LIMIT", 1);
        stops(Desk::new(), provider, end, raw(ending(provider, cut)));
    }
}

#[test]
fn a_model_that_stops_without_submitting_or_repeats_a_mistake_is_not_a_success() {
    let end = ("failed NO_SUBMISSION", 1);
    stops(Desk::new(), Anthropic, end, |_, _| Say::Done);
    // 不能跳过步骤，连续三轮同样的错误就停。
    let end = ("failed TOOL_FAILED", 3);
    stops(Desk::new(), Deepseek, end, |_, _| {
        Say::Calls(vec![advance("reporting")])
    });
}

#[test]
fn a_failed_local_write_stops_the_job_at_the_first_failure() {
    let desk = Desk::new();
    let full = "CREATE TRIGGER full BEFORE INSERT ON ops_candidates
        BEGIN SELECT RAISE(ABORT,'full'); END";
    desk.db.execute(full, []).unwrap();
    let end = ("failed STORAGE_FAILED", 2);
    stops(desk, Deepseek, end, |round, seen| match round {
        1 => Say::Calls(vec![cached()]),
        _ => Say::Calls(vec![submit(seen), advance("pricing")]),
    });
}

#[test]
fn a_change_to_the_cap_or_the_price_stops_the_next_request() {
    let desk = Desk::new();
    let dir = desk.path().to_owned();
    let lower = first(move || set_cap(&dir, Some("0.01")), rules);
    let job = stops(desk, Deepseek, ("failed MODEL_BUDGET_EXCEEDED", 1), lower);
    // 没有获准发送的请求不算轮数，也不算费用。
    assert_eq!(
        (&job["rounds"], &job["costUsd"]),
        (&json!(1), &json!("0.000999"))
    );

    let desk = Desk::new();
    let dir = desk.path().to_owned();
    let remove = first(move || set_cap(&dir, None), rules);
    stops(desk, Deepseek, ("failed MODEL_CAP_REQUIRED", 1), remove);

    let desk = Desk::new();
    let dir = desk.path().to_owned();
    let void = move || {
        let sql = "UPDATE ops_params SET status='voided' WHERE table_name='model.price'";
        let db = storage::open(dir.clone()).unwrap();
        assert_eq!(db.execute(sql, []).unwrap(), 2);
    };
    let end = ("failed MODEL_PRICE_MISSING", 1);
    stops(desk, Deepseek, end, first(void, rules));
}

#[test]
fn an_unreadable_ledger_stops_the_job_and_the_result_is_saved_once_it_is_back() {
    let desk = Desk::new();
    let dir = desk.path().to_owned();
    let version = store::SCHEMA_VERSION;
    let lock_out = move || {
        let local = store::open(&dir).unwrap();
        local.pragma_update(None, "user_version", 99).unwrap();
        // 收尾要写的也是这个库，过一会恢复正常。
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1500));
            local.pragma_update(None, "user_version", version).unwrap();
        });
    };
    let done = || Say::Calls(vec![("no_such_tool", json!({}))]);
    let end = ("failed MODEL_USAGE_UNAVAILABLE", 1);
    stops(desk, Deepseek, end, first(lock_out, done));
}

#[test]
fn stopping_while_the_model_is_answering_puts_the_task_back() {
    let desk = Desk::new();
    let (runtime, dir) = (desk.runtime.clone(), desk.path().to_owned());
    let press_stop = move || {
        let running = list(&runtime, &dir, &[]).unwrap().running.unwrap();
        // 别的编号不影响正在运行的这次。
        stop(&runtime, &dir, "SAMPLE-1").unwrap();
        stop(&runtime, &dir, &running.record.id).unwrap();
        // 之后再改设置，原因仍是先发生的那个。
        runtime.cancel();
    };
    let end = ("cancelled STOPPED", 1);
    let job = stops(desk, Deepseek, end, first(press_stop, || Say::Silent));
    assert_eq!(job["costUsd"], Value::Null);

    let desk = Desk::new();
    let runtime = desk.runtime.clone();
    let end = ("cancelled SETTINGS_CHANGED", 1);
    let change = first(move || runtime.cancel(), || Say::Silent);
    stops(desk, Anthropic, end, change);
}

#[test]
fn a_change_made_before_the_first_request_stops_it_from_being_sent() {
    let mut desk = Desk::new();
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let (job, run) = desk.start(Deepseek, &vendor.url, desk.input()).unwrap();
    desk.runtime.cancel();
    block_on(run.execute());
    let id = &job.record.id;
    // 已经结束的，再停一次也算成功。
    stop(&desk.runtime, desk.path(), id).unwrap();
    assert!(vendor.requests.lock().unwrap().is_empty());
    let job = desk.latest();
    assert_eq!(job["errorCode"], "SETTINGS_CHANGED");
    assert_eq!(job["costUsd"], "0");
    assert_eq!(job["released"], true);
    desk.assert_put_back("SETTINGS_CHANGED");
}

#[test]
fn re_enabling_in_another_window_cannot_revive_the_old_job() {
    let desk = Desk::new();
    let dir = desk.path().to_owned();
    let toggle = move || {
        disable(&dir);
        let local = store::open(&dir).unwrap();
        let id = registry::builtin(&local).unwrap().id;
        store::set_status(&local, &id, AgentStatus::Active).unwrap();
    };
    let done = desk.run(
        Deepseek,
        desk.input(),
        first(toggle, || Say::Calls(vec![cached()])),
    );
    assert_eq!(done.end(), "cancelled AGENT_DISABLED");
    assert_eq!(done.requests.len(), 1);
    assert_eq!(
        desk.audit(),
        ["task_claim ok", "cache_lookup denied AGENT_DISABLED"]
    );
}

#[test]
fn disabling_the_built_in_agent_stops_the_job_before_the_next_call() {
    // 模型正在回复时停用：它要求的调用不执行。
    let desk = Desk::new();
    let dir = desk.path().to_owned();
    let calls = || Say::Calls(vec![cached(), ("rules_get", json!({}))]);
    let done = desk.run(Deepseek, desk.input(), first(move || disable(&dir), calls));
    assert_eq!(done.end(), "cancelled AGENT_DISABLED");
    assert_eq!(done.requests.len(), 1);
    assert_eq!(
        desk.audit(),
        ["task_claim ok", "cache_lookup denied AGENT_DISABLED"]
    );
    let mut desk = desk;
    desk.assert_put_back("AGENT_DISABLED");

    // 两轮之间停用：不再请求模型。
    let mut desk = {
        drop(desk);
        Desk::new()
    };
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let (_, run) = desk.start(Deepseek, &vendor.url, desk.input()).unwrap();
    disable(desk.path());
    block_on(run.execute());
    assert!(vendor.requests.lock().unwrap().is_empty());
    assert_eq!(desk.latest()["errorCode"], "AGENT_DISABLED");
    desk.assert_put_back("AGENT_DISABLED");
}

#[test]
fn an_exception_reported_by_the_model_leaves_the_task_on_hold() {
    let mut desk = Desk::new();
    let done = desk.run(Anthropic, desk.input(), |_, _| {
        let fail = json!({ "reason": "dataMissing", "note": "缺少合成样品的重量" });
        // 上报之后，同一轮剩下的调用也不执行。
        Say::Calls(vec![("task_fail", fail), cached()])
    });
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("failed TASK_FAILED", 1)
    );
    assert_eq!(desk.audit(), ["task_claim ok", "task_fail ok"]);
    let task = desk.task();
    let exception = Some(ExceptionKind::DataMissing);
    assert_eq!(
        (task.hold, task.exception),
        (Some(Hold::Exception), exception)
    );
    assert_eq!(desk.runs(), ["failed 缺少合成样品的重量"]);
    assert_eq!(desk.claim_elsewhere().unwrap_err().code, "no_task");
}

#[test]
fn an_exception_raised_by_the_platform_has_the_same_reason() {
    let desk = Desk::new();
    desk.enable_source();
    let input = TaskInput {
        allow_source: true,
        ..desk.input()
    };
    let done = desk.run(Deepseek, input, |_, _| {
        // 没有缓存的查询。
        let arguments = json!({ "marketplace": "US", "asin": "B0TEST0009" });
        let query = json!({ "tool": "asin_detail", "arguments": arguments });
        Say::Calls(vec![("source_query", query)])
    });
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("failed TASK_FAILED", 1)
    );
    let refused = "source_query error quota_exhausted";
    assert_eq!(desk.audit(), ["task_claim ok", refused]);
    assert_eq!(desk.task().exception, Some(ExceptionKind::QuotaExhausted));
}

#[test]
fn a_task_taken_away_by_a_person_is_left_as_they_set_it() {
    let assign = Action::Assign {
        assignee: None,
        agent: Some("another-agent".into()),
    };
    for (action, hold) in [
        (Action::Pause, Some(Hold::Paused)),
        (Action::Cancel, Some(Hold::Cancelled)),
        (Action::Rerun, None),
        (assign, None),
    ] {
        let desk = Desk::new();
        let (dir, task) = (desk.path().to_owned(), desk.task.clone());
        let mut action = Some(action);
        let change = move || act(&dir, &task, action.take().unwrap());
        let calls = || Say::Calls(vec![cached()]);
        let usage = || {
            desk.db
                .query_row("SELECT count(*) FROM ops_usage", [], |row| {
                    row.get::<_, u32>(0)
                })
                .unwrap()
        };
        let before = usage();
        let done = desk.run(Deepseek, desk.input(), first(change, calls));
        assert_eq!(usage(), before, "失租后不能留下新的缓存用量");
        // 任务不在手里了，不再花钱请求模型。
        assert_eq!(
            (done.end().as_str(), done.requests.len()),
            ("failed LEASE_LOST", 1)
        );
        let task = desk.task();
        assert_eq!((task.hold, task.exception), (hold, None));
        assert!(!desk.runs()[0].contains("后台任务"), "{:?}", desk.runs());
    }

    // 请求失败的同时被人暂停：任务不是这次运行放回的，不能写成厂商错误。
    let desk = Desk::new();
    let (dir, task) = (desk.path().to_owned(), desk.task.clone());
    let pause = move || act(&dir, &task, Action::Pause);
    let fails = || Say::Raw(http("500 Internal Server Error", "{}"));
    let done = desk.run(Deepseek, desk.input(), first(pause, fails));
    assert_eq!(done.end(), "failed LEASE_LOST");
    assert_eq!(desk.task().hold, Some(Hold::Paused));
}

#[test]
fn a_lease_that_ran_out_while_the_computer_slept_is_reported_as_lost() {
    let mut desk = Desk::new();
    let dir = desk.path().to_owned();
    let sleep = move || expire(&storage::open(dir.clone()).unwrap());
    let calls = || Say::Calls(vec![("task_progress", json!({}))]);
    let done = desk.run(Deepseek, desk.input(), first(sleep, calls));
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("failed LEASE_LOST", 1)
    );
    desk.claim_elsewhere().unwrap();
}

#[test]
fn a_missing_purchase_price_has_its_own_reason_however_the_model_reacts() {
    let without_notes = |desk: &Desk| TaskInput {
        notes: String::new(),
        ..desk.input()
    };
    type Reaction = fn(usize, &Seen) -> Say;
    let gives_up: Reaction = |_, _| Say::Done;
    let tries_once: Reaction = |round, seen| match round {
        3 => Say::Calls(vec![price(seen)]),
        _ => {
            assert_eq!(seen.error(), "price_not_in_notes");
            Say::Done
        }
    };
    let insists: Reaction = |_, seen| Say::Calls(vec![price(seen)]);
    let skips: Reaction = |_, _| Say::Calls(vec![advance("shortlisted")]);
    for (reaction, requests) in [(gives_up, 3), (tries_once, 4), (insists, 5), (skips, 5)] {
        let mut desk = Desk::new();
        let done = desk.run(Deepseek, without_notes(&desk), after_screening(reaction));
        assert_eq!(
            (done.end().as_str(), done.requests.len()),
            ("failed PRICE_MISSING", requests)
        );
        assert_eq!(desk.task().status, Stage::Pricing);
        let candidates = candidates::list(&desk.db, &desk.task).unwrap();
        let mut metrics = candidates[0].metrics.iter();
        assert!(metrics.all(|metric| metric.name != "purchase_price"));
        desk.assert_put_back("PRICE_MISSING");
    }
    // 价格补上以后再停下，就不是缺价格。
    let desk = Desk::new();
    let done = desk.run(
        Deepseek,
        desk.input(),
        after_screening(|round, seen| match round {
            3 => Say::Calls(vec![price(seen)]),
            _ => Say::Done,
        }),
    );
    assert_eq!(done.end(), "failed NO_SUBMISSION");
}

/// 候选带一条液体风险，级别由 [`rank_liquid`] 设定。
fn risky(seen: &Seen) -> Call {
    let (name, mut arguments) = submit(seen);
    let risk = json!({ "code": "liquid_paste_powder", "note": "需核实包装内液体" });
    arguments["items"][0]["risks"] = json!([risk]);
    (name, arguments)
}

#[test]
fn a_candidate_excluded_for_its_risk_needs_no_price() {
    // 待人判定的 P2 还没有排除，仍然缺采购价。
    for (level, reason) in [("P0", "NO_SUBMISSION"), ("P2", "PRICE_MISSING")] {
        let mut desk = Desk::new();
        rank_liquid(&mut desk.db, level, None);
        let done = desk.run(Deepseek, desk.input(), |round, seen| match round {
            1 => Say::Calls(vec![cached()]),
            2 => Say::Calls(vec![risky(seen), advance("pricing")]),
            _ => Say::Done,
        });
        assert_eq!(done.end(), format!("failed {reason}"), "{level}");
        assert_eq!(desk.task().status, Stage::Pricing);
        desk.assert_put_back(reason);
    }
}

#[test]
fn a_risk_that_needs_a_person_ends_the_job_and_the_next_one_continues_from_there() {
    let mut desk = Desk::new();
    rank_liquid(&mut desk.db, "P2", None);
    let done = desk.run(Deepseek, desk.input(), |round, seen| match round {
        1 => Say::Calls(vec![cached()]),
        2 => Say::Calls(vec![risky(seen), advance("pricing")]),
        3 => Say::Calls(vec![price(seen), advance("shortlisted")]),
        _ => {
            assert_eq!(seen.error(), "human_review_required");
            Say::Done
        }
    });
    assert_eq!(done.end(), "failed HUMAN_REVIEW_REQUIRED");
    assert_eq!(desk.task().status, Stage::Pricing);

    // 再次开始时从停下的阶段接着做。
    let next = desk.run(Deepseek, desk.input(), |_, seen| {
        assert_eq!(seen.briefing["stage"], "pricing");
        assert_eq!(seen.briefing["playbook"]["goal"], "补录合成样品的采购价");
        Say::Done
    });
    // 价格已经有了，这次停下只是没有提交。
    assert_eq!(next.end(), "failed NO_SUBMISSION");
    assert_ne!(next.job["id"], done.job["id"]);
}

/// 复制回同一份库，任务、租约和时间戳都相同。
pub(super) fn reload_same_workspace(dir: &Path) {
    let other = tempfile::tempdir().unwrap();
    let source = other.path().join("copy.sqlite3");
    let db = storage::open(dir.into()).unwrap();
    db.execute("VACUUM INTO ?1", [source.to_str().unwrap()])
        .unwrap();
    drop(db);
    storage::import_database(dir.into(), &source).unwrap();
}

#[test]
fn loading_a_copy_during_key_lookup_cannot_claim_the_restored_task() {
    let mut desk = Desk::new();
    desk.db = Connection::open_in_memory().unwrap();
    let runtime = desk.runtime.clone();
    let keys = desk.keys.clone();
    let prepare = move |dir: &Path, id: &str| {
        let choice = ModelChoice {
            provider: Deepseek,
            model: MODEL.into(),
        };
        let plan = plan(dir, &*keys, choice, JobKind::Task, id)?;
        runtime.cancel();
        reload_same_workspace(dir);
        Ok(plan)
    };
    let result = block_on(start(
        &desk.runtime,
        desk.path().into(),
        desk.input(),
        prepare,
    ));
    let db = storage::open(desk.path().into()).unwrap();
    assert!(tasks::list_runs(&db, &desk.task).unwrap().is_empty());
    assert!(result.is_err());
}

#[test]
fn a_later_active_lease_prevents_a_promise_of_immediate_reclaim() {
    let mut desk = Desk::new();
    let done = desk.run(Deepseek, desk.input(), |_, _| Say::Done);
    assert_eq!(done.job["released"], true);
    let other = desk.claim_elsewhere().unwrap();
    assert_eq!(desk.latest()["released"], false);
    assert_eq!(desk.claim_elsewhere().unwrap_err().code, "no_task");
    desk.db
        .execute(
            "UPDATE ops_task_runs SET updated_at='2000-01-01T00:00:00.000Z' WHERE uid=?1",
            [other["leaseId"].as_str().unwrap()],
        )
        .unwrap();
    assert_eq!(desk.latest()["released"], true);
    desk.claim_elsewhere().unwrap();
}

#[test]
fn finishing_a_cancelled_job_does_not_release_the_restored_lease() {
    let mut desk = Desk::new();
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let (_, run) = desk.start(Deepseek, &vendor.url, desk.input()).unwrap();
    let lease = tasks::list_runs(&desk.db, &desk.task).unwrap().remove(0);
    desk.db = Connection::open_in_memory().unwrap();
    desk.runtime.cancel();
    reload_same_workspace(desk.path());
    block_on(run.execute());
    let db = storage::open(desk.path().into()).unwrap();
    let after = tasks::list_runs(&db, &desk.task).unwrap().remove(0);
    assert_eq!(after.id, lease.id);
    assert_eq!(after.outcome, "running");
    assert_eq!(after.version, lease.version);
    assert_eq!(desk.latest()["released"], false);
    assert!(vendor.requests.lock().unwrap().is_empty());
}

#[test]
fn loading_another_database_stops_the_job_and_leaves_the_new_data_alone() {
    let mut desk = Desk::new();
    let other = tempfile::tempdir().unwrap();
    storage::open(other.path().into()).unwrap();
    let source = other.path().join("tradequill.sqlite3");
    // Windows 不能替换还开着的文件。
    desk.db = Connection::open_in_memory().unwrap();
    let (runtime, dir) = (desk.runtime.clone(), desk.path().to_owned());
    let (loaded, wait) = std::sync::mpsc::channel();
    let load = move || {
        // 与导入命令的顺序相同：先停任务，再替换数据库。
        runtime.cancel();
        let result = storage::restore::import_database(dir.clone(), &source);
        loaded.send(result).unwrap();
    };
    let vendor = vendor(Deepseek, first(load, || Say::Silent));
    let (_, run) = desk.start(Deepseek, &vendor.url, desk.input()).unwrap();
    block_on(run.execute());
    // 取消能先于导入完成。读取运行状态会核对当前库的租约，须等换库释放独占锁。
    wait.recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
    let job = desk.latest();
    assert_eq!(job["status"], "cancelled");
    assert_eq!(job["errorCode"], "SETTINGS_CHANGED");
    assert_eq!(job["released"], false);
    let db = storage::open(desk.path().into()).unwrap();
    assert!(tasks::list(&db).unwrap().is_empty());
}
