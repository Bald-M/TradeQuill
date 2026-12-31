use amazon_core::{Breakdown, BreakdownLine, Calculation, ParamKey, ParamRef, ParamSnapshot};
use rusqlite::{Connection, TransactionBehavior};
use serde_json::json;

use crate::candidates::{MetricInput, NewCandidate, Provenance};
use crate::evidence::{NewEvidence, NewUsage};
use crate::params::{Content, ParamInput, Status};
use crate::suggestions::{Basis, Decision, DecisionInput, NewSuggestion};
use crate::tasks::{Action, ExceptionKind, Hold, Module, NewTask, Source, Stage, TaskAction};
use crate::*;

fn db() -> Connection {
    test_database(false)
}

fn test_database(rates: bool) -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    migrate(&tx).unwrap();
    migrate_board(&tx).unwrap();
    if rates {
        migrate_rates(&tx).unwrap();
    }
    migrate_shortlist(&tx).unwrap();
    migrate_uids(&tx).unwrap();
    migrate_usage_runs(&tx).unwrap();
    migrate_workflow(&tx).unwrap();
    migrate_products(&tx).unwrap();
    migrate_conversations(&tx).unwrap();
    migrate_reports(&tx).unwrap();
    tx.commit().unwrap();
    conn
}

fn agent() -> Actor {
    Actor::Agent("a1".into())
}

fn human() -> Actor {
    Actor::local_human()
}

fn task(conn: &mut Connection) -> String {
    let input = NewTask {
        module: Module::Selection,
        title: "厨房小工具".into(),
        input: json!({ "source": "keyword", "value": "kitchen" }),
        assignee: None,
        agent: None,
    };
    tasks::create(conn, &human(), input).unwrap().id
}

fn new_evidence(task_id: &str) -> NewEvidence {
    NewEvidence {
        task_id: Some(task_id.into()),
        source: "sellersprite".into(),
        tool: "asin_detail".into(),
        arguments: json!({ "asin": "B0TEST" }),
        response: "{\"price\":9.9}".into(),
        device: "mac-1".into(),
        quota_used: 2,
    }
}

fn evidence(conn: &mut Connection, task_id: &str) -> String {
    evidence::record(conn, &agent(), new_evidence(task_id)).unwrap()
}

fn new_candidate(task_id: &str) -> NewCandidate {
    NewCandidate {
        task_id: task_id.into(),
        marketplace: "US".into(),
        asin: "B0TEST".into(),
        title: "样品".into(),
    }
}

fn candidate(conn: &mut Connection, task_id: &str) -> String {
    candidates::create(conn, &agent(), new_candidate(task_id)).unwrap()
}

fn metric(candidate_id: &str, value: &str, provenance: Provenance) -> MetricInput {
    MetricInput {
        candidate_id: candidate_id.into(),
        name: "price".into(),
        value: value.parse().unwrap(),
        unit: "USD".into(),
        provenance,
    }
}

fn param(id: Option<&str>, version: u32, value: &str, status: Status) -> ParamInput {
    ParamInput {
        id: id.map(Into::into),
        version,
        table: "screen_rule".into(),
        key: "monopoly_max".into(),
        content: Content::Number(value.into()),
        effective_from: "2026-01-01".into(),
        effective_to: None,
        status,
        document: Some("https://example.com".into()),
    }
}

