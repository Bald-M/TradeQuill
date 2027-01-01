//! #61 首批备货分批方案。参数全部是合成的，期望值按注释里的算式手工推导，没有用真实报价验证。
//!
//! 单件口径（汇率 7）：采购 10 元 + 国内处理 4 元（装箱 1.5、贴标包装 2.5）= 2 美元；
//! 头程 air 14 元 = 2 美元、sea 7 元 = 1 美元、boat 3.5 元 = 0.5 美元；
//! 佣金 20 × 0.15 = 3、配送费 5、入库配置费 0.5、广告 20 × 0.2 = 4 美元。
//! 每件恰好 1 ft³，月仓储费按当月天数 ÷ 100 定价，所以仓储费 = 在库件数 × 天数 × 0.01 美元。
use std::collections::BTreeSet;

use amazon_core::cost::*;
use amazon_core::replenish::*;
use amazon_core::{
    CoreError, Currency, Dimensions, Length, Money, ParamKey, ParamRecord, ParamSnapshot,
    ParamSource, ParamStatus, ParamValue, Weight,
};
use chrono::{Days, Months, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::{json, Value};

fn d(value: &str) -> Decimal {
    value.parse().unwrap()
}

fn date(value: &str) -> NaiveDate {
    value.parse().unwrap()
}

fn usd(amount: &str) -> Money {
    Money::new(d(amount), Currency::Usd)
}

fn cny(amount: &str) -> Money {
    Money::new(d(amount), Currency::Cny)
}

fn source() -> ParamSource {
    ParamSource {
        document: Some("合成参数".into()),
        entered_by: "test".into(),
        confirmed_by: None,
        confirmed_at: None,
    }
}

fn entry(table: &str, key: &str, value: Value) -> ParamRecord {
    ParamRecord {
        id: format!("{table}:{key}"),
        key: ParamKey::new(table, key),
        value: ParamValue::Json(value),
        effective_from: date("2026-01-01"),
        effective_to: None,
        version: 1,
        status: ParamStatus::Active,
        source: source(),
    }
}

fn number(table: &str, key: &str, value: &str) -> ParamRecord {
    ParamRecord {
        value: ParamValue::Number(d(value)),
        ..entry(table, key, Value::Null)
    }
}

fn quote(rate: &str, transit_days: u32) -> Value {
    json!({
        "billing": "actual_kg", "minimum": "0", "bands": [{"from":"0","rate":rate}],
        "currency":"CNY", "extra_flat":"0", "extra_rate":"0", "extra_per_carton":"0",
        "transit_days":transit_days, "tax_included":true
    })
}

fn cost_records() -> Vec<ParamRecord> {
    let mut records = vec![
        number("exchange_rate", "USD_CNY", "7"),
        number("cost_rule", "low_price_below_usd", "10"),
        number("cost_rule", "high_price_above_usd", "50"),
        number("cost_rule", "fuel_rate", "0"),
        number("cost_rule", "purchase_share", "0.55"),
        number("cost_rule", "capital_monthly_rate", "0"),
        number("referral_rate", "accessories", "0.15"),
        entry("cost_rule", "season", json!("off_peak")),
        entry(
            "cost_rule",
            "carton_limits",
            json!({"max_lb":"50", "max_units":150, "max_side_in":"36"}),
        ),
        entry(
            "fba_size",
            "us",
            json!([{"name":"box", "max_in":["18","14","12"], "max_lb":"20",
                    "actual_only":true, "storage_class":"standard"}]),
        ),
        entry(
            "inbound_placement",
            "box/optimized_usd",
            json!([{"max_lb":"20", "usd":"0.50"}]),
        ),
        entry(
            "low_inventory",
            "box_usd",
            json!({"exempt_days":365, "bands":[{"below_days":"28","usd":"0.40"}]}),
        ),
    ];
    for (key, rate, days) in [
        ("air/off_peak", "14", 10),
        ("air/peak", "21", 12),
        ("sea/off_peak", "7", 30),
        ("sea/peak", "10.5", 35),
        ("boat/off_peak", "3.5", 45),
        ("boat/peak", "7", 50),
    ] {
        records.push(entry("freight_quote", key, quote(rate, days)));
    }
    for (season, fee) in [("off_peak", "5"), ("peak", "6")] {
        records.push(entry(
            "fba_fulfillment_fee",
            &format!("general/box/{season}_usd"),
            json!([{"max_lb":"20", "low_usd":fee, "regular_usd":fee, "high_usd":fee, "step":null}]),
        ));
    }
    let mut monthly = json!({});
    let mut month = date("2026-01-01");
    while month < date("2029-01-01") {
        let next = month + Months::new(1);
        let days = Decimal::from((next - month).num_days());
        monthly[month.format("%Y-%m").to_string()] = json!((days / d("100")).to_string());
        month = next;
    }
    records.push(entry(
        "storage_monthly",
        "standard",
        json!({
            "per_ft3_usd":monthly,
            "utilization":{"after_seller_days":365,"min_ft3":"25","after_stock_days":30,
                "bands":[{"over_weeks":"22","per_ft3_usd":"0.44"}]},
            "assessment_day":15,
            "aged":[{"from_days":181,"per_ft3_usd":"0.50","min_item_usd":"0"}]
        }),
    ));
    records
}

fn change<'a>(p: &'a mut [ParamRecord], table: &str, key: &str) -> &'a mut ParamRecord {
    p.iter_mut()
        .find(|r| r.key == ParamKey::new(table, key))
        .unwrap()
}

/// 每箱 10 件、10 kg，900 件即 90 箱。
fn cost_input() -> CostInput {
    let foot = Length::from_inches(d("12"));
    CostInput {
        ship_on: date("2026-03-02"),
        channels: vec!["air".into()],
        product: Product {
            dimensions: Dimensions {
                length: foot,
                width: foot,
                height: foot,
            },
            weight: Weight::from_pounds(d("2")),
            price: usd("20"),
            fee_group: "general".into(),
            category: "accessories".into(),
            purchase: cny("10"),
            boxing: cny("1.5"),
            labeling_and_packing: cny("2.5"),
            factory_labeled: false,
            customs: None,
        },
        cartons: vec![Carton {
            count: 90,
            units: 10,
            dimensions: Dimensions {
                length: Length::from_cm(d("80")),
                width: Length::from_cm(d("60")),
                height: Length::from_cm(d("60")),
            },
            gross_weight: Weight::from_kg(d("10")),
        }],
        placement: "optimized".into(),
        seller: Seller {
            professional: true,
            first_received_on: None,
            daily_volume_ft3: d("0"),
            utilization_weeks: d("0"),
            supply_days_30: d("0"),
            supply_days_90: d("0"),
        },
        inventory: Inventory::HoldDays(31),
        daily_sales: d("10"),
        turnover_days: 45,
    }
}

fn snapshot(records: &[ParamRecord], on: NaiveDate) -> ParamSnapshot {
    ParamSnapshot::resolve(records, on)
}

/// 去掉多次除法留下的末位误差，只比较到百万分之一。
fn near(actual: Money, expected: Money) {
    assert_eq!(
        Money::new(actual.amount.round_dp(6), actual.currency),
        expected
    );
}

// ---------- 成本引擎扩展 ----------

#[test]
fn batch_cost_reproduces_the_matrix_cell_line_by_line() {
    let mut i = cost_input();
    let s = snapshot(&cost_records(), i.ship_on);
    for inventory in [Inventory::HoldDays(31), Inventory::SellThrough] {
        i.inventory = inventory;
        let matrix = cost_matrix(&i, &s).unwrap();
        let row = &matrix.result.rows[0];
        for (season, key, cell) in [
            (Season::OffPeak, "off_peak", &row.off_peak),
            (Season::Peak, "peak", &row.peak),
        ] {
            let batch = batch_cost(&i, "air", season, season, &s).unwrap();
            assert_eq!(&batch.result, cell.as_ref().unwrap());
            // 公共行（除了只有矩阵才有的「计划发货日是否为旺季」）加上这一格的行，前缀去掉后完全相同。
            let mut expected: Vec<_> = matrix
                .breakdown
                .lines
                .iter()
                .skip(1)
                .filter(|line| !line.item.starts_with("air/"))
                .cloned()
                .collect();
            let prefix = format!("air/{key}/");
            expected.extend(matrix.breakdown.lines.iter().filter_map(|line| {
                let mut line = line.clone();
                line.item = line.item.strip_prefix(&prefix)?.to_string();
                Some(line)
            }));
            assert_eq!(batch.breakdown.lines, expected);
        }
    }
}

#[test]
fn batch_cost_prices_a_later_shipment_with_separate_freight_and_sale_seasons() {
    let mut i = cost_input();
    let s = snapshot(&cost_records(), i.ship_on);
    i.ship_on = date("2026-10-10");
    assert!(matches!(
        cost_matrix(&i, &s),
        Err(CoreError::InvalidInput { field, .. }) if field == "ship_on"
    ));
    let cost = batch_cost(&i, "sea", Season::OffPeak, Season::Peak, &s)
        .unwrap()
        .result;
    // 发货在淡季：7 元 × 900 kg、30 天；上架在旺季：配送费 6 美元。
    assert_eq!(cost.freight.total, cny("6300"));
    assert_eq!(cost.freight.arrival_on, date("2026-11-09"));
    assert_eq!(cost.fulfillment, usd("6"));
    // 报价和规则取下单日快照，不能给快照之前的发货日计价。
    i.ship_on = date("2026-03-01");
    assert!(matches!(
        batch_cost(&i, "sea", Season::OffPeak, Season::Peak, &s),
        Err(CoreError::InvalidInput { field, .. }) if field == "ship_on"
    ));
}

#[test]
fn daily_stock_is_priced_like_the_equivalent_holding_or_sell_through() {
    let mut i = cost_input();
    // 到仓前已开店 360 天：利用率附加费和低库存费都有一部分落在豁免期外，1 月到 8 月还会收超龄费。
    i.ship_on = date("2026-01-06");
    i.seller.first_received_on = Some(date("2025-01-21"));
    i.seller.daily_volume_ft3 = d("30");
    i.seller.utilization_weeks = d("25");
    let s = snapshot(&cost_records(), i.ship_on);
    let cost = |inventory: Inventory| {
        let mut i = i.clone();
        i.inventory = inventory;
        batch_cost(&i, "air", Season::OffPeak, Season::OffPeak, &s)
            .unwrap()
            .result
    };
    let held = cost(Inventory::HoldDays(228));
    assert_eq!(cost(Inventory::Daily(vec![d("900"); 228])), held);
    assert_ne!(held.months[7].aged, usd("0"));
    assert_ne!(held.months[7].utilization, usd("0"));

    let selling = cost(Inventory::SellThrough);
    let levels = (0..90).map(|day| Decimal::from(900 - 10 * day)).collect();
    assert_eq!(cost(Inventory::Daily(levels)), selling);
    // 1 月 16 日到仓时已开店 360 天，前 5 天卖 50 件免收，其余 850 件每件 0.40，摊到 900 件。
    near(selling.low_inventory, usd("0.377778"));
}

#[test]
fn daily_stock_must_start_full_and_never_grow() {
    let mut i = cost_input();
    let s = snapshot(&cost_records(), i.ship_on);
    for levels in [
        vec![],
        vec![d("890"), d("880")],
        vec![d("900"), d("880"), d("890")],
        vec![d("900"), d("-1")],
    ] {
        i.inventory = Inventory::Daily(levels);
        assert!(matches!(
            batch_cost(&i, "air", Season::OffPeak, Season::OffPeak, &s),
            Err(CoreError::InvalidInput { field, .. }) if field == "inventory"
        ));
    }
    // 卖完后补 0 不多占月份，也不要求那些月份有费率。
    i.inventory = Inventory::Daily(vec![d("900"), d("0"), d("0")]);
    let cost = batch_cost(&i, "air", Season::OffPeak, Season::OffPeak, &s)
        .unwrap()
        .result;
    assert_eq!(cost.months.len(), 1);
    // 900 件在库 1 天 × 0.01 美元 ÷ 900 件。
    near(cost.storage, usd("0.01"));
}

