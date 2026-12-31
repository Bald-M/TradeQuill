//! 报告里的数字和两版对比：跨时段的最晚发货日、算不出的原因，以及要列出来的差异。
use super::*;

fn sql(case: &Case, text: &str) {
    assert!(case.db.execute(text, []).unwrap() > 0, "{text}");
}

fn generate(case: &mut Case, options: &ReportOptions) -> (String, Value) {
    let candidate = case.candidates[0].clone();
    let saved = reports::generate(&mut case.db, &human(), &candidate, options).unwrap();
    assert!(saved.created);
    let content = view(&mut case.db, &saved.id)["content"].clone();
    (saved.id, content)
}

fn compare(case: &mut Case, base: &str, target: &str) -> Value {
    json!(reports::compare(&mut case.db, base, target).unwrap())
}

/// 2026-05-12 起进入旺季，海运时效从 23 天变成 30 天。
fn crossing() -> Case {
    let mut case = reviewing();
    sql(
        &case,
        "UPDATE ops_params SET effective_to='2026-05-12' WHERE param_key='season'",
    );
    let mut peak = param(None, 1, "0", Status::Active);
    (peak.table, peak.key) = ("cost_rule".into(), "season".into());
    peak.content = Content::Json(json!("peak"));
    peak.effective_from = "2026-05-12".into();
    peak.effective_to = Some("2026-07-01".into());
    params::save(&mut case.db, &human(), peak).unwrap();
    sql(
        &case,
        "UPDATE ops_params SET value=json_set(value,'$.transit_days',30) WHERE param_key='sea/peak'",
    );
    case
}

fn peak_from(day: &str) -> ReportOptions {
    ReportOptions {
        peak_start_on: Some(date(day)),
        ..options(SHIP)
    }
}

const LATEST: &str = "lifecycle.sea.latestShipOn";

