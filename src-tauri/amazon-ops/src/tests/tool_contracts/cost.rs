use super::*;

pub(super) fn cost_parameters(db: &mut Connection) {
    let records: Value = serde_json::from_str(include_str!("../fixtures/agent_cost.json")).unwrap();
    for (table, entries) in records.as_object().unwrap() {
        for (key, value) in entries.as_object().unwrap() {
            let mut input = param(None, 1, "0", Status::Active);
            input.table = table.clone();
            input.key = key.clone();
            input.effective_to = Some("2026-07-01".into());
            input.content = match value
                .as_str()
                .filter(|v| v.parse::<rust_decimal::Decimal>().is_ok())
            {
                Some(text) => Content::Number(text.into()),
                None => Content::Json(value.clone()),
            };
            params::save(db, &human(), input).unwrap();
        }
    }
}

#[test]
fn cost_tool_uses_confirmed_rates_and_typed_evidence_for_each_season_without_agent_overrides() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = submit(&mut db, &lease, &eid);
    let args = json!({"candidateId":cid,"shipOn":"2026-05-01"});
    reject(&mut db, "cost_estimate", args.clone(), "evidence_missing");
    priced(&mut db, &lease, &eid);
    reject(
        &mut db,
        "cost_estimate",
        args.clone(),
        "cost_plan_unavailable",
    );
    cost_parameters(&mut db);
    reject(
        &mut db,
        "cost_estimate",
        with(args.clone(), json!({"price":"888"})),
        "invalid_arguments",
    );
    reject(
        &mut db,
        "cost_estimate",
        with(args.clone(), json!({"shipOn":"2026-02-30"})),
        "invalid_arguments",
    );
    reject(
        &mut db,
        "cost_estimate",
        with(args.clone(), json!({"shipOn":"2026-07-01"})),
        "cost_plan_unavailable",
    );
    let result = call(&mut db, &reader(), "cost_estimate", args).unwrap();
    assert_eq!(result["candidateId"], cid);
    let output = &result["output"];
    assert_eq!(output["plannedSeason"], "offPeak");
    assert_eq!(output["rows"].as_array().unwrap().len(), 2);
    let air = &output["rows"][0];
    assert_eq!(air["channel"], "air");
    assert_eq!(
        air["offPeak"]["freight"]["perUnit"],
        json!({"amount":"1.8","currency":"CNY"})
    );
    assert_eq!(
        air["peak"]["freight"]["perUnit"],
        json!({"amount":"2.4","currency":"CNY"})
    );
    assert_eq!(
        air["offPeak"]["baseFulfillment"],
        json!({"amount":"4.2","currency":"USD"})
    );
    assert_eq!(
        air["peak"]["baseFulfillment"],
        json!({"amount":"4.4","currency":"USD"})
    );
    assert!(air["peak"]["grossMargin"].is_string() && air["offPeak"]["roi"].is_string());
    let calc = params::get_calculation(&db, result["calculationId"].as_str().unwrap()).unwrap();
    assert_eq!(calc.task_id.as_ref(), Some(&id));
    assert_eq!(calc.calculated_by, "agent:a1");
    assert_eq!(calc.input["candidateId"], cid);
    assert_eq!(calc.input["metrics"].as_array().unwrap().len(), 6);
    assert!(calc.input["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["origin"]["evidenceId"] == eid));
    for table in [
        "selection.costPlan",
        "freight_quote",
        "fba_fulfillment_fee",
        "exchange_rate",
    ] {
        assert!(
            calc.param_refs
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["table"] == table && r["version"] == 1),
            "{table}"
        );
    }
    let history = invoke(
        &mut db,
        "data_query",
        json!({"scope":{"candidateId":cid},"kind":"costs"}),
    );
    assert_eq!(history["items"][0], result);
    // 四格矩阵的明细远大于客户端能放入上下文的内容。先交付结果和引用，再按需翻页。
    assert!(result.to_string().len() < 16 * 1024);
    assert_eq!(
        result["breakdownCount"],
        calc.breakdown.as_array().unwrap().len()
    );
    let lines = json!({"kind":"costLines","scope":{"candidateId":cid},
        "calculationId":calc.id,"pageSize":3});
    let first = invoke(&mut db, "data_query", lines.clone());
    assert_eq!(
        first["items"],
        json!(&calc.breakdown.as_array().unwrap()[0..3])
    );
    assert_eq!(first["hasMore"], true);
    assert_eq!(first["calculationId"], calc.id);
    let next = invoke(
        &mut db,
        "data_query",
        with(lines.clone(), json!({"page":2})),
    );
    assert_eq!(
        next["items"],
        json!(&calc.breakdown.as_array().unwrap()[3..6])
    );
    let mismatch = with(lines.clone(), json!({"scope":{"taskId":"another-task"}}));
    assert_eq!(invoke(&mut db, "data_query", mismatch)["items"], json!([]));
    reject(
        &mut db,
        "data_query",
        with(lines.clone(), json!({"calculationId":null})),
        "invalid_arguments",
    );
    reject(
        &mut db,
        "data_query",
        with(lines, json!({"kind":"metrics"})),
        "invalid_arguments",
    );
    for to in ["shortlisted", "reporting"] {
        invoke(
            &mut db,
            "task_progress",
            with(lease.clone(), json!({"to":to})),
        );
    }
    let section = with(
        lease,
        json!({"candidateId":cid,"section":"cost","analysis":"淡旺季成本不同",
        "evidenceIds":[eid],"calculationIds":[calc.id]}),
    );
    reject(
        &mut db,
        "report_section_submit",
        with(section.clone(), json!({"calculationIds":["missing"]})),
        "evidence_missing",
    );
    invoke(&mut db, "report_section_submit", section.clone());
    // 引用的计算记录尚在，作为输入的采购证据已失效时不能再把它作为依据。
    db.execute("UPDATE ops_evidence SET deleted=1 WHERE source='1688'", [])
        .unwrap();
    reject(
        &mut db,
        "report_section_submit",
        section,
        "evidence_missing",
    );
}