fn calculation(params: Vec<ParamRef>) -> Calculation<String> {
    Calculation {
        result: "10.10".into(),
        breakdown: Breakdown {
            as_of: "2026-06-01".parse().unwrap(),
            lines: vec![BreakdownLine {
                item: "阈值".into(),
                value: "0.60".parse().unwrap(),
                unit: "".into(),
                params,
            }],
        },
    }
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn ops_tables(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name GLOB 'ops_*'")
        .unwrap();
    let names = stmt.query_map([], |r| r.get(0)).unwrap();
    names.collect::<Result<_, _>>().unwrap()
}

/// 走一遍全部写接口。
fn write_everything(conn: &mut Connection) {
    let task_id = task(conn);
    let assign = TaskAction {
        id: task_id.clone(),
        version: 1,
        action: Action::Assign {
            assignee: Some("甲".into()),
            agent: None,
        },
    };
    tasks::act(conn, &human(), assign).unwrap();
    let run = tasks::start_run(conn, &agent(), &task_id).unwrap();
    let evidence_id = evidence(conn, &task_id);
    let usage = NewUsage {
        task_id: Some(task_id.clone()),
        evidence_id: Some(evidence_id.clone()),
        source: "sellersprite".into(),
        tool: "asin_detail".into(),
        quota_used: 0,
        cached: true,
    };
    evidence::record_usage(conn, &agent(), usage).unwrap();
    let candidate_id = candidate(conn, &task_id);
    let from_evidence = metric(
        &candidate_id,
        "9.90",
        Provenance::Evidence(evidence_id.clone()),
    );
    candidates::set_metric(conn, &agent(), from_evidence).unwrap();
    params::save(conn, &human(), param(None, 1, "0.60", Status::Active)).unwrap();
    let snapshot = ParamSnapshot::resolve(
        &params::records(conn).unwrap(),
        "2026-06-01".parse().unwrap(),
    );
    let (_, reference) = snapshot
        .number(&ParamKey::new("screen_rule", "monopoly_max"))
        .unwrap();
    let calculation_id = params::record_calculation(
        conn,
        &Actor::Platform,
        Some(task_id.clone()),
        "test",
        &json!({ "price": "9.90" }),
        &calculation(vec![reference.clone()]),
    )
    .unwrap();
    let from_calculation = metric(
        &candidate_id,
        "10.10",
        Provenance::Calculation(calculation_id.clone()),
    );
    candidates::set_metric(conn, &Actor::Platform, from_calculation).unwrap();
    let suggestion = NewSuggestion {
        task_id: Some(task_id),
        kind: "price".into(),
        params: json!({ "price": "9.50" }),
        basis: Basis {
            evidence: vec![evidence_id.clone()],
            calculations: vec![calculation_id],
        },
    };
    let suggestion = suggestions::create(conn, &agent(), suggestion).unwrap();
    let decision = DecisionInput {
        id: suggestion.id,
        version: 1,
        decision: Decision::Modify {
            params: json!({ "price": "9.60" }),
        },
        reason: "先小步".into(),
    };
    suggestions::decide(conn, &human(), decision).unwrap();
    shortlist::load_default_rules(conn, &human(), date("2026-01-01")).unwrap();
    shortlist::set_check(conn, &agent(), &candidate_id, "essential", true, "刚需").unwrap();
    shortlist::set_check(conn, &agent(), &candidate_id, "essential", false, "改判").unwrap();
    let risk = shortlist::NewRisk {
        candidate_id: candidate_id.clone(),
        code: "liquid_paste_powder".into(),
        evidence_id: evidence_id.clone(),
        note: None,
    };
    shortlist::flag_risk(conn, &agent(), risk, date("2026-06-01")).unwrap();
    let p0 = shortlist::NewRisk {
        candidate_id: candidate_id.clone(),
        code: "baby".into(),
        evidence_id: evidence_id.clone(),
        note: None,
    };
    shortlist::flag_risk(conn, &agent(), p0, date("2026-06-01")).unwrap();
    let release = shortlist::OverrideInput {
        candidate_id: candidate_id.clone(),
        rule: "risk".into(),
        reason: "负责人确认可做".into(),
        review_key: shortlist::view(conn, &run.task_id, date("2026-06-01"))
            .unwrap()
            .rows[0]
            .rules
            .risk
            .review_key
            .clone(),
        owner_confirmed: true,
        accessory_confirmed: true,
    };
    shortlist::override_rule(conn, &human(), release, date("2026-06-01")).unwrap();
    let p2: String = conn
        .query_row(
            "SELECT uid FROM ops_candidate_risks WHERE code = 'liquid_paste_powder'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let judged = shortlist::P2DecisionInput {
        risk_id: p2,
        version: 1,
        decision: shortlist::P2Decision::NeedMoreInfo,
        reason: "补 MSDS".into(),
    };
    shortlist::decide_p2(conn, &human(), judged, date("2026-06-01")).unwrap();
    let attached = conversations::conversation(&run.task_id, &["选定的一条消息"]);
    conversations::save(conn, &human(), attached).unwrap();
    tasks::finish_run(conn, &agent(), &run.id, 2, None).unwrap();
    let sample = crate::workflow::SampleInput {
        sample: crate::workflow::SourceKind::UpstreamCompleted,
        store_id: None,
        object_version: "1".into(),
    };
    crate::workflow::replay_sample(conn, &human(), sample).unwrap();
    products::write_archive(conn);
    write_report(conn);
}

/// 另一个任务的报告、评审、结论、排雷清单和定款。
fn write_report(conn: &mut Connection) {
    let task_id = task(conn);
    let candidate_id = candidate(conn, &task_id);
    for stage in [
        Stage::Screening,
        Stage::Shortlisted,
        Stage::Reporting,
        Stage::Reviewing,
    ] {
        advance(conn, &agent(), &task_id, stage).unwrap();
    }
    let options = reports::ReportOptions {
        ship_on: date("2026-06-01"),
        channel: None,
        daily_sales: None,
        peak_start_on: None,
    };
    let report = reports::generate(conn, &human(), &candidate_id, &options).unwrap();
    let review = |rating, version| reports::ReviewInput {
        report_id: report.id.clone(),
        reviewer: "甲".into(),
        rating,
        comment: String::new(),
        version,
    };
    reports::review(conn, &human(), &review(4, None)).unwrap();
    reports::review(conn, &human(), &review(5, Some(1))).unwrap();
    let keep = reports::ConcludeInput {
        report_id: report.id.clone(),
        decision: reports::Verdict::Keep,
        reason: "先拿样".into(),
        task_version: tasks::get(conn, &task_id).unwrap().version,
        owner_confirmed: true,
    };
    let tx = conn.transaction().unwrap();
    let today = date("2026-06-01");
    reports::conclude_in(&tx, &human(), reports::Access::Unbound, &keep, today).unwrap();
    tx.commit().unwrap();
    let item: String = conn
        .query_row("SELECT uid FROM ops_vetting_items LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    let tick = reports::VettingInput {
        id: item,
        version: 1,
        done: true,
        note: "已观察".into(),
    };
    reports::update_vetting(conn, &human(), &tick).unwrap();
    let money = |amount: i64| amazon_core::Money::new(amount.into(), amazon_core::Currency::Cny);
    let plan = reports::FirstBatch {
        calculation_id: conn
            .query_row("SELECT uid FROM ops_calculations LIMIT 1", [], |r| r.get(0))
            .unwrap(),
        peak: money(100),
        cap: money(200),
        finalizable: true,
        stale: false,
        reasons: Vec::new(),
        complete_per_unit: money(30),
        lines: Vec::new(),
    };
    let tx = conn.transaction().unwrap();
    reports::record_finalization(&tx, &human(), &report.id, &plan, &json!([]), "试卖").unwrap();
    tx.commit().unwrap();
}

fn date(text: &str) -> chrono::NaiveDate {
    text.parse().unwrap()
}

#[test]
fn every_row_has_uuid7_and_sync_columns() {
    let mut conn = db();
    write_everything(&mut conn);
    let tables = ops_tables(&conn);
    assert_eq!(tables.len(), 27);
    for table in tables {
        assert!(table.starts_with("ops_"), "{table}");
        let rows: Vec<String> = conn
            .prepare(&format!("SELECT uid FROM {table}"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(!rows.is_empty(), "{table}");
        for id in rows {
            let version = uuid::Uuid::parse_str(&id).unwrap().get_version_num();
            assert_eq!(version, 7, "{table}");
        }
        let incomplete = format!(
            "SELECT count(*) FROM {table}
             WHERE version < 1 OR updated_by = '' OR updated_at = '' OR deleted <> 0"
        );
        assert_eq!(count(&conn, &incomplete), 0, "{table}");
    }
}

/// 每个表的每一行的每个版本都有且只有一条审计，操作人一致。
#[test]
fn every_write_is_audited_once_with_its_actor() {
    let mut conn = db();
    write_everything(&mut conn);
    let mut expected = 0;
    for table in ops_tables(&conn) {
        if table == "ops_audit_log" {
            continue;
        }
        // 参数每个版本是一行；其余表一行累计 version 次写入。
        expected += if table == "ops_params" {
            count(&conn, "SELECT count(*) FROM ops_params")
        } else {
            count(&conn, &format!("SELECT sum(version) FROM {table}"))
        };
        let unmatched = format!(
            "SELECT count(*) FROM {table} t WHERE NOT EXISTS (
                SELECT 1 FROM ops_audit_log a WHERE a.entity = '{table}' AND a.entity_id = t.uid
                  AND a.entity_version = t.version AND a.updated_by = t.updated_by)"
        );
        assert_eq!(count(&conn, &unmatched), 0, "{table}");
    }
    assert_eq!(count(&conn, "SELECT count(*) FROM ops_audit_log"), expected);
    let entries = audit::list(&conn).unwrap();
    assert_eq!(entries.len() as i64, expected);
    let metric_update = entries
        .iter()
        .find(|e| e.entity == "ops_metrics" && e.action == "update")
        .unwrap();
    let detail = metric_update.detail.as_ref().unwrap();
    assert_eq!(detail["before"]["value"], "9.90");
    assert_eq!(detail["after"]["value"], "10.10");
}

#[test]
fn audit_log_is_append_only() {
    let mut conn = db();
    task(&mut conn);
    for sql in [
        "UPDATE ops_audit_log SET updated_by = 'x'",
        "DELETE FROM ops_audit_log",
        "INSERT OR REPLACE INTO ops_audit_log
            SELECT NULL, uid, action, 'x', entity_id, entity_version, detail, version, updated_by,
                updated_at, deleted FROM ops_audit_log",
        "INSERT OR REPLACE INTO ops_audit_log
            SELECT id, 'new', action, 'x', entity_id, entity_version, detail, version, updated_by,
                updated_at, deleted FROM ops_audit_log",
    ] {
        let error = conn.execute(sql, []).unwrap_err().to_string();
        assert!(error.contains("append-only"), "{sql}: {error}");
    }
    assert_eq!(audit::list(&conn).unwrap()[0].entity, "ops_tasks");
}

#[test]
fn failed_write_leaves_no_audit() {
    let mut conn = db();
    assert!(tasks::start_run(&mut conn, &agent(), "missing").is_err());
    let task_id = task(&mut conn);
    let mut second = || candidates::create(&mut conn, &agent(), new_candidate(&task_id));
    second().unwrap();
    assert!(second().is_err());
    assert_eq!(audit::list(&conn).unwrap().len(), 2);
}

#[test]
fn missing_references_are_rejected_before_any_write_without_foreign_keys() {
    let mut conn = db();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    let task_id = task(&mut conn);
    let evidence_id = evidence(&mut conn, &task_id);
    let candidate_id = candidate(&mut conn, &task_id);
    let source = Provenance::Evidence(evidence_id.clone());
    candidates::set_metric(
        &mut conn,
        &agent(),
        metric(&candidate_id, "1", source.clone()),
    )
    .unwrap();
    let before = conn.total_changes();
    let usage = |task: &str, evidence: &str| NewUsage {
        task_id: Some(task.into()),
        evidence_id: Some(evidence.into()),
        source: "sellersprite".into(),
        tool: "asin_detail".into(),
        quota_used: 0,
        cached: true,
    };
    let suggestion = NewSuggestion {
        task_id: Some("missing".into()),
        kind: "price".into(),
        params: json!({}),
        basis: Basis {
            evidence: vec![evidence_id.clone()],
            calculations: vec![],
        },
    };
    #[track_caller]
    fn rejected<T>(result: Result<T, String>) {
        assert_eq!(
            result.err().as_deref(),
            Some("关联的记录不存在，或内容不符合要求。")
        );
    }
    rejected(candidates::create(
        &mut conn,
        &agent(),
        new_candidate("missing"),
    ));
    rejected(evidence::record(
        &mut conn,
        &agent(),
        new_evidence("missing"),
    ));
    rejected(evidence::record_usage(
        &mut conn,
        &agent(),
        usage("missing", &evidence_id),
    ));
    rejected(evidence::record_usage(
        &mut conn,
        &agent(),
        usage(&task_id, "missing"),
    ));
    rejected(tasks::start_run(&mut conn, &agent(), "missing"));
    rejected(params::record_calculation(
        &mut conn,
        &Actor::Platform,
        Some("missing".into()),
        "test",
        &json!({}),
        &calculation(vec![]),
    ));
    rejected(suggestions::create(&mut conn, &agent(), suggestion));
    for input in [
        metric("missing", "2", source),
        metric(&candidate_id, "2", Provenance::Evidence("missing".into())),
        metric(
            &candidate_id,
            "2",
            Provenance::Calculation("missing".into()),
        ),
    ] {
        rejected(candidates::set_metric(&mut conn, &agent(), input));
    }
    assert_eq!(
        conn.total_changes(),
        before,
        "包括用量、审计和已有指标的更新"
    );
}

#[test]
fn metric_must_point_to_exactly_one_existing_source() {
    let mut conn = db();
    let task_id = task(&mut conn);
    let candidate_id = candidate(&mut conn, &task_id);
    let missing = metric(&candidate_id, "1", Provenance::Evidence("missing".into()));
    assert!(candidates::set_metric(&mut conn, &agent(), missing).is_err());
    let evidence_id = evidence(&mut conn, &task_id);
    let insert = |evidence: Option<&str>, calculation: Option<&str>| {
        conn.execute(
            "INSERT INTO ops_metrics (uid, candidate_id, name, value, unit, evidence_id,
                calculation_id, updated_by, updated_at) VALUES ('m', ?1, 'x', '1', '', ?2, ?3,
                'u', 't')",
            rusqlite::params![candidate_id, evidence, calculation],
        )
    };
    assert!(insert(None, None).is_err());
    conn.execute(
        "INSERT INTO ops_calculations (uid, kind, input, as_of, param_refs, output, breakdown,
            updated_by, updated_at) VALUES ('c', 'k', '{}', 'd', '[]', '{}', '[]', 'u', 't')",
        [],
    )
    .unwrap();
    assert!(insert(Some(&evidence_id), Some("c")).is_err());
    assert!(insert(Some(&evidence_id), None).is_ok());
}