// ---------- 首批备货规则 ----------

fn records() -> Vec<ParamRecord> {
    let mut records = cost_records();
    records.extend(default_replenish_rules(date("2026-01-01"), |_| source()));
    records
}

/// 改一条规则：字符串为数值参数，其余为 JSON 参数。
fn set(p: &mut [ParamRecord], key: &str, value: Value) {
    change(p, REPLENISH_RULE_TABLE, key).value = match value {
        Value::String(number) => ParamValue::Number(d(&number)),
        json => ParamValue::Json(json),
    };
}

#[test]
fn default_rules_match_the_approved_table() {
    let rules = default_replenish_rules(date("2026-01-01"), |_| source());
    let numbers = [
        ("funding_cap_cny", "50000"),
        ("safety_days", "7"),
        ("receive_days", "7"),
        ("receive_days_peak", "14"),
        ("production_days", "7"),
        ("qc_days", "7"),
        ("own_warehouse_days", "3"),
        ("handover_days", "1"),
        ("labeling_units_per_day", "200"),
        ("labeling_margin_days", "1"),
        ("fba_cover_min_days", "28"),
        ("fba_cover_max_days", "60"),
        ("fba_cover_max_days_peak", "45"),
        ("batch_sell_out_max_days", "90"),
        ("first_order_cover_days", "90"),
        ("deposit_share", "0.3"),
        ("payout_days", "14"),
        ("ad_cost_share", "0.2"),
    ];
    let jsons = [
        ("peak_months", json!([10, 11, 12])),
        (
            "split_options",
            json!([
                ["1"],
                ["0.3", "0.7"],
                ["0.2", "0.3", "0.5"],
                ["0.1", "0.2", "0.3", "0.4"]
            ]),
        ),
        (
            "sales_ramp",
            json!([{"fromDay":0,"share":"0.3"},{"fromDay":14,"share":"0.6"},{"fromDay":28,"share":"1"}]),
        ),
    ];
    assert_eq!(rules.len(), numbers.len() + jsons.len());
    let expected = numbers
        .map(|(key, value)| (key, ParamValue::Number(d(value))))
        .into_iter()
        .chain(jsons.map(|(key, value)| (key, ParamValue::Json(value))));
    for (key, value) in expected {
        let rule = rules
            .iter()
            .find(|r| r.key == ParamKey::new("replenish_rule", key))
            .unwrap();
        assert_eq!(rule.id, format!("replenish_rule.{key}"));
        assert_eq!(rule.value, value, "{key}");
        assert_eq!((rule.version, rule.status), (1, ParamStatus::Active));
        assert_eq!(rule.effective_from, date("2026-01-01"));
        assert_eq!(rule.effective_to, None);
    }
}

#[test]
fn unusable_rules_name_the_key_instead_of_falling_back() {
    let i = input();
    for (key, values) in [
        ("funding_cap_cny", vec![json!("0"), json!("-1")]),
        ("safety_days", vec![json!("7.5"), json!("-1"), json!("366")]),
        ("receive_days", vec![json!("400")]),
        ("receive_days_peak", vec![json!("0.5")]),
        ("production_days", vec![json!("-7")]),
        ("qc_days", vec![json!("1.1")]),
        ("own_warehouse_days", vec![json!("999")]),
        ("handover_days", vec![json!("0.1")]),
        ("labeling_units_per_day", vec![json!("0"), json!("0.5")]),
        ("labeling_margin_days", vec![json!("1.5")]),
        ("fba_cover_min_days", vec![json!("-28")]),
        // 上限低于下限 28 天，规则自相矛盾。
        ("fba_cover_max_days", vec![json!("27")]),
        ("fba_cover_max_days_peak", vec![json!("27")]),
        ("batch_sell_out_max_days", vec![json!("0")]),
        ("first_order_cover_days", vec![json!("0")]),
        ("deposit_share", vec![json!("1.01"), json!("-0.1")]),
        ("payout_days", vec![json!("0")]),
        ("ad_cost_share", vec![json!("2")]),
        (
            "peak_months",
            vec![json!([0]), json!([13]), json!([11, 10]), json!(["10"])],
        ),
        (
            "split_options",
            vec![
                json!([]),
                json!([[]]),
                json!([["0.5", "0.4"]]),
                json!([["1", "0"]]),
                json!([["1.5", "-0.5"]]),
                json!([[0.5, 0.5]]),
                json!([["0.1", "0.1", "0.1", "0.1", "0.1", "0.1", "0.4"]]),
                json!([["79228162514264337593543950335", "1"]]),
            ],
        ),
    ] {
        for value in values {
            let mut p = records();
            set(&mut p, key, value.clone());
            match first_batch(&i, &snapshot(&p, i.cost.ship_on)) {
                Err(CoreError::InvalidParamValue { key: found, .. }) => {
                    assert_eq!(found, ParamKey::new("replenish_rule", key), "{value}");
                }
                other => panic!("{key} = {value} 应报参数错误，实际 {other:?}"),
            }
        }
        let mut p = records();
        p.retain(|r| r.key != ParamKey::new("replenish_rule", key));
        assert!(
            matches!(
                first_batch(&i, &snapshot(&p, i.cost.ship_on)),
                Err(CoreError::MissingParam { key: found, .. }) if found.key == key
            ),
            "{key}"
        );
    }
}

#[test]
fn sales_ramp_scales_the_target_and_rejects_broken_phases() {
    let mut p = records();
    let on = date("2026-03-02");
    let calc = ramp_sales(d("10"), &snapshot(&p, on)).unwrap();
    // 10 件 × 0.3、0.6、1。
    let phase = |from_day, units| SalesPhase {
        from_day,
        daily_units: d(units),
    };
    assert_eq!(
        calc.result,
        [phase(0, "3"), phase(14, "6"), phase(28, "10")]
    );
    assert_eq!(calc.breakdown.lines.len(), 3);
    assert!(calc
        .breakdown
        .lines
        .iter()
        .all(|line| line.params[0].key.key == "sales_ramp"));
    assert!(matches!(
        ramp_sales(d("0"), &snapshot(&p, on)),
        Err(CoreError::InvalidInput { .. })
    ));
    for value in [
        json!([]),
        json!([{"fromDay":1,"share":"1"}]),
        json!([{"fromDay":0,"share":"0.3"},{"fromDay":0,"share":"1"}]),
        json!([{"fromDay":0,"share":"0"}]),
        json!([{"fromDay":0,"share":"30"}]),
        json!([{"fromDay":0,"share":0.3}]),
    ] {
        set(&mut p, "sales_ramp", value.clone());
        assert!(
            matches!(
                ramp_sales(d("10"), &snapshot(&p, on)),
                Err(CoreError::InvalidParamValue { key, .. }) if key.key == "sales_ramp"
            ),
            "{value}"
        );
    }
}

// ---------- 首批方案 ----------

/// 2026-03-02 下单 900 件，只走空派，日销恒定 10 件；乐观 12 件，保守 5 件。
fn input() -> FirstBatchInput {
    FirstBatchInput {
        cost: cost_input(),
        sales: vec![SalesPhase {
            from_day: 0,
            daily_units: d("10"),
        }],
        optimistic: d("1.2"),
        conservative: d("0.5"),
        seasons: vec![SeasonFrom {
            from: date("2026-03-02"),
            season: Season::OffPeak,
        }],
        quotes: Vec::new(),
        season_until: None,
        order_units: Some(900),
        production_days: None,
        minimum_order: None,
        deposit_share: None,
        ad_cost: None,
    }
}

fn order_on(day: &str, units: u32) -> FirstBatchInput {
    let mut i = input();
    i.cost.ship_on = date(day);
    i.seasons[0].from = date(day);
    i.order_units = Some(units);
    i
}

fn channels(i: &mut FirstBatchInput, names: &[&str]) {
    i.cost.channels = names.iter().map(|name| name.to_string()).collect();
}

/// 只留指定的拆法。
fn split_records(splits: Value) -> Vec<ParamRecord> {
    let mut p = records();
    set(&mut p, "split_options", splits);
    p
}

fn run(i: &FirstBatchInput, p: &[ParamRecord]) -> FirstBatch {
    first_batch(i, &snapshot(p, i.cost.ship_on)).unwrap().result
}

fn issue<'a>(plan: &'a Plan, code: &str) -> Option<&'a Issue> {
    plan.issues.iter().find(|issue| issue.code == code)
}

/// 检查项的代码、是否阻止定款和批次，按字典序排好。
fn codes(plan: &Plan) -> Vec<(&str, bool, Option<u32>)> {
    let mut codes: Vec<_> = plan
        .issues
        .iter()
        .map(|issue| (issue.code, issue.blocking, issue.batch))
        .collect();
    codes.sort_unstable();
    codes
}

fn route(plan: &Plan) -> Vec<&str> {
    plan.batches.iter().map(|b| b.channel.as_str()).collect()
}

#[test]
fn cash_curve_lists_every_payment_and_the_first_peak() {
    let out = run(&input(), &split_records(json!([["1"]])));
    // 生产 7 天到 03-09；到自己仓库 3 天、质检 7 天到 03-19。
    assert_eq!(out.order_on, date("2026-03-02"));
    assert_eq!(out.ready_on, date("2026-03-19"));
    let [batch] = &out.plan.batches[..] else {
        panic!("应只有一批")
    };
    // 贴标 ceil(900 ÷ 200) = 5 天，余量 1 天到 03-25，次日送到货代；空派 10 天，上架 7 天。
    assert_eq!(batch.label_by, Some(date("2026-03-25")));
    assert_eq!(batch.latest_ship_on, None);
    assert_eq!(batch.ship_on, date("2026-03-26"));
    assert_eq!(batch.arrive_on, date("2026-04-05"));
    assert_eq!(batch.shelf_on, date("2026-04-12"));
    // 900 ÷ 10 = 90 天，04-12 起第 90 天是 07-11。
    assert_eq!(batch.sold_out_on, date("2026-07-11"));
    assert_eq!((batch.days_to_sell, batch.cover_days), (90, d("90")));
    assert_eq!((batch.units, batch.cartons), (900, 90));
    assert_eq!(batch.billable, Billed::Kg(d("900")));

    // 货款 900 × 10；处理 900 × 4；头程 900 kg × 14；配置费 900 × 0.5 × 7；包税没有关税。
    assert_eq!(batch.purchase, cny("9000"));
    assert_eq!(batch.handling, cny("3600"));
    assert_eq!(batch.freight, cny("12600"));
    assert_eq!(batch.duty, cny("0"));
    assert_eq!(batch.placement, cny("3150"));
    assert_eq!(batch.funds, cny("28350"));
    // 在库：4 月 7 × 900 + (900 + … + 720，19 天) = 21,690 件·天；5 月 710 … 410 = 17,360；
    // 6 月 400 … 110 = 7,650；7 月 100 … 10 = 550。合计 47,250 × 0.01 ÷ 900 = 0.525。
    near(batch.storage, usd("0.525"));
    // 到岸 (10 + 4 + 14) ÷ 7 = 4，加配送费 5、佣金 3、配置费 0.5、仓储 0.525。
    near(batch.complete, usd("13.025"));

    // 每件回款 (20 − 3 − 5 − 4) × 7 = 56 元，14 天 140 件即 7,840 元；
    // 月仓储费在次月第一次结算扣：4 月 216.90、5 月 173.60、6 月 76.50、7 月 5.50 美元。
    let events: Vec<_> = out
        .events
        .iter()
        .map(|e| (e.on.to_string(), e.kind, e.batch, e.amount))
        .collect();
    let expected = [
        ("2026-03-02", "deposit", None, "-2700"),
        ("2026-03-09", "balance", None, "-6300"),
        ("2026-03-26", "handling", Some(1), "-3600"),
        ("2026-03-26", "freight", Some(1), "-12600"),
        ("2026-04-05", "placement", Some(1), "-3150"),
        ("2026-04-26", "settlement", None, "7840"),
        ("2026-05-10", "settlement", None, "6321.70"),
        ("2026-05-24", "settlement", None, "7840"),
        ("2026-06-07", "settlement", None, "6624.80"),
        ("2026-06-21", "settlement", None, "7840"),
        ("2026-07-05", "settlement", None, "7304.50"),
        // 第 7 次只剩 6 天 60 件：3,360 − 38.50。
        ("2026-07-19", "settlement", None, "3321.50"),
    ]
    .map(|(on, kind, batch, amount)| (on.to_string(), kind, batch, cny(amount)));
    assert_eq!(events, expected);
    let curve: Vec<_> = out
        .cash
        .iter()
        .map(|point| (point.on.to_string(), point.occupied))
        .collect();
    let expected = [
        ("2026-03-02", "2700"),
        ("2026-03-09", "9000"),
        ("2026-03-26", "25200"),
        ("2026-04-05", "28350"),
        ("2026-04-26", "20510"),
        ("2026-05-10", "14188.30"),
        ("2026-05-24", "6348.30"),
        ("2026-06-07", "-276.50"),
        ("2026-06-21", "-8116.50"),
        ("2026-07-05", "-15421.00"),
        ("2026-07-19", "-18742.50"),
    ]
    .map(|(on, occupied)| (on.to_string(), cny(occupied)));
    assert_eq!(curve, expected);
    assert_eq!(out.plan.peak, cny("28350"));
    assert_eq!(out.plan.peak_on, date("2026-04-05"));
}