#[test]
fn quote_and_cost_tools_preserve_missing_cells_without_silently_using_expired_data() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = priced(&mut db, &lease, &eid);
    let quote = json!({"channel":"sea","shipOn":"2026-05-01","season":"peak"});
    reject(
        &mut db,
        "quote_get",
        with(quote.clone(), json!({"shipOn":"2026-5-1"})),
        "invalid_arguments",
    );
    reject(&mut db, "quote_get", quote.clone(), "quote_unavailable");
    cost_parameters(&mut db);
    let result = call(&mut db, &reader(), "quote_get", quote.clone()).unwrap();
    assert_eq!(result["quote"]["trust"], "untrusted");
    assert_eq!(result["quote"]["data"]["bands"][0]["rate"], "7");
    assert_eq!(result["parameter"]["version"], 1);
    reject(
        &mut db,
        "quote_get",
        with(quote.clone(), json!({"shipOn":"2026-07-01"})),
        "quote_unavailable",
    );
    db.execute("UPDATE ops_params SET status='voided' WHERE table_name='freight_quote' AND param_key='sea/peak'",[]).unwrap();
    reject(&mut db, "quote_get", quote, "quote_unavailable");
    let args = json!({"candidateId":cid,"shipOn":"2026-05-01"});
    let partial = invoke(&mut db, "cost_estimate", args.clone());
    let sea = &partial["output"]["rows"][1];
    assert_eq!(sea["peak"]["error"]["code"], "rate_unavailable");
    assert!(sea["offPeak"]["grossMargin"].is_string());
    db.execute(
        "UPDATE ops_params SET status='voided' WHERE table_name='freight_quote'",
        [],
    )
    .unwrap();
    reject(&mut db, "cost_estimate", args.clone(), "rate_unavailable");
    let count: i64 = db
        .query_row("SELECT count(*) FROM ops_calculations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 1, "整张矩阵无可用试算时不应留下一条成功记录");
    db.execute(
        "UPDATE ops_params SET status='active' WHERE table_name='freight_quote'",
        [],
    )
    .unwrap();
    db.execute(
        "UPDATE ops_params SET status='voided' WHERE param_key='USD_CNY'",
        [],
    )
    .unwrap();
    reject(&mut db, "cost_estimate", args, "rate_unavailable");
}
