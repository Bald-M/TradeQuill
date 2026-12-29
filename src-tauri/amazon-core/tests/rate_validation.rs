use amazon_core::cost::validate_rate;
use serde_json::json;

#[test]
fn rejects_unusable_tables_before_they_enter_any_shipment_snapshot() {
    let mut q = json!({
        "billing":{"kg":{"divisor_cm3":"6000"}},"minimum":"21",
        "bands":[{"from":"21","rate":"1.0500"}],"currency":"CNY",
        "extra_flat":"0","extra_per_carton":"1","extra_rate":"0.01","transit_days":8,"tax_included":true
    });
    validate_rate("freight_quote", &q).unwrap();
    for (field, bad) in [
        ("minimum", json!("20")),
        ("currency", json!("EUR")),
        ("billing", json!({"kg":{"divisor_cm3":"0"}})),
        ("transit_days", json!(0)),
        ("extra_rate", json!(-1)),
        (
            "bands",
            json!([{"from":"21","rate":"9"},{"from":"21","rate":"4"}]),
        ),
    ] {
        let mut value = q.clone();
        value[field] = bad;
        assert!(validate_rate("freight_quote", &value).is_err(), "{field}");
    }
    q["billing"] = json!("m3");
    validate_rate("freight_quote", &q).unwrap();
    let bad_step = json!([{"max_lb":"3","low_usd":"1","regular_usd":"2","high_usd":"3",
        "step":{"above_lb":"2","every_lb":"0","usd":"1"}}]);
    assert!(validate_rate("fba_fulfillment_fee", &bad_step).is_err());
    let bad_month = json!({
        "per_ft3_usd":{"2026-13":"1.2"},
        "utilization":{"after_seller_days":2,"min_ft3":"3","after_stock_days":4,"bands":[]},
        "assessment_day":15,"aged":[]
    });
    assert!(validate_rate("storage_monthly", &bad_month).is_err());
}

#[test]
fn rejects_positional_serde_inputs_that_would_not_render_as_records() {
    let q = json!({"billing":"actual_kg","minimum":"21","bands":[{"from":"21","rate":"12"}],"currency":"CNY",
        "extra_flat":"0","extra_per_carton":"0","extra_rate":"0","transit_days":16,"tax_included":true});
    let positional =
        json!(["actual_kg","21",[{"from":"21","rate":"12"}],"CNY","0","0","0",16,true]);
    assert!(validate_rate("freight_quote", &positional).is_err());
    for (field, bad) in [
        ("billing", json!({"actual_kg":null})),
        ("billing", json!({"kg":["6000"]})),
        ("bands", json!([["21", "12"]])),
    ] {
        let mut value = q.clone();
        value[field] = bad;
        assert!(validate_rate("freight_quote", &value).is_err(), "{field}");
    }
    assert!(validate_rate("fba_fulfillment_fee", &json!([["5", "1", "2", "3", null]])).is_err());
    assert!(validate_rate(
        "fba_fulfillment_fee",
        &json!([{"max_lb":"5","low_usd":"1","regular_usd":"2","high_usd":"3","step":["3","1","2"]}])
    )
    .is_err());
    assert!(validate_rate("storage_monthly",&json!({"per_ft3_usd":{"2026-12":"3"},"utilization":[1,"2",3,[]],"assessment_day":5,"aged":[]})).is_err());
}