#[test]
fn evidence_keeps_the_raw_response_and_its_hash() {
    let mut conn = db();
    let task_id = task(&mut conn);
    let id = evidence(&mut conn, &task_id);
    let saved = evidence::get(&conn, &id).unwrap();
    assert_eq!(saved.response, "{\"price\":9.9}");
    assert_eq!(
        saved.response_hash,
        "4bdbe616a1c5a47155f4732f835505449177b59bced6133135761f4b5e0505a7"
    );
    assert_eq!(saved.arguments, json!({ "asin": "B0TEST" }));
    assert_eq!((saved.device.as_str(), saved.quota_used), ("mac-1", 2));
    assert_eq!(saved.requested_by, "agent:a1");
    let ledger = "SELECT sum(quota_used) FROM ops_usage WHERE evidence_id IS NOT NULL";
    assert_eq!(count(&conn, ledger), 2);
}

#[test]
fn calculation_stores_input_param_versions_output_and_breakdown() {
    let mut conn = db();
    write_everything(&mut conn);
    let id: String = conn
        .query_row("SELECT uid FROM ops_calculations", [], |r| r.get(0))
        .unwrap();
    let saved = params::get_calculation(&conn, &id).unwrap();
    assert_eq!(saved.input, json!({ "price": "9.90" }));
    assert_eq!(saved.output, json!("10.10"));
    assert_eq!(saved.as_of, "2026-06-01");
    assert_eq!(saved.param_refs[0]["version"], 1);
    assert_eq!(saved.param_refs[0]["key"], "monopoly_max");
    assert_eq!(saved.breakdown[0]["value"], "0.60");
    assert_eq!(saved.breakdown[0]["params"], saved.param_refs);

    let unknown = ParamRef {
        id: "missing".into(),
        version: 1,
        key: ParamKey::new("t", "k"),
        effective_from: "2026-01-01".parse().unwrap(),
        effective_to: None,
    };
    let error = params::record_calculation(
        &mut conn,
        &Actor::Platform,
        None,
        "test",
        &json!({}),
        &calculation(vec![unknown]),
    )
    .unwrap_err();
    assert!(error.contains("不在参数表里"));
}

#[test]
fn params_keep_old_versions_and_only_humans_activate() {
    let mut conn = db();
    let draft = params::save(&mut conn, &agent(), param(None, 1, "0.60", Status::Pending)).unwrap();
    let active = |actor: &Actor, conn: &mut Connection| {
        params::save(
            conn,
            actor,
            param(Some(&draft.id), 2, "0.60", Status::Active),
        )
    };
    assert!(active(&agent(), &mut conn)
        .unwrap_err()
        .contains("需要人确认"));
    let confirmed = active(&human(), &mut conn).unwrap();
    assert_eq!(confirmed.entered_by, "agent:a1");
    assert_eq!(confirmed.confirmed_by.as_deref(), Some("human:local"));
    // 读回的内容（含确认时间）与保存的一致，旧版本仍在。
    let listed = params::list(&conn).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].status, "pending");
    assert!(listed[1].confirmed_at.is_some());
    assert!(active(&human(), &mut conn).is_err(), "版本已过期");
    let overlapping = params::save(&mut conn, &human(), param(None, 1, "0.5", Status::Draft));
    assert!(overlapping.unwrap_err().contains("重叠"));
    // 在已生效版本上再存一版会让它退出计算，Agent 不能这样做。
    let over_active = |actor: &Actor, conn: &mut Connection| {
        params::save(
            conn,
            actor,
            param(Some(&draft.id), 3, "0.70", Status::Pending),
        )
    };
    assert!(over_active(&agent(), &mut conn)
        .unwrap_err()
        .contains("需要人确认"));
    assert_eq!(over_active(&human(), &mut conn).unwrap().version, 3);
    // 自带的编号必须是已有参数，否则主键不是平台生成的 UUIDv7。
    let made_up = params::save(
        &mut conn,
        &human(),
        param(Some("p1"), 1, "0.5", Status::Draft),
    );
    assert!(made_up.unwrap_err().contains("不存在"));
}

