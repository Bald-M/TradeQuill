//! 把 #57 的外箱、单件和模拟报价作为输入，期望值只在断言时读取。
use super::*;
use amazon_core::selection::{
    default_screen_rules, micro_finance, FinanceInput, MarginInput, MarketTier,
};

fn data() -> Value {
    serde_json::from_str(include_str!("../fixtures/cost_golden.json")).unwrap()
}

fn val(v: &Value) -> Decimal {
    d(v.as_str().unwrap())
}

fn sides(v: &Value, make: fn(&str, &str, &str) -> Dimensions) -> Dimensions {
    make(
        v[0].as_str().unwrap(),
        v[1].as_str().unwrap(),
        v[2].as_str().unwrap(),
    )
}

fn config<'a>(p: &'a mut [ParamRecord], table: &str, key: &str) -> &'a mut Value {
    match &mut change(p, table, key).value {
        ParamValue::Json(json) => json,
        _ => panic!("需要 JSON 费率表"),
    }
}

// 先用原表的键和生效期独立解析各业务日期，再把选中的费用映射到计划日的两列情景。
fn dated_rates(data: &Value) -> Vec<ParamRecord> {
    data["parameters"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(id, r)| {
            let mut rate = entry("issue57", r["key"].as_str().unwrap(), r["value"].clone());
            rate.id = id.clone();
            rate.version = data["version"].as_u64().unwrap().try_into().unwrap();
            rate.effective_from = date(r["from"].as_str().unwrap());
            rate.effective_to = Some(date(r["to"].as_str().unwrap()));
            rate.source.document = Some(
                data["sources"][r["source"].as_str().unwrap()]
                    .as_str()
                    .unwrap()
                    .into(),
            );
            rate
        })
        .collect()
}