#[test]
fn funding_cap_allows_the_exact_peak_and_blocks_one_cent_less() {
    let i = input();
    let mut p = split_records(json!([["1"]]));
    set(&mut p, "funding_cap_cny", json!("28350"));
    let out = run(&i, &p);
    assert_eq!(out.cap, cny("28350"));
    assert!(out.finalizable);
    assert!(issue(&out.plan, "funding_cap").is_none());
    assert_eq!(out.affordable_units, None);
    assert!(out.suggestions.is_empty());

    set(&mut p, "funding_cap_cny", json!("28349.99"));
    let out = run(&i, &p);
    assert!(!out.finalizable);
    let blocked = issue(&out.plan, "funding_cap").unwrap();
    assert!(blocked.blocking);
    assert_eq!(
        blocked.message,
        "资金占用最高 28,350 元，超过上限 28,349.99 元，超出 0.01 元"
    );
    // 每件在首次回款前要付 10 + 4 + 14 + 3.5 = 31.5 元：890 件 28,035 元，900 件 28,350 元。
    assert_eq!(out.affordable_units, Some(890));
    assert_eq!(
        out.suggestions,
        ["减少首批：890 件分 1 批（air），资金占用最高 28,035 元"]
    );
}

#[test]
fn affordable_units_fit_the_cap_and_one_more_carton_does_not() {
    let mut p = records();
    let mut i = input();
    channels(&mut i, &["air", "sea", "boat"]);
    // 900 件货款 9,000 元，首批最少 90 件，处理和最便宜的头程每件 7.5 元，合计 9,675 元，
    // 所以任何拆法和渠道都超过 9,500 元。
    set(&mut p, "funding_cap_cny", json!("9500"));
    let out = run(&i, &p);
    assert!(out
        .alternatives
        .iter()
        .all(|plan| issue(plan, "funding_cap").is_some()));
    let units = out.affordable_units.unwrap();
    for (units, over) in [(units, false), (units + 10, true)] {
        i.order_units = Some(units);
        let out = run(&i, &p);
        assert_eq!(out.plan.units, units);
        assert_eq!(issue(&out.plan, "funding_cap").is_some(), over, "{units}");
        assert_eq!(out.plan.peak.amount > d("9500"), over);
    }
    // 起订量内没有不超上限的件数时留空，不给低于起订量的建议。
    i.order_units = Some(900);
    i.minimum_order = Some(units + 1);
    let out = run(&i, &p);
    assert_eq!(out.affordable_units, None);
    assert!(!out.suggestions.iter().any(|s| s.starts_with("减少首批")));
}

#[test]
fn affordable_units_are_the_largest_even_when_a_freight_band_makes_more_units_cheaper() {
    // 首次结算前每件付 10 + 4 + 3.5 = 17.5 元，另付头程：不到 501 kg 每件 14 元，501 kg 起每件 7 元。
    // 440 件 13,860 元，450–500 件都超过 14,000 元，510 件又降到 12,495 元，570 件 13,965 元，580 件 14,210 元。
    let mut p = split_records(json!([["1"]]));
    set(&mut p, "funding_cap_cny", json!("14000"));
    let mut air = quote("14", 10);
    air["bands"] = json!([{"from":"0","rate":"14"},{"from":"501","rate":"7"}]);
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(air);
    let out = run(&input(), &p);
    assert_eq!(out.affordable_units, Some(570));
    assert_eq!(
        out.suggestions,
        ["减少首批：570 件分 1 批（air），资金占用最高 13,965 元"]
    );
}

/// 渠道、按计费重分档的单价（起点 kg、元/kg）和淡季时效。
type Banded<'a> = (&'a str, &'a [(&'a str, &'a str)], u32);

/// 接近默认规则的合成场景：售价 24.99 美元，每箱 30 件 13.5 kg，头程分档降价，旺季慢 3 天。
fn banded(daily: &str, purchase: &str, quotes: &[Banded]) -> (FirstBatchInput, Vec<ParamRecord>) {
    let mut p = records();
    let mut i = input();
    let side = |cm: &str| Length::from_cm(d(cm));
    i.cost.product.dimensions = Dimensions {
        length: side("20"),
        width: side("15"),
        height: side("8"),
    };
    i.cost.product.weight = Weight::from_g(d("420"));
    i.cost.product.price = usd("24.99");
    i.cost.product.purchase = cny(purchase);
    i.cost.product.boxing = cny("0.3");
    i.cost.product.labeling_and_packing = cny("0.5");
    i.cost.cartons[0] = Carton {
        count: 1,
        units: 30,
        dimensions: Dimensions {
            length: side("50"),
            width: side("40"),
            height: side("30"),
        },
        gross_weight: Weight::from_kg(d("13.5")),
    };
    let daily = d(daily);
    i.sales = [(0, "0.3"), (14, "0.6"), (28, "1")]
        .map(|(from_day, share)| SalesPhase {
            from_day,
            daily_units: daily * d(share),
        })
        .to_vec();
    i.optimistic = d("1.238095");
    i.conservative = d("0.666667");
    i.seasons = [
        ("2026-03-02", Season::OffPeak),
        ("2026-10-15", Season::Peak),
        ("2027-01-15", Season::OffPeak),
        ("2027-10-15", Season::Peak),
        ("2028-01-15", Season::OffPeak),
    ]
    .map(|(from, season)| SeasonFrom {
        from: date(from),
        season,
    })
    .to_vec();
    change(&mut p, "cost_rule", "fuel_rate").value = ParamValue::Number(d("0.035"));
    change(&mut p, "inbound_placement", "box/optimized_usd").value =
        ParamValue::Json(json!([{"max_lb":"20", "usd":"0.30"}]));
    for (season, fee) in [("off_peak", "4.90"), ("peak", "5.19")] {
        change(
            &mut p,
            "fba_fulfillment_fee",
            &format!("general/box/{season}_usd"),
        )
        .value = ParamValue::Json(
            json!([{"max_lb":"3", "low_usd":fee, "regular_usd":fee, "high_usd":fee, "step":null}]),
        );
    }
    let ParamValue::Json(storage) = &mut change(&mut p, "storage_monthly", "standard").value else {
        panic!("仓储费应为 JSON")
    };
    for (month, fee) in storage["per_ft3_usd"].as_object_mut().unwrap() {
        *fee = json!(if month[5..] >= *"10" { "2.40" } else { "0.78" });
    }
    p.retain(|r| r.key.table != "freight_quote");
    for (channel, bands, days) in quotes {
        for (season, late) in [("off_peak", 0), ("peak", 3)] {
            let mut value = quote("0", days + late);
            value["billing"] = json!({"kg":{"divisor_cm3":"6000"}});
            value["minimum"] = json!("21");
            value["bands"] = bands
                .iter()
                .map(|(from, rate)| json!({"from":from, "rate":rate}))
                .collect();
            p.push(entry(
                "freight_quote",
                &format!("{channel}/{season}"),
                value,
            ));
        }
    }
    channels(&mut i, &quotes.iter().map(|q| q.0).collect::<Vec<_>>());
    (i, p)
}

/// 从当前件数往下逐箱重算整份方案，返回第一个有方案不超上限的件数。卖完期限放到最长以后，
/// 阻止项只剩超上限，推荐方案超上限就说明全部方案都超，不用照着平台的办法去排序里找。
fn first_fit(i: &FirstBatchInput, p: &[ParamRecord], from: u32) -> Option<u32> {
    let (mut i, mut p) = (i.clone(), p.to_vec());
    let per_carton = i.cost.cartons[0].units;
    set(&mut p, "batch_sell_out_max_days", json!("365"));
    (1..=from / per_carton)
        .rev()
        .map(|cartons| cartons * per_carton)
        .find(|units| {
            i.order_units = Some(*units);
            let out = first_batch(&i, &snapshot(&p, i.cost.ship_on));
            out.is_ok_and(|out| {
                let plan = out.result.plan;
                assert!(issue(&plan, "sell_out").is_none(), "期限放宽后仍有批次超期");
                issue(&plan, "funding_cap").is_none()
            })
        })
}

#[test]
fn affordable_units_match_trying_every_carton() {
    let sea: &[_] = &[
        ("0", "12"),
        ("101", "10"),
        ("301", "9"),
        ("501", "8.5"),
        ("1001", "7.5"),
    ];
    let (mut i, mut p) = banded(
        "30",
        "14",
        &[("sea", sea, 35), ("air", &[("0", "42"), ("101", "38")], 12)],
    );
    i.order_units = Some(2730);
    let out = run(&i, &p);
    assert_eq!(out.affordable_units, first_fit(&i, &p, 2730));
    assert_eq!(out.affordable_units, Some(2700));
    i.order_units = Some(1200);
    for cap in ["9000", "14000", "19000"] {
        set(&mut p, "funding_cap_cny", json!(cap));
        let out = run(&i, &p);
        assert!(out.affordable_units.is_some(), "上限 {cap}");
        assert_eq!(out.affordable_units, first_fit(&i, &p, 1200), "上限 {cap}");
    }

    let sea: &[_] = &[("0", "12"), ("101", "10"), ("301", "8.5"), ("501", "7.5")];
    (i, p) = banded("10", "12", &[("sea", sea, 35)]);
    set(&mut p, "funding_cap_cny", json!("16000"));
    for units in [1020, 1200] {
        i.order_units = Some(units);
        let out = run(&i, &p);
        assert_eq!(out.affordable_units, first_fit(&i, &p, units));
        assert_eq!(out.affordable_units, Some(990));
    }
}

