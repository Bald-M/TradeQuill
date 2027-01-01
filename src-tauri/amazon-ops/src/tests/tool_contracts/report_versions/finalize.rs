//! 从新建任务走到定款，以及每一种不能定款的情况。首批方案都由补货模块按证据和参数算出并保存。
use super::*;
use crate::replenish::Finalizable;
use crate::reports::{finalize_in, record_finalization, Access};
use std::path::Path;

/// 某张表的审计，按写入先后返回操作人和内容。
fn audited(db: &Connection, entity: &str) -> Vec<(String, Value)> {
    let mut stmt = db
        .prepare("SELECT updated_by, detail FROM ops_audit_log WHERE entity=?1 ORDER BY rowid")
        .unwrap();
    let rows = stmt.query_map([entity], |r| {
        Ok((r.get(0)?, r.get::<_, Option<String>>(1)?))
    });
    rows.unwrap()
        .map(|row| {
            let (by, detail) = row.unwrap();
            let detail = detail.map_or(Value::Null, |text| serde_json::from_str(&text).unwrap());
            (by, detail)
        })
        .collect()
}

/// 第一个候选的定款记录：方案的计算编号和操作人。
fn handed_over(case: &Case) -> Option<(String, String)> {
    let row = case.db.query_row(
        "SELECT plan_calculation_id, updated_by FROM ops_finalizations WHERE candidate_id=?1",
        [&case.candidates[0]],
        |r| Ok((r.get(0)?, r.get(1)?)),
    );
    row.ok()
}

fn number(value: &str) -> impl FnOnce(&mut Content) + '_ {
    |content| *content = Content::Number(value.into())
}

#[test]
fn from_a_new_task_to_a_finalized_product() {
    // 人建任务；Agent 领取后提交候选、证据、采购价和六个段落，再提交评审。
    let mut case = drafted();
    progress(&mut case.db, &case.lease, "reviewing");
    // 负责人评分、给结论、逐项核对排雷清单。
    let report = check_off(&mut case, 0);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Vetting);
    let shown = view(&mut case.db, &report);
    let missing = "还没有人保存过首批方案。";
    assert_eq!(
        shown["blockers"],
        json!([{"code":"planMissing","message":missing}])
    );
    assert!(shown["handoff"]["plan"].is_null());
    assert_eq!(shown["handoff"]["planReason"], missing);

    let plan = save_plan(&mut case, 0);
    let shown = view(&mut case.db, &report);
    assert_eq!(shown["blockers"], json!([]));
    assert_eq!(shown["handoff"]["plan"]["calculationId"], plan);
    assert!(shown["handoff"]["planReason"].is_null());

    let input = finalizing(&case, &report, &COMPETITORS);
    finalize(&mut case, &input).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Finalized);
    let by = String::from("human:local");
    assert_eq!(handed_over(&case), Some((plan.clone(), by.clone())));
    let shown = view(&mut case.db, &report);
    assert_eq!(shown["finalization"]["plan"]["calculationId"], plan);
    let written = audited(&case.db, "ops_finalizations");
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].0, by);
    assert_eq!(written[0].1["reason"], "首批小单试卖");
    assert_eq!(written[0].1["planCalculationId"], plan);
    let moves: Vec<_> = audited(&case.db, "ops_tasks")
        .into_iter()
        .filter(|(_, detail)| detail["before"]["status"] != detail["after"]["status"])
        .map(|(by, detail)| (by, detail["after"]["status"].clone()))
        .collect();
    let last = &moves[moves.len() - 2..];
    assert_eq!(
        last,
        [(by.clone(), json!("vetting")), (by, json!("finalized"))]
    );

    // 任务结束，不能再挂起、取消或重跑，也不能换方案。
    for action in [Action::Pause, Action::Cancel, Action::Rerun] {
        let name = format!("{action:?}");
        assert!(act(&mut case.db, &case.task, action).is_err(), "{name}");
    }
    let refused = plan_by(&mut case, &human(), 0).unwrap_err();
    assert_eq!(refused.code, "task_closed");
}