#[test]
fn calculation_only_references_active_params_covering_its_date() {
    let mut conn = db();
    let pending =
        params::save(&mut conn, &agent(), param(None, 1, "0.60", Status::Pending)).unwrap();
    let reference = ParamRef {
        id: pending.id.clone(),
        version: 1,
        key: ParamKey::new("screen_rule", "monopoly_max"),
        effective_from: "2026-01-01".parse().unwrap(),
        effective_to: None,
    };
    let error = params::record_calculation(
        &mut conn,
        &Actor::Platform,
        None,
        "screen",
        &json!({}),
        &calculation(vec![reference.clone()]),
    )
    .unwrap_err();
    assert!(error.contains("未生效"));

    // 生效后可以引用；人作废之后旧的生效版本不能再进入新的计算记录。
    let save = |version, status, conn: &mut Connection| {
        params::save(
            conn,
            &human(),
            param(Some(&pending.id), version, "0.60", status),
        )
        .unwrap()
    };
    save(2, Status::Active, &mut conn);
    let active = ParamRef {
        version: 2,
        ..reference
    };
    let record = |conn: &mut Connection| {
        params::record_calculation(
            conn,
            &Actor::Platform,
            None,
            "screen",
            &json!({}),
            &calculation(vec![active.clone()]),
        )
    };
    assert!(record(&mut conn).is_ok());
    save(3, Status::Voided, &mut conn);
    assert!(record(&mut conn).unwrap_err().contains("取代"));
}

fn act(conn: &mut Connection, id: &str, action: Action) -> Result<tasks::Task, String> {
    let version = tasks::get(conn, id).unwrap().version;
    let input = TaskAction {
        id: id.into(),
        version,
        action,
    };
    tasks::act(conn, &human(), input)
}

fn advance(
    conn: &mut Connection,
    actor: &Actor,
    id: &str,
    to: Stage,
) -> Result<tasks::Task, String> {
    let version = tasks::get(conn, id).unwrap().version;
    tasks::advance(conn, actor, id, version, to)
}

#[test]
fn stale_task_version_is_rejected() {
    let mut conn = db();
    let id = task(&mut conn);
    let mut assign = |version| {
        let input = TaskAction {
            id: id.clone(),
            version,
            action: Action::Assign {
                assignee: Some(" ".into()),
                agent: Some(" claude ".into()),
            },
        };
        tasks::act(&mut conn, &human(), input)
    };
    let saved = assign(1).unwrap();
    assert_eq!(
        (saved.version, saved.assignee, saved.agent.as_deref()),
        (2, None, Some("claude"))
    );
    assert!(assign(1).unwrap_err().contains("刷新"));
}

#[test]
fn new_tasks_start_pending_with_a_checked_source() {
    let mut conn = db();
    let mut create = |input| {
        let input = NewTask {
            module: Module::Selection,
            title: "竞品".into(),
            input,
            assignee: None,
            agent: Some("codex".into()),
        };
        tasks::create(&mut conn, &human(), input)
    };
    let created = create(json!({ "source": "asin", "value": " b0abc12345 " })).unwrap();
    assert_eq!(created.status, Stage::Pending);
    assert_eq!(
        created.input,
        json!({ "source": "asin", "value": "B0ABC12345" })
    );
    assert_eq!(created.title, "竞品 ASIN：B0ABC12345");
    assert!(create(json!({ "source": "asin", "value": "B0-1" }))
        .unwrap_err()
        .contains("ASIN"));
    assert!(create(json!({ "source": "category", "value": " " }))
        .unwrap_err()
        .contains("类目"));
    assert!(create(json!({ "keyword": "kitchen" })).is_err());
}

#[test]
fn stages_follow_the_board_and_humans_decide() {
    let mut conn = db();
    let id = task(&mut conn);
    assert!(advance(&mut conn, &agent(), &id, Stage::Reviewing)
        .unwrap_err()
        .contains("不能"));
    for stage in [
        Stage::Screening,
        Stage::Pricing,
        Stage::Shortlisted,
        Stage::Reporting,
        Stage::Reviewing,
    ] {
        assert_eq!(
            advance(&mut conn, &agent(), &id, stage).unwrap().status,
            stage
        );
    }
    for stage in [Stage::Kept, Stage::Dropped, Stage::Undecided] {
        assert!(advance(&mut conn, &agent(), &id, stage)
            .unwrap_err()
            .contains("人确认"));
    }
    // 排雷中还可以改结论。
    for stage in [
        Stage::Undecided,
        Stage::Kept,
        Stage::Vetting,
        Stage::Undecided,
        Stage::Kept,
        Stage::Vetting,
    ] {
        advance(&mut conn, &human(), &id, stage).unwrap();
    }
    // 单步推进到不了定款，只有报告模块核对后可以。
    assert!(advance(&mut conn, &human(), &id, Stage::Finalized)
        .unwrap_err()
        .contains("选品报告"));
    let version = tasks::get(&conn, &id).unwrap().version;
    let mut finalize =
        |actor: &Actor| write(&mut conn, |tx| tasks::finalize_in(tx, actor, &id, version));
    assert!(finalize(&agent()).unwrap_err().contains("人确认"));
    assert_eq!(finalize(&human()).unwrap().status, Stage::Finalized);
    assert!(act(&mut conn, &id, Action::Pause)
        .unwrap_err()
        .contains("已结束"));
    assert!(act(&mut conn, &id, Action::Cancel).is_err());
    assert!(act(&mut conn, &id, Action::Rerun)
        .unwrap_err()
        .contains("评审结论"));
}

#[test]
fn decided_tasks_cannot_be_cancelled_and_unchanged_assigns_do_not_write() {
    let mut conn = db();
    let id = task(&mut conn);
    for stage in [
        Stage::Screening,
        Stage::Shortlisted,
        Stage::Reporting,
        Stage::Reviewing,
    ] {
        advance(&mut conn, &agent(), &id, stage).unwrap();
    }
    advance(&mut conn, &human(), &id, Stage::Kept).unwrap();
    assert!(act(&mut conn, &id, Action::Cancel)
        .unwrap_err()
        .contains("评审结论"));
    let audits = count(&conn, "SELECT count(*) FROM ops_audit_log");
    let same = Action::Assign {
        assignee: None,
        agent: Some(" ".into()),
    };
    assert_eq!(act(&mut conn, &id, same).unwrap().version, 6);
    assert_eq!(count(&conn, "SELECT count(*) FROM ops_audit_log"), audits);
}

#[test]
fn screening_may_skip_pricing_when_all_prices_are_found() {
    let mut conn = db();
    let id = task(&mut conn);
    advance(&mut conn, &agent(), &id, Stage::Screening).unwrap();
    let task = advance(&mut conn, &agent(), &id, Stage::Shortlisted).unwrap();
    assert_eq!(task.status, Stage::Shortlisted);
}

