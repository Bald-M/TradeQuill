//! #57 公开核对表的独立复算和 #60 选品门禁与压力测试。成本引擎对照见 cost/issue57.rs。

use amazon_core::selection::*;
use amazon_core::{
    convert_money, exchange_rate_key, validate_save, CoreError, Currency, Dimensions,
    FreightDivisor, Length, Money, ParamKey, ParamRecord, ParamSnapshot, ParamSource, ParamStatus,
    ParamValue, Weight,
};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::Value;

fn text(v: &Value) -> &str {
    v.as_str().expect("样例中的小数和日期须用字符串")
}

fn d(v: &Value) -> Decimal {
    text(v).parse().unwrap()
}

fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn key(name: &str) -> ParamKey {
    if name == "USD_CNY" {
        exchange_rate_key()
    } else {
        ParamKey::new("issue57", name)
    }
}

fn fixture() -> (Value, Vec<ParamRecord>) {
    let data: Value = serde_json::from_str(include_str!("fixtures/cost_golden.json")).unwrap();
    let source = |document: &str| ParamSource {
        document: Some(document.into()),
        entered_by: text(&data["agent"]).into(),
        confirmed_by: None,
        confirmed_at: None,
    };
    let mut params = default_screen_rules(
        date("2026-11-25"),
        source("docs/amazon-ops/需求-01-选品.md"),
    );
    for (id, row) in data["parameters"].as_object().unwrap() {
        let value = &row["value"];
        let param = ParamRecord {
            id: id.clone(),
            version: data["version"].as_u64().unwrap().try_into().unwrap(),
            key: key(text(&row["key"])),
            value: if value.is_string() {
                ParamValue::Number(d(value))
            } else {
                ParamValue::Json(value.clone())
            },
            effective_from: date(text(&row["from"])),
            effective_to: Some(date(text(&row["to"]))),
            status: ParamStatus::Active,
            source: source(text(&data["sources"][text(&row["source"])])),
        };
        validate_save(&params, &param).unwrap();
        params.push(param);
    }
    (data, params)
}

fn number(snapshot: &ParamSnapshot, name: &str) -> Decimal {
    snapshot.number(&key(name)).unwrap().0
}

fn row<'a>(snapshot: &'a ParamSnapshot, name: &str) -> &'a Value {
    snapshot.json(&key(name)).unwrap().0
}

fn dimensions(sides: &Value, length: fn(Decimal) -> Length) -> Dimensions {
    Dimensions {
        length: length(d(&sides[0])),
        width: length(d(&sides[1])),
        height: length(d(&sides[2])),
    }
}

// 仅复算非服装手机壳与熨斗两道例题。费率表中的基础费用不含燃油附加费。
fn base_fee(item: &Value, price: Decimal, snapshot: &ParamSnapshot) -> Decimal {
    let size = &item["size_in"];
    let limits = row(snapshot, "standard_limits");
    let fits = |max: &Value| (0..3).all(|i| d(&size[i]) <= d(&max[i]));
    let band = row(snapshot, "delivery_bands");
    let fees = row(snapshot, "delivery");
    let low = price < number(snapshot, "low_price_below_usd");
    assert!(price <= d(&band["regular_through_usd"]));
    let dimensional = dimensions(size, Length::from_inches).fba_dimensional_weight();
    if fits(&limits["small_max_in"]) {
        let oz = d(&item["weight_oz"]);
        assert!(oz <= d(&limits["small_max_oz"]) && oz < dimensional.ounces());
        assert!(oz > d(&band["small_above_oz"]) && oz <= d(&band["small_through_oz"]));
        return if low {
            d(&fees["small_2_4_low_usd"])
        } else {
            d(&fees["small_2_4_regular_usd"])
        };
    }
    assert!(!low && fits(&limits["large_max_in"]));
    assert_eq!(dimensional.pounds().round_dp(2), d(&item["dimensional_lb"]));
    let lb = d(&item["weight_lb"]).max(dimensional.pounds());
    let first = d(&band["large_first_lb"]);
    assert!(lb > first && lb <= d(&limits["large_max_lb"]));
    let steps = (Weight::from_pounds(lb - first).ounces() / d(&band["extra_step_oz"])).ceil();
    d(&fees["large_first_3_lb_usd"]) + steps * d(&fees["per_extra_4_oz_usd"])
}

