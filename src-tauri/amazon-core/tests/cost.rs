//! #59 公开算例和合成参数。真实报价、采购及后台费率的人工核对由 #57 跟踪。
use amazon_core::cost::*;
use amazon_core::{
    CoreError, Currency, Dimensions, Length, Money, ParamKey, ParamRecord, ParamSnapshot,
    ParamSource, ParamStatus, ParamValue, Weight,
};
use chrono::NaiveDate;
use rust_decimal::Decimal;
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

fn inches(a: &str, b: &str, c: &str) -> Dimensions {
    let [length, width, height] = [a, b, c].map(|side| Length::from_inches(d(side)));
    Dimensions {
        length,
        width,
        height,
    }
}

fn entry(table: &str, key: &str, value: Value) -> ParamRecord {
    ParamRecord {
        id: format!("{table}:{key}"),
        key: ParamKey::new(table, key),
        value: ParamValue::Json(value),
        effective_from: date("2026-01-15"),
        effective_to: Some(date("2027-01-15")),
        version: 1,
        status: ParamStatus::Active,
        source: ParamSource {
            document: Some("公开算例与脱敏试算".into()),
            entered_by: "test".into(),
            confirmed_by: Some("test".into()),
            confirmed_at: None,
        },
    }
}

fn number(table: &str, key: &str, value: &str) -> ParamRecord {
    ParamRecord {
        value: ParamValue::Number(d(value)),
        ..entry(table, key, Value::Null)
    }
}

fn input() -> CostInput {
    CostInput {
        ship_on: date("2026-05-01"),
        channels: vec!["air".into()],
        product: Product {
            dimensions: inches("0.7", "13.8", "9"),
            weight: Weight::from_ounces(d("2.88")),
            price: usd("9.99"),
            fee_group: "general".into(),
            category: "accessories".into(),
            purchase: cny("14"),
            boxing: cny("0.70"),
            labeling_and_packing: cny("1.40"),
            factory_labeled: false,
            customs: None,
        },
        cartons: vec![Carton {
            count: 1,
            units: 10,
            dimensions: inches("15", "10", "8"),
            gross_weight: Weight::from_kg(d("2")),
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
        daily_sales: d("2"),
        turnover_days: 45,
    }
}

fn quote(rate: &str) -> Value {
    json!({
        "billing": "actual_kg", "minimum": "0", "bands": [{"from":"0","rate":rate}],
        "currency":"CNY", "extra_flat":"0", "extra_rate":"0", "extra_per_carton":"0",
        "transit_days":0, "tax_included":true
    })
}

fn records() -> Vec<ParamRecord> {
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
            json!({
                "max_lb":"50", "max_units":150, "max_side_in":"36"
            }),
        ),
        entry(
            "fba_size",
            "us",
            json!([
                {"name":"small", "max_in":["15","12","0.75"], "max_lb":"1",
                 "actual_only":true, "storage_class":"standard"},
                {"name":"large", "max_in":["18","14","8"], "max_lb":"20",
                 "actual_only":false, "storage_class":"standard"},
                {"name":"bulky", "max_in":["37","28","20"], "max_lb":"50",
                 "max_length_girth_in":"130", "actual_only":false, "storage_class":"oversize"}
            ]),
        ),
    ];
    for (season, freight, small, large, bulky) in [
        ("off_peak", "7", "2.49", "6.15", "6.78"),
        ("peak", "14", "2.68", "6.69", "7.82"),
    ] {
        records.push(entry(
            "freight_quote",
            &format!("air/{season}"),
            quote(freight),
        ));
        for (tier, max_lb, low, step) in [
            ("small", "0.25", small, Value::Null),
            (
                "large",
                "20",
                large,
                json!({"above_lb":"3","every_lb":"0.25","usd":"0.08"}),
            ),
            (
                "bulky",
                "50",
                bulky,
                json!({"above_lb":"1","every_lb":"1","usd":"0.38"}),
            ),
        ] {
            records.push(entry(
                "fba_fulfillment_fee",
                &format!("general/{tier}/{season}_usd"),
                json!([
                    {"max_lb":max_lb, "low_usd":low, "regular_usd":"4", "high_usd":"5", "step":step}
                ]),
            ));
        }
    }
    for tier in ["small", "large", "bulky"] {
        records.push(entry(
            "inbound_placement",
            &format!("{tier}/optimized_usd"),
            json!([{"max_lb":"50", "usd":"0"}]),
        ));
        records.push(entry(
            "low_inventory",
            &format!("{tier}_usd"),
            json!({
                "exempt_days":365, "bands":[{"below_days":"28","usd":"0.50"}]
            }),
        ));
    }
    let mut monthly = json!({"2028-02":"0.78"});
    for month in 1..=12 {
        monthly[format!("2026-{month:02}")] = json!(if month <= 9 { "0.78" } else { "2.40" });
    }
    for class in ["standard", "oversize"] {
        records.push(entry("storage_monthly", class, json!({
            "per_ft3_usd":monthly,
            "utilization":{"after_seller_days":365,"min_ft3":"25","after_stock_days":30,
                "bands":[{"over_weeks":"22","per_ft3_usd":"0.44"},{"over_weeks":"28","per_ft3_usd":"0.76"}]},
            "assessment_day":15, "aged":[
                {"from_days":181,"per_ft3_usd":"0.50","min_item_usd":"0"},
                {"from_days":211,"per_ft3_usd":"1","min_item_usd":"0.20"}]
        })));
    }
    records
}