#[test]
fn exceptions_hold_the_stage_until_a_human_resolves_them() {
    let mut conn = db();
    let id = task(&mut conn);
    advance(&mut conn, &agent(), &id, Stage::Screening).unwrap();
    advance(&mut conn, &agent(), &id, Stage::Pricing).unwrap();
    let version = tasks::get(&conn, &id).unwrap().version;
    let held = tasks::report_exception(
        &mut conn,
        &agent(),
        &id,
        version,
        ExceptionKind::RateExpired,
        Some("头程报价已过期".into()),
    )
    .unwrap();
    assert_eq!(
        (held.status, held.hold, held.exception),
        (
            Stage::Pricing,
            Some(Hold::Exception),
            Some(ExceptionKind::RateExpired)
        )
    );
    assert!(advance(&mut conn, &agent(), &id, Stage::Shortlisted)
        .unwrap_err()
        .contains("异常"));
    let resolve = TaskAction {
        id: id.clone(),
        version: held.version,
        action: Action::ResolveException,
    };
    assert!(tasks::act(&mut conn, &agent(), resolve)
        .unwrap_err()
        .contains("人确认"));
    let resolved = act(&mut conn, &id, Action::ResolveException).unwrap();
    assert_eq!(
        (
            resolved.status,
            resolved.hold,
            resolved.exception,
            resolved.hold_note
        ),
        (Stage::Pricing, None, None, None)
    );
    assert!(act(&mut conn, &id, Action::ResolveException).is_err());
}

#[test]
fn pause_cancel_and_rerun() {
    let mut conn = db();
    let id = task(&mut conn);
    assert!(act(&mut conn, &id, Action::Rerun)
        .unwrap_err()
        .contains("无需"));
    assert!(act(&mut conn, &id, Action::Resume).is_err());
    advance(&mut conn, &agent(), &id, Stage::Screening).unwrap();

    let paused = act(&mut conn, &id, Action::Pause).unwrap();
    assert_eq!(
        (paused.status, paused.hold),
        (Stage::Screening, Some(Hold::Paused))
    );
    assert!(advance(&mut conn, &agent(), &id, Stage::Pricing)
        .unwrap_err()
        .contains("暂停"));
    assert_eq!(act(&mut conn, &id, Action::Resume).unwrap().hold, None);

    let cancelled = act(&mut conn, &id, Action::Cancel).unwrap();
    assert_eq!(cancelled.hold, Some(Hold::Cancelled));
    assert!(act(&mut conn, &id, Action::Pause)
        .unwrap_err()
        .contains("取消"));
    let rerun = act(&mut conn, &id, Action::Rerun).unwrap();
    assert_eq!((rerun.status, rerun.hold), (Stage::Pending, None));
}

#[test]
fn every_board_change_is_audited_with_before_and_after() {
    let mut conn = db();
    let id = task(&mut conn);
    advance(&mut conn, &agent(), &id, Stage::Screening).unwrap();
    act(&mut conn, &id, Action::Pause).unwrap();
    let entries = audit::list(&conn).unwrap();
    let pause = &entries[0];
    assert_eq!(
        (pause.actor.as_str(), pause.entity_version),
        ("human:local", 3)
    );
    let detail = pause.detail.as_ref().unwrap();
    assert_eq!(detail["before"]["hold"], json!(null));
    assert_eq!(detail["after"]["hold"], json!("paused"));
    assert_eq!(entries[1].actor, "agent:a1");
    assert_eq!(
        entries[1].detail.as_ref().unwrap()["after"]["status"],
        json!("screening")
    );
}

#[test]
fn board_counts_candidates_and_pending_p2_reviews() {
    let mut conn = db();
    let id = task(&mut conn);
    candidate(&mut conn, &id);
    let evidence_id = evidence(&mut conn, &id);
    for kind in [tasks::P2_REVIEW_KIND, "price"] {
        let input = NewSuggestion {
            task_id: Some(id.clone()),
            kind: kind.into(),
            params: json!({}),
            basis: Basis {
                evidence: vec![evidence_id.clone()],
                calculations: vec![],
            },
        };
        suggestions::create(&mut conn, &agent(), input).unwrap();
    }
    let cost = NewTask {
        module: Module::Cost,
        title: "费率".into(),
        input: json!({}),
        assignee: None,
        agent: None,
    };
    tasks::create(&mut conn, &human(), cost).unwrap();

    let board = tasks::board(&conn).unwrap();
    assert_eq!(board.len(), 1, "only selection tasks");
    assert_eq!((board[0].candidates, board[0].p2_pending), (1, 1));
}

#[test]
fn quota_estimate_comes_from_the_param_table() {
    let mut conn = db();
    let today = "2026-12-10".parse().unwrap();
    let estimate = |conn: &Connection| tasks::estimate_quota(conn, Source::Keyword, today).unwrap();
    assert!(matches!(
        estimate(&conn),
        tasks::QuotaEstimate::Unavailable { reason } if reason.contains("没有已生效的参数")
    ));
    let input = ParamInput {
        id: None,
        version: 1,
        table: tasks::QUOTA_ESTIMATE_TABLE.into(),
        key: "keyword".into(),
        content: Content::Number("12.0".into()),
        effective_from: "2026-12-01".into(),
        effective_to: None,
        status: Status::Active,
        document: None,
    };
    let saved = params::save(&mut conn, &human(), input).unwrap();
    assert_eq!(
        estimate(&conn),
        tasks::QuotaEstimate::Ready {
            units: "12".into(),
            param_id: saved.id,
            param_version: 1,
            effective_from: "2026-12-01".into(),
        }
    );
    assert_eq!(
        serde_json::to_value(estimate(&conn)).unwrap()["paramVersion"],
        1
    );
}

#[test]
fn runs_finish_once() {
    let mut conn = db();
    let id = task(&mut conn);
    let run = tasks::start_run(&mut conn, &agent(), &id).unwrap();
    let failed =
        tasks::finish_run(&mut conn, &agent(), &run.id, 3, Some("次数不足".into())).unwrap();
    assert_eq!((failed.outcome.as_str(), failed.quota_used), ("failed", 3));
    assert!(tasks::finish_run(&mut conn, &agent(), &run.id, 0, None).is_err());
    assert_eq!(tasks::list_runs(&conn, &id).unwrap(), vec![failed]);
}

#[test]
fn suggestions_need_basis_and_a_human_decision() {
    let mut conn = db();
    let task_id = task(&mut conn);
    let evidence_id = evidence(&mut conn, &task_id);
    let mut create = |basis| {
        let input = NewSuggestion {
            task_id: None,
            kind: "price".into(),
            params: json!({}),
            basis,
        };
        suggestions::create(&mut conn, &agent(), input)
    };
    let basis = |id: &str| Basis {
        evidence: vec![id.into()],
        calculations: vec![],
    };
    assert!(create(Basis::default()).is_err());
    assert!(create(basis("missing")).is_err());
    let id = create(basis(&evidence_id)).unwrap().id;
    let mut decide = |actor: &Actor, reason: &str, version| {
        let input = DecisionInput {
            id: id.clone(),
            version,
            decision: Decision::Reject,
            reason: reason.into(),
        };
        suggestions::decide(&mut conn, actor, input)
    };
    assert!(decide(&agent(), "理由", 1).is_err());
    assert!(decide(&human(), " ", 1).is_err());
    let decided = decide(&human(), "利润不足", 1).unwrap();
    assert_eq!(decided.status, "rejected");
    assert!(decide(&human(), "再改", 2).is_err());
}

