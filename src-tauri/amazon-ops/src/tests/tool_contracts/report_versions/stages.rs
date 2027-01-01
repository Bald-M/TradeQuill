//! 产品被排除、数据过期、发货日已过或评分规则换版之后，以及两个窗口同时评审时，
//! 哪些结论还能给，任务阶段怎么走。
use super::*;

/// 标一条 P1 风险并放行，返回这次放行。
pub(super) fn release(case: &mut Case, index: usize) -> shortlist::RevokeInput {
    let risk = shortlist::NewRisk {
        candidate_id: case.candidates[index].clone(),
        code: "electronics".into(),
        evidence_id: case.evidence.clone(),
        note: None,
    };
    shortlist::flag_risk(&mut case.db, &agent(), risk, date(SHIP)).unwrap();
    release_again(case, index)
}

fn release_again(case: &mut Case, index: usize) -> shortlist::RevokeInput {
    release_for(case, index, "已核实是不带电的配件")
}

pub(super) fn release_for(case: &mut Case, index: usize, reason: &str) -> shortlist::RevokeInput {
    let candidate = case.candidates[index].clone();
    let board = json!(shortlist::view(&case.db, &case.task, date(SHIP)).unwrap());
    let row = array(&board["rows"]).iter().find(|r| r["id"] == candidate);
    let input = shortlist::OverrideInput {
        candidate_id: candidate,
        rule: "risk".into(),
        reason: reason.into(),
        review_key: row.unwrap()["rules"]["risk"]["reviewKey"]
            .as_str()
            .unwrap()
            .into(),
        owner_confirmed: true,
        accessory_confirmed: true,
    };
    let saved = shortlist::override_rule(&mut case.db, &human(), input, date(SHIP)).unwrap();
    shortlist::RevokeInput {
        id: saved.id,
        version: saved.version,
    }
}

fn revoke(case: &mut Case, release: shortlist::RevokeInput) {
    shortlist::revoke_override(&mut case.db, &human(), release).unwrap();
}

fn now_at(case: &Case) -> Stage {
    stage(&case.db, &case.task)
}

fn keep_blockers(view: &Value) -> Vec<&str> {
    array(&view["keepBlockers"])
        .iter()
        .map(|blocker| blocker["code"].as_str().unwrap())
        .collect()
}

#[test]
fn a_task_whose_products_are_all_excluded_waits_until_the_owner_drops_them() {
    let mut case = drafted();
    exclude(&mut case, 1);
    let released = release(&mut case, 0);
    progress(&mut case.db, &case.lease, "reviewing");

    // 只剩的产品被撤销放行。没有可评审的产品不等于都已砍。
    revoke(&mut case, released);
    assert_eq!(now_at(&case), Stage::Reviewing);
    conclude(&mut case, 0, Verdict::Undecided).unwrap();
    assert_eq!(now_at(&case), Stage::Reviewing);

    // 重新放行后，已有的结论重新计入，也还能改成「留」。
    let released = release_again(&mut case, 0);
    assert_eq!(now_at(&case), Stage::Undecided);
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    assert_eq!(now_at(&case), Stage::Vetting);

    // 排雷中撤销放行：原样再保存一次「留」被拒绝，任务停在原处。
    revoke(&mut case, released);
    assert_eq!(now_at(&case), Stage::Vetting);
    let error = conclude(&mut case, 0, Verdict::Keep).unwrap_err();
    assert_eq!(error.code, "OPS_DECISION_REJECTED");
    assert_eq!(error.message, "该产品已被风险规则排除，不能选「留」。");
    assert_eq!(now_at(&case), Stage::Vetting);
    let (report, _) = latest(&case.db, &case.candidates[0]);
    let shown = view(&mut case.db, &report);
    assert_eq!(keep_blockers(&shown), ["excluded"]);
    assert!(blockers(&shown).contains(&"excluded".to_string()));

    let released = release_again(&mut case, 0);
    assert_eq!(now_at(&case), Stage::Vetting);
    let shown = view(&mut case.db, &report);
    assert_eq!(shown["decision"]["decision"], "keep");
    assert!(keep_blockers(&shown).is_empty());

    // 负责人明确选「砍」，任务才结束。
    revoke(&mut case, released);
    conclude(&mut case, 0, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Dropped);
}