/// 界面类型在 `src/lib/amazon-reports.ts`，改字段名要两边一起改。
#[test]
fn the_report_shows_the_saved_plan_and_every_reason_it_cannot_be_used() {
    let (mut case, report) = vetted();
    let candidate = case.candidates[0].clone();
    let saved = replenish::latest(&case.db, &candidate, date(TODAY));
    let saved = saved.unwrap().unwrap();
    let plan = &saved.outcome.plan;
    let figure = |money: &replenish::Amount| json!({"value":money.amount,"unit":money.currency});
    let mut expected = json!({
        "calculationId": saved.calculation_id,
        "savedAt": saved.calculated_at,
        "savedBy": "human:local",
        "units": plan.units,
        "batches": plan.batches.len(),
        "shipments": plan.batches.iter().map(|batch| json!({
            "number": batch.number, "units": batch.units, "channel": batch.channel, "shipOn": batch.ship_on,
        })).collect::<Vec<_>>(),
        "peak": figure(&plan.peak),
        "cap": {"value":"50000","unit":"CNY"},
        "completePerUnit": figure(&plan.complete_per_unit),
        "finalizable": true,
        "stale": false,
        "reasons": [],
        "lines": saved.lines,
    });
    assert!(plan.batches.len() > 1 && !saved.lines.is_empty());
    assert_eq!(view(&mut case.db, &report)["handoff"]["plan"], expected);

    // 过期后仍是那份方案，逐条写明原因，没有重新计算。
    renew(&mut case, "replenish_rule/safety_days", number("8"));
    case.db
        .execute(
            "UPDATE ops_metrics SET value='12.40' WHERE name='price'",
            [],
        )
        .unwrap();
    let reasons = [
        "所用参数已更新或失效：replenish_rule/safety_days",
        "所用证据已更新或失效：售价",
    ];
    (expected["stale"], expected["reasons"]) = (json!(true), json!(reasons));
    let shown = view(&mut case.db, &report);
    assert_eq!(shown["handoff"]["plan"], expected);
    let blocker = json!({"code":"planStale",
        "message":format!("首批方案已过期（{}；{}）。", reasons[0], reasons[1])});
    assert!(
        array(&shown["blockers"]).contains(&blocker),
        "{}",
        shown["blockers"]
    );
}

/// 其余条件都满足，每次只差一样：写明原因，数据库一行不变。
#[test]
fn each_missing_condition_is_refused_with_its_reason_and_writes_nothing() {
    /// 定款前的最后一处变化。
    fn after(change: impl FnOnce(&mut Case)) -> (Case, String) {
        let (mut case, report) = vetted();
        change(&mut case);
        (case, report)
    }
    /// 保存方案之前的变化。
    fn before(change: impl FnOnce(&mut Case)) -> (Case, String) {
        let mut case = reviewing();
        let report = check_off(&mut case, 0);
        conclude(&mut case, 1, Verdict::Drop).unwrap();
        change(&mut case);
        (case, report)
    }
    let refuse = |(mut case, report): (Case, String), actor: Actor, today: &str| {
        let input = finalizing(&case, &report, &COMPETITORS);
        let error = finalize_by(&mut case, &actor, &input, today).unwrap_err();
        assert_eq!(error.code, "OPS_FINALIZE_BLOCKED");
        assert_eq!(stage(&case.db, &case.task), Stage::Vetting);
        assert_eq!(handed_over(&case), None);
        error.message
    };

    // 没有方案。Agent 的试算只供报告引用，不算。
    let none = before(|case| {
        plan_by(case, &agent(), 0).unwrap();
    });
    assert_eq!(
        refuse(none, human(), TODAY),
        "还不能定款：还没有人保存过首批方案。"
    );
    // 方案过期。
    let stale = after(|case| renew(case, "replenish_rule/safety_days", number("8")));
    assert_eq!(
        refuse(stale, human(), TODAY),
        "还不能定款：首批方案已过期（所用参数已更新或失效：replenish_rule/safety_days）。"
    );
    // 资金超上限，原因就是方案自己的那一条。
    let over = before(|case| {
        renew(case, "replenish_rule/funding_cap_cny", number("10000"));
        save_plan(case, 0);
    });
    let saved = replenish::latest(&over.0.db, &over.0.candidates[0], date(TODAY));
    let mut issues = saved.unwrap().unwrap().outcome.plan.issues;
    issues.retain(|issue| issue.blocking);
    assert_eq!(issues.len(), 1);
    let reason = &issues[0].message;
    assert!(reason.contains("超过上限 10,000 元"), "{reason}");
    assert_eq!(
        refuse(over, human(), TODAY),
        format!("还不能定款：首批方案有阻止项：{reason}。")
    );
    // 清单没完成。
    let unchecked = after(|case| {
        let (report, _) = latest(&case.db, &case.candidates[0]);
        let item = view(&mut case.db, &report)["vetting"][0].clone();
        let untick = VettingInput {
            id: item["id"].as_str().unwrap().into(),
            version: 2,
            done: false,
            note: String::new(),
        };
        reports::update_vetting(&mut case.db, &human(), &untick).unwrap();
    });
    assert_eq!(
        refuse(unchecked, human(), TODAY),
        "还不能定款：排雷清单还有 1 项未完成。"
    );
    // 报告过期：方案用不到的指标变了。
    let outdated = after(|case| {
        let metric = "UPDATE ops_metrics SET value='124' WHERE name='bsr'";
        case.db.execute(metric, []).unwrap();
    });
    assert_eq!(
        refuse(outdated, human(), TODAY),
        "还不能定款：数据或参数已变化，请先生成新版本。"
    );
    // 计划发货日已过。
    assert_eq!(
        refuse(vetted(), human(), "2026-05-02"),
        "还不能定款：计划发货日已过，请按新的发货日生成新版本。"
    );
    // 产品被排除。
    let excluded = after(|case| {
        let released = stages::release(case, 0);
        shortlist::revoke_override(&mut case.db, &human(), released).unwrap();
    });
    assert_eq!(
        refuse(excluded, human(), TODAY),
        "还不能定款：该产品已被风险规则排除，不能定款。"
    );
    // Agent 身份调用。
    assert_eq!(refuse(vetted(), agent(), TODAY), "定款需要人确认。");
}