#[test]
fn official_delivery_examples_and_price_boundary() {
    let (data, records) = fixture();
    for (day, expected) in [("2026-10-14", "off_peak_usd"), ("2026-10-15", "peak_usd")] {
        let snapshot = ParamSnapshot::resolve(&records, date(day));
        for name in ["case", "iron"] {
            let item = &data["official"][name];
            let price = d(&data["synthetic"][name]["price_usd"]);
            assert_eq!(
                base_fee(item, price, &snapshot),
                d(&item[expected]),
                "{name} {day}"
            );
        }
        let case = &data["official"]["case"];
        assert_eq!(
            base_fee(case, Decimal::TEN, &snapshot),
            d(&case[format!("at_10_{expected}")])
        );
    }
    let peak = ParamSnapshot::resolve(&records, date("2027-01-14"));
    let case = &data["official"]["case"];
    assert_eq!(
        base_fee(case, Decimal::new(999, 2), &peak),
        d(&case["peak_usd"])
    );
}

#[test]
fn rate_windows_do_not_switch_together_or_extend_past_the_fixture() {
    let (_, records) = fixture();
    let at = |day| ParamSnapshot::resolve(&records, date(day));
    for (day, name, id) in [
        ("2026-04-17", "fuel_ratio", "F"),
        ("2026-09-30", "monthly_standard_usd_ft3", "M1"),
        ("2026-10-01", "monthly_standard_usd_ft3", "M2"),
        ("2026-10-01", "delivery", "D1"),
        ("2026-10-15", "delivery", "D2"),
        ("2027-01-01", "monthly_standard_usd_ft3", "M3"),
        ("2027-01-01", "delivery", "D2"),
    ] {
        assert_eq!(at(day).get(&key(name)).unwrap().id, id);
    }
    assert!(matches!(
        at("2026-04-16").get(&key("fuel_ratio")),
        Err(CoreError::NotYetEffective { .. })
    ));
    for (day, name) in [
        ("2026-11-01", "case_freight"),
        ("2027-01-15", "delivery"),
        ("2027-01-15", "low_price_below_usd"),
        ("2027-02-01", "monthly_standard_usd_ft3"),
        ("2027-02-01", "aged"),
    ] {
        assert!(matches!(
            at(day).get(&key(name)),
            Err(CoreError::ExpiredParam { .. })
        ));
    }
}

#[test]
fn official_monthly_storage_with_and_without_utilization_surcharge() {
    let (data, records) = fixture();
    let july = ParamSnapshot::resolve(&records, date("2026-07-31"));
    let item = &data["official"]["july"];
    let volume = d(&item["unit_ft3"]);
    let base = d(&item["average_units"]) * volume * number(&july, "monthly_standard_usd_ft3");
    let extra = d(&item["over_30_days_at_25_weeks"])
        * volume
        * number(&july, "utilization_22_28_weeks_usd_ft3");
    assert_eq!(base, d(&item["total_at_14_weeks_usd"]));
    assert_eq!(base + extra, d(&item["total_at_25_weeks_usd"]));
}

#[test]
fn official_aged_inventory_uses_the_higher_charge_for_the_batch() {
    let (data, records) = fixture();
    let snapshot = ParamSnapshot::resolve(&records, date("2026-12-15"));
    let bands = row(&snapshot, "aged").as_array().unwrap();
    let cases = data["official"]["aged"].as_array().unwrap();
    assert_eq!(cases.len(), 6);
    for item in cases {
        let days = item["days"].as_u64().unwrap();
        let band = bands
            .iter()
            .rev()
            .find(|r| days >= r["from_days"].as_u64().unwrap())
            .unwrap();
        // 沿用官方例题给出的三位小数体积，按批量取高后再舍入到美分。
        let volume_fee = d(&item["unit_ft3"]) * d(&band["usd_ft3"]);
        let total = d(&item["units"]) * volume_fee.max(d(&band["usd_unit"]));
        assert_eq!(total.round_dp(2), d(&item["total_usd"]), "{days} days");
    }
}

fn usd(amount: Decimal) -> Money {
    Money::new(amount, Currency::Usd)
}

fn cny(amount: Decimal) -> Money {
    Money::new(amount, Currency::Cny)
}

const TOP100: u32 = 20_000;