/// 先比阻止项个数，不超上限但几批都超期的方案会排在只超上限的方案后面。这个件数仍然付得起。
#[test]
fn affordable_units_count_a_plan_ranked_behind_one_over_the_cap() {
    // 空派不到 1,000 kg 每公斤 40 元，1,000 kg 起 14 元。乐观日销 12 件。
    let mut p = split_records(json!([["0.5", "0.5"], ["0.25", "0.25", "0.25", "0.25"]]));
    let mut air = quote("14", 10);
    air["bands"] = json!([{"from":"0","rate":"40"},{"from":"1000","rate":"14"}]);
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(air);
    set(&mut p, "funding_cap_cny", json!("42000"));
    let mut i = input();
    i.order_units = Some(2100);
    let calc = first_batch(&i, &snapshot(&p, i.cost.ship_on)).unwrap();
    let out = calc.result;
    let blocking = out.plan.issues.iter().filter(|issue| issue.blocking);
    let blocking: Vec<_> = blocking.map(|issue| issue.code).collect();
    assert_eq!((out.plan.batches.len(), blocking), (4, vec!["funding_cap"]));
    // 分两批 2,020 件：首次结算前付货款 20,200 + 首批 1,010 × (4 + 14 + 3.5) = 41,915 元；
    // 2,030 件首批 1,020 件，要 42,230 元。首批卖 101 天；第 2 批在乐观第 85 天卖完前 7 天上架，
    // 第 202 天才卖完。
    assert_eq!(first_fit(&i, &p, 2100), Some(2020));
    assert_eq!(out.affordable_units, Some(2020));
    let fits = "2,020 件分 2 批（air→air），资金占用最高 41,915 元，但仍不能定款：\
                第 1 批上架后 101 天才卖完，超过 90 天；第 2 批上架后 124 天才卖完，超过 90 天";
    assert_eq!(out.suggestions, [format!("减少首批：{fits}")]);
    let line = |item: &str| {
        let line = calc.breakdown.lines.iter().find(|line| line.item == item);
        line.unwrap().value
    };
    assert_eq!(line("不超资金上限的最大下单件数"), d("2020"));

    // 填入以后推荐的仍是分四批。件数已经是最大的，不再往下减，写明换哪个方案才不超。
    i.order_units = Some(2020);
    let out = run(&i, &p);
    assert_eq!(out.plan.batches.len(), 4);
    assert!(issue(&out.plan, "funding_cap").is_some());
    assert_eq!(out.affordable_units, Some(2020));
    assert_eq!(out.suggestions, [format!("改用其他拆法或渠道：{fits}")]);
}

#[test]
fn a_plan_that_fits_the_current_units_is_suggested_once() {
    // 3,000 件每批都超期：一次发完再加超上限是两个阻止项，排在分三批的三个阻止项前面。
    let mut p = split_records(json!([["1"], ["0.4", "0.3", "0.3"]]));
    set(&mut p, "funding_cap_cny", json!("60000"));
    let mut i = input();
    i.order_units = Some(3000);
    let out = run(&i, &p);
    assert_eq!(route(&out.plan), ["air"]);
    assert_eq!(out.affordable_units, first_fit(&i, &p, 3000));
    assert_eq!(out.affordable_units, Some(3000));
    // 货款 30,000 + 首批 1,200 × 21.5。已经列在「增加批次」里，不再重复。
    let [only] = &out.suggestions[..] else {
        panic!("应只有一条建议：{:?}", out.suggestions)
    };
    assert!(only.starts_with(
        "增加批次：3,000 件分 3 批（air→air→air），资金占用最高 55,800 元，但仍不能定款：第 1 批"
    ));
}

#[test]
fn affordable_units_start_from_the_fewest_cartons_the_splits_allow() {
    // 没有「1 批」的拆法时，1 箱排不出方案，不等于超过上限。
    let sea: &[_] = &[("0", "12"), ("101", "10")];
    let (mut i, mut p) = banded("10", "12", &[("sea", sea, 35), ("air", &[("0", "42")], 12)]);
    set(&mut p, "funding_cap_cny", json!("16000"));
    set(
        &mut p,
        "split_options",
        json!([["0.3", "0.7"], ["0.2", "0.3", "0.5"]]),
    );
    i.order_units = Some(1200);
    let out = run(&i, &p);
    assert_eq!(out.affordable_units, first_fit(&i, &p, 1200));
    assert_eq!(out.affordable_units, Some(870));
    assert!(out.suggestions[0].starts_with("减少首批：870 件"));
    // 只剩一种件数能排出方案时也要找到；连它都超上限才留空。
    i.order_units = Some(90);
    set(&mut p, "funding_cap_cny", json!("1400"));
    assert_eq!(run(&i, &p).affordable_units, Some(60));
    set(&mut p, "funding_cap_cny", json!("1000"));
    assert_eq!(run(&i, &p).affordable_units, None);
}

#[test]
fn equal_complete_cost_prefers_fewer_batches_despite_division_noise() {
    // 工厂已贴标，各批同一天走同一渠道，单件完整成本相同，只差除法留下的末位误差。
    let (mut i, mut p) = banded("60", "12", &[("sea", &[("0", "12")], 35)]);
    i.cost.product.factory_labeled = true;
    i.cost.cartons[0].gross_weight = Weight::from_kg(d("21"));
    set(
        &mut p,
        "split_options",
        json!([
            ["0.3", "0.7"],
            ["0.2", "0.3", "0.5"],
            ["0.1", "0.2", "0.3", "0.4"]
        ]),
    );
    i.order_units = Some(120);
    let out = run(&i, &p);
    let units: Vec<_> = out.plan.batches.iter().map(|b| b.units).collect();
    assert_eq!(units, [30, 90]);
    for units in (150..=900).step_by(30) {
        i.order_units = Some(units);
        let out = run(&i, &p);
        let key = |plan: &Plan| {
            let (blocking, notes): (Vec<_>, Vec<_>) = plan.issues.iter().partition(|i| i.blocking);
            let kinds: BTreeSet<_> = notes.iter().map(|issue| issue.code).collect();
            (
                blocking.len(),
                kinds.len(),
                plan.complete.amount.round_dp(10),
            )
        };
        let equal = out
            .alternatives
            .iter()
            .filter(|plan| key(plan) == key(&out.plan));
        let fewest = equal.map(|plan| plan.batches.len()).min();
        assert_eq!(Some(out.plan.batches.len()), fewest, "{units} 件");
    }
}

#[test]
fn suggestions_offer_more_batches_or_cheaper_channels_only_when_the_peak_drops() {
    // 2,000 件、乐观日销 20：两批各 1,000 件，第 1 批卖 100 天，第 2 批第 43 天上架、第 200 天卖完；
    // 三批多一个超过 90 天的批次，阻止项更多，但第 2 次付款少一半，最高占用更低。
    let mut i = input();
    i.order_units = Some(2000);
    i.optimistic = d("2");
    let mut p = split_records(json!([["0.5", "0.5"], ["0.5", "0.25", "0.25"]]));
    set(&mut p, "funding_cap_cny", json!("40000"));
    let out = run(&i, &p);
    assert_eq!(out.plan.batches.len(), 2);
    // 货款 20,000 + 首批 1,000 × 21.5 − 首次回款 7,840 + 第 2 批处理和头程 1,000 × 18，在 05-08。
    assert_eq!(out.plan.peak, cny("51660"));
    assert_eq!(out.plan.peak_on, date("2026-05-08"));
    // 三批时同一天只付 500 × 18：33,660 + 9,000。
    let more = out
        .suggestions
        .iter()
        .find(|s| s.starts_with("增加批次"))
        .unwrap();
    assert!(more.starts_with(
        "增加批次：2,000 件分 3 批（air→air→air），资金占用最高 42,660 元，但仍不能定款："
    ));

    // 07-10 下单 1,230 件，分 480 和 750。海运首批 09-07 上架，第 2 批为避开 10 月要提前到 10-07
    // 上架，123 − 30 = 93 天才卖完，被阻止；空派首批 08-18 上架，第 2 批正好 90 天。
    let mut i = order_on("2026-07-10", 1230);
    channels(&mut i, &["air", "sea"]);
    let mut p = split_records(json!([["0.39", "0.61"]]));
    set(&mut p, "funding_cap_cny", json!("27000"));
    let out = run(&i, &p);
    assert_eq!(route(&out.plan), ["air", "sea"]);
    // 货款 12,300 + 首批 480 × 21.5 + 第 2 批处理和头程 750 × 11，在 08-14，早于 09-01 首次结算。
    assert_eq!(out.plan.peak, cny("30870"));
    assert_eq!(out.plan.peak_on, date("2026-08-14"));
    // 全海运：12,300 + 480 × 14.5 + 750 × 11，在 08-31。
    assert_eq!(
        out.suggestions.last().unwrap(),
        "改用更便宜渠道：1,230 件分 2 批（sea→sea），资金占用最高 27,510 元，但仍不能定款：\
         资金占用最高 27,510 元，超过上限 27,000 元，超出 510 元；第 2 批上架后 93 天才卖完，超过 90 天"
    );
    assert!(!out.suggestions.iter().any(|s| s.starts_with("增加批次")));
}

#[test]
fn a_batch_may_take_ninety_days_to_sell_but_not_ninety_one() {
    let mut i = input();
    let single = split_records(json!([["1"]]));
    assert!(issue(&run(&i, &single).plan, "sell_out").is_none());

    i.order_units = Some(910);
    let out = run(&i, &single);
    assert!(!out.finalizable);
    let blocked = issue(&out.plan, "sell_out").unwrap();
    assert!(blocked.blocking);
    assert_eq!(blocked.batch, Some(1));
    assert_eq!(blocked.message, "第 1 批上架后 91 天才卖完，超过 90 天");

    // 拆成 46 箱和 45 箱：第 1 批 46 天；乐观第 39 天卖完，第 2 批第 32 天上架，第 91 天卖完。
    let out = run(&i, &split_records(json!([["1"], ["0.5", "0.5"]])));
    assert!(out.finalizable);
    let days: Vec<_> = out
        .plan
        .batches
        .iter()
        .map(|b| (b.units, b.days_to_sell))
        .collect();
    assert_eq!(days, [(460, 46), (450, 59)]);
}

/// 每天的件数除不尽时，正好卖完的那天不能因为逐日取整晚算一天，后一批也不能因此晚发。
#[test]
fn a_batch_that_sells_out_exactly_is_not_counted_a_day_late() {
    let mut i = input();
    i.optimistic = d("4") / d("3");
    i.conservative = d("1") / d("3");
    // 保守每天 10 ÷ 3 件，900 件正好卖 270 天。
    let single = run(&i, &split_records(json!([["1"]])));
    assert_eq!(
        issue(&single.plan, "conservative_sell_out")
            .unwrap()
            .message,
        "保守销量下第 1 批上架后 270 天才卖完，超过 90 天"
    );
    // 乐观每天 40 ÷ 3 件，首批 400 件正好卖 30 天。提前 7 天上架，减 7 天上架处理、10 天空派。
    i.order_units = Some(1000);
    let out = run(&i, &split_records(json!([["0.4", "0.6"]])));
    let [first, second] = &out.plan.batches[..] else {
        panic!("应有两批")
    };
    assert_eq!((first.units, second.units), (400, 600));
    assert_eq!(
        second.latest_ship_on,
        Some(first.shelf_on + Days::new(30 - 7 - 7 - 10))
    );
}

/// 默认首单按 90 天销量凑满整箱，一次发完会多卖几天。规则不变，原因里写明是凑整造成的。
#[test]
fn selling_past_ninety_days_because_of_whole_cartons_says_so() {
    let single = split_records(json!([["1"]]));
    let mut i = input();
    i.order_units = None;
    // 9.95 × 90 = 895.5，凑满 90 箱 900 件，900 ÷ 9.95 卖到第 91 天。
    i.sales[0].daily_units = d("9.95");
    let out = run(&i, &single);
    assert_eq!(out.plan.units, 900);
    let blocked = issue(&out.plan, "sell_out").unwrap();
    assert!(blocked.blocking);
    assert_eq!(
        blocked.message,
        "第 1 批上架后 91 天才卖完，超过 90 天\
         （首单按 90 天销量 895.5 件向上凑满整箱到 900 件，多卖 1 天）"
    );
    // 人指定的件数或为满足起订量提高的件数，不是凑整造成的。
    i.order_units = Some(900);
    let out = run(&i, &single);
    assert_eq!(
        issue(&out.plan, "sell_out").unwrap().message,
        "第 1 批上架后 91 天才卖完，超过 90 天"
    );
    i.order_units = None;
    i.minimum_order = Some(1000);
    let out = run(&i, &single);
    assert_eq!(
        issue(&out.plan, "sell_out").unwrap().message,
        "第 1 批上架后 101 天才卖完，超过 90 天"
    );
    // 件数上千时带千分位。
    i.minimum_order = None;
    i.sales[0].daily_units = d("19.95");
    let out = run(&i, &single);
    assert_eq!(
        issue(&out.plan, "sell_out").unwrap().message,
        "第 1 批上架后 91 天才卖完，超过 90 天\
         （首单按 90 天销量 1,795.5 件向上凑满整箱到 1,800 件，多卖 1 天）"
    );
}