fn snapshot(records: &[ParamRecord], input: &CostInput) -> ParamSnapshot {
    ParamSnapshot::resolve(records, input.ship_on)
}

// Seller Central GMUTB89XM7AATPR3 的两款示例，只核对未叠加燃油附加费的配送费。
#[test]
fn official_examples_use_unit_only_for_small_and_round_up_extra_intervals() {
    let mut i = input();
    for (sides, weight, tier, off, peak) in [
        (
            inches("0.7", "13.8", "9"),
            Weight::from_ounces(d("2.88")),
            "small",
            "2.49",
            "2.68",
        ),
        (
            inches("24", "7.5", "6"),
            Weight::from_pounds(d("7.90")),
            "bulky",
            "9.44",
            "10.48",
        ),
    ] {
        i.product.dimensions = sides;
        i.product.weight = weight;
        let calc = cost_matrix(&i, &snapshot(&records(), &i)).unwrap();
        let row = &calc.result.rows[0];
        let a = row.off_peak.as_ref().unwrap();
        let b = row.peak.as_ref().unwrap();
        assert_eq!(a.size_tier, tier);
        assert_eq!(a.shipping_weight_lb, weight.pounds());
        assert_eq!(a.fulfillment, usd(off));
        assert_eq!(b.fulfillment, usd(peak));
        assert_eq!(a.commission, usd("1.4985"));
        assert!(a.low_price);
    }
}

#[test]
fn dimensional_weight_and_strict_price_boundaries_are_parameter_driven() {
    let mut i = input();
    i.product.dimensions = inches("10", "8", "6");
    let mut p = records();
    for (price, fee, low) in [
        ("9.99", "6.31", true),
        ("10", "4.16", false),
        ("50", "4.16", false),
        ("50.01", "5.16", false),
    ] {
        i.product.price = usd(price);
        let result = cost_matrix(&i, &snapshot(&p, &i)).unwrap().result;
        let a = result.rows[0].off_peak.as_ref().unwrap();
        assert_eq!(a.shipping_weight_lb.round_dp(6), d("3.453237"));
        assert_eq!(a.fulfillment, usd(fee));
        assert_eq!(a.low_price, low);
    }
    i.product.price = usd("10");
    let low = p
        .iter_mut()
        .find(|r| r.key.key == "low_price_below_usd")
        .unwrap();
    low.value = ParamValue::Number(d("11"));
    let rate = p.iter_mut().find(|r| r.key.key == "fuel_rate").unwrap();
    rate.value = ParamValue::Number(d("0.035"));
    let result = cost_matrix(&i, &snapshot(&p, &i)).unwrap().result;
    let a = result.rows[0].off_peak.as_ref().unwrap();
    assert_eq!(a.fuel, usd("0.22085"));
    assert_eq!(a.fulfillment, usd("6.53085"));
    assert_eq!(a.commission, usd("1.5"));
}

fn change<'a>(p: &'a mut [ParamRecord], table: &str, key: &str) -> &'a mut ParamRecord {
    p.iter_mut()
        .find(|r| r.key == ParamKey::new(table, key))
        .unwrap()
}

#[test]
fn invalid_dimensions_mismatched_snapshot_and_unusable_rates_are_errors() {
    let mut i = input();
    let mut p = records();
    let first = snapshot(&p, &i);
    i.ship_on = date("2026-05-02");
    assert!(matches!(
        cost_matrix(&i, &first),
        Err(CoreError::InvalidInput { .. })
    ));
    i.product.dimensions.width = Length::from_cm(Decimal::ZERO);
    assert!(matches!(
        cost_matrix(&i, &snapshot(&p, &i)),
        Err(CoreError::InvalidInput { .. })
    ));
    i.product.dimensions = inches("10", "8", "6");
    let fee = "general/large/off_peak_usd";
    for value in [json!("0"), json!("-1"), json!(0.25), json!("bad")] {
        let ParamValue::Json(ref mut rows) = change(&mut p, "fba_fulfillment_fee", fee).value
        else {
            panic!()
        };
        rows[0]["step"]["every_lb"] = value;
        let result = cost_matrix(&i, &snapshot(&p, &i)).unwrap().result;
        assert!(
            matches!(&result.rows[0].off_peak, Err(CoreError::InvalidParamValue {key,..}) if key.key == fee)
        );
        assert!(result.rows[0].peak.is_ok());
    }
}

fn cm(a: &str, b: &str, c: &str) -> Dimensions {
    let [length, width, height] = [a, b, c].map(|side| Length::from_cm(d(side)));
    Dimensions {
        length,
        width,
        height,
    }
}