#[test]
fn each_product_is_finalized_with_its_own_plan() {
    let mut case = reviewing();
    let reports = [vet(&mut case, 0), check_off(&mut case, 1)];
    // 第一个产品的方案不能替第二个过关。
    let input = finalizing(&case, &reports[1], &COMPETITORS);
    let error = finalize(&mut case, &input).unwrap_err();
    assert_eq!(error.message, "还不能定款：还没有人保存过首批方案。");
    let input = finalizing(&case, &reports[0], &COMPETITORS);
    finalize(&mut case, &input).unwrap();
    // 另一个产品也留下了，任务要等它。已定款的产品不能再换方案。
    assert_eq!(stage(&case.db, &case.task), Stage::Vetting);
    let before = fingerprint(&case.db);
    for actor in [human(), agent()] {
        let refused = plan_by(&mut case, &actor, 0).unwrap_err();
        assert_eq!(refused.code, "task_closed");
        assert_eq!(refused.message, "该产品已定款，不能再保存首批方案。");
    }
    assert_eq!(fingerprint(&case.db), before);
    // 也不再判断过期，补货计划里只剩另一个产品。任务还在排雷，详情和 Agent 工具都要写明它已定款。
    renew(&mut case, "replenish_rule/safety_days", number("8"));
    let first = replenish::latest(&case.db, &case.candidates[0], date(TODAY));
    let first = first.unwrap().unwrap();
    assert!(!first.stale, "{:?}", first.stale_reason);
    let closed = |case: &mut Case, index: usize| {
        let candidate = case.candidates[index].clone();
        let detail = replenish::detail(&mut case.db, &candidate, date(TODAY)).unwrap();
        json!(detail)["closedReason"].clone()
    };
    let finalized = "该产品已定款，不能再保存首批方案。";
    assert_eq!(closed(&mut case, 0), finalized);
    assert_eq!(closed(&mut case, 1), Value::Null);
    let id = json!({"candidateId": case.candidates[0]});
    let tool = invoke(&mut case.db, "replenish_plan_get", id);
    assert_eq!(tool["closedReason"], finalized);
    let listed = json!(replenish::list(&mut case.db, 1, date(TODAY)).unwrap());
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["entries"][0]["candidateId"], case.candidates[1]);

    let second = save_plan(&mut case, 1);
    let input = finalizing(&case, &reports[1], &COMPETITORS);
    finalize(&mut case, &input).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Finalized);
    let cited: Vec<_> = audited(&case.db, "ops_finalizations")
        .into_iter()
        .map(|(_, detail)| detail["planCalculationId"].clone())
        .collect();
    assert_eq!(cited.len(), 2);
    assert_eq!(cited[1], second);
    assert_ne!(cited[0], cited[1]);
    // 任务也结束之后，仍说清是产品自己定了款。
    assert_eq!(closed(&mut case, 0), finalized);
}

