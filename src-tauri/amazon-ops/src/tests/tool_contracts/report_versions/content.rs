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

/// 旺季 `day` 开始销售，货最晚这天上架。5、6 月签收后 7 天上架，所以要早 7 天到仓。
fn peak_from(day: &str) -> ReportOptions {
    ReportOptions {
        peak_start_on: Some(date(day)),
        ..options(SHIP)
    }
}

const LATEST: &str = "lifecycle.sea.latestShipOn";

/// 改某个报价全部各段的时效。
fn transit(case: &Case, key: &str, days: i64) {
    let text = format!(
        "UPDATE ops_params SET value=json_set(value,'$.transit_days',{days}) WHERE param_key='{key}'"
    );
    sql(case, &text);
}

/// 某个报价到 `from` 为止，之后换成时效 `days` 天的下一段。
fn next_quote(case: &mut Case, key: &str, from: &str, days: i64) {
    let rules = params::list(&case.db).unwrap();
    let rule = rules.into_iter().find(|rule| rule.key == key).unwrap();
    let end = format!("UPDATE ops_params SET effective_to='{from}' WHERE param_key='{key}'");
    sql(case, &end);
    let Content::Json(mut quote) = rule.content else {
        panic!("{key}")
    };
    quote["transit_days"] = json!(days);
    let mut next = param(None, 1, "0", Status::Active);
    (next.table, next.key, next.content) = (rule.table, rule.key, Content::Json(quote));
    (next.effective_from, next.effective_to) = (from.into(), rule.effective_to);
    params::save(&mut case.db, &human(), next).unwrap();
}

/// 海运最晚发货日，以及明细里每一行的文字和数值。
fn latest_ship(shown: &Value) -> (&str, Vec<(&str, &str)>) {
    let latest = figure(shown, LATEST);
    assert_eq!(latest["state"], "ready", "{latest}");
    let lines = array(&latest["source"]["lines"])
        .iter()
        .map(|line| {
            (
                line["item"].as_str().unwrap(),
                line["value"].as_str().unwrap(),
            )
        })
        .collect();
    (latest["value"].as_str().unwrap(), lines)
}

/// 「生命周期」数字下面直接显示的提醒。
fn reminders(shown: &Value) -> Vec<&str> {
    let sections = array(&shown["sections"]);
    let section = sections.iter().find(|s| s["code"] == "lifecycle").unwrap();
    let notices = array(&section["notices"]).iter();
    notices.map(|notice| notice.as_str().unwrap()).collect()
}

#[test]
fn the_latest_ship_date_uses_the_transit_time_of_its_own_season() {
    let mut case = crossing();
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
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
            ("2026-06-03 到仓，收货后 2026-06-10 上架", Some("7")),
            (
                "再晚一天（2026-05-12）属于旺季，按旺季报价时效 2026-06-11 到仓、2026-06-18 上架，\
                 晚于 2026-06-17",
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
        [
            "sea/off_peak",
            "season",
            "receive_days",
            "peak_months",
            "sea/peak",
            "season",
            "receive_days",
            "peak_months"
        ],
        "每一步都带报价、时段和上架天数参数的出处"
    );
    // 空运两季都是 2 天，正好在旺季开始日上架。
    let air = figure(&shown, "lifecycle.air.latestShipOn");
    assert_eq!(air["value"], "2026-06-08");
    assert_eq!(array(&air["source"]["lines"]).len(), 2);
}