#[test]
fn freight_rates_apply_per_carton_then_by_batch_and_duty_only_when_excluded() {
    let mut i = input();
    i.channels.push("sea".into());
    i.cartons = vec![
        Carton {
            count: 2,
            units: 10,
            dimensions: cm("50", "40", "30"),
            gross_weight: Weight::from_kg(d("4")),
        },
        Carton {
            count: 1,
            units: 5,
            dimensions: cm("20", "20", "20"),
            gross_weight: Weight::from_kg(d("5")),
        },
    ];
    i.product.customs = Some(Declaration {
        hts: "sample".into(),
        value: usd("8"),
    });
    let mut p = records();
    p.push(number("duty_rate", "sample", "0.075"));
    let mut air = quote("12");
    air["billing"] = json!({"kg":{"divisor_cm3":"6000"}});
    air["bands"] = json!([{"from":"0","rate":"12"},{"from":"25","rate":"10"}]);
    air["extra_rate"] = json!("0.10");
    air["extra_flat"] = json!("25");
    air["transit_days"] = json!(3);
    air["tax_included"] = json!(false);
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(air);
    let mut sea = quote("100");
    sea["billing"] = json!("m3");
    sea["currency"] = json!("USD");
    sea["minimum"] = json!("0.2");
    p.push(entry("freight_quote", "sea/off_peak", sea));
    let calc = cost_matrix(&i, &snapshot(&p, &i)).unwrap();
    let air = calc.result.rows[0].off_peak.as_ref().unwrap();
    // 2 × 10 kg + 5 kg = 25 kg。25 × 10 × 1.1 + 25 = 300 元。
    assert_eq!(air.freight.billable, Billed::Kg(d("25")));
    assert_eq!(air.freight.total, cny("300"));
    assert_eq!(air.freight.per_unit, cny("12"));
    assert_eq!(air.freight.arrival_on, date("2026-05-04"));
    assert_eq!(air.duty, usd("0.60"));
    let a_peak = calc.result.rows[0].peak.as_ref().unwrap();
    assert_eq!(a_peak.freight.billable, Billed::Kg(d("13")));
    let sea = calc.result.rows[1].off_peak.as_ref().unwrap();
    assert_eq!(sea.freight.billable, Billed::M3(d("0.2")));
    assert_eq!(sea.freight.total, usd("20"));
    assert_eq!(sea.freight.per_unit, usd("0.8"));
    assert_eq!(sea.duty, usd("0"));
    assert!(matches!(
        &calc.result.rows[1].peak,
        Err(CoreError::MissingParam { .. })
    ));
    let duty = |name: &str| {
        calc.breakdown
            .lines
            .iter()
            .find(|line| line.item.starts_with(name))
            .unwrap()
    };
    assert!(duty("air/off_peak/关税")
        .params
        .iter()
        .any(|r| r.key.table == "duty_rate"));
    assert!(!duty("sea/off_peak/关税")
        .params
        .iter()
        .any(|r| r.key.table == "duty_rate"));
}

#[test]
fn carton_warnings_use_single_box_limits_and_all_three_are_visible() {
    let mut i = input();
    i.cartons[0] = Carton {
        count: 2,
        units: 150,
        dimensions: inches("8", "36", "10"),
        gross_weight: Weight::from_pounds(d("50")),
    };
    let mut p = records();
    let check =
        |i: &CostInput, p: &[ParamRecord]| cost_matrix(i, &snapshot(p, i)).unwrap().result.warnings;
    assert!(check(&i, &p).is_empty());
    i.cartons[0].gross_weight = Weight::from_pounds(d("50.01"));
    i.cartons[0].units = 151;
    i.cartons[0].dimensions.width = Length::from_inches(d("36.01"));
    let warnings = check(&i, &p);
    assert_eq!(warnings.len(), 3);
    for limit in ["50 lb", "150 件", "36 in"] {
        assert!(warnings.iter().any(|msg| msg.contains(limit)));
    }
    change(&mut p, "cost_rule", "carton_limits").value = ParamValue::Json(json!({
        "max_lb":"51", "max_units":152, "max_side_in":"37"
    }));
    assert!(check(&i, &p).is_empty());
}

#[test]
fn expired_unconfirmed_and_conflicting_quotes_do_not_silently_price() {
    let mut i = input();
    i.channels.extend(["pending".into(), "conflict".into()]);
    let mut p = records();
    let old = change(&mut p, "freight_quote", "air/off_peak");
    old.version = 2;
    old.effective_to = Some(i.ship_on);
    let mut earlier = old.clone();
    earlier.version = 1;
    earlier.effective_to = None;
    p.push(earlier);
    let mut pending = entry("freight_quote", "pending/peak", quote("1"));
    pending.status = ParamStatus::PendingConfirmation;
    p.push(pending);
    let duplicate = entry("freight_quote", "conflict/off_peak", quote("3"));
    p.push(duplicate.clone());
    p.push(ParamRecord {
        id: "duplicate".into(),
        ..duplicate
    });
    let calc = cost_matrix(&i, &snapshot(&p, &i)).unwrap();
    let rows = &calc.result.rows;
    assert!(
        matches!(rows[0].off_peak, Err(CoreError::ExpiredParam { ended, .. }) if ended == i.ship_on)
    );
    assert!(rows[0].peak.is_ok());
    assert!(matches!(rows[1].peak, Err(CoreError::MissingParam { .. })));
    assert!(matches!(
        rows[2].off_peak,
        Err(CoreError::ConflictingParams { .. })
    ));
    assert!(calc
        .breakdown
        .lines
        .iter()
        .any(|l| l.item.contains("air/off_peak")
            && l.item.contains("过期")
            && l.item.contains("2026-05-01")));
    assert!(!calc
        .breakdown
        .lines
        .iter()
        .flat_map(|l| &l.params)
        .any(|r| r.key.key == "air/off_peak"));
}