#[test]
fn latest_ship_date_counts_back_through_the_october_receiving_delay() {
    // 07-10 下单，07-27 质检完，首批贴标 3 + 1 天，08-01 发出，海运 30 天，09-07 上架。
    let p = split_records(json!([["0.5", "0.5"]]));
    for (units, latest, arrive, shelf) in [
        // 首批 480 件乐观 40 天卖到 10-17，须在 10-10 前上架。10-01 签收要 14 天到 10-15，来不及；
        // 09-30 签收只要 7 天到 10-07，所以最晚 08-31 发出。
        (960, "2026-08-31", "2026-09-30", "2026-10-07"),
        // 首批 600 件乐观 50 天卖到 10-27，须在 10-20 前上架：10-06 签收加 14 天正好。
        (1200, "2026-09-06", "2026-10-06", "2026-10-20"),
    ] {
        let mut i = order_on("2026-07-10", units);
        channels(&mut i, &["sea"]);
        let out = run(&i, &p);
        let [first, second] = &out.plan.batches[..] else {
            panic!("应有两批")
        };
        assert_eq!(first.ship_on, date("2026-08-01"));
        assert_eq!(first.shelf_on, date("2026-09-07"));
        assert_eq!(second.latest_ship_on, Some(date(latest)));
        assert_eq!(second.ship_on, date(latest));
        assert_eq!(second.label_by, date(latest).pred_opt());
        assert_eq!(second.arrive_on, date(arrive));
        assert_eq!(second.shelf_on, date(shelf));
        assert!(issue(&out.plan, "ship_late").is_none());
    }
}

#[test]
fn latest_ship_date_follows_the_peak_quote_and_stops_where_none_exists() {
    // 与上一例的 1,200 件相同，但 09-01 起为旺季，海运时效 35 天：
    // 09-01 发出，10-06 签收加 14 天正好 10-20；09-02 发出就晚一天。
    let mut p = split_records(json!([["0.5", "0.5"]]));
    let mut i = order_on("2026-07-10", 1200);
    channels(&mut i, &["sea"]);
    i.seasons.push(SeasonFrom {
        from: date("2026-09-01"),
        season: Season::Peak,
    });
    let second = &run(&i, &p).plan.batches[1];
    assert_eq!(second.latest_ship_on, Some(date("2026-09-01")));
    assert_eq!(second.shelf_on, date("2026-10-20"));
    // 旺季头程每件 10.5 元。
    assert_eq!(second.freight, cny("6300"));

    // 没有旺季报价时，最晚只能按 08-31 的淡季报价发，并说明原因。
    p.retain(|r| r.key.key != "sea/peak");
    let out = run(&i, &p);
    let second = &out.plan.batches[1];
    assert_eq!(second.latest_ship_on, Some(date("2026-08-31")));
    assert_eq!(second.shelf_on, date("2026-10-07"));
    assert_eq!(second.freight, cny("4200"));
    assert_eq!(
        out.skipped,
        ["渠道 sea：2026-07-10 没有已生效的参数 freight_quote/sea/peak"]
    );
}

#[test]
fn a_late_batch_needs_a_quote_for_dispatch_not_an_unattainable_deadline() {
    // 9 月 11 日下单，生产等 17 天、贴标 2 天、交货 1 天，两批最早都在 10 月 1 日发。
    // 首批仅 10 件，乐观销量一天卖完，安全期为 7 天。倒推到 9 月时无报价，但实际都走旺季。
    let mut i = order_on("2026-09-11", 20);
    i.seasons.push(SeasonFrom {
        from: date("2026-10-01"),
        season: Season::Peak,
    });
    let mut p = split_records(json!([["0.5", "0.5"]]));
    p.retain(|r| r.key.key != "air/off_peak");
    let out = run(&i, &p);
    let second = &out.plan.batches[1];
    assert_eq!(second.ship_on, date("2026-10-01"));
    assert_eq!(second.freight, cny("210"));
    assert_eq!(second.latest_ship_on, None);
    assert_eq!(issue(&out.plan, "ship_late").unwrap().batch, Some(2));
    assert!(out
        .lacking
        .contains(&ParamKey::new("freight_quote", "air/off_peak")));
}

#[test]
fn slow_labeling_makes_the_second_batch_late_and_counts_stock_outs_on_three_lines() {
    // 每天只贴 20 件：首批 270 件贴 14 + 1 天，04-04 发出，04-21 上架；
    // 两批累计 900 件贴 45 + 1 天，第 2 批最早 05-05 发出，05-22 上架，即第 31 天。
    let mut p = split_records(json!([["0.3", "0.7"]]));
    set(&mut p, "labeling_units_per_day", json!("20"));
    let out = run(&input(), &p);
    let [first, second] = &out.plan.batches[..] else {
        panic!("应有两批")
    };
    assert_eq!((first.units, second.units), (270, 630));
    assert_eq!(first.ship_on, date("2026-04-04"));
    assert_eq!(first.shelf_on, date("2026-04-21"));
    // 乐观 270 ÷ 12 = 22.5，第 23 天断货，提前 7 天须 05-07 上架，减 7 天上架、10 天空派是 04-20。
    assert_eq!(second.latest_ship_on, Some(date("2026-04-20")));
    assert_eq!(second.ship_on, date("2026-05-05"));
    assert_eq!(second.shelf_on, date("2026-05-22"));
    // 正常第 27–30 天、乐观第 23–30 天无货；保守 270 ÷ 5 = 54 天，不断货。
    assert_eq!(
        out.plan.stock_out_days,
        StockOutDays {
            expected: 4,
            optimistic: 8,
            conservative: 0
        }
    );
    assert_eq!((first.days_to_sell, first.cover_days), (27, d("27")));
    assert_eq!((second.days_to_sell, second.cover_days), (63, d("63")));
    assert_eq!(second.sold_out_on, date("2026-07-24"));
    // 保守线第 31 天首批还剩 115 件：(115 + 630) ÷ 5 = 149 天才卖完。
    assert_eq!(
        codes(&out.plan),
        [
            ("conservative_sell_out", false, Some(2)),
            ("cover_high", false, Some(2)),
            ("cover_low", false, Some(1)),
            ("ship_late", false, Some(2)),
            ("stock_out", false, None),
        ]
    );
    assert!(out.finalizable);
    for (code, message) in [
        (
            "conservative_sell_out",
            "保守销量下第 2 批上架后 149 天才卖完，超过 90 天",
        ),
        (
            "cover_high",
            "第 2 批上架当天按保守销量够卖 149 天，高于 60 天，容易压货",
        ),
        (
            "cover_low",
            "第 1 批上架当天按乐观销量只够卖 22.5 天，低于 28 天，容易断货",
        ),
        (
            "ship_late",
            "第 2 批最晚应在 2026-04-20 发出，最早只能在 2026-05-05 发出，晚 15 天",
        ),
        ("stock_out", "正常销量下预计断货 4 天"),
    ] {
        assert_eq!(issue(&out.plan, code).unwrap().message, message);
    }
}

#[test]
fn earliest_dispatch_only_counts_the_time_required_for_one_carton() {
    let p = split_records(json!([["1"]]));
    let mut i = input();
    let params = snapshot(&p, i.cost.ship_on);
    let first = |cost: &CostInput, days| earliest_dispatch(cost, &params, days).unwrap();
    // 3 月 2 日下单，生产天数待填。到仓和质检共 10 天，贴一箱 2 天，交货 1 天。
    assert_eq!(first(&i.cost, None), date("2026-03-15"));
    assert_eq!(first(&i.cost, Some(7)), date("2026-03-22"));
    i.cost.product.factory_labeled = true;
    assert_eq!(first(&i.cost, Some(0)), date("2026-03-13"));
    assert_eq!(first(&i.cost, Some(7)), date("2026-03-20"));
}

#[test]
fn factory_labeling_skips_the_labeling_days_and_fee() {
    let p = split_records(json!([["0.3", "0.7"]]));
    let mut i = input();
    // 散货首批 270 件：ceil(270 ÷ 200) = 2 天，余量 1 天到 03-22，次日发出；处理费每件 4 元。
    let loose = &run(&i, &p).plan.batches[0];
    assert_eq!(loose.label_by, Some(date("2026-03-22")));
    assert_eq!(loose.ship_on, date("2026-03-23"));
    assert_eq!(loose.handling, cny("1080"));
    // 工厂代贴标：03-19 质检完，次日发出；只剩装箱费每件 1.5 元。
    i.cost.product.factory_labeled = true;
    let labeled = &run(&i, &p).plan.batches[0];
    assert_eq!(labeled.label_by, None);
    assert_eq!(labeled.ship_on, date("2026-03-20"));
    assert_eq!(labeled.handling, cny("405"));
}

/// 1,000 件分 400 和 600，海运起运量 500 kg：首批走海运不划算，推荐先空派后海运。
fn two_channels() -> (FirstBatchInput, Vec<ParamRecord>) {
    let mut i = input();
    i.order_units = Some(1000);
    i.conservative = d("0.8");
    channels(&mut i, &["sea", "air"]);
    let mut p = split_records(json!([["0.4", "0.6"]]));
    let mut sea = quote("7", 30);
    sea["minimum"] = json!("500");
    change(&mut p, "freight_quote", "sea/off_peak").value = ParamValue::Json(sea);
    (i, p)
}

#[test]
fn complete_cost_weights_every_batch_and_includes_its_storage() {
    let (i, mut p) = two_channels();
    let out = run(&i, &p);
    assert_eq!(route(&out.plan), ["air", "sea"]);
    let [air, sea] = &out.plan.batches[..] else {
        panic!("应有两批")
    };
    // 空派 03-23 发、04-09 上架；乐观 400 ÷ 12 第 34 天断货，第 27 天即 05-06 前上架，海运 03-30 发。
    assert_eq!(air.shelf_on, date("2026-04-09"));
    assert_eq!(sea.ship_on, date("2026-03-30"));
    assert_eq!(sea.shelf_on, date("2026-05-06"));
    // 首批 7 × 400 + (400 + … + 10) = 11,000 件·天，每件 0.275；12.5 + 0.275。
    near(air.storage, usd("0.275"));
    near(air.complete, usd("12.775"));
    // 第 2 批第 20 天签收、第 40 天才开卖：20 × 600 + (600 + … + 10) = 30,300 件·天，每件 0.505；
    // 到岸 3，11.5 + 0.505。第 100 天卖完，上架后 73 天。
    near(sea.storage, usd("0.505"));
    near(sea.complete, usd("12.005"));
    assert_eq!(sea.days_to_sell, 73);
    // (12.775 × 400 + 12.005 × 600) ÷ 1000；(110 + 303) ÷ 1000。
    near(out.plan.complete, usd("12.313"));
    near(out.plan.storage, usd("0.413"));
    // 货款 10,000 + 首批 400 × 18 + 第 2 批 600 × 11 + 首批配置费 1,400，04-23 才首次结算。
    assert_eq!(out.plan.peak, cny("25200"));
    assert_eq!(out.plan.peak_on, date("2026-04-02"));
    // 全部结算后的净流入就是利润，说明每项费用都付了且只付一次：
    // 1000 × (20 − 广告 4 − 12.313) × 7 = 25,809。
    assert_eq!(out.cash.last().unwrap().occupied, cny("-25809"));

    // 仓储费率改为 0，完整成本只少掉仓储费。
    let ParamValue::Json(ref mut storage) = change(&mut p, "storage_monthly", "standard").value
    else {
        panic!()
    };
    for rate in storage["per_ft3_usd"].as_object_mut().unwrap().values_mut() {
        *rate = json!("0");
    }
    let free = run(&i, &p);
    assert_eq!(route(&free.plan), ["air", "sea"]);
    assert_eq!(free.plan.storage, usd("0"));
    near(
        out.plan
            .complete
            .checked_sub(free.plan.complete)
            .unwrap()
            .checked_sub(out.plan.storage)
            .unwrap(),
        usd("0"),
    );
}