/// 页面上没有任何阻止项，但推迟了提交：以当天重算的结果为准。
#[test]
fn a_plan_that_cannot_be_recomputed_on_the_day_is_refused() {
    let mut case = reviewing();
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    // 样例的配送费只到 5 月 9 日，这里不换费率。
    let fee = "UPDATE ops_params SET effective_to='2026-07-01' WHERE effective_to='2026-05-10'";
    assert_eq!(case.db.execute(fee, []).unwrap(), 1);
    // 仓储费率只录到 10 月。5 月 1 日下单够用，5 月 19 日下单时有的走法要卖到 11 月。
    renew(&mut case, "storage_monthly/standard", |content| {
        let Content::Json(value) = content else {
            panic!("仓储费率是一张表")
        };
        let months = value["per_ft3_usd"].as_object_mut().unwrap();
        months.retain(|month, _| month.as_str() <= "2026-10");
    });
    let day = "2026-05-19";
    let candidate = case.candidates[0].clone();
    reports::generate(&mut case.db, &human(), &candidate, &options(day)).unwrap();
    let report = vet(&mut case, 0);
    let shown = view_on(&mut case.db, &report, day);
    assert_eq!(shown["blockers"], json!([]));

    let input = finalizing(&case, &report, &COMPETITORS);
    let error = finalize_by(&mut case, &human(), &input, day).unwrap_err();
    assert_eq!(error.code, "OPS_FINALIZE_BLOCKED");
    assert_eq!(
        error.message,
        "还不能定款：首批方案按今天（2026-05-19）重新测算：\
         参数 storage_monthly/standard 的值无效：缺少 2026-11 的月仓储费率。"
    );
    // 在保存当天提交就可以。
    finalize(&mut case, &input).unwrap();
}

/// 当天推荐的走法和保存的不同时，不能拿保存的那份定款。
#[test]
fn a_plan_with_another_route_recommended_on_the_day_is_refused() {
    let mut case = reviewing();
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    // 让淡旺季确认期覆盖各批上架日，只比较已知的运价变化，避免海运多一项跨期提醒。
    let season = "UPDATE ops_params SET effective_to='2026-10-01'
                  WHERE table_name='cost_rule' AND param_key='season'";
    assert_eq!(case.db.execute(season, []).unwrap(), 1);
    // 海运从 6 月 21 日起涨价。5 月 1 日下单，第 2 批 6 月 20 日发出，还是旧价；
    // 晚一天下单就要按新价，分 4 批反而便宜。
    let raise = "2026-06-21";
    let end = "UPDATE ops_params SET effective_to=?1 WHERE param_key='sea/off_peak'";
    assert_eq!(case.db.execute(end, [raise]).unwrap(), 1);
    let mut quote = cost::sample_parameters()["freight_quote"]["sea/off_peak"].clone();
    quote["bands"][0]["rate"] = json!("8");
    let mut next = param(None, 1, "0", Status::Active);
    (next.table, next.key) = ("freight_quote".into(), "sea/off_peak".into());
    (next.content, next.effective_from) = (Content::Json(quote), raise.into());
    params::save(&mut case.db, &human(), next).unwrap();

    let day = "2026-05-02";
    let candidate = case.candidates[0].clone();
    reports::generate(&mut case.db, &human(), &candidate, &options(day)).unwrap();
    let report = vet(&mut case, 0);
    // 保存时就知道要涨价，方案不算过期，页面上也没有阻止项。
    let shown = view_on(&mut case.db, &report, day);
    assert_eq!(shown["blockers"], json!([]));

    let input = finalizing(&case, &report, &COMPETITORS);
    let error = finalize_by(&mut case, &human(), &input, day).unwrap_err();
    assert_eq!(error.code, "OPS_FINALIZE_BLOCKED");
    assert_eq!(
        error.message,
        "还不能定款：首批方案按今天（2026-05-02）重新测算：推荐方案已变为 2,520 件分 4 批\
         （air 250 件、air 510 件、sea 750 件、sea 1,010 件），请重新测算并保存。"
    );
    assert_eq!(stage(&case.db, &case.task), Stage::Vetting);
    assert_eq!(handed_over(&case), None);

    // 当天重新保存，就按新的走法定款。
    let plan = replenish::Options::default();
    let plan = replenish::record(&mut case.db, &human(), &candidate, &plan, date(day)).unwrap();
    let input = finalizing(&case, &report, &COMPETITORS);
    finalize_by(&mut case, &human(), &input, day).unwrap();
    let by = String::from("human:local");
    assert_eq!(handed_over(&case), Some((plan.calculation_id.unwrap(), by)));
}