#[test]
fn zero_divisor_invalid_cartons_or_missing_declaration_never_mean_free_freight_or_duty() {
    let mut i = input();
    let mut p = records();
    let mut q = quote("1");
    q["billing"] = json!({"kg":{"divisor_cm3":"0"}});
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(q);
    let mut q = quote("2");
    q["tax_included"] = json!(false);
    change(&mut p, "freight_quote", "air/peak").value = ParamValue::Json(q);
    let s = snapshot(&p, &i);
    let r = cost_matrix(&i, &s).unwrap().result;
    assert!(matches!(
        r.rows[0].off_peak,
        Err(CoreError::InvalidParamValue { .. })
    ));
    assert!(matches!(
        r.rows[0].peak,
        Err(CoreError::InvalidInput { .. })
    ));
    i.cartons[0].units = 0;
    assert!(cost_matrix(&i, &s).is_err());
    i.cartons.clear();
    assert!(cost_matrix(&i, &s).is_err());
}

fn cube() -> CostInput {
    // 每件 6 × 6 × 6 英寸即 1/8 ft³，方便按日核对。
    let mut i = input();
    i.product.dimensions = inches("6", "6", "6");
    i.product.weight = Weight::from_pounds(d("1"));
    i.cartons[0].units = 8;
    i.cartons[0].dimensions = cm("40", "40", "40");
    i.cartons[0].gross_weight = Weight::from_kg(d("5"));
    i
}

#[test]
fn monthly_storage_starts_at_arrival_and_allocates_calendar_days_before_and_after_october() {
    let mut i = cube();
    i.ship_on = date("2026-09-13");
    i.inventory = Inventory::HoldDays(46);
    let mut p = records();
    let mut q = quote("7");
    q["transit_days"] = json!(3);
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(q);
    let calc = cost_matrix(&i, &snapshot(&p, &i)).unwrap();
    let a = calc.result.rows[0].off_peak.as_ref().unwrap();
    assert_eq!(a.months.len(), 2);
    assert_eq!(a.months[0].month, date("2026-09-01"));
    assert_eq!(a.months[0].average_units, d("4"));
    assert_eq!(a.months[0].base, usd("0.39"));
    assert_eq!(a.months[1].month, date("2026-10-01"));
    assert_eq!(a.months[1].average_units, d("8"));
    assert_eq!(a.months[1].base, usd("2.40"));
    assert_eq!(a.storage, usd("0.34875"));
}

#[test]
fn daily_sell_through_prorates_leap_february_and_does_not_charge_after_sellout() {
    let mut i = cube();
    i.ship_on = date("2028-02-27");
    i.daily_sales = d("3");
    i.inventory = Inventory::SellThrough;
    let mut p = records();
    for r in &mut p {
        r.effective_to = None;
    }
    let result = cost_matrix(&i, &snapshot(&p, &i)).unwrap().result;
    let a = result.rows[0].off_peak.as_ref().unwrap();
    // 2 月 27–29 日日初在库 8、5、2 件。
    assert_eq!(a.months.len(), 1);
    assert_eq!(a.months[0].average_units.round_dp(8), d("0.51724138"));
    assert_eq!(a.months[0].base.amount.round_dp(8), d("0.05043103"));
    i.daily_sales = Decimal::ZERO;
    assert!(cost_matrix(&i, &snapshot(&p, &i)).is_err());
}