/// 运营表只引用运营表，不接触客户、询盘、报价、样品、订单。
#[test]
fn ops_tables_reference_only_ops_tables() {
    let tables = ops_tables(&db());
    for &(child, _, parent, _) in LOGICAL_RELATIONS
        .iter()
        .chain(SHORTLIST_RELATIONS)
        .chain(WORKFLOW_RELATIONS)
        .chain(PRODUCT_RELATIONS)
        .chain(CONVERSATION_RELATIONS)
        .chain(REPORT_RELATIONS)
    {
        for table in [child, parent] {
            assert!(
                table.starts_with("ops_") && tables.iter().any(|name| name == table),
                "{table}"
            );
        }
    }
}

mod shortlist_view {
    use super::*;
    use crate::shortlist::{
        metric as m, NewRisk, OverrideInput, P2Decision, P2DecisionInput, RevokeInput,
    };

    fn setup(conn: &mut Connection) -> (String, String, String) {
        let task_id = task(conn);
        let evidence_id = evidence(conn, &task_id);
        let candidate_id = candidate(conn, &task_id);
        (task_id, candidate_id, evidence_id)
    }

    fn set(conn: &mut Connection, candidate_id: &str, evidence_id: &str, values: &[(&str, &str)]) {
        for (name, value) in values {
            let input = MetricInput {
                candidate_id: candidate_id.into(),
                name: (*name).into(),
                value: value.parse().unwrap(),
                unit: "".into(),
                provenance: Provenance::Evidence(evidence_id.into()),
            };
            candidates::set_metric(conn, &agent(), input).unwrap();
        }
    }

    /// 小市场，品牌口径 63%，CPC $11 > $7.99，自营 1 个。
    fn small_market(conn: &mut Connection, candidate_id: &str, evidence_id: &str) {
        set(
            conn,
            candidate_id,
            evidence_id,
            &[
                (m::TOP100_MONTHLY_UNITS, "61000"),
                (m::RANK5_MONTHLY_UNITS, "3900"),
                (m::LISTING_TOP3, "52"),
                (m::LISTING_TOP100, "100"),
                (m::BRAND_TOP3, "63"),
                (m::BRAND_TOP100, "100"),
                (m::SELLER_TOP3, "45"),
                (m::SELLER_TOP100, "100"),
                (m::PRICE, "7.99"),
                (m::CORE_KEYWORD_CPC, "1.10"),
                (m::AMAZON_RETAIL_TOP5, "1"),
                (m::AMAZON_BASICS_IN_HEAD, "0"),
                (m::VC_IN_HEAD, "0"),
            ],
        );
    }

    const AS_OF: &str = "2026-06-01";

    fn view(conn: &Connection, task_id: &str) -> shortlist::ShortlistView {
        shortlist::view(conn, task_id, date(AS_OF)).unwrap()
    }

    #[test]
    fn rules_need_params_and_only_humans_load_defaults() {
        let mut conn = db();
        let (task_id, candidate_id, evidence_id) = setup(&mut conn);
        small_market(&mut conn, &candidate_id, &evidence_id);
        let before = view(&conn, &task_id);
        assert!(before.can_load_defaults);
        assert!(!before.rules_unavailable.is_empty());
        assert_eq!(before.rows[0].rules.market.status, "unavailable");
        assert_eq!(before.rows[0].conclusion.status, "pending");

        assert!(shortlist::load_default_rules(&mut conn, &agent(), date("2026-01-01")).is_err());
        let loaded =
            shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        assert_eq!(
            loaded as i64,
            count(&conn, "SELECT count(*) FROM ops_params")
        );
        assert_eq!(
            count(&conn, "SELECT count(*) FROM ops_params WHERE status = 'active' AND confirmed_by = 'human:local'"),
            loaded as i64
        );
        // 已有的键不重复写入。
        assert_eq!(
            shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap(),
            0
        );
        let after = view(&conn, &task_id);
        assert!(after.rules_unavailable.is_empty());
        assert!(!after.can_load_defaults);
    }

    #[test]
    fn gates_are_calculated_with_param_versions() {
        let mut conn = db();
        let (task_id, candidate_id, evidence_id) = setup(&mut conn);
        shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        small_market(&mut conn, &candidate_id, &evidence_id);
        let row = view(&conn, &task_id).rows.remove(0);
        assert_eq!(row.rules.market.status, "pass");
        assert_eq!(row.rules.market.details["tier"], "small");
        assert_eq!(row.rules.market.details["targetUnits"], "4095");
        assert_eq!(row.rules.concentration.status, "exclude");
        assert_eq!(row.rules.concentration.details["brand"]["ratio"], "0.63");
        assert_eq!(row.rules.cpc.status, "exclude");
        assert_eq!(row.rules.cpc.details["cpcMultiple"], "11");
        assert_eq!(row.rules.amazon_retail.status, "review");
        assert_eq!(row.rules.finance.status, "notApplicable");
        assert_eq!(row.conclusion.status, "exclude");
        assert!(row
            .conclusion
            .reasons
            .iter()
            .any(|r| r.starts_with("垄断系数")));
        let line = &row.rules.concentration.lines[0];
        assert!(line
            .params
            .iter()
            .all(|p| p.version == 1 && p.table == "screen_rule"));
        assert_eq!(
            row.metrics[m::PRICE].evidence_id.as_deref(),
            Some(evidence_id.as_str())
        );
    }

    #[test]
    fn missing_metrics_and_micro_finance_stay_pending() {
        let mut conn = db();
        let (task_id, candidate_id, evidence_id) = setup(&mut conn);
        shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        set(
            &mut conn,
            &candidate_id,
            &evidence_id,
            &[
                (m::TOP100_MONTHLY_UNITS, "24000"),
                (m::RANK5_MONTHLY_UNITS, "2900"),
            ],
        );
        let row = view(&conn, &task_id).rows.remove(0);
        assert_eq!(row.rules.market.details["tier"], "micro");
        assert_eq!(row.rules.finance.status, "pending");
        assert_eq!(row.rules.cpc.status, "missing");
        assert_eq!(row.rules.cpc.missing, [m::PRICE, m::CORE_KEYWORD_CPC]);
        assert_eq!(row.conclusion.status, "pending");
    }

    fn release(
        conn: &mut Connection,
        actor: &Actor,
        candidate_id: &str,
        rule: &str,
        reason: &str,
    ) -> Result<shortlist::Override, String> {
        let task_id: String = conn
            .query_row(
                "SELECT task_id FROM ops_candidates WHERE uid=?1",
                [candidate_id],
                |r| r.get(0),
            )
            .unwrap();
        let input = OverrideInput {
            review_key: view(conn, &task_id).rows[0]
                .rules
                .get(rule)
                .review_key
                .clone(),
            owner_confirmed: true,
            accessory_confirmed: true,
            candidate_id: candidate_id.into(),
            rule: rule.into(),
            reason: reason.into(),
        };
        shortlist::override_rule(conn, actor, input, date(AS_OF))
    }