#[test]
fn each_day_is_checked_against_the_quote_in_force_on_that_day() {
    // 05-10 起换成更慢的下一段。旺季报价仍是 23 天，但 05-18 属于淡季，不能借用。
    let mut case = reviewing();
    next_quote(&mut case, "sea/off_peak", "2026-05-10", 40);
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    let slower = (
        "2026-05-09",
        vec![
            (
                "最晚发货日 2026-05-09 属于淡季，按淡季报价时效 2026-06-01 到仓",
                "23",
            ),
            ("2026-06-01 到仓，收货后 2026-06-08 上架", "7"),
            (
                "再晚一天（2026-05-10）属于淡季，按淡季报价时效 2026-06-19 到仓、2026-06-26 上架，\
                 晚于 2026-06-17",
                "40",
            ),
        ],
    );
    assert_eq!(latest_ship(&shown), slower);
    let lines = array(&figure(&shown, LATEST)["source"]["lines"]);
    let quoted_from = |line: usize| &lines[line]["params"][0]["effectiveFrom"];
    assert_eq!(quoted_from(0), "2026-01-01");
    assert_eq!(quoted_from(2), "2026-05-10", "写明换成了哪一段报价");
    // 旺季报价也变慢时，那天不论属于哪个时段都赶不上，依据仍写那天的报价。
    next_quote(&mut case, "sea/peak", "2026-05-10", 45);
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    assert_eq!(latest_ship(&shown), slower);
    assert!(reminders(&shown).is_empty());

    // 05-10 起换成更快的下一段，05-18 发货赶得上。
    let mut case = reviewing();
    transit(&case, "sea/off_peak", 40);
    next_quote(&mut case, "sea/off_peak", "2026-05-10", 23);
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    assert_eq!(latest_ship(&shown).0, "2026-05-18");
    assert!(reminders(&shown).is_empty());

    // 最快的一段在计划发货日之前就换掉了，同样要算到。
    let mut case = reviewing();
    transit(&case, "sea/off_peak", 10);
    next_quote(&mut case, "sea/off_peak", "2026-05-15", 40);
    let late = ReportOptions {
        ship_on: date("2026-05-20"),
        ..peak_from("2026-06-17")
    };
    let (_, shown) = generate(&mut case, &late);
    assert_eq!(latest_ship(&shown).0, "2026-05-14");
    assert!(reminders(&shown).is_empty());

    // 旺季和旺季报价同一天才生效，计划发货日还没有这份报价，按 05-18 当天有效的报价算。
    let mut case = crossing();
    let same_day = "UPDATE ops_params SET effective_from='2026-05-12' WHERE param_key='sea/peak'";
    sql(&case, same_day);
    transit(&case, "sea/peak", 23);
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    let expected = vec![
        (
            "最晚发货日 2026-05-18 属于旺季，按旺季报价时效 2026-06-10 到仓",
            "23",
        ),
        ("2026-06-10 到仓，收货后 2026-06-17 上架", "7"),
    ];
    assert_eq!(latest_ship(&shown), ("2026-05-18", expected));
    assert!(reminders(&shown).is_empty());
    // 这份报价要 30 天时，旺季里每天都赶不上，退到换季前一天。
    transit(&case, "sea/peak", 30);
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    let (day, lines) = latest_ship(&shown);
    assert_eq!(day, "2026-05-11");
    let later = "再晚一天（2026-05-12）属于旺季，按旺季报价时效 2026-06-11 到仓、2026-06-18 上架，\
                 晚于 2026-06-17";
    assert_eq!(lines[2], (later, "30"));
    assert!(reminders(&shown).is_empty());
}

#[test]
fn a_quote_that_lapses_on_the_way_is_an_estimate_and_the_report_says_when_it_ends() {
    let mut case = reviewing();
    let ends = |case: &Case, day: &str| {
        let text =
            format!("UPDATE ops_params SET effective_to='{day}' WHERE param_key='sea/off_peak'");
        sql(case, &text);
    };
    // 结束日当天已经失效，前一天还有效。
    ends(&case, "2026-05-19");
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    assert_eq!(latest_ship(&shown).0, "2026-05-18");
    assert!(reminders(&shown).is_empty());
    for day in ["2026-05-18", "2026-05-10"] {
        ends(&case, day);
        let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
        let arrival = format!(
            "最晚发货日 2026-05-18 属于淡季，按淡季报价时效 2026-06-10 到仓；\
             该报价 {day} 失效，发货前要重新询价"
        );
        let expected = vec![
            (arrival.as_str(), "23"),
            ("2026-06-10 到仓，收货后 2026-06-17 上架", "7"),
        ];
        assert_eq!(latest_ship(&shown), ("2026-05-18", expected));
        // 空运报价还有效，不用提醒。
        let reminder = format!(
            "sea 最晚发货日：2026-05-18 按淡季报价估算；该报价 {day} 失效，发货前要重新询价。"
        );
        assert_eq!(reminders(&shown), [reminder]);
    }
    // 结果用的报价有效，但再晚一天赶不上是按失效的旺季报价算的，明细同样写明。
    let mut crossed = crossing();
    let ended = "UPDATE ops_params SET effective_to='2026-05-10' WHERE param_key='sea/peak'";
    sql(&crossed, ended);
    let (_, shown) = generate(&mut crossed, &peak_from("2026-06-17"));
    let (day, lines) = latest_ship(&shown);
    assert_eq!(day, "2026-05-11");
    let later = "再晚一天（2026-05-12）属于旺季，按旺季报价时效 2026-06-11 到仓、2026-06-18 上架，\
                 晚于 2026-06-17；该报价 2026-05-10 失效，发货前要重新询价";
    assert_eq!(lines[2], (later, "30"));
    assert!(reminders(&shown).is_empty());
    // 倒推到计划发货日之前，那时计划用的报价还没有生效。
    let starts = "UPDATE ops_params SET effective_from='2026-05-01' WHERE param_key='sea/off_peak'";
    sql(&case, starts);
    let (_, shown) = generate(&mut case, &peak_from("2026-05-17"));
    assert_eq!(latest_ship(&shown).0, "2026-04-17");
    assert_eq!(
        reminders(&shown),
        ["sea 最晚发货日：2026-04-17 按淡季报价估算；该报价 2026-05-01 才生效，发货前要重新询价。"]
    );
}