#[test]
fn a_verdict_counts_only_while_its_version_is_the_latest() {
    let mut case = reviewing();
    conclude(&mut case, 0, Verdict::Drop).unwrap();
    // 换发货日另存一版后，旧版上的「砍」不再计入，要在新版上重新确认。
    let candidate = case.candidates[0].clone();
    let next = reports::generate(&mut case.db, &human(), &candidate, &options("2026-05-02"));
    assert!(next.unwrap().created);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Reviewing);
    conclude(&mut case, 0, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Dropped);
}

#[test]
fn an_old_version_only_says_that_it_is_not_the_latest() {
    let (mut case, report) = vetted();
    let candidate = case.candidates[0].clone();
    let next = reports::generate(&mut case.db, &human(), &candidate, &options("2026-05-02"));
    let next = next.unwrap().id;
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    // 最新版照常逐条列出还差什么。
    let shown = view(&mut case.db, &next);
    assert_eq!(blockers(&shown), ["checklist", "score"]);
    // 「留」是在第 2 版给的。第 1 版上什么都做不了，不能再要求在本版重新给出结论。
    let old = view(&mut case.db, &report);
    assert_eq!(
        old["blockers"],
        json!([{"code":"locked","message":"这不是最新版，请在最新版上操作。"}])
    );
    let input = finalizing(&case, &report, &COMPETITORS);
    let error = finalize(&mut case, &input).unwrap_err();
    assert_eq!(error.code, "OPS_FINALIZE_BLOCKED");
    assert_eq!(
        error.message,
        "还不能定款：这不是最新版，请在最新版上操作。"
    );
}

#[test]
fn products_ruled_out_by_people_do_not_end_the_task_without_a_verdict() {
    let mut case = reviewing();
    exclude(&mut case, 0);
    assert_eq!(now_at(&case), Stage::Reviewing);
    // 两个产品都被人判为「排除」，但负责人还没有给过结论，已砍又不能撤回。
    exclude(&mut case, 1);
    assert_eq!(now_at(&case), Stage::Reviewing);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Dropped);
}

/// 概览里第二个产品被排除的原因，以及人是否已经判为「排除」。
fn exclusion(case: &mut Case) -> (Value, bool) {
    let row = overview(case)["candidates"][1].clone();
    assert_eq!(row["excluded"], row["exclusionReasons"] != json!([]));
    (row["exclusionReasons"].clone(), row["ruledOut"] == true)
}

#[test]
fn the_overview_says_which_risk_excluded_a_product_and_whether_it_can_be_released() {
    let mut case = drafted();
    assert_eq!(exclusion(&mut case), (json!([]), false));
    let risk = shortlist::NewRisk {
        candidate_id: case.candidates[1].clone(),
        code: "electronics".into(),
        evidence_id: case.evidence.clone(),
        note: Some("带锂电池".into()),
    };
    shortlist::flag_risk(&mut case.db, &agent(), risk, date(SHIP)).unwrap();
    let unreleased = "P1 电子产品：没有放行，备注：带锂电池";
    assert_eq!(exclusion(&mut case), (json!([unreleased]), false));

    let released = release_again(&mut case, 1);
    assert_eq!(exclusion(&mut case), (json!([]), false));
    // 规则换版后原放行失效，和没有放行过不是一回事。
    renew(&mut case, "screen_rule/risk_levels", |_| {});
    let stale = "P1 电子产品：原放行已失效，须重新核对，备注：带锂电池";
    assert_eq!(exclusion(&mut case), (json!([stale]), false));
    revoke(&mut case, released);
    assert_eq!(exclusion(&mut case), (json!([unreleased]), false));

    // P2 判为「排除」后不能再放行，其他原因仍一并列出。
    exclude(&mut case, 1);
    let ruled_out = "P2 液体、膏体或粉末：判为「排除」，理由：不做液体";
    assert_eq!(exclusion(&mut case), (json!([unreleased, ruled_out]), true));
}