#[test]
fn the_latest_ship_date_uses_the_transit_time_of_its_own_season() {
    let mut case = crossing();
    let (_, shown) = generate(&mut case, &peak_from("2026-06-10"));
    assert_eq!(shown["plannedSeason"], "offPeak");
    assert_eq!(figure(&shown, "lifecycle.sea.transitDays")["value"], "23");
    // 直接减淡季的 23 天得到 05-18，但那天已是旺季，要 30 天才到。
    let latest = figure(&shown, LATEST);
    assert_eq!(latest["value"], "2026-05-11");
    let lines: Vec<_> = array(&latest["source"]["lines"])
        .iter()
        .map(|line| (line["item"].as_str().unwrap(), line["value"].as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (
                "最晚发货日 2026-05-11 属于淡季，按淡季报价时效 2026-06-03 到仓",
                Some("23")
            ),
            ("2026-05-11 是否为旺季", Some("0")),
            (
                "再晚一天（2026-05-12）属于旺季，按旺季报价时效赶不上旺季开始日 2026-06-10",
                Some("30")
            ),
        ]
    );
    let used: Vec<_> = array(&latest["source"]["lines"])
        .iter()
        .flat_map(|line| array(&line["params"]))
        .map(|param| param["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        used,
        ["sea/off_peak", "season", "sea/peak", "season"],
        "每一步都带报价和时段参数的出处"
    );
    // 空运两季都是 2 天，正好在旺季开始日到仓。
    let air = figure(&shown, "lifecycle.air.latestShipOn");
    assert_eq!(air["value"], "2026-06-08");
    assert_eq!(array(&air["source"]["lines"]).len(), 2);
}

#[test]
fn a_season_without_a_quote_or_a_rule_leaves_the_latest_ship_date_missing() {
    let mut case = crossing();
    let reason = |case: &mut Case, start: &str| {
        let (_, shown) = generate(case, &peak_from(start));
        let latest = figure(&shown, LATEST).clone();
        assert_eq!(latest["state"], "missing", "{latest}");
        assert!(latest["value"].is_null());
        latest["reason"].as_str().unwrap().to_string()
    };
    // 07-09 起淡旺季参数没有覆盖，不能猜它属于哪个时段。
    let uncovered = reason(&mut case, "2026-08-01");
    assert!(uncovered.contains("2026-07-09"), "{uncovered}");
    assert!(uncovered.contains("cost_rule/season"), "{uncovered}");
    // 旺季报价已过期，05-18 属于旺季，算不出它能不能赶上。
    sql(
        &case,
        "UPDATE ops_params SET effective_to='2026-04-01' WHERE param_key='sea/peak'",
    );
    let unquoted = reason(&mut case, "2026-06-10");
    assert!(unquoted.contains("2026-05-18 属于旺季"), "{unquoted}");
    assert!(unquoted.contains("freight_quote/sea/peak"), "{unquoted}");
    // 旺季从 06-01 才开始：剩下的天数比已知的最短时效还少，缺旺季报价不影响结果。
    for (value, day) in [("off_peak", "effective_to"), ("peak", "effective_from")] {
        let text = format!(
            "UPDATE ops_params SET {day}='2026-06-01' WHERE param_key='season'
               AND value='\"{value}\"'"
        );
        sql(&case, &text);
    }
    let (_, shown) = generate(&mut case, &peak_from("2026-06-10"));
    assert_eq!(figure(&shown, LATEST)["value"], "2026-05-18");
}

#[test]
fn an_unusable_parameter_reads_as_not_computed_and_only_bad_data_as_an_error() {
    let mut case = reviewing();
    for text in [
        "UPDATE ops_params SET effective_to='2026-04-30' WHERE param_key='sea/off_peak'",
        "UPDATE ops_params SET effective_from='2026-06-01'
         WHERE param_key='sensitivity_fx_change'",
        "UPDATE ops_params SET effective_to='2026-04-30'
         WHERE param_key='concentration_acceptable_max'",
        "UPDATE ops_metrics SET unit='CNY' WHERE name='core_keyword_cpc'",
    ] {
        sql(&case, text);
    }
    let (_, shown) = generate(&mut case, &options(SHIP));
    for (key, reason) in [
        ("lifecycle.sea.transitDays", "2026-04-30"),
        ("scenario.shock.fx", "2026-06-01"),
        ("competition.listingShare", "2026-04-30"),
    ] {
        let figure = figure(&shown, key);
        assert_eq!(figure["state"], "unavailable", "{key}");
        assert!(figure["value"].is_null(), "{key}");
        let text = figure["reason"].as_str().unwrap();
        assert!(text.contains(reason), "{key}: {text}");
    }
    // 单位不对才是数据有误。
    let cpc = figure(&shown, "competition.cpcMultiple");
    assert_eq!(cpc["state"], "error");
    assert!(cpc["reason"].as_str().unwrap().contains("单位应为 USD"));
}

#[test]
fn retail_share_is_listed_as_missing_instead_of_borrowing_the_top5_count() {
    let mut case = reviewing();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    let content = view(&mut case.db, &report)["content"].clone();
    let share = figure(&content, "competition.retailShare");
    assert_eq!(share["label"], "自营份额");
    assert_eq!(share["state"], "missing");
    assert!(share["value"].is_null());
    assert!(share["reason"].as_str().unwrap().contains("卖家类型"));
}

#[test]
fn a_comparison_lists_finance_numbers_gate_reasons_and_renewed_parameters() {
    let mut case = drafted();
    let released = stages::release(&mut case, 0);
    // 财务门槛只用于微小市场。
    sql(
        &case,
        "UPDATE ops_metrics SET value='9000' WHERE name='top100_monthly_units'",
    );
    progress(&mut case.db, &case.lease, "reviewing");
    let (first, _) = latest(&case.db, &case.candidates[0]);

    // 首批投入和回款周期只在财务门槛里，变化后三档情景的数字都不变。
    renew(&mut case, "selection.microPlan/US/B0TEST0001", |content| {
        let Content::Json(plan) = content else {
            unreachable!()
        };
        (plan["investmentCny"], plan["paybackDays"]) = (json!("12000"), json!("50"));
    });
    let (second, _) = generate(&mut case, &options(SHIP));
    let diff = compare(&mut case, &first, &second);
    let listed: Vec<_> = array(&diff["figures"])
        .iter()
        .map(|figure| {
            let side = |side: &str| figure[side]["value"].as_str().unwrap();
            let key = figure["key"].as_str().unwrap();
            (key, side("before"), side("after"))
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("finance.paybackDays", "55", "50"),
            ("finance.investmentCny", "15000", "12000")
        ]
    );
    let payback = &diff["figures"][0];
    assert_eq!(payback["label"], "回款周期");
    assert_eq!(payback["group"], "微小市场财务");
    for (side, version) in [("before", 1), ("after", 2)] {
        let params = array(&payback[side]["params"]);
        assert_eq!(params.len(), 1, "只列换了版本的参数");
        assert_eq!(params[0]["key"], "US/B0TEST0001");
        assert_eq!(params[0]["version"], version);
    }
    assert_eq!(
        diff["params"],
        json!({"before":[],"after":[]}),
        "表里已列出"
    );
    assert_eq!(diff["gates"], json!([]));
    assert_eq!(diff["identical"], false);

    // 放行理由变了，门禁状态没变。
    shortlist::revoke_override(&mut case.db, &human(), released).unwrap();
    stages::release_for(&mut case, 0, "供应商已补齐检测报告");
    let (third, _) = generate(&mut case, &options(SHIP));
    let diff = compare(&mut case, &second, &third);
    assert_eq!(
        diff["gates"],
        json!([{"gate":"G2","label":"场景与类目","before":"pass","after":"pass",
            "beforeReasons":["风险分级：已放行，已核实是不带电的配件"],
            "afterReasons":["风险分级：已放行，供应商已补齐检测报告"]}])
    );
    assert_eq!(diff["figures"], json!([]));

    // 参数另存了数值相同的新版本，没有数字可以带出它。
    renew(
        &mut case,
        "screen_rule/concentration_acceptable_max",
        |_| {},
    );
    let (fourth, _) = generate(&mut case, &options(SHIP));
    let diff = compare(&mut case, &third, &fourth);
    assert_eq!(diff["figures"], json!([]));
    for (side, version) in [("before", 1), ("after", 2)] {
        let params = array(&diff["params"][side]);
        assert_eq!(params.len(), 1, "{side}");
        assert_eq!(params[0]["key"], "concentration_acceptable_max");
        assert_eq!(params[0]["version"], version);
    }

    // 比例不变、背后的销量变了：没有可列的数字，也不能说两版相同。
    sql(
        &case,
        "UPDATE ops_metrics SET value=CAST(value*2 AS TEXT)
         WHERE name IN ('listing_top3_units','listing_top100_units')",
    );
    let (fifth, _) = generate(&mut case, &options(SHIP));
    let diff = compare(&mut case, &fourth, &fifth);
    for part in ["figures", "gates", "texts"] {
        assert_eq!(diff[part], json!([]), "{part}");
    }
    assert_eq!(diff["params"], json!({"before":[],"after":[]}));
    assert_eq!(diff["identical"], false);
}

#[test]
fn a_comparison_names_the_season_the_plan_falls_into() {
    let mut case = reviewing();
    let (first, _) = latest(&case.db, &case.candidates[0]);
    // 发货日没变，淡旺季参数改了，成本按另一个时段取。
    renew(&mut case, "cost_rule/season", |content| {
        *content = Content::Json(json!("peak"));
    });
    let (second, _) = generate(&mut case, &options(SHIP));
    let diff = compare(&mut case, &first, &second);
    let season = array(&diff["figures"])
        .iter()
        .find(|figure| figure["key"] == "options.plannedSeason")
        .expect("时段变化要列出来");
    assert_eq!(season["label"], "计划发货时段");
    assert_eq!(season["group"], "生成条件");
    assert_eq!(season["before"]["value"], "淡季");
    assert_eq!(season["after"]["value"], "旺季");
}

#[test]
fn versions_with_the_same_content_are_reported_as_identical() {
    let mut case = reviewing();
    let (first, _) = latest(&case.db, &case.candidates[0]);
    let (second, _) = generate(&mut case, &options("2026-05-02"));
    let (third, _) = generate(&mut case, &options(SHIP));
    assert_eq!(compare(&mut case, &first, &third)["identical"], true);
    assert_eq!(compare(&mut case, &first, &second)["identical"], false);
}

#[test]
fn a_comparison_shows_the_gate_the_report_page_shows() {
    let mut case = reviewing();
    let (first, _) = latest(&case.db, &case.candidates[0]);
    let (second, _) = generate(&mut case, &options("2026-05-02"));
    reports::score(&mut case.db, &human(), &scoring(&second, STRONG)).unwrap();
    let g8 = |case: &mut Case| {
        let diff = compare(case, &first, &second);
        let found = array(&diff["gates"]).iter().find(|g| g["gate"] == "G8");
        found.map(|gate| (gate["after"].clone(), gate["afterReasons"].clone()))
    };
    assert_eq!(g8(&mut case), Some((json!("pass"), json!([]))));
    renew(&mut case, "screen_rule/score_strong_min", |_| {});
    let page = gate(&view(&mut case.db, &second), "G8");
    assert_eq!(page["status"], "pending");
    let expected = (page["status"].clone(), page["reasons"].clone());
    assert_eq!(g8(&mut case), Some(expected));
}

#[test]
fn a_comparison_says_how_each_risk_was_settled() {
    let mut case = drafted();
    stages::release(&mut case, 0);
    judge_liquid(&mut case, 0, shortlist::P2Decision::ContinueWithConditions);
    progress(&mut case.db, &case.lease, "reviewing");
    let (first, _) = latest(&case.db, &case.candidates[0]);
    sql(&case, "UPDATE ops_candidate_risks SET note='补充了说明'");
    let (second, _) = generate(&mut case, &options(SHIP));
    let diff = compare(&mut case, &first, &second);
    assert_eq!(diff["texts"][0]["section"], "ip");
    let text = diff["texts"][0]["after"].as_str().unwrap();
    // 放行后的 P1 和从来没有问题的风险不能写成一样。
    assert!(
        text.contains("风险 P1 ") && text.contains("：已放行，补充了说明"),
        "{text}"
    );
    assert!(
        text.contains("风险 P2 ") && text.contains("：有条件继续，补充了说明"),
        "{text}"
    );
}