    #[test]
    fn human_override_needs_reason_and_can_be_revoked() {
        let mut conn = db();
        let (task_id, candidate_id, evidence_id) = setup(&mut conn);
        shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        small_market(&mut conn, &candidate_id, &evidence_id);
        let c = candidate_id.as_str();
        assert!(release(&mut conn, &agent(), c, "cpc", "理由").is_err());
        assert!(release(&mut conn, &human(), c, "cpc", "  ").is_err());
        assert!(release(&mut conn, &human(), c, "unknown", "理由").is_err());
        assert!(
            release(&mut conn, &human(), c, "market", "理由").is_err(),
            "only red gates can be released"
        );
        for rule in ["concentration", "cpc", "amazonRetail"] {
            release(&mut conn, &human(), c, rule, "差异化明显").unwrap();
        }
        assert!(release(&mut conn, &human(), c, "cpc", "再来").is_err());
        let row = view(&conn, &task_id).rows.remove(0);
        assert_eq!(row.rules.cpc.status, "exclude", "rule result is kept");
        let cpc = row.rules.cpc.override_.as_ref().unwrap();
        assert_eq!((cpc.reason.as_str(), cpc.stale), ("差异化明显", false));
        assert_eq!(row.conclusion.status, "pass");
        let detail: String = conn
            .query_row(
                "SELECT detail FROM ops_audit_log WHERE entity = 'ops_rule_overrides'
                 AND entity_id = ?1",
                [&cpc.id],
                |r| r.get(0),
            )
            .unwrap();
        let detail: serde_json::Value = serde_json::from_str(&detail).unwrap();
        assert_eq!(detail["reason"], "差异化明显");
        assert_eq!(detail["released"]["cpcMultiple"], "11");

        // 数据变了，放行失效，结论回到排除。
        set(
            &mut conn,
            &candidate_id,
            &evidence_id,
            &[(m::CORE_KEYWORD_CPC, "1.50")],
        );
        let row = view(&conn, &task_id).rows.remove(0);
        assert!(row.rules.cpc.override_.as_ref().unwrap().stale);
        assert_eq!(row.conclusion.status, "exclude");

        let stale = row.rules.cpc.override_.unwrap();
        let revoke = |version| RevokeInput {
            id: stale.id.clone(),
            version,
        };
        assert!(shortlist::revoke_override(&mut conn, &human(), revoke(9)).is_err());
        shortlist::revoke_override(&mut conn, &human(), revoke(1)).unwrap();
        let row = view(&conn, &task_id).rows.remove(0);
        assert!(row.rules.cpc.override_.is_none());
        let audited = count(
            &conn,
            "SELECT count(*) FROM ops_audit_log WHERE entity = 'ops_rule_overrides' AND updated_by = 'human:local'",
        );
        assert_eq!(audited, 4, "three releases and one revoke");
    }