#[test]
fn excluding_the_last_open_product_moves_the_board_in_the_same_transaction() {
    use Verdict::*;
    let expected = [
        (Keep, Stage::Vetting),
        (Undecided, Stage::Undecided),
        (Drop, Stage::Dropped),
    ];
    for (decision, expected) in expected {
        // 人把 P2 判为「排除」。
        let mut case = reviewing();
        conclude(&mut case, 0, decision).unwrap();
        exclude(&mut case, 1);
        assert_eq!(now_at(&case), expected, "{decision:?}");
        let decisions = "SELECT count(*) FROM ops_report_decisions";
        assert_eq!(count(&case.db, decisions), 1, "不另存结论");

        // 历史 P2 判定单没有风险行，同样要核对。
        let mut case = reviewing();
        conclude(&mut case, 0, decision).unwrap();
        let candidate = case.candidates[1].clone();
        let legacy = NewSuggestion {
            task_id: Some(case.task.clone()),
            kind: tasks::P2_REVIEW_KIND.into(),
            params: json!({"candidateId":candidate,"code":"liquid_paste_powder"}),
            basis: Basis {
                evidence: vec![case.evidence.clone()],
                calculations: Vec::new(),
            },
        };
        let legacy = crate::suggestions::create(&mut case.db, &agent(), legacy).unwrap();
        let judged = shortlist::P2DecisionInput {
            risk_id: legacy.id,
            version: 1,
            decision: shortlist::P2Decision::Exclude,
            reason: "不做液体".into(),
        };
        assert_eq!(now_at(&case), Stage::Reviewing);
        shortlist::decide_legacy_p2(&mut case.db, &human(), judged, &candidate).unwrap();
        assert_eq!(now_at(&case), expected, "{decision:?}");
        let reason = "历史 P2 液体、膏体或粉末：判为「排除」，理由：不做液体";
        assert_eq!(exclusion(&mut case), (json!([reason]), true));
    }

    // 撤销放行，以及风险分级规则另存新版后原放行失效。
    for renewed in [false, true] {
        let mut case = drafted();
        let released = release(&mut case, 1);
        progress(&mut case.db, &case.lease, "reviewing");
        conclude(&mut case, 0, Keep).unwrap();
        assert_eq!(now_at(&case), Stage::Reviewing);
        if renewed {
            renew(&mut case, "screen_rule/risk_levels", |_| {});
        } else {
            revoke(&mut case, released);
        }
        assert_eq!(overview(&mut case)["candidates"][1]["excluded"], true);
        assert_eq!(now_at(&case), Stage::Vetting, "{renewed}");
    }
}

#[test]
fn a_product_that_can_be_released_again_is_not_dropped_with_the_others() {
    let mut case = drafted();
    let released = release(&mut case, 1);
    progress(&mut case.db, &case.lease, "reviewing");
    conclude(&mut case, 0, Verdict::Drop).unwrap();
    // 已砍不能撤回。放行失效时必须先撤销才能重新放行，撤销的一刻不能把任务结束掉。
    revoke(&mut case, released);
    assert_eq!(now_at(&case), Stage::Reviewing);
    let released = release_again(&mut case, 1);
    conclude(&mut case, 1, Verdict::Keep).unwrap();
    assert_eq!(now_at(&case), Stage::Vetting);
    revoke(&mut case, released);
    assert_eq!(now_at(&case), Stage::Vetting);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Dropped);
}

#[test]
fn a_product_excluded_before_the_review_is_not_waited_for() {
    let mut case = drafted();
    let released = release(&mut case, 1);
    revoke(&mut case, released);
    progress(&mut case.db, &case.lease, "reviewing");
    // 它没有报告，给不了结论。一直等下去，任务就结束不了。
    conclude(&mut case, 0, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Dropped);

    // 评审中重新放行的，要等它生成报告并给出结论。
    let mut case = drafted();
    let released = release(&mut case, 1);
    revoke(&mut case, released);
    progress(&mut case.db, &case.lease, "reviewing");
    release_again(&mut case, 1);
    conclude(&mut case, 0, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Reviewing);
    let candidate = case.candidates[1].clone();
    reports::generate(&mut case.db, &human(), &candidate, &options(SHIP)).unwrap();
    conclude(&mut case, 1, Verdict::Undecided).unwrap();
    assert_eq!(now_at(&case), Stage::Undecided);
}

/// 第一个候选带一条已放行的风险，只差定款；第二个候选还是「待定」。
fn vetted_with_release() -> (Case, String, shortlist::RevokeInput) {
    let mut case = drafted();
    let released = release(&mut case, 0);
    progress(&mut case.db, &case.lease, "reviewing");
    let report = vet(&mut case, 0);
    conclude(&mut case, 1, Verdict::Undecided).unwrap();
    (case, report, released)
}

#[test]
fn a_product_excluded_after_it_was_finalized_still_counts_as_finalized() {
    let (mut case, report, released) = vetted_with_release();
    let input = finalizing(&case, &report, &COMPETITORS);
    finalize(&mut case, &input).unwrap();
    assert_eq!(now_at(&case), Stage::Vetting);
    revoke(&mut case, released);
    assert_eq!(now_at(&case), Stage::Vetting);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Finalized);
}