/// 重算方案时不占数据库，写入前要把全部条件和方案的输入再核对一遍。
#[test]
fn a_change_between_the_recomputation_and_the_write_stops_the_finalization() {
    let (mut case, report) = vetted();
    let mut attempt = |change: &dyn Fn(&mut Case)| {
        let input = finalizing(&case, &report, &COMPETITORS);
        let (task, candidate) = (case.task.clone(), case.candidates[0].clone());
        let checked = Finalizable::check(&mut case.db, &task, &candidate, date(TODAY)).unwrap();
        change(&mut case);
        let before = fingerprint(&case.db);
        let tx = case.db.transaction().unwrap();
        let result = finalize_in(&tx, &human(), Access::Owner, &input, &checked, date(TODAY));
        drop(tx);
        assert_eq!(fingerprint(&case.db), before);
        result
    };
    assert!(attempt(&|_| {}).is_ok(), "没有变化时可以写入");
    // 另存的一份同样可以定款，但不是重算过的那份，负责人也没有看过。
    let changed = attempt(&|case| {
        save_plan(case, 0);
    });
    let changed = changed.unwrap_err();
    assert_eq!(changed.code, "OPS_REPORT_CHANGED");
    assert_eq!(changed.message, ANOTHER_PLAN);
    let unchecked = attempt(&|case| {
        let item = "UPDATE ops_vetting_items SET done=0 WHERE code='samples'";
        case.db.execute(item, []).unwrap();
    });
    let unchecked = unchecked.unwrap_err();
    assert_eq!(unchecked.code, "OPS_FINALIZE_BLOCKED");
    assert!(
        unchecked.message.contains("排雷清单"),
        "{}",
        unchecked.message
    );
}

const ANOTHER_PLAN: &str = "首批方案已另存一份，请核对最新的方案后再定款。";

/// 负责人按页面上的方案确认。读取之后又另存过，就要先看过新的那份，不能直接按它定款。
#[test]
fn a_plan_saved_after_the_report_was_read_is_not_finalized_unseen() {
    let (mut case, report) = vetted();
    let seen = finalizing(&case, &report, &COMPETITORS);
    let candidate = case.candidates[0].clone();
    // 另一个窗口改了件数，另存一份，同样没有阻止项。
    let options = replenish::Options {
        order_units: Some(2_000),
        ..Default::default()
    };
    let other = replenish::record(&mut case.db, &human(), &candidate, &options, date(TODAY));
    let other = other.unwrap();
    let shown = view(&mut case.db, &report);
    assert_eq!(shown["blockers"], json!([]));
    assert_eq!(shown["handoff"]["plan"]["units"], 2_000);

    let error = finalize(&mut case, &seen).unwrap_err();
    assert_eq!(error.code, "OPS_REPORT_CHANGED");
    assert_eq!(error.message, ANOTHER_PLAN);
    assert_eq!(stage(&case.db, &case.task), Stage::Vetting);

    // 看过新方案再提交，交接的就是它。
    let input = finalizing(&case, &report, &COMPETITORS);
    finalize(&mut case, &input).unwrap();
    let by = String::from("human:local");
    assert_eq!(
        handed_over(&case),
        Some((other.calculation_id.unwrap(), by))
    );
}

/// 重算可能要几秒。提交时还是当天、写入时已过零点，就按写入那天重新核对。
#[test]
fn a_finalization_that_runs_past_midnight_is_checked_against_the_new_day() {
    let (mut case, report) = vetted();
    let next_day = "2026-05-02";
    let past_midnight = |case: &mut Case, report: &str| {
        let input = finalizing(case, report, &COMPETITORS);
        let before = fingerprint(&case.db);
        // 开始时取一次日期，写入时再取一次。
        let dates = std::cell::RefCell::new(vec![next_day, TODAY]);
        let clock = || date(dates.borrow_mut().pop().unwrap());
        let result = reports::finalize(&mut case.db, &LocalKey, &human(), &input, clock);
        assert_eq!(fingerprint(&case.db), before);
        assert!(dates.borrow().is_empty());
        result.unwrap_err()
    };
    // 计划发货日就是提交那天。
    let passed = past_midnight(&mut case, &report);
    assert_eq!(passed.code, "OPS_FINALIZE_BLOCKED");
    assert_eq!(
        passed.message,
        "还不能定款：计划发货日已过，请按新的发货日生成新版本。"
    );

    // 发货日还没到，但方案是按前一天重算的。
    let candidate = case.candidates[0].clone();
    let next = reports::generate(&mut case.db, &human(), &candidate, &options(next_day));
    let next = next.unwrap().id;
    vet(&mut case, 0);
    let changed = past_midnight(&mut case, &next);
    assert_eq!(changed.code, "OPS_REPORT_CHANGED");
    assert_eq!(
        changed.message,
        "核对期间日期、首批方案、证据或参数有变化，这次没有定款，请再试一次。"
    );
    // 再提交一次就按新的一天重算。
    let input = finalizing(&case, &next, &COMPETITORS);
    finalize_by(&mut case, &human(), &input, next_day).unwrap();
}