#[test]
fn days_without_a_quote_are_skipped_and_the_report_names_them() {
    let mut case = crossing();
    // 旺季报价已过期：旺季那几天不考虑，也不借用淡季的时效，退到淡季最后一天。
    sql(
        &case,
        "UPDATE ops_params SET effective_to='2026-04-01' WHERE param_key='sea/peak'",
    );
    // 淡季报价中途换了一段，和旺季无关，没有报价的几天仍合成一段写。
    next_quote(&mut case, "sea/off_peak", "2026-05-15", 23);
    let skipped = |days: &str, season: &str| {
        format!("{days} 属于{season}，没有可用报价，没有考虑在这段时间发货，实际可能可以更晚")
    };
    let reminder = |text: &str| format!("sea 最晚发货日：{text}。");
    let peak = skipped("2026-05-12 至 2026-05-18", "旺季");
    let expected = vec![
        (
            "最晚发货日 2026-05-11 属于淡季，按淡季报价时效 2026-06-03 到仓",
            "23",
        ),
        ("2026-06-03 到仓，收货后 2026-06-10 上架", "7"),
        (peak.as_str(), "7"),
    ];
    // 计划在没有报价的旺季里发货时，更早的淡季仍有报价，结果不变。
    for ship in [SHIP, "2026-05-20"] {
        let options = ReportOptions {
            ship_on: date(ship),
            ..peak_from("2026-06-17")
        };
        let (_, shown) = generate(&mut case, &options);
        assert_eq!(latest_ship(&shown), ("2026-05-11", expected.clone()));
        assert_eq!(reminders(&shown), [reminder(&peak)]);
    }
    // 中间几天有报价但赶不上，没有报价的两段分开写。
    sql(
        &case,
        "UPDATE ops_params SET effective_from='2026-05-13', effective_to='2026-05-17'
         WHERE param_key='sea/peak'",
    );
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    assert_eq!(latest_ship(&shown).0, "2026-05-11");
    assert_eq!(
        reminders(&shown),
        [
            reminder(&skipped("2026-05-17 至 2026-05-18", "旺季")),
            reminder(&skipped("2026-05-12", "旺季")),
        ]
    );
    // 旺季从 06-01 才开始：剩下的天数比已知的最短时效还少，缺旺季报价不影响结果。
    for (value, day) in [("off_peak", "effective_to"), ("peak", "effective_from")] {
        let text = format!(
            "UPDATE ops_params SET {day}='2026-06-01' WHERE param_key='season'
               AND value='\"{value}\"'"
        );
        sql(&case, &text);
    }
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    assert_eq!(latest_ship(&shown).0, "2026-05-18");
    assert!(reminders(&shown).is_empty());
    // 05-15 起的淡季报价只要 5 天，比计划发货日那份快：06-01 至 06-05 又可能赶上，要提醒。
    let faster = "UPDATE ops_params SET value=json_set(value,'$.transit_days',5)
        WHERE param_key='sea/off_peak' AND effective_from='2026-05-15'";
    sql(&case, faster);
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    assert_eq!(latest_ship(&shown).0, "2026-05-31");
    let possible = skipped("2026-06-01 至 2026-06-05", "旺季");
    assert_eq!(reminders(&shown), [reminder(&possible)]);

    // 同一天有两份报价时分不清用哪份，不能悄悄改用计划发货日的那份。
    let mut case = reviewing();
    next_quote(&mut case, "sea/off_peak", "2026-05-10", 40);
    let overlap = "UPDATE ops_params SET effective_to='2026-07-01' WHERE param_key='sea/off_peak'";
    sql(&case, overlap);
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    assert_eq!(latest_ship(&shown).0, "2026-05-09");
    let conflicting = skipped("2026-05-10 至 2026-05-18", "淡季");
    assert_eq!(reminders(&shown), [reminder(&conflicting)]);
}

#[test]
fn an_unknown_season_or_no_quote_at_all_leaves_the_latest_ship_date_missing() {
    let mut case = crossing();
    let reason = |case: &mut Case, start: &str| {
        let (_, shown) = generate(case, &peak_from(start));
        let latest = figure(&shown, LATEST).clone();
        assert_eq!(latest["state"], "missing", "{latest}");
        assert!(latest["value"].is_null());
        assert!(reminders(&shown).is_empty());
        latest["reason"].as_str().unwrap().to_string()
    };
    // 07-09 起淡旺季参数没有覆盖，不能猜它属于哪个时段。
    let uncovered = reason(&mut case, "2026-08-08");
    assert!(uncovered.contains("2026-07-09"), "{uncovered}");
    assert!(uncovered.contains("cost_rule/season"), "{uncovered}");
    // 计划发货日和之前两个时段都没有报价。
    sql(
        &case,
        "UPDATE ops_params SET effective_from='2026-06-20' WHERE param_key LIKE 'sea/%'",
    );
    let unquoted = reason(&mut case, "2026-06-17");
    assert!(unquoted.contains("2026-06-10 属于旺季"), "{unquoted}");
    assert!(unquoted.contains("freight_quote/sea/peak"), "{unquoted}");

    // 时段未知的几天离旺季开始日太近，反正赶不上，不影响结果。早已过期的更快报价不能当依据。
    let mut case = reviewing();
    transit(&case, "sea/off_peak", 10);
    next_quote(&mut case, "sea/off_peak", "2026-03-01", 23);
    let ends = "UPDATE ops_params SET effective_to='2026-05-25' WHERE param_key='season'";
    sql(&case, ends);
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    assert_eq!(latest_ship(&shown).0, "2026-05-18");
    assert!(reminders(&shown).is_empty());
    // 旺季报价只要 10 天：那几天如果是旺季就赶得上，05-18 不一定是最晚的一天。
    transit(&case, "sea/peak", 10);
    let uncertain = reason(&mut case, "2026-06-17");
    assert!(uncertain.contains("2026-05-31"), "{uncertain}");
    assert!(uncertain.contains("cost_rule/season"), "{uncertain}");
}