#[test]
fn a_finalized_product_does_not_end_the_task_while_another_can_be_released_again() {
    let mut case = drafted();
    let released = release(&mut case, 1);
    progress(&mut case.db, &case.lease, "reviewing");
    let report = vet(&mut case, 0);
    conclude(&mut case, 1, Verdict::Undecided).unwrap();
    revoke(&mut case, released);
    let input = finalizing(&case, &report, &COMPETITORS);
    finalize(&mut case, &input).unwrap();
    // 已定款的任务不能再打开，另一个产品重新放行后还要能继续评审。
    assert_eq!(now_at(&case), Stage::Vetting);
    release_again(&mut case, 1);
    assert_eq!(now_at(&case), Stage::Vetting);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Finalized);
}

#[test]
fn a_held_task_is_checked_when_it_resumes_and_never_blocks_the_revocation() {
    for exception in [false, true] {
        let mut case = drafted();
        let released = release(&mut case, 1);
        progress(&mut case.db, &case.lease, "reviewing");
        conclude(&mut case, 0, Verdict::Keep).unwrap();
        if exception {
            let version = tasks::get(&case.db, &case.task).unwrap().version;
            let kind = ExceptionKind::DataMissing;
            tasks::report_exception(&mut case.db, &agent(), &case.task, version, kind, None)
                .unwrap();
        } else {
            action(&mut case.db, &case.task, Action::Pause);
        }
        revoke(&mut case, released);
        assert_eq!(overview(&mut case)["candidates"][1]["excluded"], true);
        assert_eq!(now_at(&case), Stage::Reviewing);
        let task = tasks::get(&case.db, &case.task).unwrap();
        let input = TaskAction {
            id: task.id,
            version: task.version,
            action: if exception {
                Action::ResolveException
            } else {
                Action::Resume
            },
        };
        let resumed = tasks::act(&mut case.db, &human(), input).unwrap();
        assert_eq!(resumed.status, Stage::Vetting, "返回核对后的阶段");
        assert_eq!(resumed, tasks::get(&case.db, &case.task).unwrap());
    }
}

#[test]
fn a_stage_that_cannot_be_saved_rolls_back_the_exclusion() {
    let mut case = drafted();
    let released = release(&mut case, 1);
    progress(&mut case.db, &case.lease, "reviewing");
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    case.db
        .execute_batch(
            "CREATE TEMP TRIGGER stage_fails BEFORE INSERT ON ops_audit_log
             WHEN NEW.entity='ops_tasks' BEGIN SELECT RAISE(ABORT,'forced'); END;",
        )
        .unwrap();
    let before = fingerprint(&case.db);
    assert!(shortlist::revoke_override(&mut case.db, &human(), released).is_err());
    assert_eq!(fingerprint(&case.db), before);
    assert_eq!(overview(&mut case)["candidates"][1]["excluded"], false);
}

/// 让当日风险分级和发货日的分级可以不同。
fn rules_before_april(case: &mut Case, edit: impl FnOnce(&mut Value)) {
    case.db
        .execute(
            "UPDATE ops_params SET effective_from='2026-04-01' WHERE param_key='risk_levels'",
            [],
        )
        .unwrap();
    let rules = params::list(&case.db).unwrap();
    let rule = rules.into_iter().find(|rule| rule.key == "risk_levels");
    let mut earlier = param(None, 1, "0", Status::Active);
    (earlier.key, earlier.content) = ("risk_levels".into(), rule.unwrap().content);
    earlier.effective_to = Some("2026-04-01".into());
    let Content::Json(rules) = &mut earlier.content else {
        unreachable!()
    };
    edit(rules);
    params::save(&mut case.db, &human(), earlier).unwrap();
}

#[test]
fn unresolved_risks_today_only_block_the_affected_product() {
    let mut case = drafted();
    let code = "head_concentration";
    rules_before_april(&mut case, |rules| {
        rules["P3"]
            .as_array_mut()
            .unwrap()
            .retain(|item| item != code);
        rules["P2"].as_array_mut().unwrap().push(json!(code));
    });
    let risk = shortlist::NewRisk {
        candidate_id: case.candidates[0].clone(),
        code: code.into(),
        evidence_id: case.evidence.clone(),
        note: None,
    };
    shortlist::flag_risk(&mut case.db, &agent(), risk, date(SHIP)).unwrap();
    progress(&mut case.db, &case.lease, "reviewing");
    let report = vet(&mut case, 0);
    let other = vet(&mut case, 1);
    let today = "2026-03-15";
    let input = finalizing(&case, &report, &COMPETITORS);
    let before = fingerprint(&case.db);
    let shown = view_on(&mut case.db, &report, today);
    assert_eq!(shown["stale"], false);
    assert_eq!(keep_blockers(&shown), ["riskPending"]);
    assert_eq!(blockers(&shown), ["riskPending"]);
    assert!(conclude_on(&mut case, 0, Verdict::Keep, today).is_err());
    let error = finalize_by(&mut case, &human(), &input, today).unwrap_err();
    assert_eq!(error.code, "OPS_FINALIZE_BLOCKED");
    assert_eq!(fingerprint(&case.db), before);
    assert!(blockers(&view_on(&mut case.db, &other, today)).is_empty());
    assert!(blockers(&view(&mut case.db, &report)).is_empty());
}

