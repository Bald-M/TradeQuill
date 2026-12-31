//! 首批方案的最晚发出日（#61）和报告的最晚发货日（#68）。两边传同样的数据，日期和说明必须一致。
//! 下单日（计划日）都是 2026-07-10，淡季海运 30 天。
use super::*;
use chrono::{Datelike, Days};

/// 首批 600 件 08-01 发出、09-07 上架，按乐观每天 12 件卖 50 天到 10-27，第二批要早 7 天上架。
/// 10 月签收的 14 天后上架，所以最晚 10-06 签收。
const SHELF_BY: &str = "2026-10-20";

struct Case {
    input: FirstBatchInput,
    params: Vec<ParamRecord>,
}

/// 从 `from` 到 `to`（不含）有效的一份海运报价。
fn segment(season: &str, from: &str, to: Option<&str>, value: Value) -> ParamRecord {
    ParamRecord {
        id: format!("{season} {from}"),
        effective_from: date(from),
        effective_to: to.map(date),
        ..entry("freight_quote", &format!("sea/{season}"), value)
    }
}

fn off_peak(from: &str, to: Option<&str>, value: Value) -> ParamRecord {
    segment("off_peak", from, to, value)
}

/// 海运 1,200 件分两批，只用这些报价；`peak_from` 起为旺季。
fn case(peak_from: Option<&str>, quotes: &[ParamRecord]) -> Case {
    let mut params = split_records(json!([["0.5", "0.5"]]));
    params.retain(|r| r.key.table != "freight_quote");
    params.extend_from_slice(quotes);
    let mut input = order_on("2026-07-10", 1200);
    channels(&mut input, &["sea"]);
    input.quotes = quotes.to_vec();
    if let Some(from) = peak_from.map(date) {
        input.seasons.push(SeasonFrom {
            from,
            season: Season::Peak,
        });
        change(&mut params, "cost_rule", "season").effective_to = Some(from);
        params.push(ParamRecord {
            id: "peak".into(),
            effective_from: from,
            ..entry("cost_rule", "season", json!("peak"))
        });
    }
    Case { input, params }
}

fn report(case: &Case) -> Result<LatestShip, String> {
    let planned = snapshot(&case.params, case.input.cost.ship_on);
    let seasons = SeasonSpan::read(&case.params);
    let calendar = ShipCalendar::new("sea", &seasons, &case.input.quotes, &planned);
    calendar.unwrap().latest(date(SHELF_BY))
}

/// 两边各算一遍，核对日期、说明和数值，返回首批方案和报告的结论。
fn both(case: &Case) -> (FirstBatch, LatestShip) {
    let found = report(case).unwrap();
    let params = snapshot(&case.params, case.input.cost.ship_on);
    let calc = first_batch(&case.input, &params).unwrap();
    let second = &calc.result.plan.batches[1];
    assert_eq!(second.latest_ship_on, Some(found.ship_on));
    assert_eq!(second.ship_on, found.ship_on);
    let lines = calc.breakdown.lines.iter();
    let lines: Vec<_> = lines
        .filter_map(|l| Some((l.item.strip_prefix("第 2 批/")?, l.value, l.unit.as_str())))
        .collect();
    let expected = found.lines.iter();
    let expected: Vec<_> = expected
        .map(|l| (l.item.as_str(), l.value, l.unit.as_str()))
        .collect();
    assert!(
        lines.windows(expected.len()).any(|part| part == expected),
        "首批方案缺少 {expected:#?}"
    );
    (calc.result, found)
}

fn items(found: &LatestShip) -> Vec<(&str, String)> {
    let lines = found.lines.iter();
    lines
        .map(|l| (l.item.as_str(), format!("{} {}", l.value, l.unit)))
        .collect()
}

fn line(item: &str, value: &str) -> (String, String) {
    (item.into(), value.into())
}