#[test]
fn a_handoff_only_cites_a_plan_that_exists() {
    let (mut case, report) = vetted();
    let tx = case.db.transaction().unwrap();
    let (none, plan) = (json!([]), json!({}));
    let unknown = record_finalization(&tx, &human(), &report, "missing", &plan, &none, "试卖");
    assert!(unknown.unwrap_err().message.contains("关联的记录不存在"));
}

/// 定款时交接的内容不再变，页面也不拿之后的参数去判断它。
#[test]
fn later_changes_leave_a_finalized_product_as_it_was_handed_over() {
    let (mut case, report) = vetted();
    let input = finalizing(&case, &report, &COMPETITORS);
    finalize(&mut case, &input).unwrap();
    let before = view(&mut case.db, &report);
    assert_eq!(before["handoff"]["plan"], before["finalization"]["plan"]);

    renew(&mut case, "replenish_rule/funding_cap_cny", number("10000"));
    case.db
        .execute(
            "UPDATE ops_metrics SET value='12.40' WHERE name='price'",
            [],
        )
        .unwrap();
    // 方案的首批发出日也已经过了。
    let after = view_on(&mut case.db, &report, "2026-12-01");
    assert_eq!(after["finalization"], before["finalization"]);
    assert_eq!(after["handoff"], before["handoff"]);
    assert_eq!(blockers(&after), ["locked"]);
}

/// 任务结束后，没有定款的产品也不能再换方案，留下的就是最后保存的那份。报告和补货计划说法一致：
/// 不判断过期，也不要求补上或重新测算。定款照样拒绝。
#[test]
fn a_closed_task_shows_the_last_plan_without_asking_for_another() {
    let read = |case: &mut Case, index: usize, today: &str| {
        let candidate = case.candidates[index].clone();
        let (report, _) = latest(&case.db, &candidate);
        let shown = view_on(&mut case.db, &report, today);
        let input = finalizing(case, &report, &COMPETITORS);
        let refused = finalize_by(case, &human(), &input, today).unwrap_err();
        assert_eq!(refused.code, "OPS_FINALIZE_BLOCKED");
        let codes = blockers(&shown);
        assert_eq!(codes[0], "locked");
        let about: Vec<_> = codes
            .into_iter()
            .filter(|c| c.starts_with("plan"))
            .collect();
        let handoff = shown["handoff"].clone();
        assert_eq!(handoff["closed"], true);
        assert_eq!(handoff["planReason"], Value::Null);
        // 同一份方案，补货计划怎么说，报告就怎么说。
        let plan = replenish::latest(&case.db, &candidate, date(today)).unwrap();
        let plan = plan.map(|plan| json!([plan.calculation_id, plan.stale]));
        let same = json!([handoff["plan"]["calculationId"], handoff["plan"]["stale"]]);
        assert_eq!(plan.unwrap_or(json!([null, null])), same);
        (handoff["plan"].clone(), about)
    };

    // 甲定款，乙保存过方案后被砍，任务随之定款；之后补货参数换了版本。
    let mut case = reviewing();
    let report = vet(&mut case, 0);
    let dropped = save_plan(&mut case, 1);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(view(&mut case.db, &report)["handoff"]["closed"], false);
    let input = finalizing(&case, &report, &COMPETITORS);
    finalize(&mut case, &input).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Finalized);
    renew(&mut case, "replenish_rule/safety_days", number("8"));
    let (plan, about) = read(&mut case, 1, TODAY);
    assert_eq!(
        (&plan["calculationId"], &plan["reasons"]),
        (&json!(dropped), &json!([]))
    );
    assert!(about.is_empty(), "{about:?}");
    // 定款的产品仍显示交接时的方案。
    assert_eq!(view(&mut case.db, &report)["handoff"]["closed"], false);

    // 整单淘汰，首批发出日也过了。乙没有保存过方案。
    let mut case = reviewing();
    renew(&mut case, "replenish_rule/funding_cap_cny", number("10000"));
    save_plan(&mut case, 0);
    conclude(&mut case, 0, Verdict::Drop).unwrap();
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Dropped);
    let (plan, about) = read(&mut case, 0, "2026-12-01");
    // 保存时就有的阻止项是方案自己的内容，照常列出。
    assert!(plan["reasons"][0].as_str().unwrap().contains("超过上限"));
    assert_eq!(about, ["planNotFinalizable"]);
    let (plan, about) = read(&mut case, 1, "2026-12-01");
    assert_eq!((plan, about), (Value::Null, Vec::new()));
}