#[test]
fn finalizing_checks_the_risk_rules_of_that_day() {
    let mut case = drafted();
    // 风险规则分两段生效，放行只在后一段有效。
    rules_before_april(&mut case, |_| {});
    release(&mut case, 0);
    progress(&mut case.db, &case.lease, "reviewing");
    let report = vet(&mut case, 0);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(now_at(&case), Stage::Vetting);
    assert!(blockers(&view(&mut case.db, &report)).is_empty());

    let other_day = "2026-03-15";
    let shown = view_on(&mut case.db, &report, other_day);
    assert_eq!(keep_blockers(&shown), ["excluded"]);
    assert_eq!(blockers(&shown), ["excluded"]);
    let input = finalizing(&case, &report, &COMPETITORS);
    let error = finalize_by(&mut case, &human(), &input, other_day).unwrap_err();
    assert_eq!(error.code, "OPS_FINALIZE_BLOCKED");
    assert_eq!(
        error.message,
        "还不能定款：该产品已被风险规则排除，不能定款。"
    );
    finalize(&mut case, &input).unwrap();
}

#[test]
fn a_rule_that_expires_without_a_write_is_settled_by_the_next_verdict() {
    let mut case = drafted();
    release(&mut case, 1);
    progress(&mut case.db, &case.lease, "reviewing");
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    let waiting = |view: &Value| {
        let found = array(&view["blockers"])
            .iter()
            .find(|b| b["code"] == "stage");
        found.unwrap()["message"].as_str().unwrap().to_string()
    };
    assert!(waiting(&view(&mut case.db, &report)).contains("请先给其余产品的最新版给出结论"));
    // 风险规则换到下一段生效期，原放行不再有效，但没有任何写入。
    let risk = "UPDATE ops_params SET uid=?1 WHERE param_key='risk_levels'";
    let next = "00000000-0000-7000-8000-000000000001";
    case.db.execute(risk, [next]).unwrap();
    assert_eq!(overview(&mut case)["candidates"][1]["excluded"], true);
    assert_eq!(now_at(&case), Stage::Reviewing);
    let hint = waiting(&view(&mut case.db, &report));
    assert!(hint.contains("请再保存一次本产品的结论"), "{hint}");
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    assert_eq!(now_at(&case), Stage::Vetting);
}

#[test]
fn only_an_up_to_date_version_can_be_kept() {
    let mut case = reviewing();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    let fresh = view(&mut case.db, &report);
    assert!(
        keep_blockers(&fresh).is_empty(),
        "{}",
        fresh["keepBlockers"]
    );
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    // 新数据会让 G1 变成「排除」。旧版上的门禁仍显示通过，不能凭它留。
    let metric = "UPDATE ops_metrics SET value='100000' WHERE name='top100_monthly_units'";
    case.db.execute(metric, []).unwrap();
    let shown = view(&mut case.db, &report);
    assert_eq!(gate(&shown, "G1")["status"], "pass");
    assert_eq!(keep_blockers(&shown), ["stale"]);
    let before = fingerprint(&case.db);
    let error = conclude(&mut case, 0, Verdict::Keep).unwrap_err();
    assert_eq!(error.code, "OPS_DECISION_REJECTED");
    assert!(
        error.message.contains("请先生成新版本"),
        "{}",
        error.message
    );
    assert_eq!(fingerprint(&case.db), before);
    // 待定和砍不受影响。
    conclude(&mut case, 0, Verdict::Undecided).unwrap();
    assert!(conclude(&mut case, 0, Verdict::Keep).is_err());
    conclude(&mut case, 0, Verdict::Drop).unwrap();

    let next =
        reports::generate(&mut case.db, &human(), &case.candidates[0], &options(SHIP)).unwrap();
    assert_eq!(keep_blockers(&view(&mut case.db, &next.id)), ["gateFailed"]);
    let error = conclude(&mut case, 0, Verdict::Keep).unwrap_err();
    assert!(error.message.contains("G1"), "{}", error.message);
}