fn reconcile(name: &str, status: RuleStatus) {
    let (data, records) = fixture();
    let sample = &data["synthetic"];
    let item = &data["official"][name];
    let input = &sample[name];
    let value = |k: &str| d(&input[k]);
    let check = |k: &str, actual: Decimal| {
        assert_eq!(actual, d(&input["expected"][k]), "{name} {k}");
    };
    let at = |field: &str| ParamSnapshot::resolve(&records, date(text(&sample[field])));
    let dispatch = at("dispatch_on");
    let month = at("full_month_from");
    let sale = at("fba_ship_on");
    let quote = row(&dispatch, &format!("{name}_freight"));
    let assumptions = row(&sale, "assumptions");

    // 头程按外箱，FBA 按单件包装。两份模拟报价均按整箱实际计费重、不进位。
    let carton = dimensions(&input["carton_cm"], Length::from_cm);
    let divisor = FreightDivisor::cm3_per_kg(d(&quote["divisor_cm3_kg"])).unwrap();
    let kg = carton
        .freight_volumetric_weight(divisor)
        .unwrap()
        .kg()
        .max(value("carton_kg"));
    let freight = (kg * d(&quote["cny_kg"]) + d(&quote["extra_cny_carton"])) / value("units");
    let duty = if quote["duty_included"].as_bool().unwrap() {
        Decimal::ZERO
    } else {
        value("declared_usd") * d(&assumptions["duty_ratio"])
    };
    check("billable_kg", kg);
    check("freight_cny", freight);
    check("duty_usd", duty);
    let domestic = value("purchase_cny") + value("handling_cny") + freight;
    let converted = convert_money(cny(domestic), Currency::Usd, &sale).unwrap();
    assert_eq!(converted.breakdown.lines[0].params[0].id, "X");
    let landed = converted.result.amount + duty;
    check("landed_usd", landed);

    let price = value("price_usd");
    let fba = base_fee(item, price, &sale) * (Decimal::ONE + number(&sale, "fuel_ratio"));
    let referral = d(&assumptions["referral_ratio"]);
    let break_even = landed + fba + price * referral;
    let ft3 = dimensions(&item["size_in"], Length::from_inches).volume_in3() / Decimal::from(1728);
    let storage = ft3 * number(&month, "monthly_standard_usd_ft3");
    let complete = break_even + storage + value("placement_usd");
    check("fba_usd", fba);
    check("commission_usd", price * referral);
    check("break_even_usd", break_even);
    check("storage_usd", storage);
    check("complete_usd", complete);
    check(
        "complete_cny",
        convert_money(usd(complete), Currency::Cny, &sale)
            .unwrap()
            .result
            .amount,
    );

    // 用选品核心独立汇总基准净利，退货损失只扣一次。这里的净销售额假设不决定团队口径。
    let return_rate = d(&assumptions["return_ratio"]);
    let sales = price - return_rate * value("loss_per_return_usd");
    // #60 以类目第五名推算目标月销量。每箱件数只用于分摊头程。
    let selection = &input["selection"];
    let market = market_tier(
        &MarketInput {
            top100_monthly_units: Decimal::from(TOP100),
            rank5_monthly_units: d(&selection["rank5_monthly_units"]),
        },
        &sale,
    )
    .unwrap()
    .result;
    assert_eq!(market.tier, MarketTier::Micro);
    let costs = SensitivityInput {
        price: usd(price),
        monthly_units: market.target_monthly_units,
        referral_rate: referral,
        fba_fee: usd(fba),
        ad_cost_per_unit: usd(value("ad_usd")),
        return_rate,
        loss_per_return: usd(value("loss_per_return_usd")),
        other_cost_per_unit: usd(duty + storage + value("placement_usd")),
        purchase_cost: cny(value("purchase_cny") + value("handling_cny")),
        first_leg_cost: cny(freight),
    };
    let economics = sensitivity(&costs, &sale).unwrap().result;
    let base = &economics.base;
    let stress = &economics.stressed;
    for (field, actual) in [
        ("target_units", base.monthly_units),
        ("monthly_profit_usd", base.monthly_profit.amount),
        ("stress_price_usd", stress.price.amount),
        ("stress_units", stress.monthly_units),
        ("stress_unit_profit_usd", stress.unit_profit.amount),
        ("stress_net_margin", stress.net_margin),
        ("stress_monthly_profit_usd", stress.monthly_profit.amount),
    ] {
        assert_eq!(
            actual.round_dp(8),
            d(&selection["expected"][field]),
            "{name} {field}"
        );
    }
    assert_eq!(stress.exchange_rate, Decimal::new(6984, 3));
    check("break_even_net_margin", base.net_margin.round_dp(8));
    let net = base.unit_profit;
    assert_eq!(net, usd(sales - complete - value("ad_usd")));
    check("net_sales_usd", sales);
    check("net_profit_usd", net.amount);
    check("workflow_gross_usd", sales - landed);
    check("break_even_gross_usd", price - break_even);

    let margin = |revenue, gross_cost| MarginInput {
        revenue: usd(revenue),
        gross_cost: usd(gross_cost),
        net_profit: net,
    };
    let finance = FinanceInput {
        tier: market.tier,
        workflow: margin(sales, landed),
        break_even: margin(price, break_even),
        payback_days: d(&assumptions["payback_days"]),
    };
    let result = micro_finance(&finance, &sale).unwrap().result;
    assert_eq!(result.status, status);
    assert_eq!(result.payback_ok, Some(true));
    assert_eq!(result.workflow.as_ref().unwrap().passes, name == "case");
    assert!(!result.break_even.as_ref().unwrap().passes);
    check_gates(name, &sale, &market, costs.price, result.status);
    for (basis, margins) in [
        ("workflow", result.workflow),
        ("break_even", result.break_even),
    ] {
        let margins = margins.unwrap();
        check(
            &format!("{basis}_gross_margin"),
            margins.gross_margin.round_dp(8),
        );
        check(
            &format!("{basis}_net_margin"),
            margins.net_margin.round_dp(8),
        );
    }
}