#[test]
fn baseline_sends_everything_once_by_the_cheapest_channel() {
    let (i, p) = two_channels();
    let baseline = run(&i, &p).baseline.unwrap();
    // 海运 03-26 发、04-25 签收、05-02 上架，卖 100 天；7 × 1000 + (1000 + … + 10) = 57,500 件·天。
    assert_eq!(route(&baseline), ["sea"]);
    assert_eq!(baseline.split, [d("1")]);
    near(baseline.storage, usd("0.575"));
    near(baseline.complete, usd("12.075"));
    // 10,000 + 1,000 × (4 + 7 + 3.5)，在签收日。
    assert_eq!(baseline.peak, cny("24500"));
    assert_eq!(baseline.peak_on, date("2026-04-25"));
    assert_eq!(baseline.stock_out_days.expected, 0);
    assert!(issue(&baseline, "sell_out").is_some());
}

#[test]
fn single_batch_without_lead_time_equals_the_cost_matrix() {
    // 下单当天就能发、签收即上架，按日销逐日售罄，与成本矩阵同一天发货的算法应完全一致。
    let mut i = input();
    i.production_days = Some(0);
    i.cost.product.factory_labeled = true;
    let mut p = split_records(json!([["1"]]));
    for key in [
        "own_warehouse_days",
        "qc_days",
        "handover_days",
        "receive_days",
    ] {
        set(&mut p, key, json!("0"));
    }
    let out = run(&i, &p);
    i.cost.inventory = Inventory::SellThrough;
    let matrix = cost_matrix(&i.cost, &snapshot(&p, i.cost.ship_on)).unwrap();
    let cell = matrix.result.rows[0].off_peak.as_ref().unwrap();
    let batch = &out.plan.batches[0];
    assert_eq!(batch.ship_on, i.cost.ship_on);
    assert_eq!(batch.arrive_on, cell.freight.arrival_on);
    assert_eq!(batch.freight, cell.freight.total);
    assert_eq!(batch.billable, cell.freight.billable);
    assert_eq!(batch.storage, cell.storage);
    assert_eq!(batch.complete, cell.complete);
    near(
        out.plan.complete.checked_sub(cell.complete).unwrap(),
        usd("0"),
    );
}

#[test]
fn freight_uses_the_shipping_season_and_delivery_the_shelf_season() {
    // 08-20 下单，09-13 海运发出（淡季 7 元），10-13 签收，旺季 14 天到 10-27 上架，配送费 6 美元。
    let mut i = order_on("2026-08-20", 900);
    channels(&mut i, &["sea"]);
    i.seasons.push(SeasonFrom {
        from: date("2026-10-15"),
        season: Season::Peak,
    });
    let out = run(&i, &split_records(json!([["1"]])));
    let batch = &out.plan.batches[0];
    assert_eq!(batch.ship_on, date("2026-09-13"));
    assert_eq!(batch.shelf_on, date("2026-10-27"));
    assert_eq!(batch.freight, cny("6300"));
    // 14 × 900 + 40,950 = 53,550 件·天，每件 0.595；到岸 3 + 6 + 3 + 0.5 + 0.595。
    near(batch.storage, usd("0.595"));
    near(batch.complete, usd("13.095"));
    // 10 月上架按旺季上限 45 天提醒。
    assert_eq!(
        issue(&out.plan, "cover_high").unwrap().message,
        "第 1 批上架当天按保守销量够卖 180 天，高于 45 天，容易压货"
    );
}

#[test]
fn cover_limits_are_inclusive_and_the_last_batch_may_run_low() {
    let mut i = input();
    i.optimistic = d("1.25");
    i.conservative = d("0.8");
    let half = split_records(json!([["0.5", "0.5"]]));
    // 乐观日销 12.5 件：350 件正好 28 天，340 件 27.2 天。
    i.order_units = Some(700);
    assert!(issue(&run(&i, &half).plan, "cover_low").is_none());
    i.order_units = Some(680);
    let low = run(&i, &half);
    let low = issue(&low.plan, "cover_low").unwrap();
    assert_eq!(low.batch, Some(1));
    assert!(low.message.contains("27.2 天"));
    // 最后一批 100 件上架时只剩 (87.5 + 100) ÷ 12.5 = 15 天，不提醒。
    i.order_units = Some(500);
    let out = run(&i, &split_records(json!([["0.8", "0.2"]])));
    assert_eq!(out.plan.batches[1].units, 100);
    assert!(issue(&out.plan, "cover_low").is_none());
    // 保守日销 8 件：480 件正好 60 天，490 件 61.25 天。
    let single = split_records(json!([["1"]]));
    i.order_units = Some(480);
    assert!(issue(&run(&i, &single).plan, "cover_high").is_none());
    i.order_units = Some(490);
    let out = run(&i, &single);
    assert!(issue(&out.plan, "cover_high")
        .unwrap()
        .message
        .contains("61.25 天"));
}

#[test]
fn reminders_never_round_a_number_onto_its_limit() {
    let mut i = input();
    // 350 ÷ 12.501 = 27.9977… 天，保守 480 ÷ 7.9999 = 60.0007… 天。
    i.optimistic = d("1.2501");
    i.conservative = d("0.79999");
    i.order_units = Some(700);
    let low = run(&i, &split_records(json!([["0.5", "0.5"]])));
    assert!(issue(&low.plan, "cover_low")
        .unwrap()
        .message
        .contains("只够卖 27.99 天，低于 28 天"));
    i.order_units = Some(480);
    let high = run(&i, &split_records(json!([["1"]])));
    assert!(issue(&high.plan, "cover_high")
        .unwrap()
        .message
        .contains("够卖 60.01 天，高于 60 天"));
}

#[test]
fn new_seller_exemption_runs_from_the_first_batch_arrival() {
    // 低库存费每件 0.40 美元，首件签收后 30 天内免收：首批 04-02 签收，豁免到 05-02。
    let (mut i, mut p) = two_channels();
    change(&mut p, "low_inventory", "box_usd").value =
        ParamValue::Json(json!({"exempt_days":30, "bands":[{"below_days":"28","usd":"0.40"}]}));
    let out = run(&i, &p);
    assert_eq!(route(&out.plan), ["air", "sea"]);
    // 首批到 05-02 卖了 23 天 230 件，其余 170 件收费：12.775 + 0.40 × 170 ÷ 400。
    near(out.plan.batches[0].complete, usd("12.945"));
    // 第 2 批 04-29 签收，到 05-02 还没开卖，全部收费：12.005 + 0.40。
    near(out.plan.batches[1].complete, usd("12.405"));
    // 填了首件接收日的老店按填写的算，首批也不豁免：12.775 + 0.40。
    i.cost.seller.first_received_on = Some(date("2025-01-01"));
    near(run(&i, &p).plan.batches[0].complete, usd("13.175"));
}

#[test]
fn conservative_peak_is_only_a_reminder() {
    // 910 件分 460 和 450，都走空派。首次结算 04-24，第 2 批 04-25 发出、05-05 签收。
    // 正常：9,100 + 460 × 21.5 − 140 × 56 + 450 × 21.5 = 20,825；保守首次只卖 70 件，多占 3,920。
    let mut i = input();
    i.order_units = Some(910);
    let mut p = split_records(json!([["0.5", "0.5"]]));
    set(&mut p, "funding_cap_cny", json!("20825"));
    let out = run(&i, &p);
    assert_eq!(out.plan.peak, cny("20825"));
    assert_eq!(out.plan.peak_on, date("2026-05-05"));
    assert_eq!(out.plan.conservative_peak, cny("24745"));
    assert!(out.finalizable);
    let reminder = issue(&out.plan, "conservative_peak").unwrap();
    assert!(!reminder.blocking);
    assert_eq!(
        reminder.message,
        "保守销量下资金占用最高 24,745 元，超过上限 20,825 元"
    );
}

#[test]
fn minimum_weight_expired_quote_and_oversize_carton_are_reminders() {
    let mut p = split_records(json!([["1"]]));
    let mut sea = quote("7", 30);
    sea["minimum"] = json!("500");
    change(&mut p, "freight_quote", "sea/off_peak").value = ParamValue::Json(sea);
    let mut i = input();
    channels(&mut i, &["sea"]);
    // 500 件正好 500 kg，不提醒；490 件按 500 kg 收费。
    i.order_units = Some(500);
    assert!(issue(&run(&i, &p).plan, "minimum_billable").is_none());
    i.order_units = Some(490);
    let out = run(&i, &p);
    assert_eq!(out.plan.batches[0].billable, Billed::Kg(d("500")));
    assert_eq!(out.plan.batches[0].freight, cny("3500"));
    assert_eq!(
        issue(&out.plan, "minimum_billable").unwrap().message,
        "第 1 批计费量 490 kg，低于渠道 sea 的起运量 500 kg，按起运量收费"
    );

    // 490 件贴标 3 + 1 天，03-24 发出。失效日当天就不能再用，后一天失效则来得及。
    let quote = "sea/off_peak";
    change(&mut p, "freight_quote", quote).effective_to = Some(date("2026-03-25"));
    assert!(issue(&run(&i, &p).plan, "quote_expired").is_none());
    change(&mut p, "freight_quote", quote).effective_to = Some(date("2026-03-24"));
    assert_eq!(
        issue(&run(&i, &p).plan, "quote_expired").unwrap().message,
        "第 1 批 2026-03-24 发出时，渠道 sea 的报价已于 2026-03-24 失效，发货前要重新询价"
    );

    // 23 kg ≈ 50.7 lb，超过单箱 50 lb。
    i.cost.cartons[0].gross_weight = Weight::from_kg(d("23"));
    let out = run(&i, &p);
    let limit = issue(&out.plan, "carton_limit").unwrap();
    assert_eq!((limit.blocking, limit.batch), (false, None));
    assert!(limit.message.contains("上限 50 lb"));
}

#[test]
fn order_units_round_up_to_cartons_and_respect_the_minimum_order() {
    let p = split_records(json!([["1"], ["0.3", "0.7"], ["0.2", "0.3", "0.5"]]));
    let mut i = input();
    // 默认按 90 天销量：9.95 × 90 = 895.5，取 896 件再凑满 90 箱。
    i.order_units = None;
    i.sales[0].daily_units = d("9.95");
    let out = run(&i, &p);
    assert_eq!(out.plan.units, 900);
    assert!(issue(&out.plan, "minimum_order").is_none());
    i.minimum_order = Some(1_045);
    let out = run(&i, &p);
    assert_eq!(out.plan.units, 1_050);
    let raised = issue(&out.plan, "minimum_order").unwrap();
    assert!(!raised.blocking);
    assert_eq!(
        raised.message,
        "按销量只需 900 件，不足起订量 1,045 件，已提高到 1,050 件"
    );
    // 人指定的件数先凑整箱再比较起订量，不足时报错，不替人加量。
    i.order_units = Some(1_041);
    assert_eq!(run(&i, &p).plan.units, 1_050);
    let error = |i: &FirstBatchInput| {
        first_batch(i, &snapshot(&p, i.cost.ship_on))
            .unwrap_err()
            .to_string()
    };
    i.order_units = Some(1_040);
    assert_eq!(
        error(&i),
        "输入 order_units 无效：下单 1,040 件，低于起订量 1,045 件"
    );
    i.order_units = Some(0);
    assert!(error(&i).contains("order_units"));
    // 不足一箱按一箱算，分不出 2 批、3 批。
    i.minimum_order = None;
    i.order_units = Some(5);
    let out = run(&i, &p);
    assert_eq!((out.plan.units, out.plan.batches.len()), (10, 1));
    assert_eq!(out.alternatives.len(), 1);
    assert_eq!(
        out.skipped,
        [
            "分 2 批：只有 1 箱，每批至少 1 箱",
            "分 3 批：只有 1 箱，每批至少 1 箱"
        ]
    );
}