#[test]
fn a_passed_ship_date_allows_neither_keeping_nor_finalizing() {
    let (mut case, report) = vetted();
    let next_day = "2026-05-02";
    assert_eq!(view(&mut case.db, &report)["shipPassed"], false);
    let shown = view_on(&mut case.db, &report, next_day);
    assert_eq!(shown["shipPassed"], true);
    assert_eq!(shown["stale"], false, "与数据、参数变化分开");
    assert_eq!(keep_blockers(&shown), ["shipPassed"]);
    assert_eq!(blockers(&shown), ["shipPassed"]);
    let input = finalizing(&case, &report, &COMPETITORS);
    let error = finalize_by(&mut case, &human(), &input, next_day).unwrap_err();
    assert_eq!(
        error.message,
        "还不能定款：计划发货日已过，请按新的发货日生成新版本。"
    );
    let error = conclude_on(&mut case, 0, Verdict::Keep, next_day).unwrap_err();
    assert_eq!(error.message, "计划发货日已过，请按新的发货日生成新版本。");
    conclude_on(&mut case, 0, Verdict::Undecided, next_day).unwrap();

    let candidate = case.candidates[0].clone();
    let next = reports::generate(&mut case.db, &human(), &candidate, &options(next_day)).unwrap();
    let shown = view_on(&mut case.db, &next.id, next_day);
    assert_eq!(shown["shipPassed"], false, "发货日当天仍然有效");
    assert!(keep_blockers(&shown).is_empty());
    conclude_on(&mut case, 0, Verdict::Keep, next_day).unwrap();
    // 旧版只供查看，不提示重新生成。
    let old = view_on(&mut case.db, &report, next_day);
    assert_eq!(old["shipPassed"], false);
}

#[test]
fn a_changed_scoring_rule_reopens_g8_until_the_report_is_scored_again() {
    let (mut case, report) = vetted();
    let scored = view(&mut case.db, &report);
    assert_eq!(scored["conclusion"]["band"], "strong");
    renew(&mut case, "screen_rule/score_conditional_min", |value| {
        *value = Content::Number("80".into());
    });
    let shown = view(&mut case.db, &report);
    let g8 = gate(&shown, "G8");
    assert_eq!(g8["status"], "pending");
    assert_eq!(g8["reasons"], json!(["评分规则已变化，请重新评分。"]));
    assert_eq!(shown["stale"], false, "报告内容不含评分规则");
    assert_eq!(keep_blockers(&shown), ["score"]);
    assert_eq!(blockers(&shown), ["score"]);
    // 已保存的分数按评分时的满分和最低分显示，不套用新规则给出结论。
    assert_eq!(shown["score"], scored["score"]);
    assert!(shown["conclusion"].is_null());
    let error = conclude(&mut case, 0, Verdict::Keep).unwrap_err();
    assert_eq!(error.message, "评分规则已变化，请重新评分。");
    let input = finalizing(&case, &report, &COMPETITORS);
    let error = finalize(&mut case, &input).unwrap_err();
    assert!(error.message.contains("请重新评分"), "{}", error.message);

    // 规则换过以后，旧窗口重发相同分数不能代替看过本次评分后重新确认。
    let mut again = scoring(&report, STRONG);
    let before = fingerprint(&case.db);
    let error = reports::score(&mut case.db, &human(), &again).unwrap_err();
    assert_eq!(error.code, "OPS_REPORT_CHANGED");
    assert_eq!(fingerprint(&case.db), before);
    again.calculation_id = shown_id(&shown["score"]["calculationId"]);
    reports::score(&mut case.db, &human(), &again).unwrap();
    assert_eq!(gate(&view(&mut case.db, &report), "G8")["status"], "pass");
    // 满分或最低分换版，同样要重新评分；旧版按当时的规则显示。
    renew(&mut case, "screen_rule/score_dimensions", |_| {});
    let shown = view(&mut case.db, &report);
    assert_eq!(gate(&shown, "G8")["status"], "pending");
    let candidate = case.candidates[0].clone();
    let next = options("2026-05-02");
    reports::generate(&mut case.db, &human(), &candidate, &next).unwrap();
    let old = view(&mut case.db, &report);
    assert_eq!(gate(&old, "G8")["status"], "pass");
    assert_eq!(old["conclusion"]["band"], "strong");
}