/// 非测试源码里出现 `text` 的文件，出现几次列几次。
fn sources_with(text: &str) -> Vec<String> {
    fn walk(dir: &Path, text: &str, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap();
            if name == "tests" {
                continue;
            } else if path.is_dir() {
                walk(&path, text, found);
            } else if path.extension().is_some_and(|kind| kind == "rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                found.extend(source.matches(text).map(|_| name.to_string()));
            }
        }
    }
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for dir in [package.join("src"), package.join("../src")] {
        walk(&dir, text, &mut found);
    }
    found
}

/// 对标竞品只能从本版的抽样里挑，没有抽样时要写明，不能让人到定款表单里才发现选不出来。
#[test]
fn a_report_without_sampled_competitors_leaves_the_competitor_gate_open() {
    let mut case = drafted();
    // 商品自己的证据也能带市场指标，但里面没有排名靠前的其他商品。
    let changed = case.db.execute(
        "UPDATE ops_metrics SET evidence_id=?1 WHERE name='rank5_monthly_units'",
        [&case.evidence],
    );
    assert_eq!(changed.unwrap(), 2);
    progress(&mut case.db, &case.lease, "reviewing");
    let (report, _) = latest(&case.db, &case.candidates[0]);
    reports::score(&mut case.db, &human(), &scoring(&report, STRONG)).unwrap();

    let shown = view(&mut case.db, &report);
    assert_eq!(shown["content"]["sample"]["competitors"], json!([]));
    let gate = array(&shown["gates"])
        .iter()
        .find(|gate| gate["gate"] == "G4")
        .unwrap();
    assert_eq!(gate["status"], "pending");
    assert_eq!(
        gate["reasons"],
        json!(["竞品抽样：还没有这个精准类目的完整 Top100 样本。定款时要从抽样里挑对标竞品。"])
    );
    // 和其他缺数据的门禁一样，可以先留，定款前要处理。
    assert_eq!(shown["keepBlockers"], json!([]));
    let pending = json!({"code":"gatePending","message":"门禁待处理：G4 竞品。"});
    assert!(array(&shown["blockers"]).contains(&pending));
    conclude(&mut case, 0, Verdict::Keep).unwrap();
}

/// 进入「定款」只有一条路：人在报告里提交，逐项核对后由报告模块推进。
#[test]
fn the_report_is_the_only_way_into_finalized() {
    let (mut case, _) = vetted();
    let before = fingerprint(&case.db);
    let version = tasks::get(&case.db, &case.task).unwrap().version;
    for actor in [human(), agent(), Actor::Platform] {
        let to = Stage::Finalized;
        let refused = tasks::advance(&mut case.db, &actor, &case.task, version, to);
        assert!(refused.is_err(), "{actor}");
    }
    let to = with(case.lease.clone(), json!({"to":"finalized"}));
    reject(&mut case.db, "task_progress", to, "invalid_arguments");
    assert_eq!(fingerprint(&case.db), before);
    assert!(TOOLS.iter().all(|tool| !tool.name.contains("finaliz")));

    // 新增写任务状态的代码，或在别处调用这个入口时，这里会先失败。
    assert_eq!(sources_with("UPDATE ops_tasks"), ["tasks"]);
    assert_eq!(sources_with("status: Stage::Finalized"), ["tasks"]);
    assert_eq!(sources_with("tasks::finalize_in("), ["verdict"]);
}