#[test]
fn utilization_exemptions_and_aged_stock_use_different_bases() {
    let mut i = cube();
    i.ship_on = date("2026-01-16");
    i.inventory = Inventory::HoldDays(228);
    i.seller.first_received_on = Some(date("2024-01-01"));
    i.seller.daily_volume_ft3 = d("25");
    i.seller.utilization_weeks = d("25");
    let p = records();
    let calc = |i: &CostInput| {
        cost_matrix(i, &snapshot(&p, i))
            .unwrap()
            .result
            .rows
            .remove(0)
            .off_peak
            .unwrap()
    };
    let a = calc(&i);
    assert_eq!(a.months[0].utilization, usd("0"));
    assert_eq!(a.months[1].utilization.amount.round_dp(8), d("0.20428571")); // 2 月 16–28 日，13 天。
    assert_eq!(a.months[5].aged, usd("0"));
    assert_eq!(a.months[6].aged, usd("0")); // 7 月 15 日恰好 180 天。
    assert_eq!(a.months[7].aged, usd("1.60")); // 211 天，每件取 max(0.125, 0.20)
    assert_eq!(a.months[7].utilization, usd("0.44"));
    i.ship_on = date("2026-01-15");
    assert_eq!(calc(&i).months[6].aged, usd("0.50")); // 恰好 181 天。
    i.seller.utilization_weeks = d("22");
    assert_eq!(calc(&i).months[2].utilization, usd("0"));
    i.seller.utilization_weeks = d("29");
    assert_eq!(calc(&i).months[2].utilization, usd("0.76"));
    i.seller.daily_volume_ft3 = d("24.99");
    assert_eq!(calc(&i).months[2].utilization, usd("0"));
    i.seller.daily_volume_ft3 = d("30");
    i.seller.professional = false;
    assert_eq!(calc(&i).months[2].utilization, usd("0"));
    i.seller.professional = true;
    i.seller.first_received_on = None;
    let new_seller = calc(&i);
    assert_eq!(new_seller.months[7].utilization, usd("0"));
    assert_eq!(new_seller.months[7].aged, usd("1.60"));
}

#[test]
fn low_inventory_requires_both_supply_windows_and_placement_uses_the_weight_band() {
    let mut i = cube();
    i.seller.supply_days_30 = d("7");
    i.seller.supply_days_90 = d("27.9");
    let mut p = records();
    change(&mut p, "inbound_placement", "large/optimized_usd").value = ParamValue::Json(json!([
        {"max_lb":"1","usd":"0.25"}, {"max_lb":"2","usd":"0.35"}
    ]));
    let calc = |i: &CostInput| {
        cost_matrix(i, &snapshot(&p, i))
            .unwrap()
            .result
            .rows
            .remove(0)
            .off_peak
            .unwrap()
    };
    assert_eq!(calc(&i).low_inventory, usd("0")); // 新专业卖家
    i.seller.first_received_on = Some(date("2024-01-01"));
    let a = calc(&i);
    assert_eq!(a.placement, usd("0.35"));
    assert_eq!(a.low_inventory, usd("0.50"));
    assert_eq!(a.fulfillment, usd("6.65"));
    i.seller.supply_days_90 = d("28");
    assert_eq!(calc(&i).low_inventory, usd("0"));
    i.seller.supply_days_90 = d("7");
    i.seller.supply_days_30 = d("28");
    assert_eq!(calc(&i).low_inventory, usd("0"));
}

#[test]
fn full_cost_is_not_the_break_even_basis_and_only_uses_contributing_versions() {
    let mut i = cube();
    i.product.price = usd("20");
    let mut p = records();
    change(&mut p, "cost_rule", "capital_monthly_rate").value = ParamValue::Number(d("0.02"));
    change(&mut p, "inbound_placement", "large/optimized_usd").value =
        ParamValue::Json(json!([{"max_lb":"20","usd":"0.35"}]));
    let q = change(&mut p, "freight_quote", "air/off_peak");
    q.version = 3;
    let calc = cost_matrix(&i, &snapshot(&p, &i)).unwrap();
    let a = calc.result.rows[0].off_peak.as_ref().unwrap();
    assert_eq!(a.handling, cny("2.10"));
    assert_eq!(a.landed, usd("2.925"));
    assert_eq!(a.break_even, usd("9.925"));
    assert_eq!(a.gross_profit, usd("10.075"));
    assert_eq!(a.gross_margin, d("0.50375"));
    assert_eq!(a.roi.round_dp(8), d("3.44444444"));
    assert_eq!(a.capital_cost, usd("0.0585"));
    assert_eq!(a.complete, usd("10.431"));
    assert_eq!(a.cash_tied, cny("1842.75"));
    assert_eq!(a.purchase_ceiling, cny("44.625"));
    assert_eq!(calc.breakdown.as_of, i.ship_on);
    let line = |name: &str, unit: &str| {
        calc.breakdown
            .lines
            .iter()
            .find(|l| l.item.starts_with(&format!("air/off_peak/{name}")) && l.unit == unit)
            .unwrap()
    };
    let full = line("单件完整成本", "USD");
    assert!(full.item.contains("盈亏平衡点"));
    assert_eq!(line("单件完整成本", "CNY").value, d("73.017"));
    for (table, key) in [
        ("freight_quote", "air/off_peak"),
        ("exchange_rate", "USD_CNY"),
        ("referral_rate", "accessories"),
        ("fba_size", "us"),
        ("fba_fulfillment_fee", "general/large/off_peak_usd"),
        ("storage_monthly", "standard"),
        ("inbound_placement", "large/optimized_usd"),
        ("cost_rule", "capital_monthly_rate"),
        ("cost_rule", "fuel_rate"),
    ] {
        assert!(
            full.params
                .iter()
                .any(|r| r.key == ParamKey::new(table, key)),
            "{table}/{key}"
        );
    }
    assert!(full
        .params
        .iter()
        .any(|r| r.key.table == "freight_quote" && r.version == 3));
    for l in &calc.breakdown.lines {
        assert!(l
            .params
            .iter()
            .all(|r| r.effective_from <= i.ship_on
                && r.effective_to.is_none_or(|end| i.ship_on < end)));
    }
    assert!(line("毛利率", "比例")
        .params
        .iter()
        .all(|r| r.key.table != "storage_monthly"));
    assert!(line("采购价上限", "CNY")
        .params
        .iter()
        .all(|r| r.key.table != "referral_rate"));
    i.product.factory_labeled = true;
    let labeled = cost_matrix(&i, &snapshot(&p, &i))
        .unwrap()
        .result
        .rows
        .remove(0)
        .off_peak
        .unwrap();
    assert_eq!(labeled.handling, cny("0.70"));
    assert_eq!(labeled.landed, usd("2.725"));
}