/// 清单里各项是否完成，按模板顺序。
fn done(view: &Value) -> Vec<bool> {
    let items = array(&view["vetting"]);
    items.iter().map(|i| i["done"].as_bool().unwrap()).collect()
}

#[test]
fn changed_checklist_requirements_need_a_new_report_and_new_evidence() {
    let (mut case, report) = vetted();
    let input = finalizing(&case, &report, &COMPETITORS);
    let old = view(&mut case.db, &report);
    assert!(blockers(&old).is_empty());
    // 只改拿样要求，抽样名次和对标数量没变。
    let template = json!({
        "items": [
            {"code":"samples","label":"至少 5 家供应商拿样"},
            {"code":"negotiate","label":"砍价"}
        ],
        "competitorMin":3,"competitorMax":7,
        "sampleRanks":{"head":[1,2,5],"mid":[20,30],"tail":[70,90]}
    });
    configure(&mut case.db, "selection.vetting", "checklist", template);
    let before = fingerprint(&case.db);
    assert!(finalize(&mut case, &input)
        .unwrap_err()
        .message
        .contains("生成新版本"));
    assert_eq!(fingerprint(&case.db), before);
    let stale = view(&mut case.db, &report);
    assert_eq!(stale["stale"], true);
    assert_eq!(stale["vetting"], old["vetting"]);
    let next =
        reports::generate(&mut case.db, &human(), &case.candidates[0], &options(SHIP)).unwrap();
    assert!(next.created);
    let diff = json!(reports::compare(&mut case.db, &report, &next.id).unwrap());
    assert!(array(&diff["params"]["after"])
        .iter()
        .any(|entry| entry["table"] == "selection.vetting"
            && entry["key"] == "checklist"
            && entry["version"] == 1));
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    let now = view(&mut case.db, &next.id);
    assert_eq!(done(&now), [false, true]);
    assert_eq!(now["vetting"][0]["note"], "");
    assert_eq!(now["vetting"][1]["note"], "已核对第 1 版");
    // 同样内容另存一个参数版本，也能追溯换过版本。
    renew(&mut case, "selection.vetting/checklist", |_| {});
    assert_eq!(view(&mut case.db, &next.id)["stale"], true);
}

#[test]
fn a_checklist_from_an_older_report_is_read_only() {
    let (mut case, report) = vetted();
    let old = view(&mut case.db, &report);
    let item = &old["vetting"][0];
    let edit = VettingInput {
        id: item["id"].as_str().unwrap().into(),
        version: item["version"].as_i64().unwrap(),
        done: false,
        note: "在旧窗口修改".into(),
    };
    let next = reports::generate(
        &mut case.db,
        &human(),
        &case.candidates[0],
        &options("2026-05-02"),
    )
    .unwrap();
    assert!(next.created);
    let before = fingerprint(&case.db);
    let err = reports::update_vetting(&mut case.db, &human(), &edit).unwrap_err();
    assert_eq!(err.code, "OPS_REPORT_CHANGED");
    assert_eq!(fingerprint(&case.db), before);
    assert_eq!(view(&mut case.db, &next.id)["vetting"], old["vetting"]);
}

#[test]
fn the_checklist_comes_from_the_last_kept_verdict() {
    let mut case = reviewing();
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    let kept = view(&mut case.db, &report);
    for index in [0, 3] {
        let tick = VettingInput {
            id: kept["vetting"][index]["id"].as_str().unwrap().into(),
            version: 1,
            done: true,
            note: "按第 1 版核对".into(),
        };
        reports::update_vetting(&mut case.db, &human(), &tick).unwrap();
    }
    let ticked = [true, false, false, true, false];

    // 同一版只改理由，核对过的利润仍然有效。
    let mut reworded = verdict(&case.db, &case.task, &report, Verdict::Keep);
    reworded.reason = "补充理由".into();
    reports::conclude(&mut case.db, &LocalKey, &human(), &reworded, date(TODAY)).unwrap();
    let shown = view(&mut case.db, &report);
    assert_eq!(done(&shown), ticked);
    assert_eq!(shown["vetting"][3]["note"], "按第 1 版核对");

    // 中间改过待定、砍（另一个产品重新待定，任务没有结束），再留时带回来。
    conclude(&mut case, 1, Verdict::Undecided).unwrap();
    for between in [Verdict::Undecided, Verdict::Drop] {
        conclude(&mut case, 0, between).unwrap();
        assert_eq!(view(&mut case.db, &report)["vetting"], json!([]));
        conclude(&mut case, 0, Verdict::Keep).unwrap();
        assert_eq!(done(&view(&mut case.db, &report)), ticked, "{between:?}");
    }

    // 换了版本才需要重新核对利润，中间隔着「待定」也一样。
    conclude(&mut case, 0, Verdict::Undecided).unwrap();
    let candidate = case.candidates[0].clone();
    let next = options("2026-05-02");
    let next = reports::generate(&mut case.db, &human(), &candidate, &next).unwrap();
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    let carried = view(&mut case.db, &next.id);
    assert_eq!(done(&carried), [true, false, false, false, false]);
    assert_eq!(carried["vetting"][0]["note"], "按第 1 版核对");
    assert_eq!(carried["vetting"][3]["note"], "");
}