fn reconcile(name: &str, quote_id: &str) {
    let data = data();
    let product = &data["official"][name];
    let sample = &data["synthetic"];
    let raw = &sample[name];
    let mut i = input();
    i.ship_on = date(sample["dispatch_on"].as_str().unwrap());
    let arrival = date(sample["full_month_from"].as_str().unwrap());
    let sale = date(sample["fba_ship_on"].as_str().unwrap());
    let rates = dated_rates(&data);
    let dispatch = ParamSnapshot::resolve(&rates, i.ship_on);
    let stock = ParamSnapshot::resolve(&rates, arrival);
    let outbound = ParamSnapshot::resolve(&rates, sale);
    let source = |at: &ParamSnapshot, id: &str| {
        let key = ParamKey::new("issue57", data["parameters"][id]["key"].as_str().unwrap());
        let record = at.get(&key).unwrap();
        assert_eq!(record.id, id, "{} {key:?}", at.as_of());
        &data["parameters"][&record.id]["value"]
    };
    let quote = source(&dispatch, quote_id);
    let assumptions = source(&dispatch, "S");
    let limits = source(&outbound, "T");
    let weights = source(&outbound, "W");
    assert_eq!(
        source(&stock, "M2"),
        source(
            &ParamSnapshot::resolve(&rates, sale.pred_opt().unwrap()),
            "M2"
        )
    );
    i.inventory = Inventory::HoldDays((sale - arrival).num_days().try_into().unwrap());
    i.product.dimensions = sides(&product["size_in"], inches);
    i.product.weight = if name == "case" {
        Weight::from_ounces(val(&product["weight_oz"]))
    } else {
        Weight::from_pounds(val(&product["weight_lb"]))
    };
    i.product.price = usd(raw["price_usd"].as_str().unwrap());
    i.product.purchase = cny(raw["purchase_cny"].as_str().unwrap());
    i.product.boxing = cny(raw["handling_cny"].as_str().unwrap());
    i.product.factory_labeled = true;
    i.product.customs = Some(Declaration {
        hts: "example".into(),
        value: usd(raw["declared_usd"].as_str().unwrap()),
    });
    i.cartons[0].dimensions = sides(&raw["carton_cm"], cm);
    i.cartons[0].gross_weight = Weight::from_kg(val(&raw["carton_kg"]));
    i.cartons[0].units = raw["units"].as_str().unwrap().parse().unwrap();
    let mut p = records();
    for (table, key, value) in [
        ("cost_rule", "low_price_below_usd", source(&outbound, "L")),
        (
            "cost_rule",
            "high_price_above_usd",
            &weights["regular_through_usd"],
        ),
        ("cost_rule", "fuel_rate", source(&outbound, "F")),
        (
            "referral_rate",
            "accessories",
            &assumptions["referral_ratio"],
        ),
        ("exchange_rate", "USD_CNY", source(&dispatch, "X")),
    ] {
        change(&mut p, table, key).value = ParamValue::Number(val(value));
    }
    p.push(number(
        "duty_rate",
        "example",
        assumptions["duty_ratio"].as_str().unwrap(),
    ));
    let lb = |oz: &Value| json!(Weight::from_ounces(val(oz)).pounds().to_string());
    let tiers = config(&mut p, "fba_size", "us");
    tiers[0]["max_in"] = limits["small_max_in"].clone();
    tiers[0]["max_lb"] = lb(&limits["small_max_oz"]);
    tiers[1]["max_in"] = limits["large_max_in"].clone();
    tiers[1]["max_lb"] = limits["large_max_lb"].clone();
    let tier = if name == "case" {
        assert!(i.product.weight.ounces() > val(&weights["small_above_oz"]));
        "small"
    } else {
        "large"
    };
    config(
        &mut p,
        "inbound_placement",
        &format!("{tier}/optimized_usd"),
    )[0]["usd"] = raw["placement_usd"].clone();
    config(&mut p, "storage_monthly", "standard")["per_ft3_usd"]["2026-11"] =
        source(&stock, "M2").clone();
    // 计划发货日的同一张货代报价，配两组公开的配送情景。实际对账取 12 月出库对应的旺季列。
    for (label, id, at) in [("off_peak", "D1", &dispatch), ("peak", "D2", &outbound)] {
        let row = change(&mut p, "freight_quote", &format!("air/{label}"));
        row.id = format!("{quote_id}/{label}");
        row.effective_from = date(data["parameters"][quote_id]["from"].as_str().unwrap());
        row.effective_to = Some(date(data["parameters"][quote_id]["to"].as_str().unwrap()));
        row.value = ParamValue::Json(json!({
            "billing":{"kg":{"divisor_cm3":quote["divisor_cm3_kg"]}},
            "bands":[{"from":"0","rate":quote["cny_kg"]}], "minimum":"0",
            "currency":"CNY","extra_flat":"0","extra_rate":"0","extra_per_carton":quote["extra_cny_carton"],
            "tax_included":quote["duty_included"],"transit_days":(arrival-i.ship_on).num_days()
        }));
        let fees = source(at, id);
        let projection = change(
            &mut p,
            "fba_fulfillment_fee",
            &format!("general/{tier}/{label}_usd"),
        );
        projection.id = format!("scenario/{id}/{tier}");
        projection.source = at
            .get(&ParamKey::new("issue57", "delivery"))
            .unwrap()
            .source
            .clone();
        let small = config(
            &mut p,
            "fba_fulfillment_fee",
            &format!("general/small/{label}_usd"),
        );
        small[0]["max_lb"] = lb(&weights["small_through_oz"]);
        small[0]["low_usd"] = fees["small_2_4_low_usd"].clone();
        small[0]["regular_usd"] = fees["small_2_4_regular_usd"].clone();
        let large = config(
            &mut p,
            "fba_fulfillment_fee",
            &format!("general/large/{label}_usd"),
        );
        large[0]["max_lb"] = limits["large_max_lb"].clone();
        large[0]["step"]["above_lb"] = weights["large_first_lb"].clone();
        large[0]["step"]["every_lb"] = lb(&weights["extra_step_oz"]);
        large[0]["regular_usd"] = fees["large_first_3_lb_usd"].clone();
        large[0]["step"]["usd"] = fees["per_extra_4_oz_usd"].clone();
    }

    let s = snapshot(&p, &i);
    let calc = cost_matrix(&i, &s).unwrap();
    let row = &calc.result.rows[0];
    let off = row.off_peak.as_ref().unwrap();
    let peak = row.peak.as_ref().unwrap();
    assert_eq!(off.base_fulfillment.amount, val(&product["off_peak_usd"]));
    assert_eq!(peak.base_fulfillment.amount, val(&product["peak_usd"]));
    assert_eq!(peak.freight.arrival_on, arrival);
    assert_eq!(peak.months.len(), 1);
    assert_eq!(peak.months[0].month, arrival);
    assert_eq!(calc.result.planned_season, Season::OffPeak);
    if name == "iron" {
        let dim = calc
            .breakdown
            .lines
            .iter()
            .find(|l| l.item.starts_with("FBA 体积重"))
            .unwrap();
        assert_eq!(dim.value.round_dp(2), val(&product["dimensional_lb"]));
        assert_eq!(peak.shipping_weight_lb, val(&product["weight_lb"]));
    }
    assert_eq!(raw["expected"].as_object().unwrap().len(), 18);
    let check = |key: &str, n: Decimal| assert_eq!(n, val(&raw["expected"][key]), "{name} {key}");
    let Billed::Kg(kg) = peak.freight.billable else {
        panic!()
    };
    let complete_cny = calc
        .breakdown
        .lines
        .iter()
        .find(|l| l.item.starts_with("air/peak/单件完整成本") && l.unit == "CNY")
        .unwrap();
    for id in [format!("{quote_id}/peak"), format!("scenario/D2/{tier}")] {
        assert!(complete_cny.params.iter().any(|r| r.id == id));
    }
    for (key, n) in [
        ("billable_kg", kg),
        ("freight_cny", peak.freight.per_unit.amount),
        ("duty_usd", peak.duty.amount),
        ("landed_usd", peak.landed.amount),
        ("fba_usd", peak.fulfillment.amount),
        ("commission_usd", peak.commission.amount),
        ("break_even_usd", peak.break_even.amount),
        ("storage_usd", peak.storage.amount),
        ("complete_usd", peak.complete.amount),
        ("complete_cny", complete_cny.value),
        ("break_even_gross_usd", peak.gross_profit.amount),
        ("break_even_gross_margin", peak.gross_margin.round_dp(8)),
    ] {
        check(key, n)
    }
    // 01 的两种口径仍由选品核心核算。广告和退货按 #57 的合成假设另计。
    let sales = i.product.price.amount
        - val(&assumptions["return_ratio"]) * val(&raw["loss_per_return_usd"]);
    let net = sales - peak.complete.amount - val(&raw["ad_usd"]);
    check("net_sales_usd", sales);
    check("net_profit_usd", net);
    check("workflow_gross_usd", sales - peak.landed.amount);
    let margin = |revenue, gross_cost| MarginInput {
        revenue,
        gross_cost,
        net_profit: Money::new(net, Currency::Usd),
    };
    let rules = default_screen_rules(date("2026-11-25"), p[0].source.clone());
    let finance = micro_finance(
        &FinanceInput {
            tier: MarketTier::Micro,
            workflow: margin(Money::new(sales, Currency::Usd), peak.landed),
            break_even: margin(i.product.price, peak.break_even),
            payback_days: val(&assumptions["payback_days"]),
        },
        &ParamSnapshot::resolve(&rules, sale),
    )
    .unwrap()
    .result;
    let workflow = finance.workflow.unwrap();
    check("workflow_gross_margin", workflow.gross_margin.round_dp(8));
    check("workflow_net_margin", workflow.net_margin.round_dp(8));
    check(
        "break_even_net_margin",
        finance.break_even.unwrap().net_margin.round_dp(8),
    );
    if name == "case" {
        i.product.price = usd("10");
        let matrix = cost_matrix(&i, &s).unwrap().result;
        let regular = &matrix.rows[0];
        assert_eq!(
            regular.off_peak.as_ref().unwrap().base_fulfillment.amount,
            val(&product["at_10_off_peak_usd"])
        );
        assert_eq!(
            regular.peak.as_ref().unwrap().base_fulfillment.amount,
            val(&product["at_10_peak_usd"])
        );
    }
}