#[test]
fn shipment_date_switches_season_rate_and_fx_with_no_early_rounding() {
    let mut i = input();
    i.product.price = usd("3");
    let mut p = records();
    for (table, key, mut new) in [
        (
            "cost_rule",
            "season",
            entry("cost_rule", "season", json!("peak")),
        ),
        (
            "exchange_rate",
            "USD_CNY",
            number("exchange_rate", "USD_CNY", "8"),
        ),
        (
            "freight_quote",
            "air/peak",
            entry("freight_quote", "air/peak", quote("10")),
        ),
    ] {
        let switch = date("2026-10-15");
        change(&mut p, table, key).effective_to = Some(switch);
        new.id.push_str("-next");
        new.effective_from = switch;
        p.push(new);
    }
    for (on, season, fee, landed) in [
        ("2026-10-14", Season::OffPeak, "2.80", "2.70"),
        ("2026-10-15", Season::Peak, "2", "2.2625"),
    ] {
        i.ship_on = date(on);
        let r = cost_matrix(&i, &snapshot(&p, &i)).unwrap().result;
        assert_eq!(r.planned_season, season);
        let cell = r.rows[0].peak.as_ref().unwrap();
        assert_eq!(cell.freight.per_unit, cny(fee));
        assert_eq!(cell.landed, usd(landed));
        assert!(cell.gross_profit.amount < Decimal::ZERO);
        assert!(cell.purchase_ceiling.amount < Decimal::ZERO);
    }
}

#[test]
fn invalid_inputs_and_extreme_values_return_errors_without_partial_totals() {
    let p = records();
    let s = snapshot(&p, &input());
    let mut i = input();
    i.product.price = cny("9");
    assert!(cost_matrix(&i, &s).is_err());
    i = input();
    i.product.purchase = cny("-1");
    assert!(cost_matrix(&i, &s).is_err());
    i = input();
    i.channels.push("air".into());
    assert!(cost_matrix(&i, &s).is_err());
    i = input();
    i.product.purchase = Money::new(Decimal::MAX, Currency::Cny);
    i.product.boxing = cny("2000");
    assert!(cost_matrix(&i, &s).is_err());
    i = input();
    i.cartons[0].units = u32::MAX;
    i.cartons[0].count = 2;
    assert!(cost_matrix(&i, &s).is_err());
    i = input();
    i.product.dimensions.width = Length::from_cm(Decimal::MAX);
    assert!(cost_matrix(&i, &s).is_err());
}

#[test]
fn an_unquoted_future_month_cannot_reuse_last_years_price() {
    let mut i = cube();
    i.ship_on = date("2026-12-31");
    i.inventory = Inventory::HoldDays(2);
    let p = records();
    let result = cost_matrix(&i, &snapshot(&p, &i)).unwrap().result;
    assert!(
        matches!(result.rows[0].off_peak, Err(CoreError::InvalidParamValue {ref key, ref reason}) if key.table == "storage_monthly" && reason.contains("2027-01"))
    );
}

#[test]
fn per_carton_and_flat_extras_are_separate_and_a_cny_declaration_uses_fx() {
    let mut i = input();
    i.cartons[0].count = 3;
    i.product.customs = Some(Declaration {
        hts: "sample".into(),
        value: cny("28"),
    });
    let mut p = records();
    let mut q = quote("7");
    q["extra_per_carton"] = json!("2");
    q["extra_flat"] = json!("3");
    q["tax_included"] = json!(false);
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(q);
    p.push(number("duty_rate", "sample", "1.25"));
    let calc = cost_matrix(&i, &snapshot(&p, &i)).unwrap();
    let a = calc.result.rows[0].off_peak.as_ref().unwrap();
    assert_eq!(a.freight.total, cny("51"));
    assert_eq!(a.freight.per_unit, cny("1.70"));
    assert_eq!(a.duty, usd("5"));
    assert!(calc
        .breakdown
        .lines
        .iter()
        .any(|line| line.item.starts_with("air/off_peak/关税")
            && line.unit == "USD"
            && line.params.iter().any(|r| r.key.table == "exchange_rate")));
}