/// 两边都由同一份参数表算：首批方案第二批的最晚发出日，和报告按同一个最晚上架日倒推的最晚发货日。
#[test]
fn the_report_and_the_first_batch_plan_agree_on_the_latest_ship_date() {
    // 05-01 下单 520 件分两批，只走海运，时效 23 天。首批 260 件 05-22 发出、06-21 上架，按乐观
    // 每天 10.8 × 1.3 ÷ 1.05 ≈ 13.4 件，第 20 天卖完，到 07-11。第二批要早 7 天，最晚 07-04 上架，
    // 即 06-27 签收、06-04 发出。
    let shelf_by = peak_from("2026-07-04");
    let options = replenish::Options {
        order_units: Some(520),
        sales: Some(vec![replenish::Phase {
            from_day: 0,
            daily_units: "10.8".into(),
        }]),
        ..replenish::Options::default()
    };
    let only_sea = || {
        let mut case = reviewing();
        renew(&mut case, "selection.costPlan/US/B0TEST0001", |content| {
            let Content::Json(plan) = content else {
                panic!()
            };
            plan["channels"] = json!(["sea"]);
        });
        renew(&mut case, "replenish_rule/split_options", |content| {
            *content = Content::Json(json!([["0.5", "0.5"]]));
        });
        case
    };
    let plan = |case: &mut Case| {
        let candidate = case.candidates[0].clone();
        replenish::preview(&mut case.db, &candidate, &options, date(TODAY))
    };
    let season_turns = |case: &mut Case| {
        let end = "UPDATE ops_params SET effective_to='2026-06-01' WHERE param_key='season'";
        sql(case, end);
        let mut peak = param(None, 1, "0", Status::Active);
        (peak.table, peak.key) = ("cost_rule".into(), "season".into());
        (peak.content, peak.effective_from) = (Content::Json(json!("peak")), "2026-06-01".into());
        params::save(&mut case.db, &human(), peak).unwrap();
    };
    type Change<'a> = &'a dyn Fn(&mut Case);
    let lapses = |case: &mut Case| {
        let end = "UPDATE ops_params SET effective_to='2026-06-01' WHERE param_key='sea/off_peak'";
        sql(case, end);
    };
    let slower = |case: &mut Case| next_quote(case, "sea/off_peak", "2026-06-02", 40);
    let same_day = |case: &mut Case| {
        season_turns(case);
        transit(case, "sea/peak", 26);
        let start = "UPDATE ops_params SET effective_from='2026-06-01' WHERE param_key='sea/peak'";
        sql(case, start);
    };
    let unquoted = |case: &mut Case| {
        season_turns(case);
        sql(
            case,
            "UPDATE ops_params SET status='voided' WHERE param_key='sea/peak'",
        );
    };
    for (change, day, said) in [
        // 报价在途中到期，按 23 天估算。
        (
            &lapses as Change,
            "2026-06-04",
            "2026-06-27 到仓；该报价 2026-06-01 失效，发货前要重新询价",
        ),
        // 途中换成更慢的下一段：06-02 发要 07-12 才到。
        (
            &slower,
            "2026-06-01",
            "再晚一天（2026-06-02）属于淡季，按淡季报价时效 2026-07-12 到仓、2026-07-19 上架，\
             晚于 2026-07-04",
        ),
        // 旺季和旺季报价同一天才生效：06-01 发，26 天正好 06-27 到。
        (
            &same_day,
            "2026-06-01",
            "最晚发货日 2026-06-01 属于旺季，按旺季报价时效 2026-06-27 到仓",
        ),
        // 旺季没有报价，不借用淡季的 23 天。
        (
            &unquoted,
            "2026-05-31",
            "2026-06-01 至 2026-06-04 属于旺季，没有可用报价，没有考虑在这段时间发货，\
             实际可能可以更晚",
        ),
    ] {
        let mut case = only_sea();
        change(&mut case);
        let planned = plan(&mut case).unwrap();
        let [_, second] = &planned.outcome.plan.batches[..] else {
            panic!("应有两批")
        };
        assert_eq!(second.latest_ship_on.as_deref(), Some(day));
        assert_eq!(second.ship_on, day);
        let (_, shown) = generate(&mut case, &shelf_by);
        let (latest, lines) = latest_ship(&shown);
        assert_eq!(latest, day);
        assert!(
            lines.iter().any(|(item, _)| item.ends_with(said)),
            "{lines:#?}"
        );
        let planned: Vec<_> = planned
            .lines
            .iter()
            .filter_map(|line| Some((line.item.strip_prefix("第 2 批/")?, line.value.as_str())))
            .collect();
        assert!(
            planned.windows(lines.len()).any(|part| part == lines),
            "首批方案的说明不同：{planned:#?}"
        );
    }

    // 海运整段都没有报价：首批方案跳过它，报告标缺数据，都不给日期。
    let none = "UPDATE ops_params SET status='voided' WHERE param_key LIKE 'sea/%'";
    let mut case = reviewing();
    sql(&case, none);
    let skipped = plan(&mut case).unwrap().outcome.skipped;
    let reason = "渠道 sea：2026-05-01 没有已生效的参数 freight_quote/sea/off_peak";
    assert_eq!(skipped, [reason]);
    let (_, shown) = generate(&mut case, &shelf_by);
    let latest = figure(&shown, LATEST);
    assert_eq!(
        (&latest["state"], &latest["value"]),
        (&json!("missing"), &Value::Null)
    );
    assert_eq!(
        latest["reason"],
        "2026-06-27 属于淡季，没有可用报价：2026-06-27 没有已生效的参数 freight_quote/sea/off_peak"
    );
    // 只有这一个渠道时，方案和成本表都算不出来，报告的最晚发货日写同样的原因。
    let mut case = only_sea();
    sql(&case, none);
    assert_eq!(plan(&mut case).unwrap_err().code, "rate_unavailable");
    let (_, shown) = generate(&mut case, &shelf_by);
    let latest = figure(&shown, "lifecycle.latestShipOn");
    assert_eq!(latest["state"], "unavailable");
    let transit = figure(&shown, "lifecycle.transitDays");
    assert_eq!(latest["reason"], transit["reason"]);
}