#[test]
fn mobile_case_at_low_and_regular_prices() {
    reconcile("case", "Q1");
}

#[test]
fn iron_with_separate_duty_and_two_weight_increments() {
    reconcile("iron", "Q2");
}

// 早一批 5/31 到仓，7 月整月库龄超过 30 天。第二批 7/1 到仓，7 月整月未超过 30 天。
#[test]
fn july_applies_utilization_to_old_inventory_only() {
    let data = data();
    let july = &data["official"]["july"];
    let old: u32 = july["over_30_days_at_25_weeks"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let all: u32 = july["average_units"].as_str().unwrap().parse().unwrap();
    let mut p = records();
    let rates = config(&mut p, "storage_monthly", "standard");
    rates["per_ft3_usd"]["2026-07"] = data["parameters"]["M1"]["value"].clone();
    rates["utilization"]["bands"][0]["per_ft3_usd"] = data["parameters"]["U"]["value"].clone();
    let batch = |on: &str, units: u32, weeks: &str| {
        let mut i = cube();
        i.ship_on = date(on);
        i.seller.first_received_on = Some(date("2024-01-01"));
        i.seller.daily_volume_ft3 = d("30");
        i.seller.utilization_weeks = d(weeks);
        i.product.dimensions = inches("12", "7.2", "1");
        i.cartons[0].units = units;
        i.inventory = Inventory::HoldDays(
            (date("2026-08-01") - i.ship_on)
                .num_days()
                .try_into()
                .unwrap(),
        );
        let calc = cost_matrix(&i, &snapshot(&p, &i)).unwrap();
        assert!(calc
            .breakdown
            .lines
            .iter()
            .any(|l| l.unit == "ft³" && l.value == val(&july["unit_ft3"])));
        let a = calc.result.rows[0].off_peak.as_ref().unwrap();
        a.months.last().unwrap().total.amount
    };
    for (weeks, key) in [
        ("14", "total_at_14_weeks_usd"),
        ("25", "total_at_25_weeks_usd"),
    ] {
        let total = batch("2026-05-31", old, weeks) + batch("2026-07-01", all - old, weeks);
        assert_eq!(total, val(&july[key]));
    }
}