#[test]
fn size_bands_must_not_shadow_smaller_sizes_or_reuse_identifiers() {
    let i = input();
    for shadow in [true, false] {
        let mut p = records();
        let ParamValue::Json(ref mut rows) = change(&mut p, "fba_size", "us").value else {
            panic!()
        };
        if shadow {
            rows.as_array_mut().unwrap().swap(0, 1);
        } else {
            rows[1]["name"] = json!("small");
        }
        assert!(
            matches!(cost_matrix(&i,&snapshot(&p,&i)),Err(CoreError::InvalidParamValue { key,..}) if key.table=="fba_size")
        );
    }
}

#[test]
fn exceptional_fees_use_the_event_snapshot_and_do_not_inflate_normal_per_unit_cost() {
    let i = cube();
    let mut p = records();
    let normal = cost_matrix(&i, &snapshot(&p, &i)).unwrap().result;
    let mut event = InventoryEvent {
        kind: EventKind::InboundDefect,
        dimensions: i.product.dimensions,
        weight: i.product.weight,
        units: 4,
    };
    assert!(matches!(
        event_fee(&event, &snapshot(&p, &i)),
        Err(CoreError::MissingParam { .. })
    ));
    for (kind, key, rate, expected) in [
        (EventKind::InboundDefect, "defect", "0.60", "2.40"),
        (EventKind::Removal, "removal", "1.10", "4.40"),
        (EventKind::Disposal, "disposal", "1.20", "4.80"),
    ] {
        event.kind = kind;
        p.push(entry(
            "fba_event",
            &format!("large/{key}_usd"),
            json!([
                {"max_lb":"1","usd":"0.2"}, {"max_lb":"2","usd":rate}
            ]),
        ));
        let calc = event_fee(&event, &snapshot(&p, &i)).unwrap();
        assert_eq!(calc.result, usd(expected));
        assert!(calc
            .breakdown
            .lines
            .iter()
            .any(|l| l.unit == "CNY" && l.params.iter().any(|r| r.key.table == "fba_event")));
    }
    assert_eq!(normal, cost_matrix(&i, &snapshot(&p, &i)).unwrap().result);
    event.units = 0;
    assert!(event_fee(&event, &snapshot(&p, &i)).is_err());
}

#[path = "cost/issue57.rs"]
mod issue57;

#[test]
fn repeating_dimensional_weights_reach_exact_batch_price_breaks() {
    let mut i = input();
    let carton = Carton {
        dimensions: cm("50", "40", "25"),
        count: 3,
        units: 10,
        gross_weight: Weight::from_kg(d("4")),
    };
    let mut q = quote("12");
    q["billing"] = json!({"kg":{"divisor_cm3":"6000"}});
    q["bands"] = json!([{"from":"0","rate":"12"},{"from":"25","rate":"10"}]);
    let mut p = records();
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(q);
    // 3 × 50 000 / 6 000 = 25。第二组用 2 × 50 000 和 1 × 20 000，再加 5 kg 实重。
    for cartons in [
        vec![carton],
        vec![
            Carton { count: 2, ..carton },
            Carton {
                count: 1,
                dimensions: cm("20", "40", "25"),
                gross_weight: Weight::from_kg(d("3")),
                ..carton
            },
            Carton {
                count: 1,
                dimensions: cm("20", "20", "20"),
                gross_weight: Weight::from_kg(d("5")),
                ..carton
            },
        ],
    ] {
        i.cartons = cartons;
        let a = cost_matrix(&i, &snapshot(&p, &i))
            .unwrap()
            .result
            .rows
            .remove(0)
            .off_peak
            .unwrap();
        assert_eq!(
            a.freight.billable,
            Billed::Kg(d("25")),
            "总价 {:?}",
            a.freight.total
        );
        assert_eq!(a.freight.total, cny("250"));
    }
    // 真正略低于 25 kg 时不能靠按小数位取整进入高档。
    i.cartons = vec![Carton {
        dimensions: cm("50", "40", "24.99999"),
        ..carton
    }];
    let a = cost_matrix(&i, &snapshot(&p, &i))
        .unwrap()
        .result
        .rows
        .remove(0)
        .off_peak
        .unwrap();
    assert_eq!(a.freight.total, cny("299.99988"));
}

#[test]
fn cubic_centimeters_respect_exact_fba_step_boundaries() {
    let mut i = input();
    let p = records();
    // 整体换算恰好 451.75 in³。先逐边换算会把 3.25 lb 算进下一档。
    for (side, fee) in [("26", "6.23"), ("26.00001", "6.31")] {
        i.product.dimensions = cm(side, "17.653", "16.129");
        let result = cost_matrix(&i, &snapshot(&p, &i)).unwrap().result;
        let a = result.rows[0].off_peak.as_ref().unwrap();
        assert_eq!(a.base_fulfillment, usd(fee), "{} lb", a.shipping_weight_lb);
        if side == "26" {
            assert_eq!(i.product.dimensions.volume_in3(), d("451.75"));
            assert_eq!(a.shipping_weight_lb, d("3.25"));
        }
    }
}