#[test]
fn order_units_alone_match_the_plan() {
    let mut p = records();
    let mut i = input();
    for (units, minimum) in [(None, None), (None, Some(945)), (Some(941), None)] {
        i.order_units = units;
        i.minimum_order = minimum;
        let s = snapshot(&p, i.cost.ship_on);
        assert_eq!(order_units(&i, &s).unwrap(), run(&i, &p).plan.units);
    }
    // 只换箱规和规则读取，不需要任何报价。
    p.retain(|r| r.key.table != "freight_quote");
    let s = snapshot(&p, i.cost.ship_on);
    assert_eq!(order_units(&i, &s).unwrap(), 950);
    assert!(first_batch(&i, &s).is_err());
}

#[test]
fn every_split_gets_a_best_plan_with_faster_channels_first() {
    let mut i = input();
    channels(&mut i, &["boat", "sea", "air"]);
    let out = run(&i, &records());
    let shares = [
        vec![d("1")],
        vec![d("0.3"), d("0.7")],
        vec![d("0.2"), d("0.3"), d("0.5")],
        vec![d("0.1"), d("0.2"), d("0.3"), d("0.4")],
    ];
    let splits: Vec<_> = out.alternatives.iter().map(|p| p.split.clone()).collect();
    assert_eq!(splits, shares);
    let units: Vec<Vec<u32>> = out
        .alternatives
        .iter()
        .map(|p| p.batches.iter().map(|b| b.units).collect())
        .collect();
    // 90 箱按累计份额四舍五入。
    assert_eq!(
        units,
        [
            vec![900],
            vec![270, 630],
            vec![180, 270, 450],
            vec![90, 180, 270, 360]
        ]
    );
    let speed = |name: &str| ["air", "sea", "boat"].iter().position(|c| *c == name);
    for plan in &out.alternatives {
        assert!(route(plan).iter().map(|c| speed(c)).is_sorted(), "{plan:?}");
        assert_eq!(plan.units, 900);
    }
    assert!(out.alternatives.contains(&out.plan));
    assert!(out.skipped.is_empty());
}

/// 拆得细的方案会逐批重复同一种提醒，排序时每种只算一次。
#[test]
fn repeated_reminders_of_one_kind_do_not_outrank_a_lower_cost() {
    let mut p = split_records(json!([["0.5", "0.5"], ["0.3", "0.3", "0.4"]]));
    set(&mut p, "fba_cover_min_days", json!("0"));
    let out = run(&input(), &p);
    let [two, three] = &out.alternatives[..] else {
        panic!("两种拆法都应有方案")
    };
    // 保守日销 5 件。两批：首批 450 件够卖 90 天，第 2 批第 31 天上架，要到第 180 天才卖完；
    // 三批：第 2、3 批各重复一次「压货」和「保守销量下卖不完」。
    assert_eq!(
        codes(two),
        [
            ("conservative_sell_out", false, Some(2)),
            ("cover_high", false, Some(1)),
            ("cover_high", false, Some(2)),
        ]
    );
    assert_eq!(
        codes(three),
        [
            ("conservative_sell_out", false, Some(2)),
            ("conservative_sell_out", false, Some(3)),
            ("cover_high", false, Some(2)),
            ("cover_high", false, Some(3)),
        ]
    );
    // 种类相同，三批在库时间短，单件完整成本低，排在前面。
    assert!(three.complete.amount < two.complete.amount);
    assert_eq!(&out.plan, three);
}

#[test]
fn a_channel_without_a_quote_is_skipped_unless_none_is_left() {
    let mut i = input();
    channels(&mut i, &["rail", "air"]);
    let p = records();
    let out = run(&i, &p);
    assert!(out.alternatives.iter().all(|p| !route(p).contains(&"rail")));
    assert_eq!(
        out.skipped,
        ["渠道 rail：2026-03-02 没有已生效的参数 freight_quote/rail/off_peak"]
    );
    assert_eq!(
        out.lacking,
        [ParamKey::new("freight_quote", "rail/off_peak")]
    );
    channels(&mut i, &["rail"]);
    assert!(matches!(
        first_batch(&i, &snapshot(&p, i.cost.ship_on)),
        Err(CoreError::MissingParam { key, .. }) if key.key == "rail/off_peak"
    ));
    // 各渠道原因不同时一次列全，不只报第一个。
    channels(&mut i, &["truck", "rail"]);
    let error = first_batch(&i, &snapshot(&p, i.cost.ship_on)).unwrap_err();
    let missing = |channel: &str| {
        let error = CoreError::MissingParam {
            key: ParamKey::new("freight_quote", format!("{channel}/off_peak")),
            as_of: i.cost.ship_on,
        };
        (channel.to_owned(), error)
    };
    let reasons = ["rail", "truck"].map(missing);
    assert_eq!(error, CoreError::NoChannel(reasons.into()));
    assert_eq!(
        error.to_string(),
        "渠道 rail：2026-03-02 没有已生效的参数 freight_quote/rail/off_peak；\
         渠道 truck：2026-03-02 没有已生效的参数 freight_quote/truck/off_peak"
    );
}

/// 对比方案单独排期。只有它用到的参数缺了，跳过原因里看不到，补齐以后结果却会变，也要列出来。
#[test]
fn a_parameter_only_the_baseline_needs_is_listed_as_lacking() {
    // 分两批时空派在 04-10、05-11 上架；一次全发要多贴 2 天标，04-12 上架，正好在旺季里。
    let mut i = input();
    channels(&mut i, &["sea", "air"]);
    for (from, season) in [
        ("2026-04-11", Season::Peak),
        ("2026-04-20", Season::OffPeak),
    ] {
        let from = date(from);
        i.seasons.push(SeasonFrom { from, season });
    }
    let mut p = split_records(json!([["0.5", "0.5"]]));
    // 海运贵到 28 元，比旺季走空派还贵。
    change(&mut p, "freight_quote", "sea/off_peak").value = ParamValue::Json(quote("28", 30));
    let complete = run(&i, &p);
    assert_eq!(route(complete.baseline.as_ref().unwrap()), ["air"]);
    assert!(complete.lacking.is_empty());

    let peak = ParamKey::new("fba_fulfillment_fee", "general/box/peak_usd");
    p.retain(|r| r.key != peak);
    let out = run(&i, &p);
    assert_eq!((&out.plan, out.skipped.len()), (&complete.plan, 0));
    assert_eq!(route(out.baseline.as_ref().unwrap()), ["sea"]);
    assert_eq!(out.lacking, std::slice::from_ref(&peak));

    // 只有空派时，一次发完缺的是配送费。不能把其他费率错误当成跨季头程报价缺口。
    channels(&mut i, &["air"]);
    assert!(matches!(
        first_batch(&i, &snapshot(&p, i.cost.ship_on)),
        Err(CoreError::MissingParam { key, .. }) if key == peak
    ));
}

#[test]
fn affordable_units_stop_when_the_whole_carton_search_is_too_large() {
    // 单件一箱且采购价很低，光看货款几乎排除不了任何箱数。
    // 每个件数只排出一批，但要逐箱试 16 个渠道，累计超过 65,536 次。
    let mut p = split_records(json!([["1"]]));
    set(&mut p, "funding_cap_cny", json!("3500"));
    let mut i = input();
    i.cost.cartons[0].units = 1;
    i.cost.product.factory_labeled = true;
    i.cost.product.purchase = cny("0.1");
    i.order_units = Some(4200);
    i.sales[0].daily_units = d("100");
    i.cost
        .channels
        .extend((1..16).map(|n| format!("missing-{n}")));
    let calculation = first_batch(&i, &snapshot(&p, i.cost.ship_on));
    assert!(matches!(calculation,
        Err(CoreError::InvalidInput {field, reason})
        if field == "order_units" && reason.contains("减少下单件数")
    ));
    // 缩小范围后仍能查到确切的可负担件数，不能把上一轮的计数带到下一轮。
    i.order_units = Some(100);
    assert_eq!(run(&i, &p).affordable_units, Some(24));
}

#[test]
fn an_excessive_search_never_returns_a_partial_recommendation() {
    // 4 个同速渠道，两种 6 批拆法。一批发完本来可以排出来，也不能只比较前一部分就推荐。
    let mut p = split_records(json!([
        ["1"],
        ["0.1", "0.1", "0.2", "0.2", "0.2", "0.2"],
        ["0.2", "0.2", "0.2", "0.2", "0.1", "0.1"]
    ]));
    let mut i = input();
    i.order_units = Some(100);
    i.cost.channels.clear();
    for n in 0..4 {
        let name = format!("same-{n}");
        p.push(entry(
            "freight_quote",
            &format!("{name}/off_peak"),
            quote("14", 10),
        ));
        i.cost.channels.push(name);
    }
    let calculation = first_batch(&i, &snapshot(&p, i.cost.ship_on));
    assert!(matches!(calculation,
        Err(CoreError::InvalidInput {field, reason})
        if field == "channels" && reason.contains("减少候选渠道或拆法")
    ));
    // 只留一条可报价渠道时，不能根据渠道名和拆法的数量误拦。
    p.retain(|r| !r.key.key.starts_with("same-") || r.key.key == "same-0/off_peak");
    assert_eq!(run(&i, &p).alternatives.len(), 3);
}

#[test]
fn repeated_runs_and_reordered_channels_give_the_same_plan() {
    let mut i = input();
    channels(&mut i, &["air", "sea", "boat"]);
    let p = snapshot(&records(), i.cost.ship_on);
    let calc = first_batch(&i, &p).unwrap();
    assert_eq!(first_batch(&i, &p).unwrap(), calc);
    channels(&mut i, &["boat", "air", "sea"]);
    assert_eq!(first_batch(&i, &p).unwrap(), calc);
    // 两个渠道报价完全相同时按渠道键取，与填写顺序无关。
    let mut records = records();
    records.push(entry("freight_quote", "air2/off_peak", quote("14", 10)));
    let p = snapshot(&records, i.cost.ship_on);
    channels(&mut i, &["air2", "air"]);
    let out = first_batch(&i, &p).unwrap().result;
    assert!(route(&out.plan).iter().all(|c| *c == "air"));
}