fn assert_items(found: &LatestShip, expected: &[(String, String)]) {
    let found = items(found);
    let found: Vec<_> = found.iter().map(|(i, v)| (*i, v.as_str())).collect();
    let expected: Vec<_> = expected
        .iter()
        .map(|(i, v)| (i.as_str(), v.as_str()))
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn a_quote_lapsing_on_the_way_is_only_an_estimate() {
    // 报价 09-01 失效，之后没有新报价。仍按 30 天估算：09-06 发，10-06 签收，10-20 上架。
    let quotes = [off_peak("2026-01-01", Some("2026-09-01"), quote("7", 30))];
    let (out, found) = both(&case(None, &quotes));
    assert_eq!(found.ship_on, date("2026-09-06"));
    assert_eq!(found.quote.effective_to, Some(date("2026-09-01")));
    assert_items(
        &found,
        &[
            line(
                "最晚发货日 2026-09-06 属于淡季，按淡季报价时效 2026-10-06 到仓；\
                 该报价 2026-09-01 失效，发货前要重新询价",
                "30 天",
            ),
            line("2026-09-06 是否为旺季", "0 是=1"),
            line("2026-10-06 到仓，收货后 2026-10-20 上架", "14 天"),
        ],
    );
    assert_eq!(
        found.notes,
        ["2026-09-06 按淡季报价估算；该报价 2026-09-01 失效，发货前要重新询价"]
    );
    assert_eq!(
        issue(&out.plan, "quote_expired").unwrap().message,
        "第 2 批 2026-09-06 发出时，渠道 sea 的报价已于 2026-09-01 失效，发货前要重新询价"
    );
}

#[test]
fn a_slower_next_quote_is_used_from_the_day_it_starts() {
    // 09-03 起换成 40 天：那天发 10-13 签收、10-27 上架，晚了。前一天按旧报价 10-02 签收、10-16 上架。
    let quotes = [
        off_peak("2026-01-01", Some("2026-09-03"), quote("7", 30)),
        off_peak("2026-09-03", None, quote("8", 40)),
    ];
    let (out, found) = both(&case(None, &quotes));
    assert_eq!(found.ship_on, date("2026-09-02"));
    assert_eq!(found.quote.effective_from, date("2026-01-01"));
    assert_items(
        &found,
        &[
            line(
                "最晚发货日 2026-09-02 属于淡季，按淡季报价时效 2026-10-02 到仓",
                "30 天",
            ),
            line("2026-09-02 是否为旺季", "0 是=1"),
            line("2026-10-02 到仓，收货后 2026-10-16 上架", "14 天"),
            line(
                "再晚一天（2026-09-03）属于淡季，按淡季报价时效 2026-10-13 到仓、2026-10-27 上架，\
                 晚于 2026-10-20",
                "40 天",
            ),
        ],
    );
    assert_eq!(found.notes, [""; 0]);
    assert!(issue(&out.plan, "quote_expired").is_none());
    // 第二批按发出那天的报价付头程：600 kg × 7。
    assert_eq!(out.plan.batches[1].freight, cny("4200"));
}

#[test]
fn peak_season_and_its_quote_may_start_on_the_same_day() {
    // 下单日还没有旺季报价，09-01 换季当天才生效。35 天：09-01 发，10-06 签收，10-20 上架。
    let quotes = [
        off_peak("2026-01-01", None, quote("7", 30)),
        segment("peak", "2026-09-01", None, quote("10.5", 35)),
    ];
    let (out, found) = both(&case(Some("2026-09-01"), &quotes));
    assert_eq!(found.ship_on, date("2026-09-01"));
    assert_eq!(found.quote.key.key, "sea/peak");
    assert_items(
        &found,
        &[
            line(
                "最晚发货日 2026-09-01 属于旺季，按旺季报价时效 2026-10-06 到仓",
                "35 天",
            ),
            line("2026-09-01 是否为旺季", "1 是=1"),
            line("2026-10-06 到仓，收货后 2026-10-20 上架", "14 天"),
        ],
    );
    assert_eq!(found.notes, [""; 0]);
    assert_eq!(out.skipped, [""; 0]);
    // 600 kg × 10.5，用的是下单之后才生效的报价。
    assert_eq!(out.plan.batches[1].freight, cny("6300"));
}

#[test]
fn an_unquoted_period_is_skipped_and_named() {
    // 09-01 起是旺季，但一直没有旺季报价，不借用淡季时效。08-31 发，09-30 签收，7 天后上架。
    let quotes = [off_peak("2026-01-01", None, quote("7", 30))];
    let (out, found) = both(&case(Some("2026-09-01"), &quotes));
    assert_eq!(found.ship_on, date("2026-08-31"));
    // 按已知最短的 30 天，09-07 起发货无论如何来不及，不用写。
    let skipped = "2026-09-01 至 2026-09-06 属于旺季，没有可用报价，\
                   没有考虑在这段时间发货，实际可能可以更晚";
    assert_items(
        &found,
        &[
            line(
                "最晚发货日 2026-08-31 属于淡季，按淡季报价时效 2026-09-30 到仓",
                "30 天",
            ),
            line("2026-08-31 是否为旺季", "0 是=1"),
            line("2026-09-30 到仓，收货后 2026-10-07 上架", "7 天"),
            line(skipped, "6 天"),
        ],
    );
    assert_eq!(found.notes, [skipped]);
    assert_eq!(
        out.skipped,
        ["渠道 sea：2026-07-10 没有已生效的参数 freight_quote/sea/peak"]
    );

    // 旺季参数从 09-04 起换了一条记录，仍是同一段旺季，不拆开写。
    let mut renewed = case(Some("2026-09-01"), &quotes);
    let first = renewed.params.iter_mut().find(|r| r.id == "peak").unwrap();
    let mut second = first.clone();
    first.effective_to = Some(date("2026-09-04"));
    (second.id, second.effective_from) = ("peak again".into(), date("2026-09-04"));
    renewed.params.push(second);
    renewed.input.seasons.push(SeasonFrom {
        from: date("2026-09-04"),
        season: Season::Peak,
    });
    let (_, found) = both(&renewed);
    assert_eq!(found.notes, [skipped]);
    let cited = found.lines[3].params.iter().map(|r| r.id.as_str());
    assert_eq!(cited.collect::<Vec<_>>(), ["peak", "peak again"]);
}

#[test]
fn without_any_quote_neither_side_gives_a_date() {
    let none = case(None, &[]);
    assert_eq!(
        report(&none).unwrap_err(),
        "2026-10-06 属于淡季，没有可用报价：2026-10-06 没有已生效的参数 freight_quote/sea/off_peak"
    );
    assert!(matches!(
        first_batch(&none.input, &snapshot(&none.params, date("2026-07-10"))),
        Err(CoreError::MissingParam { key, .. }) if key.key == "sea/off_peak"
    ));
}

#[test]
fn a_broken_quote_is_not_replaced_by_the_planned_one() {
    // 09-03 起的报价时效写错，09-05 起的两份互相冲突：都不能当成没有报价去沿用旧的。
    let quotes = [
        off_peak("2026-01-01", Some("2026-09-03"), quote("7", 30)),
        off_peak("2026-09-03", Some("2026-09-05"), quote("7", 0)),
        off_peak("2026-09-05", None, quote("7", 30)),
        ParamRecord {
            id: "duplicate".into(),
            ..off_peak("2026-09-05", None, quote("7", 31))
        },
    ];
    let (_, found) = both(&case(None, &quotes));
    assert_eq!(found.ship_on, date("2026-09-02"));
    assert_eq!(
        found.notes,
        ["2026-09-03 至 2026-09-06 属于淡季，没有可用报价，没有考虑在这段时间发货，实际可能可以更晚"]
    );
}

#[test]
fn a_season_the_parameters_do_not_cover_is_not_guessed() {
    let mut case = case(None, &[off_peak("2026-01-01", None, quote("7", 30))]);
    change(&mut case.params, "cost_rule", "season").effective_to = Some(date("2026-09-06"));
    assert_eq!(
        report(&case).unwrap_err(),
        "不知道 2026-09-06 属于淡季还是旺季：参数 cost_rule/season 已于 2026-09-06 结束，2026-09-06 没有可用版本"
    );
    // 赶不上的日子不影响结论。
    change(&mut case.params, "cost_rule", "season").effective_to = Some(date("2026-09-07"));
    assert_eq!(report(&case).unwrap().ship_on, date("2026-09-06"));
}

/// 计算记录只能引用下单日还没有失效的参数，否则方案存不进去。
#[test]
fn a_late_batch_does_not_cite_a_quote_that_ended_before_the_order() {
    // 03-02 下单 100 件分两批。首批 50 件 03-22 空运，04-08 上架，按乐观 5 天卖完，第二批最晚
    // 04-06 上架、03-30 签收。海运要 02-28 发，淡季报价 02-25 已失效，退到 02-24。
    let sea = off_peak("2026-01-01", Some("2026-02-25"), quote("7", 30));
    let mut params = split_records(json!([["0.5", "0.5"]]));
    // 空运没有旺季报价，03-23 换季后只能改走海运，而那时已经来不及。
    let unused = ["air/peak", "sea/off_peak"];
    params.retain(|r| !unused.contains(&r.key.key.as_str()));
    params.push(sea.clone());
    set(&mut params, "labeling_units_per_day", json!("50"));
    let mut input = order_on("2026-03-02", 100);
    channels(&mut input, &["air", "sea"]);
    input.seasons.push(SeasonFrom {
        from: date("2026-03-23"),
        season: Season::Peak,
    });
    let quotes = params.iter().filter(|r| r.key.table == "freight_quote");
    input.quotes = quotes.cloned().collect();
    let calc = first_batch(&input, &snapshot(&params, input.cost.ship_on)).unwrap();
    let plan = &calc.result.plan;
    assert_eq!(route(plan), ["air", "sea"]);
    assert_eq!(plan.batches[1].latest_ship_on, Some(date("2026-02-24")));
    assert_eq!(plan.batches[1].ship_on, date("2026-03-23"));
    let mut lines = calc.breakdown.lines.iter();
    let latest = "第 2 批/最晚发货日 2026-02-24 属于淡季";
    assert!(lines.any(|line| line.item.starts_with(latest)));
    let cited = calc.breakdown.lines.iter().flat_map(|line| &line.params);
    let ended =
        |r: &&amazon_core::ParamRef| r.effective_to.is_some_and(|end| end <= input.cost.ship_on);
    assert_eq!(cited.filter(ended).count(), 0);
}

/// 逐日往回试，与按段查找的结果一致。
#[test]
fn the_latest_day_matches_trying_every_day() {
    let quotes = [
        off_peak("2026-01-01", Some("2026-09-03"), quote("7", 30)),
        off_peak("2026-09-20", Some("2026-11-01"), quote("7", 18)),
        segment("peak", "2026-10-05", Some("2026-11-20"), quote("7", 40)),
        // 换得更慢：11-19 发 12-29 签收，14 天后才上架，反而晚于 1 月初签收的。
        segment("peak", "2026-11-20", Some("2026-12-10"), quote("7", 45)),
        segment("peak", "2026-12-10", None, quote("7", 33)),
    ];
    let mut params = records();
    params.retain(|r| r.key.table != "freight_quote");
    params.extend_from_slice(&quotes);
    let seasons = [
        ("2026-01-01", Season::OffPeak),
        ("2026-10-01", Season::Peak),
        ("2027-01-15", Season::OffPeak),
    ];
    let seasons = seasons.map(|(from, season)| SeasonSpan {
        from: date(from),
        season: Ok((season, None)),
    });
    let planned = snapshot(&params, date("2026-07-10"));
    let calendar = ShipCalendar::new("sea", &seasons, &quotes, &planned).unwrap();
    let within = |day: NaiveDate, from: &str, to: &str| (date(from)..date(to)).contains(&day);
    // 当天有效的报价；没有时淡季用计划日那份 30 天的，旺季在计划日没有报价。
    let transit = |day: NaiveDate| match day {
        _ if within(day, "2026-10-01", "2026-10-05") => None,
        _ if within(day, "2026-10-05", "2026-11-20") => Some(40),
        _ if within(day, "2026-11-20", "2026-12-10") => Some(45),
        _ if within(day, "2026-12-10", "2027-01-15") => Some(33),
        _ if within(day, "2026-09-20", "2026-10-01") => Some(18),
        _ => Some(30),
    };
    let mut dates = BTreeSet::new();
    for shelf_by in date("2026-07-01").iter_days().take(300) {
        let on_time = |day: &NaiveDate| {
            transit(*day).is_some_and(|days| {
                let arrive = *day + Days::new(days);
                let receive = if arrive.month() >= 10 { 14 } else { 7 };
                arrive + Days::new(receive) <= shelf_by
            })
        };
        let expected = (0..200)
            .map(|n| shelf_by - Days::new(n))
            .find(on_time)
            .unwrap();
        let found = calendar.latest(shelf_by).unwrap();
        assert_eq!(found.ship_on, expected, "{shelf_by}");
        dates.insert(found.ship_on);
    }
    // 覆盖了各段报价和换季前后，不是一直停在同一天。
    assert!(dates.len() > 150, "{}", dates.len());
}