#[test]
fn low_inventory_exemption_tracks_each_projected_sale() {
    let mut i = cube();
    i.seller.first_received_on = Some(date("2025-05-02"));
    i.seller.supply_days_30 = d("7");
    i.seller.supply_days_90 = d("7");
    let p = records();
    let fee = |i: &CostInput| {
        let result = cost_matrix(i, &snapshot(&p, i)).unwrap().result;
        result.rows[0].off_peak.as_ref().unwrap().low_inventory
    };
    // 5 月 1 日到仓，5 月 2 日起不再豁免。
    assert_eq!(fee(&i), usd("0.50"));
    i.inventory = Inventory::HoldDays(0);
    assert_eq!(fee(&i), usd("0"));
    i.inventory = Inventory::HoldDays(1);
    assert_eq!(fee(&i), usd("0.50"));
    i.inventory = Inventory::SellThrough;
    i.daily_sales = d("3");
    assert_eq!(fee(&i), usd("0.3125")); // 首日 3 件豁免，余下 5 件收费。
    i.daily_sales = d("8.5");
    assert_eq!(fee(&i), usd("0"));
    i.seller.professional = false;
    assert_eq!(fee(&i), usd("0.50"));
}

#[test]
fn aged_exemptions_end_with_the_applicable_band() {
    let mut p = records();
    let mut i = cube();
    i.ship_on = date("2026-01-15");
    i.inventory = Inventory::HoldDays(280);
    let ParamValue::Json(schedule) = &mut change(&mut p, "storage_monthly", "standard").value
    else {
        panic!()
    };
    schedule["aged"] = json!([
        {"from_days":181,"per_ft3_usd":"0.50","min_item_usd":"0","exempt_categories":["apparel"]},
        {"from_days":271,"per_ft3_usd":"5.45","min_item_usd":"0"}
    ]);
    p.push(number("referral_rate", "apparel", "0.15"));
    for (category, july) in [("apparel", "0"), ("accessories", "0.50")] {
        i.product.category = category.into();
        let calc = cost_matrix(&i, &snapshot(&p, &i)).unwrap();
        let a = calc.result.rows[0].off_peak.as_ref().unwrap();
        assert_eq!(a.months[6].aged, usd(july)); // 7 月 15 日，库龄 181 天。
        assert_eq!(a.months[9].aged, usd("5.45")); // 10 月 15 日，库龄 273 天。
    }
}

#[test]
fn ineligible_seller_has_no_units_in_the_utilization_breakdown() {
    let mut i = cube();
    i.inventory = Inventory::HoldDays(65);
    i.seller.first_received_on = Some(date("2024-01-01"));
    i.seller.utilization_weeks = d("25");
    i.seller.daily_volume_ft3 = d("24.99");
    let calc = cost_matrix(&i, &snapshot(&records(), &i)).unwrap();
    let line = calc
        .breakdown
        .lines
        .iter()
        .find(|l| {
            l.item
                .starts_with("air/off_peak/2026-06 利用率附加费计费件数")
        })
        .unwrap();
    assert_eq!(line.value, Decimal::ZERO);
}

#[test]
fn first_day_sellout_always_counts_the_arrival_inventory() {
    let mut i = cube();
    i.inventory = Inventory::SellThrough;
    i.daily_sales = Decimal::MAX;
    i.turnover_days = 0;
    i.cartons[0].units = 1;
    i.product.purchase = cny("0.70");
    i.product.boxing = cny("0");
    i.product.factory_labeled = true;
    let mut p = records();
    change(&mut p, "freight_quote", "air/off_peak").value = ParamValue::Json(quote("0"));
    let result = cost_matrix(&i, &snapshot(&p, &i)).unwrap().result;
    let a = result.rows[0].off_peak.as_ref().unwrap();
    assert_eq!(a.months.len(), 1);
    assert_eq!(a.months[0].average_units, Decimal::ONE / d("31"));
}

#[test]
fn girth_limit_and_dimensional_minimum_use_the_sorted_package_sides() {
    let mut i = input();
    i.product.dimensions = inches("1", "20", "4");
    let mut p = records();
    let ParamValue::Json(tiers) = &mut change(&mut p, "fba_size", "us").value else {
        panic!()
    };
    tiers[2]["max_length_girth_in"] = json!("30");
    tiers[2]["min_width_height_in"] = json!("2");
    let s = snapshot(&p, &i);
    let result = cost_matrix(&i, &s).unwrap().result;
    let a = result.rows[0].off_peak.as_ref().unwrap();
    assert_eq!(a.size_tier, "bulky");
    assert_eq!(a.shipping_weight_lb, d("160") / d("139"));
    assert_eq!(a.base_fulfillment, usd("7.16"));
    // 宽高保底只用于计抛，长度加围长按实测尺寸计算。
    i.product.dimensions = inches("4", "1.001", "20");
    assert!(
        matches!(cost_matrix(&i, &s), Err(CoreError::InvalidParamValue {ref key, ..}) if key.table == "fba_size")
    );
}