    #[test]
    fn p2_risks_block_until_judged_and_risk_release_covers_only_its_risks() {
        let mut conn = db();
        let (task_id, candidate_id, evidence_id) = setup(&mut conn);
        shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        let flag = |conn: &mut Connection, code: &str| {
            let input = NewRisk {
                candidate_id: candidate_id.clone(),
                code: code.into(),
                evidence_id: evidence_id.clone(),
                note: Some("膏体".into()),
            };
            shortlist::flag_risk(conn, &agent(), input, date(AS_OF))
        };
        assert!(flag(&mut conn, "unknown").is_err());
        flag(&mut conn, "liquid_paste_powder").unwrap();
        assert!(
            flag(&mut conn, "liquid_paste_powder").is_err(),
            "flagged once"
        );
        assert_eq!(tasks::board(&conn).unwrap()[0].p2_pending, 1);
        let row = view(&conn, &task_id).rows.remove(0);
        assert_eq!(row.rules.risk.status, "pending");
        let risk = row.risks[0].clone();
        assert_eq!((risk.level, risk.decision), (Some("P2"), "undecided"));

        // 只有 P2 时没有可放行的风险，放行不能跳过判定。
        assert!(release(&mut conn, &human(), &candidate_id, "risk", "试试").is_err());

        // 通用的建议处理不接受 P2 判定单。
        let generic = DecisionInput {
            id: risk.suggestion_id.clone().unwrap(),
            version: 1,
            decision: Decision::Accept,
            reason: "x".into(),
        };
        assert!(suggestions::decide(&mut conn, &human(), generic).is_err());

        let decide = |conn: &mut Connection, actor: &Actor, version, decision| {
            let input = P2DecisionInput {
                risk_id: risk.id.clone(),
                version,
                decision,
                reason: "补齐 MSDS 后可做".into(),
            };
            shortlist::decide_p2(conn, actor, input, date(AS_OF))
        };
        assert!(decide(&mut conn, &agent(), 1, P2Decision::Exclude).is_err());
        assert!(decide(&mut conn, &human(), 9, P2Decision::Exclude).is_err());
        decide(&mut conn, &human(), 1, P2Decision::NeedMoreInfo).unwrap();
        let row = view(&conn, &task_id).rows.remove(0);
        assert_eq!(row.risks[0].decision, "needMoreInfo");
        assert_eq!(row.rules.risk.status, "pending");
        // 补资料之后可以再判定，新开一张判定单。
        decide(&mut conn, &human(), 2, P2Decision::ContinueWithConditions).unwrap();
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM ops_suggestions WHERE kind = 'selection.p2Review'"
            ),
            2
        );
        assert_eq!(tasks::board(&conn).unwrap()[0].p2_pending, 0);
        let row = view(&conn, &task_id).rows.remove(0);
        assert_eq!(row.rules.risk.status, "pass");
        assert_eq!(row.risks[0].decision, "continueWithConditions");
        assert_eq!(
            row.risks[0].decided_reason.as_deref(),
            Some("补齐 MSDS 后可做")
        );

        // P0 默认排除；放行只覆盖放行时的风险，之后新标记的 P0 仍然排除。
        flag(&mut conn, "baby").unwrap();
        assert_eq!(view(&conn, &task_id).rows[0].rules.risk.status, "exclude");
        release(&mut conn, &human(), &candidate_id, "risk", "老板确认可做").unwrap();
        let row = view(&conn, &task_id).rows.remove(0);
        assert_eq!(row.rules.risk.status, "pass");
        flag(&mut conn, "toys_games").unwrap();
        let row = view(&conn, &task_id).rows.remove(0);
        assert_eq!(row.rules.risk.status, "exclude");
        assert_eq!(row.conclusion.status, "exclude");
    }

    #[test]
    fn reporting_requires_a_completed_p2_decision_even_after_requesting_information() {
        let mut conn = db();
        let (task_id, candidate_id, evidence_id) = setup(&mut conn);
        shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        advance(&mut conn, &agent(), &task_id, Stage::Screening).unwrap();
        advance(&mut conn, &agent(), &task_id, Stage::Shortlisted).unwrap();
        shortlist::flag_risk(
            &mut conn,
            &agent(),
            NewRisk {
                candidate_id,
                evidence_id,
                code: "liquid_paste_powder".into(),
                note: None,
            },
            date(AS_OF),
        )
        .unwrap();
        let risk_id = view(&conn, &task_id).rows[0].risks[0].id.clone();
        let report = |conn: &mut Connection| advance(conn, &agent(), &task_id, Stage::Reporting);
        let decide = |conn: &mut Connection, version, decision| {
            shortlist::decide_p2(
                conn,
                &human(),
                P2DecisionInput {
                    risk_id: risk_id.clone(),
                    version,
                    decision,
                    reason: "核验材料".into(),
                },
                date(AS_OF),
            )
            .unwrap();
        };
        let before = tasks::get(&conn, &task_id).unwrap();
        assert!(report(&mut conn).unwrap_err().contains("P2"));
        assert_eq!(tasks::get(&conn, &task_id).unwrap(), before);
        decide(&mut conn, 1, P2Decision::NeedMoreInfo);
        assert_eq!(tasks::board(&conn).unwrap()[0].p2_pending, 1);
        assert!(report(&mut conn).unwrap_err().contains("P2"));
        decide(&mut conn, 2, P2Decision::ContinueWithConditions);
        assert_eq!(tasks::board(&conn).unwrap()[0].p2_pending, 0);
        assert_eq!(report(&mut conn).unwrap().status, Stage::Reporting);
    }

    #[test]
    fn release_cannot_follow_a_different_date_rule_version_or_replaced_evidence() {
        let mut conn = db();
        let (task_id, candidate_id, evidence_id) = setup(&mut conn);
        shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        small_market(&mut conn, &candidate_id, &evidence_id);
        release(&mut conn, &human(), &candidate_id, "cpc", "核对原始报价").unwrap();
        let next = shortlist::view(&conn, &task_id, date("2026-06-02")).unwrap();
        assert!(next.rows[0].rules.cpc.override_.as_ref().unwrap().stale);
        let cpc = params::list(&conn)
            .unwrap()
            .into_iter()
            .find(|p| p.key == "cpc_price_multiple")
            .unwrap();
        params::save(
            &mut conn,
            &human(),
            ParamInput {
                id: Some(cpc.id),
                key: cpc.key,
                table: cpc.table,
                version: 2,
                content: cpc.content,
                effective_from: cpc.effective_from,
                effective_to: None,
                status: Status::Active,
                document: Some("新版复核".into()),
            },
        )
        .unwrap();
        assert!(
            view(&conn, &task_id).rows[0]
                .rules
                .cpc
                .override_
                .as_ref()
                .unwrap()
                .stale
        );
        release(
            &mut conn,
            &human(),
            &candidate_id,
            "concentration",
            "核对销量",
        )
        .unwrap();
        let new_source = evidence(&mut conn, &task_id);
        set(
            &mut conn,
            &candidate_id,
            &new_source,
            &[(m::BRAND_TOP3, "63")],
        );
        assert!(
            view(&conn, &task_id).rows[0]
                .rules
                .concentration
                .override_
                .as_ref()
                .unwrap()
                .stale
        );
    }

    #[test]
    fn shortlist_relations_are_checked_in_the_application_and_use_local_integer_keys() {
        let mut conn = db();
        for table in [
            "ops_candidate_checks",
            "ops_candidate_risks",
            "ops_rule_overrides",
        ] {
            assert_eq!(
                count(
                    &conn,
                    &format!("SELECT count(*) FROM pragma_foreign_key_list('{table}')")
                ),
                0
            );
            assert_eq!(count(&conn, &format!("SELECT count(*) FROM pragma_table_info('{table}') WHERE pk=1 AND type='INTEGER'")), 1);
        }
        let (task_id, candidate_id, _) = setup(&mut conn);
        let other = task(&mut conn);
        let evidence_id = evidence(&mut conn, &other);
        shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        assert!(
            shortlist::set_check(&mut conn, &agent(), "missing", "niche", true, "可核对").is_err()
        );
        assert!(shortlist::flag_risk(
            &mut conn,
            &agent(),
            NewRisk {
                candidate_id,
                evidence_id,
                code: "liquid_paste_powder".into(),
                note: None,
            },
            date(AS_OF)
        )
        .is_err());
        assert!(view(&conn, &task_id).rows[0].risks.is_empty());
    }

    #[test]
    fn release_requires_the_reviewed_inputs_and_explicit_p0_confirmation() {
        let mut conn = db();
        let (task_id, candidate_id, evidence_id) = setup(&mut conn);
        shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        small_market(&mut conn, &candidate_id, &evidence_id);
        shortlist::flag_risk(
            &mut conn,
            &agent(),
            NewRisk {
                candidate_id: candidate_id.clone(),
                evidence_id: evidence_id.clone(),
                code: "baby".into(),
                note: None,
            },
            date(AS_OF),
        )
        .unwrap();
        let rules = view(&conn, &task_id).rows.remove(0).rules;
        let input = |rule: &str| OverrideInput {
            candidate_id: candidate_id.clone(),
            rule: rule.into(),
            review_key: rules.get(rule).review_key.clone(),
            reason: "已核对条件".into(),
            owner_confirmed: false,
            accessory_confirmed: false,
        };
        assert!(
            shortlist::override_rule(&mut conn, &human(), input("risk"), date(AS_OF))
                .unwrap_err()
                .contains("负责人")
        );
        set(
            &mut conn,
            &candidate_id,
            &evidence_id,
            &[(m::CORE_KEYWORD_CPC, "1.50")],
        );
        assert!(
            shortlist::override_rule(&mut conn, &human(), input("cpc"), date(AS_OF))
                .unwrap_err()
                .contains("刷新")
        );
        assert_eq!(count(&conn, "SELECT count(*) FROM ops_rule_overrides"), 0);
        let mut oversized = input("concentration");
        oversized.reason = "长".repeat(1001);
        assert!(shortlist::override_rule(&mut conn, &human(), oversized, date(AS_OF)).is_err());
    }

    #[test]
    fn a_final_p2_decision_cannot_be_replaced_without_a_request_for_more_information() {
        let mut conn = db();
        let (task_id, candidate_id, evidence_id) = setup(&mut conn);
        shortlist::load_default_rules(&mut conn, &human(), date("2026-01-01")).unwrap();
        shortlist::flag_risk(
            &mut conn,
            &agent(),
            NewRisk {
                candidate_id,
                evidence_id,
                code: "liquid_paste_powder".into(),
                note: None,
            },
            date(AS_OF),
        )
        .unwrap();
        let risk_id = view(&conn, &task_id).rows[0].risks[0].id.clone();
        let decide = |conn: &mut Connection, version, decision| {
            shortlist::decide_p2(
                conn,
                &human(),
                P2DecisionInput {
                    risk_id: risk_id.clone(),
                    version,
                    decision,
                    reason: "已核对".into(),
                },
                date(AS_OF),
            )
        };
        decide(&mut conn, 1, P2Decision::Exclude).unwrap();
        assert!(decide(&mut conn, 2, P2Decision::ContinueWithConditions).is_err());
        assert_eq!(view(&conn, &task_id).rows[0].rules.risk.status, "exclude");
        assert!(shortlist::report_exclusions(&conn, &task_id).is_err());
    }

    #[test]
    fn checks_are_validated_and_unchanged_writes_skip() {
        let mut conn = db();
        let (task_id, candidate_id, _) = setup(&mut conn);
        assert!(
            shortlist::set_check(&mut conn, &agent(), &candidate_id, "pretty", true, "x").is_err()
        );
        assert!(
            shortlist::set_check(&mut conn, &agent(), &candidate_id, "niche", true, " ").is_err()
        );
        let first =
            shortlist::set_check(&mut conn, &agent(), &candidate_id, "niche", true, "日销 80")
                .unwrap();
        let same =
            shortlist::set_check(&mut conn, &agent(), &candidate_id, "niche", true, "日销 80")
                .unwrap();
        assert_eq!(first.version, same.version);
        let checks = view(&conn, &task_id).rows.remove(0).checks;
        assert_eq!((checks.len(), checks[0].passed), (1, true));
    }
}

mod tool_contracts;

mod model_prices;

mod rates;

mod workflow;

mod products;

mod conversations;