// 固定竞争、首批投入和六维评分，隔离 G6 风险与 G7 财务结论的影响。
// G2 假设已完成，G9 尚未测品。所有风险标记均为测试输入。
fn check_gates(
    name: &str,
    params: &ParamSnapshot,
    market: &MarketResult,
    price: Money,
    finance: RuleStatus,
) {
    let bid = cpc(
        &CpcInput {
            price,
            suggested_cpc: usd(Decimal::new(95, 2)),
        },
        params,
    )
    .unwrap()
    .result;
    let [listing, brand, seller] = [6000, 8000, 10000].map(|units| Share {
        top3_units: Decimal::from(units),
        top100_units: Decimal::from(TOP100),
    });
    let shares = concentration(
        &ConcentrationInput {
            listing,
            brand,
            seller,
        },
        params,
    )
    .unwrap()
    .result;
    let retail = amazon_retail(
        &AmazonRetailInput {
            retail_in_top5: 0,
            amazon_basics_in_head: false,
            vc_in_head: 0,
        },
        params,
    )
    .unwrap()
    .result;
    let sku = sku_screen(
        &[LaunchSku {
            parent: name.into(),
            code: format!("{name}-1"),
            evidence_id: Some(format!("synthetic-{name}")),
        }],
        0,
        params,
    )
    .unwrap()
    .result;
    let investment = micro_investment(market.tier, cny(Decimal::from(15_000)), params).unwrap();
    assert_eq!(investment.result, RuleStatus::Pass);
    let (code, expected_risk, failed, open) = match name {
        "case" => (
            "cell_phones_accessories",
            RuleStatus::Exclude,
            Gate::G6,
            Gate::G7,
        ),
        "iron" => (
            "high_certification_or_ip_risk",
            RuleStatus::Pending,
            Gate::G7,
            Gate::G6,
        ),
        _ => panic!("缺少 {name} 的风险与门禁预期"),
    };
    let risk = risk_screen(
        &[RiskFlag {
            code: code.into(),
            decision: RiskDecision::Undecided,
        }],
        params,
    )
    .unwrap()
    .result;
    assert_eq!(risk.status, expected_risk);
    let scores = [
        ("market_top5", 20),
        ("demand_keywords", 15),
        ("competition_entry", 15),
        ("product_differentiation", 15),
        ("economics_cash", 12),
        ("execution_compliance", 8),
    ]
    .map(|(code, points)| DimensionScore {
        code: code.into(),
        score: Decimal::from(points),
    });
    let rating = score(&scores, params).unwrap().result;
    assert_eq!(rating.total, Decimal::from(85));
    assert!(rating.g8_pass);
    let result = conclude(
        &[
            (Gate::G1, market.status),
            (Gate::G2, RuleStatus::Pass),
            (Gate::G3, bid.status),
            (Gate::G4, shares.status),
            (Gate::G4, retail.status),
            (Gate::G5, sku.status),
            (Gate::G6, risk.status),
            (Gate::G7, finance),
            (Gate::G7, investment.result),
            (Gate::G9, RuleStatus::Pending),
        ],
        &rating,
    );
    assert_eq!(result.failed_gates, [failed]);
    assert_eq!(result.open_gates, [open, Gate::G9]);
    assert_eq!(result.band, ScoreBand::Eliminated);
}

#[test]
fn synthetic_low_price_case_with_duty_included() {
    reconcile("case", RuleStatus::Review);
}

#[test]
fn synthetic_regular_price_iron_with_separate_duty() {
    reconcile("iron", RuleStatus::Exclude);
}