/// 收货上架天数和首批方案用同一组参数，缺了就写明缺哪个，不当成当天上架。
#[test]
fn the_latest_ship_date_needs_the_receiving_days_the_first_batch_plan_uses() {
    let mut case = reviewing();
    renew(&mut case, "replenish_rule/receive_days", |content| {
        *content = Content::Number("10".into());
    });
    let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
    let (day, lines) = latest_ship(&shown);
    assert_eq!(day, "2026-05-15");
    assert_eq!(lines[1], ("2026-06-07 到仓，收货后 2026-06-17 上架", "10"));
    for key in ["receive_days", "receive_days_peak", "peak_months"] {
        let mut case = reviewing();
        let void = format!("UPDATE ops_params SET status='voided' WHERE param_key='{key}'");
        sql(&case, &void);
        let (_, shown) = generate(&mut case, &peak_from("2026-06-17"));
        let latest = figure(&shown, LATEST);
        assert_eq!(latest["state"], "unavailable", "{key}");
        let reason = latest["reason"].as_str().unwrap();
        assert!(
            reason.contains(&format!("replenish_rule/{key}")),
            "{reason}"
        );
    }
}

#[test]
fn an_extreme_return_rate_shock_is_reported_without_aborting_the_report() {
    let mut case = reviewing();
    renew(
        &mut case,
        "screen_rule/sensitivity_return_rate_pp",
        |value| {
            *value = Content::Number(rust_decimal::Decimal::MAX.to_string());
        },
    );
    let (_, shown) = generate(&mut case, &options(SHIP));
    let shock = figure(&shown, "scenario.shock.returnRate");
    assert_eq!(shock["state"], "unavailable");
    assert!(shock["reason"]
        .as_str()
        .unwrap()
        .contains("sensitivity_return_rate_pp"));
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
fn report_uses_verified_search_and_category_evidence_for_the_selected_product_only() {
    let mut case = drafted_with(
        |item| {
            item["coreKeywordMonthlySearches"] = json!(34567);
            item["coreKeywordSearchResults"] = json!("231");
            item["keywordConcentrationRatio"] = json!("0.218");
            item["searchPagePricesUsd"] = json!([["11.55", "9.99"], [13.2, "10.50"]]);
            item["lifecycleType"] = json!("季节型");
            item["monthlySearchTrend"] = json!([
                {"month":"2026-01","searches":20500},
                {"month":"2026-02","searches":34567}
            ]);
        },
        |n, item| {
            item["bsr"] = json!(101 - n);
            item["isAmazonRetail"] = json!(n == 10);
        },
    );
    progress(&mut case.db, &case.lease, "reviewing");
    let (first, _) = latest(&case.db, &case.candidates[0]);
    let (second, _) = latest(&case.db, &case.candidates[1]);
    let first = view(&mut case.db, &first);
    let second = view(&mut case.db, &second);
    let content = &first["content"];
    for (key, expected) in [
        ("competition.searchVolume", "34567"),
        ("competition.searchResults", "231"),
        ("competition.keywordConcentration", "0.218"),
        ("cost.searchPriceRange", "9.99–13.2 USD"),
        ("lifecycle.type", "季节型"),
        ("lifecycle.trend.2026-02", "34567"),
    ] {
        let shown = figure(content, key);
        assert_eq!(shown["value"], expected, "{key}");
        assert_eq!(shown["source"]["evidenceId"], case.evidence, "{key}");
        assert!(!figures(&second["content"])
            .iter()
            .any(|f| f["key"] == key && f["state"] == "ready"));
    }
    let sample = &content["sample"]["evidenceId"];
    for (key, expected) in [
        ("cost.bsrPriceRange", "10.5–14.5 USD"),
        ("competition.bsrUnits", "55450"),
        ("competition.retailShare", "0.0165734896302975653742110009"),
    ] {
        let shown = figure(content, key);
        assert_eq!(shown["value"], expected, "{key}");
        assert_eq!(shown["source"]["evidenceId"], *sample, "{key}");
    }
}

#[test]
fn incomplete_or_invalid_evidence_never_substitutes_sales_rank_for_bsr_or_missing_fields_for_zero()
{
    let mut case = drafted_with(
        |item| {
            item["coreKeywordMonthlySearches"] = json!(-2);
            item["coreKeywordSearchResults"] = json!(1.5);
            item["keywordConcentrationRatio"] = json!("2");
            item["searchPagePricesUsd"] = json!([["11.55"], ["not a price"]]);
            item["lifecycleType"] = json!("随意填写");
            item["monthlySearchTrend"] = json!([
                {"month":"2026-01","searches":20},{"month":"2026-01","searches":30}
            ]);
        },
        |n, item| {
            item["bsr"] = json!(n.min(99));
            if n != 100 {
                item["isAmazonRetail"] = json!(false);
            }
        },
    );
    progress(&mut case.db, &case.lease, "reviewing");
    let (first, _) = latest(&case.db, &case.candidates[0]);
    let result = view(&mut case.db, &first);
    let content = &result["content"];
    for key in [
        "competition.searchVolume",
        "competition.searchResults",
        "competition.keywordConcentration",
        "cost.searchPriceRange",
        "cost.bsrPriceRange",
        "competition.bsrUnits",
        "lifecycle.type",
        "competition.retailShare",
    ] {
        let shown = figure(content, key);
        let expected = match key {
            "cost.bsrPriceRange" | "competition.bsrUnits" | "competition.retailShare" => "missing",
            _ => "error",
        };
        assert_eq!(shown["state"], expected, "{key}");
        assert!(!shown["reason"].as_str().unwrap().is_empty());
        assert!(
            shown["value"].is_null() && shown["source"].is_null(),
            "{key}"
        );
    }
    assert!(!figures(content)
        .iter()
        .any(|f| f["key"].as_str().unwrap().starts_with("lifecycle.trend.")));
    assert_eq!(figure(content, "sample.prices.min")["value"], "10.5");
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

/// 三档情景里利润和净利率的变化，依次为键和两版的参数。
fn profit_changes(diff: &Value) -> Vec<(&str, &Value, &Value)> {
    array(&diff["figures"])
        .iter()
        .map(|f| (f["key"].as_str().unwrap(), &f["before"], &f["after"]))
        .filter(|(key, ..)| key.contains(".base.") || key.contains(".stressed."))
        .collect()
}

/// 一版列出的参数，写成「表/键 第几版」。
fn versions(side: &Value) -> Vec<String> {
    array(&side["params"])
        .iter()
        .map(|p| {
            let text = |name: &str| p[name].as_str().unwrap();
            format!("{}/{} v{}", text("table"), text("key"), p["version"])
        })
        .collect()
}

#[test]
fn monthly_profit_names_the_factor_behind_its_units() {
    let mut case = reviewing();
    let (first, _) = latest(&case.db, &case.candidates[0]);
    renew(&mut case, "screen_rule/top5_target_factor", |content| {
        *content = Content::Number("1.1".into());
    });
    let (second, _) = generate(&mut case, &options(SHIP));
    let diff = compare(&mut case, &first, &second);
    let factor = |version: u32| vec![format!("screen_rule/top5_target_factor v{version}")];
    let changes: Vec<_> = profit_changes(&diff)
        .into_iter()
        .map(|(key, before, after)| (key, versions(before), versions(after)))
        .collect();
    assert_eq!(
        changes,
        [
            ("scenario.target.base.monthlyProfit", factor(1), factor(2)),
            (
                "scenario.target.stressed.monthlyProfit",
                factor(1),
                factor(2)
            ),
        ]
    );
}

/// 改成早期版本的样子：情景没有记下成本试算，也没有单件成本和月销量用到的参数版本。
fn predate(case: &Case, report: &str) {
    let select = "SELECT content FROM ops_reports WHERE uid=?1";
    let text: String = case.db.query_row(select, [report], |r| r.get(0)).unwrap();
    let mut content: Value = serde_json::from_str(&text).unwrap();
    content["templateVersion"] = json!(1);
    for row in content["scenarios"]["rows"].as_array_mut().unwrap() {
        for side in ["base", "stressed"] {
            for figure in row[side].as_array_mut().unwrap() {
                let source = figure["source"].as_object_mut().unwrap();
                source.remove("costCalculationId");
                let lines = source["lines"].as_array_mut().unwrap();
                lines.retain(|line| !line["item"].as_str().unwrap().starts_with("成本试算："));
                for line in lines {
                    if line["item"].as_str().unwrap().ends_with("基准月销量") {
                        line["params"] = json!([]);
                    }
                }
            }
        }
    }
    case.db
        .execute_batch("DROP TRIGGER IF EXISTS ops_reports_no_update;")
        .unwrap();
    let update = "UPDATE ops_reports SET content=?1 WHERE uid=?2";
    let values = [content.to_string(), report.into()];
    assert_eq!(case.db.execute(update, values).unwrap(), 1);
}

#[test]
fn versions_without_cost_parameters_say_so_instead_of_no_change() {
    let mut case = reviewing();
    let (first, _) = latest(&case.db, &case.candidates[0]);
    predate(&case, &first);
    // 早期版本照常打开。
    let early = view(&mut case.db, &first)["content"].clone();
    assert_eq!(early["templateVersion"], 1);
    let fee = "fba_fulfillment_fee/general/standard/off_peak_usd";
    let plan = "selection.microPlan/US/B0TEST0001";
    renew(&mut case, fee, |content| {
        let Content::Json(bands) = content else {
            unreachable!()
        };
        bands[0]["regular_usd"] = json!("5.20");
    });
    renew(&mut case, plan, |content| {
        let Content::Json(plan) = content else {
            unreachable!()
        };
        plan["adCostUsd"] = json!("1.2");
    });
    let (second, _) = generate(&mut case, &options(SHIP));
    let diff = compare(&mut case, &first, &second);
    let changes = profit_changes(&diff);
    assert_eq!(changes.len(), 18);
    for (key, before, after) in changes {
        // 旧版没有写配送费，只能说没有记录；不能写成没有变化，也不能写成新版才开始引用。
        assert_eq!(before["paramsRecorded"], false, "{key}");
        assert_eq!(after["paramsRecorded"], true, "{key}");
        // 两版都写明的财务假设照常对比。
        assert_eq!(versions(before), [format!("{plan} v1")], "{key}");
        assert_eq!(versions(after), [format!("{plan} v2")], "{key}");
    }
    let cost = array(&diff["figures"])
        .iter()
        .find(|f| f["key"] == "cost.air.offPeak.fulfillment")
        .unwrap();
    for (side, version) in [("before", 1), ("after", 2)] {
        assert_eq!(cost[side]["paramsRecorded"], true);
        assert_eq!(versions(&cost[side]), [format!("{fee} v{version}")]);
    }
    // 生成新版和对比之后，旧版的内容一字不改。
    assert_eq!(view(&mut case.db, &first)["content"], early);

    predate(&case, &second);
    for (key, before, after) in profit_changes(&compare(&mut case, &first, &second)) {
        assert_eq!(before["paramsRecorded"], false, "{key}");
        assert_eq!(after["paramsRecorded"], false, "{key}");
        assert_eq!(versions(after), [format!("{plan} v2")], "{key}");
    }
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
fn identical_report_sections_do_not_hide_different_scores_or_ratings() {
    let mut case = reviewing();
    let (first, _) = latest(&case.db, &case.candidates[0]);
    reports::score(&mut case.db, &human(), &scoring(&first, STRONG)).unwrap();
    generate(&mut case, &options("2026-05-02"));
    let (third, _) = generate(&mut case, &options(SHIP));
    reports::score(&mut case.db, &human(), &scoring(&third, STRONG)).unwrap();
    let same = compare(&mut case, &first, &third);
    assert_eq!(same["identical"], true, "只换了计算记录编号");
    assert!(same["assessments"].is_null());

    let mut another = scoring(&third, ["17", "14", "13", "17", "17", "9"]);
    another.calculation_id = shown_id(&view(&mut case.db, &third)["score"]["calculationId"]);
    reports::score(&mut case.db, &human(), &another).unwrap();
    let changed = compare(&mut case, &first, &third);
    assert_eq!(changed["identical"], false, "总分相同，维度得分不同");
    assert_eq!(changed["base"]["total"], changed["target"]["total"]);
    assert!(array(&changed["gates"]).is_empty());
    assert_eq!(
        changed["assessments"][0]["score"]["dimensions"][0]["score"],
        "18"
    );
    assert_eq!(
        changed["assessments"][1]["score"]["dimensions"][0]["score"],
        "17"
    );

    let mut original = scoring(&third, STRONG);
    original.calculation_id = shown_id(&view(&mut case.db, &third)["score"]["calculationId"]);
    reports::score(&mut case.db, &human(), &original).unwrap();
    let rating = ReviewInput {
        report_id: third.clone(),
        reviewer: "甲".into(),
        rating: 4,
        comment: "样品还要复核".into(),
        version: None,
    };
    reports::review(&mut case.db, &human(), &rating).unwrap();
    let reviewed = compare(&mut case, &first, &third);
    assert_eq!(reviewed["identical"], false, "只改了团队评审");
    assert_eq!(reviewed["target"]["averageRating"], "4");
    assert_eq!(reviewed["assessments"][1]["reviews"][0]["rating"], 4);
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
    let report = view(&mut case.db, &second);
    let diff = compare(&mut case, &first, &second);
    assert_eq!(diff["target"]["total"], "87");
    assert_eq!(diff["target"]["band"], Value::Null);
    assert_eq!(report["version"]["band"], Value::Null);
    assert_eq!(report["score"]["band"], "strong");
    let board = overview(&mut case);
    let selected = array(&board["candidates"])
        .iter()
        .flat_map(|r| array(&r["versions"]))
        .find(|v| v["id"] == second)
        .unwrap();
    assert_eq!(selected["total"], "87");
    assert_eq!(selected["band"], Value::Null);
    assert!(report["content"].get("vettingTemplate").is_none());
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

#[test]
fn report_only_supplementary_data_obeys_the_same_limits_as_product_measurements() {
    let mut case = drafted_with(
        |item| {
            item["coreKeywordMonthlySearches"] = json!("1000000000001");
            item["coreKeywordSearchResults"] = json!(0);
            item["keywordConcentrationRatio"] = json!(0);
            item["searchPagePricesUsd"] = json!([[15], ["1000000000001"]]);
            item["monthlySearchTrend"] = json!([
                {"month":"2026-02","searches":12},{"month":"2026-01","searches":1000000000001_u64}
            ]);
            item["lifecycleType"] = json!("刚需型");
        },
        |_, _| {},
    );
    progress(&mut case.db, &case.lease, "reviewing");
    let (first, _) = latest(&case.db, &case.candidates[0]);
    let result = view(&mut case.db, &first);
    let content = &result["content"];
    for key in [
        "competition.searchVolume",
        "cost.searchPriceRange",
        "lifecycle.type",
    ] {
        assert_eq!(figure(content, key)["state"], "error", "{key}");
    }
    for key in [
        "competition.searchResults",
        "competition.keywordConcentration",
    ] {
        assert_eq!(figure(content, key)["value"], "0", "{key}");
    }
}

#[test]
fn malformed_sample_fields_and_classification_remain_distinct_from_a_missing_series() {
    let mut case = drafted_with(
        |item| {
            item["lifecycleType"] = json!("未经定义的类型");
            item["monthlySearchTrend"] = json!([
                {"month":"2026-02","searches":12},{"month":"2026-01","searches":0}
            ]);
            item["searchPagePricesUsd"] = json!([[12]]);
            item["coreKeywordSearchResults"] = Value::Null;
        },
        |n, item| {
            item["bsr"] = if n == 100 { json!("x") } else { json!(n) };
            item["isAmazonRetail"] = if n == 21 { json!("no") } else { json!(false) };
        },
    );
    progress(&mut case.db, &case.lease, "reviewing");
    let (first, _) = latest(&case.db, &case.candidates[0]);
    let result = view(&mut case.db, &first);
    let content = &result["content"];
    for key in [
        "competition.retailShare",
        "competition.bsrUnits",
        "cost.bsrPriceRange",
        "lifecycle.type",
    ] {
        assert_eq!(figure(content, key)["state"], "error", "{key}");
    }
    for key in ["competition.searchResults", "cost.searchPriceRange"] {
        assert_eq!(figure(content, key)["state"], "missing", "{key}");
    }
    assert_eq!(figure(content, "lifecycle.trend.2026-01")["value"], "0");
}

#[test]
fn invalid_us_prices_are_not_silently_treated_as_missing_or_non_us_prices() {
    let mut case = drafted_with(
        |_| {},
        |n, item| {
            item["bsr"] = json!(n);
            match n {
                20 => item["price"] = Value::Null,
                30 => item["currency"] = json!("EUR"),
                70 => item["price"] = json!(0),
                90 => item["price"] = json!("bad"),
                _ => {}
            }
        },
    );
    progress(&mut case.db, &case.lease, "reviewing");
    let (first, _) = latest(&case.db, &case.candidates[0]);
    let result = view(&mut case.db, &first);
    let content = &result["content"];
    for key in ["sample.70.price", "sample.90.price", "cost.bsrPriceRange"] {
        let shown = figure(content, key);
        assert_eq!(shown["state"], "error", "{key}");
        assert!(shown["reason"].as_str().unwrap().contains("美元售价"));
    }
    for key in ["sample.20.price", "sample.30.price"] {
        assert_eq!(figure(content, key)["state"], "missing", "{key}");
    }
    let min = figure(content, "sample.prices.min");
    assert_eq!(min["value"], "10.5");
    assert!(min["label"].as_str().unwrap().contains("96 个"));
    assert_eq!(figure(content, "competition.bsrUnits")["value"], "55450");
}