#[test]
fn unusable_inputs_and_sales_beyond_two_years_are_errors() {
    let p = records();
    let error = |change: &dyn Fn(&mut FirstBatchInput)| {
        let mut i = input();
        change(&mut i);
        match first_batch(&i, &snapshot(&p, date("2026-03-02"))) {
            Err(CoreError::InvalidInput { field, reason }) => (field, reason),
            other => panic!("应报输入错误，实际 {other:?}"),
        }
    };
    let phase = |from_day, units| SalesPhase {
        from_day,
        daily_units: d(units),
    };
    type Change<'a> = &'a dyn Fn(&mut FirstBatchInput);
    let cases: [(&str, Change<'_>); 20] = [
        ("ship_on", &|i| i.cost.ship_on = date("2026-03-03")),
        ("sales", &|i| i.sales.clear()),
        ("sales", &|i| i.sales[0].daily_units = d("0")),
        ("sales", &|i| i.sales[0].daily_units = d("-1")),
        ("sales", &|i| i.sales[0].daily_units = Decimal::MAX),
        ("sales", &|i| i.sales[0].from_day = 1),
        ("sales", &|i| i.sales.push(phase(0, "5"))),
        ("optimistic", &|i| i.optimistic = d("0.9")),
        ("conservative", &|i| i.conservative = d("0")),
        ("conservative", &|i| i.conservative = d("1.1")),
        ("seasons", &|i| i.seasons.clear()),
        ("seasons", &|i| i.seasons[0].from = date("2026-03-03")),
        ("deposit_share", &|i| i.deposit_share = Some(d("1.5"))),
        ("ad_cost", &|i| i.ad_cost = Some(cny("4"))),
        ("production_days", &|i| i.production_days = Some(366)),
        ("cartons", &|i| i.cost.cartons.clear()),
        ("channels", &|i| i.cost.channels.clear()),
        // 超出定点范围时报错，不崩溃：单价乘汇率、货款加处理费、广告费累加。
        ("cost", &|i| {
            i.cost.product.price = Money::new(Decimal::MAX, Currency::Usd)
        }),
        ("cost", &|i| {
            i.cost.product.purchase = Money::new(Decimal::MAX, Currency::Cny)
        }),
        ("cost", &|i| {
            i.ad_cost = Some(Money::new(Decimal::MAX, Currency::Usd))
        }),
    ];
    for (field, change) in cases {
        let (found, reason) = error(change);
        assert_eq!(found, field);
        assert!(!reason.is_empty());
    }
    // 保守日销 5 件，730 天最多卖 3,650 件。
    let (field, reason) = error(&|i| i.order_units = Some(3660));
    assert_eq!(field, "sales");
    assert_eq!(reason, "按当前销量无法在两年内卖完");
}

#[test]
fn a_missing_storage_month_is_named() {
    // 卖到 07-10，费率只录到 6 月。
    let i = input();
    let mut p = split_records(json!([["1"]]));
    let ParamValue::Json(ref mut storage) = change(&mut p, "storage_monthly", "standard").value
    else {
        panic!()
    };
    storage["per_ft3_usd"]
        .as_object_mut()
        .unwrap()
        .retain(|month, _| month.as_str() < "2026-07");
    let error = first_batch(&i, &snapshot(&p, i.cost.ship_on)).unwrap_err();
    assert!(error.to_string().contains("缺少 2026-07 的月仓储费率"));
}

#[test]
fn manual_overrides_replace_the_rules() {
    // 生产 10 天、定金一半、广告 2 美元：每件回款 (20 − 3 − 5 − 2) × 7 = 70 元。
    let mut i = input();
    i.production_days = Some(10);
    i.deposit_share = Some(d("0.5"));
    i.ad_cost = Some(usd("2"));
    let out = run(&i, &split_records(json!([["1"]])));
    assert_eq!(out.ready_on, date("2026-03-22"));
    let amount = |kind: &str| {
        let event = out.events.iter().find(|e| e.kind == kind).unwrap();
        (event.on, event.amount)
    };
    assert_eq!(amount("deposit"), (date("2026-03-02"), cny("-4500")));
    assert_eq!(amount("balance"), (date("2026-03-12"), cny("-4500")));
    assert_eq!(amount("settlement"), (date("2026-04-29"), cny("9800")));
}

#[test]
fn duty_and_dollar_freight_enter_the_cash_curve_in_cny() {
    // 美元报价 1 美元/kg 且不包税：头程 900 × 7，关税 8 × 7.5% × 900 × 7，都在签收前后付。
    let mut i = input();
    i.cost.product.customs = Some(Declaration {
        hts: "sample".into(),
        value: usd("8"),
    });
    let mut p = split_records(json!([["1"]]));
    p.push(number("duty_rate", "sample", "0.075"));
    let mut air = quote("1", 10);
    air["currency"] = json!("USD");
    air["tax_included"] = json!(false);
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(air);
    let out = run(&i, &p);
    let batch = &out.plan.batches[0];
    assert_eq!(batch.freight, cny("6300"));
    assert_eq!(batch.duty, cny("3780"));
    assert_eq!(batch.funds, cny("25830"));
    let duty = out.events.iter().find(|e| e.kind == "duty").unwrap();
    assert_eq!((duty.on, duty.amount), (date("2026-04-05"), cny("-3780")));
    assert_eq!(out.plan.peak, cny("25830"));
}

#[test]
fn duty_declared_in_cny_matches_the_direct_product_to_the_cent() {
    // 申报货值先折成美元再折回来，正好半分的金额不能因为除以汇率的尾数少一分。
    let mut i = input();
    let mut p = split_records(json!([["1"]]));
    p.push(number("duty_rate", "sample", "1"));
    let mut air = quote("14", 10);
    air["tax_included"] = json!(false);
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(air);
    for fx in ["7", "7.1234", "7.25"] {
        change(&mut p, "exchange_rate", "USD_CNY").value = ParamValue::Number(d(fx));
        for (value, rate) in ["1.99", "2.99", "3.99", "4.95"]
            .into_iter()
            .flat_map(|value| ["0.075", "0.325", "0.485"].map(|rate| (value, rate)))
        {
            i.cost.product.customs = Some(Declaration {
                hts: "sample".into(),
                value: cny(value),
            });
            change(&mut p, "duty_rate", "sample").value = ParamValue::Number(d(rate));
            let batch = &run(&i, &p).plan.batches[0];
            let exact = d(value) * d(rate) * Decimal::from(batch.units);
            let expected = exact.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
            assert_eq!(batch.duty.amount, expected, "汇率 {fx}，{value} × {rate}");
        }
    }
}

#[test]
fn breakdown_puts_the_summary_first_and_only_details_the_recommended_plan() {
    let (i, p) = two_channels();
    let calc = first_batch(&i, &snapshot(&p, i.cost.ship_on)).unwrap();
    let (out, lines) = (&calc.result, &calc.breakdown.lines);
    assert_eq!(calc.breakdown.as_of, date("2026-03-02"));
    let detail = |item: &str| item.starts_with("第 ");
    let first = lines.iter().position(|l| detail(&l.item)).unwrap();
    assert!(lines[first..].iter().all(|l| detail(&l.item)));
    let find = |start: &str| {
        lines
            .iter()
            .find(|l| l.item.starts_with(start))
            .unwrap_or_else(|| panic!("缺少明细 {start}"))
    };
    let tables = |start: &str| -> Vec<String> {
        find(start)
            .params
            .iter()
            .map(|r| r.key.to_string())
            .collect()
    };
    for (start, value) in [
        ("下单件数", d("1000")),
        ("资金上限", d("50000")),
        ("资金占用最高点 2026-04-02", out.plan.peak.amount),
        (
            "保守销量下资金占用最高点",
            out.plan.conservative_peak.amount,
        ),
        ("单件完整成本", out.plan.complete.amount),
        ("单件在库成本", out.plan.storage.amount),
        ("第 1 批/本批资金", out.plan.batches[0].funds.amount),
        ("第 2 批/单件完整成本", out.plan.batches[1].complete.amount),
        ("第 2 批/单件在库成本", out.plan.batches[1].storage.amount),
        ("第 2 批/上架后卖完天数", d("73")),
        (
            "对比/1,000 件一次发出（sea）/单件完整成本",
            out.baseline.as_ref().unwrap().complete.amount,
        ),
        (
            "对比/1,000 件一次发出（sea）/资金占用最高点",
            out.baseline.as_ref().unwrap().peak.amount,
        ),
    ] {
        assert_eq!(find(start).value, value, "{start}");
    }
    assert_eq!(tables("资金上限"), ["replenish_rule/funding_cap_cny"]);
    // 首次结算之前的最高点只用到定金、头程、配置费等参数，不会引用回款才用到的佣金。
    let peak = tables("资金占用最高点 2026-04-02");
    assert!(peak.contains(&"freight_quote/air/off_peak".into()));
    assert!(peak.contains(&"freight_quote/sea/off_peak".into()));
    assert!(peak.contains(&"exchange_rate/USD_CNY".into()));
    assert!(!peak.contains(&"referral_rate/accessories".into()));
    let settlement = tables("资金/2026-04-23 第 1 次结算");
    for key in [
        "referral_rate/accessories",
        "fba_fulfillment_fee/general/box/off_peak_usd",
        "replenish_rule/ad_cost_share",
        "replenish_rule/payout_days",
        "exchange_rate/USD_CNY",
    ] {
        assert!(settlement.contains(&key.into()), "{key}");
    }
    // 每笔进出都有一行，金额一致。
    for event in &out.events {
        let line = find(&format!("资金/{} {}", event.on, event.label));
        assert_eq!(
            (line.value, line.unit.as_str()),
            (event.amount.amount, "CNY")
        );
    }
    // 每批的费用和日期都能查到参数。
    for (start, key) in [
        ("第 1 批/本批头程", "freight_quote/air/off_peak"),
        ("第 2 批/本批关税", "freight_quote/sea/off_peak"),
        (
            "第 2 批/本批入库配置费",
            "inbound_placement/box/optimized_usd",
        ),
        ("第 2 批/本批资金", "exchange_rate/USD_CNY"),
        (
            "第 2 批/最晚发出日 2026-03-30",
            "replenish_rule/safety_days",
        ),
        ("第 2 批/上架日 2026-05-06", "replenish_rule/receive_days"),
        ("单件完整成本", "inbound_placement/box/optimized_usd"),
        ("单件在库成本", "storage_monthly/standard"),
        (
            "对比/1,000 件一次发出（sea）/单件在库成本",
            "storage_monthly/standard",
        ),
    ] {
        assert!(tables(start).contains(&key.into()), "{start} 缺少 {key}");
    }
    // 成本引擎的压款按成本方案的日销和周转天数估算，和资金曲线口径不同，不混在一起列。
    assert!(!lines.iter().any(|l| l.item.contains("压款")));
    // 没被推荐的空派第 2 批只出现在搜索里，不写逐项明细。
    assert!(!lines.iter().any(|l| l.item.contains("air→air")));
}

#[test]
fn everything_compared_is_cited_even_when_it_was_not_chosen() {
    // 只比较一次发出，海运便宜所以推荐海运。空派报价和安全天数没用上，但它们变了推荐就可能不同。
    let (mut i, mut p) = two_channels();
    i.order_units = Some(800);
    set(&mut p, "split_options", json!([["1"]]));
    let cited = |i: &FirstBatchInput| -> (Vec<String>, BTreeSet<String>) {
        let calc = first_batch(i, &snapshot(&p, i.cost.ship_on)).unwrap();
        let channels = route(&calc.result.plan);
        let lines = calc.breakdown.lines.iter();
        let keys = lines
            .flat_map(|line| &line.params)
            .map(|r| r.key.to_string())
            .collect();
        (channels.into_iter().map(Into::into).collect(), keys)
    };
    let (channels, keys) = cited(&i);
    assert_eq!(channels, ["sea"]);
    for key in [
        "freight_quote/air/off_peak",
        "freight_quote/sea/off_peak",
        "replenish_rule/safety_days",
        "replenish_rule/receive_days",
        "replenish_rule/receive_days_peak",
    ] {
        assert!(keys.contains(key), "缺少 {key}");
    }
    // 旺季的报价和配送费只在排期够得着旺季时才算参与比较：全部货在 07-20 卖完。
    let peak = |from: &str| {
        let mut i = i.clone();
        i.seasons.push(SeasonFrom {
            from: date(from),
            season: Season::Peak,
        });
        let (_, keys) = cited(&i);
        [
            "freight_quote/air/peak",
            "freight_quote/sea/peak",
            "fba_fulfillment_fee/general/box/peak_usd",
        ]
        .map(|key| keys.contains(key))
    };
    assert_eq!(peak("2026-10-01"), [false; 3]);
    assert_eq!(peak("2026-04-20"), [true; 3]);
}

#[path = "replenish/ship_date.rs"]
mod ship_date;