/// 结论没有带动任务阶段时任务版本不变，只核对它发现不了另一个窗口刚给的结论。
#[test]
fn a_verdict_from_another_window_is_not_replaced_unseen() {
    // 甲还没有结论；或者甲已定款，乙一选「砍」任务就结束，不能再改回来。
    for finalized in [false, true] {
        let mut case = reviewing();
        if finalized {
            let first = vet(&mut case, 0);
            conclude(&mut case, 1, Verdict::Undecided).unwrap();
            let input = finalizing(&case, &first, &COMPETITORS);
            finalize(&mut case, &input).unwrap();
        }
        let (report, _) = latest(&case.db, &case.candidates[1]);
        // 两个窗口读到的内容相同。
        let keep = verdict(&case.db, &case.task, &report, Verdict::Keep);
        let mut stale = verdict(&case.db, &case.task, &report, Verdict::Drop);
        let save = |db: &mut Connection, input: &ConcludeInput| {
            reports::conclude(db, &LocalKey, &human(), input, date(TODAY))
        };
        save(&mut case.db, &keep).unwrap();
        let task = tasks::get(&case.db, &case.task).unwrap();
        assert_eq!(task.version, stale.task_version, "任务版本发现不了");
        let (before, shown) = (fingerprint(&case.db), view(&mut case.db, &report));

        let error = save(&mut case.db, &stale).unwrap_err();
        assert_eq!(error.code, "OPS_REPORT_CHANGED");
        assert_eq!(error.message, "结论已被更新，请刷新后重试。");
        assert_eq!(fingerprint(&case.db), before);
        assert_eq!(view(&mut case.db, &report), shown, "结论和清单都没有变");
        assert_eq!(now_at(&case), task.status);
        // 同一窗口原样重复提交仍然接受，不另存。
        save(&mut case.db, &keep).unwrap();
        assert_eq!(fingerprint(&case.db), before);

        // 看过那次结论之后可以改。
        stale.decision_id = shown_id(&shown["decision"]["id"]);
        save(&mut case.db, &stale).unwrap();
        let expected = [Stage::Reviewing, Stage::Finalized][usize::from(finalized)];
        assert_eq!(now_at(&case), expected);
    }
}

#[test]
fn a_score_from_another_window_is_not_replaced_unseen() {
    let mut case = reviewing();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    // 两个窗口都显示「未评分」，先保存的一份有一个维度低于最低分。
    let low = scoring(&report, ["1", "13", "13", "17", "17", "9"]);
    let mut stale = scoring(&report, STRONG);
    reports::score(&mut case.db, &human(), &low).unwrap();
    let (before, shown) = (fingerprint(&case.db), view(&mut case.db, &report));
    assert_eq!(gate(&shown, "G8")["status"], "review");

    let error = reports::score(&mut case.db, &human(), &stale).unwrap_err();
    assert_eq!(error.code, "OPS_REPORT_CHANGED");
    assert_eq!(error.message, "评分已被更新，请刷新后重试。");
    assert_eq!(fingerprint(&case.db), before);
    assert_eq!(view(&mut case.db, &report), shown);
    // 原样重发不新增计算记录，也不让已经读到这份评分的窗口失效。
    reports::score(&mut case.db, &human(), &low).unwrap();
    assert_eq!(fingerprint(&case.db), before);
    assert_eq!(view(&mut case.db, &report), shown);

    // 看过那次评分之后可以重新评分。
    let shown = view(&mut case.db, &report);
    assert_eq!(shown["score"]["total"], "70");
    stale.calculation_id = shown_id(&shown["score"]["calculationId"]);
    reports::score(&mut case.db, &human(), &stale).unwrap();
    assert_eq!(gate(&view(&mut case.db, &report), "G8")["status"], "pass");
}
