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

struct LocalKey;
impl crate::rates::OwnerStore for LocalKey {
    fn register(&self, _: &str) -> Result<String, String> {
        Ok("local".into())
    }
    fn identity(&self, _: &str) -> Result<Option<String>, String> {
        Ok(Some("local".into()))
    }
}

#[test]
fn updated_rates_rank_real_estimates_recheck_preview_and_append_new_calculations() {
    use crate::rates::{self, ImpactRequest};
    let mut db = db();
    let tx = db.transaction().unwrap();
    migrate_rates(&tx).unwrap();
    tx.commit().unwrap();
    rates::bind(&mut db, &human(), &LocalKey).unwrap();
    cost_parameters(&mut db);
    // 两份旧估算都引用同一配送档，但属于相邻的两个版本。消除跨月费用对本例差值的影响。
    db.execute_batch("UPDATE ops_params SET effective_to='2026-05-10' WHERE table_name='fba_fulfillment_fee' AND param_key='general/standard/off_peak_usd';
        UPDATE ops_params SET value='0' WHERE param_key='capital_monthly_rate';
        UPDATE ops_params SET value=json_set(value,'$.per_ft3_usd.2026-05','0','$.per_ft3_usd.2026-06','0') WHERE table_name='storage_monthly';").unwrap();
    let draft = |from: &str, to: &str, fee: &str| {
        let data = serde_json::from_value(json!({"effectiveFrom":from,"effectiveTo":to,
            "detail":{"kind":"fulfillment","period":"offPeak","group":"general","tier":"standard",
                "bands":[{"max_lb":"20","low_usd":"3.90","regular_usd":fee,"high_usd":"5"}]}}))
        .unwrap();
        (
            rates::Source {
                name: "rate.txt".into(),
                tool: "text".into(),
                content: fee.as_bytes().to_vec(),
                mapping: None,
            },
            vec![data],
        )
    };
    let publish = |db: &mut Connection, from: &str, to: &str, fee: &str| {
        let (source, drafts) = draft(from, to, fee);
        let r = rates::submit(db, &human(), source, drafts)
            .unwrap()
            .remove(0);
        rates::confirm(db, &human(), &LocalKey, &r).unwrap();
        r.id
    };
    publish(&mut db, "2026-05-10", "2026-05-20", "2.20");
    let estimate = |db: &mut Connection, ship: &str| {
        let id = task(db);
        let lease = claim(db, &id);
        let eid = product_evidence(db, &id);
        let cid = priced(db, &lease, &eid);
        let result = invoke(
            db,
            "cost_estimate",
            json!({"candidateId":cid,"shipOn":ship}),
        );
        result["calculationId"].as_str().unwrap().to_owned()
    };
    let higher = estimate(&mut db, "2026-05-11");
    let lower = estimate(&mut db, "2026-05-01");
    let id = publish(&mut db, "2026-05-20", "2026-07-01", "5.20");
    let mut request = ImpactRequest {
        rate_id: id,
        ship_on: "2026-05-19".into(),
    };
    assert!(
        rates::impact(&mut db, &request).is_err(),
        "不能套用尚未生效的费率"
    );
    request.ship_on = "2026-05-20".into();
    let preview = rates::impact(&mut db, &request).unwrap();
    assert_eq!(preview.items.len(), 2);
    assert_eq!(preview.items[0].previous_id, higher);
    assert_eq!(preview.items[0].change.as_ref().unwrap().delta_usd, "3");
    assert_eq!(preview.items[1].previous_id, lower);
    assert_eq!(preview.items[1].change.as_ref().unwrap().delta_usd, "1");
    let n = |db: &Connection| count(db, "SELECT count(*) FROM ops_calculations");
    assert_eq!(n(&db), 2, "预览不能写入计算记录");
    assert!(rates::recalculate(&mut db, &human(), &request, "stale").is_err());
    assert_eq!(n(&db), 2);
    let updated = rates::recalculate(&mut db, &human(), &request, &preview.token).unwrap();
    assert_eq!(updated.len(), 2);
    assert_eq!(n(&db), 4);
    let latest = params::get_calculation(&db, &updated[0]).unwrap();
    assert_eq!(latest.as_of, "2026-05-20");
    assert_eq!(latest.calculated_by, "human:local");
    assert_eq!(
        latest.output["rows"][0]["offPeak"]["baseFulfillment"]["amount"],
        "5.2"
    );
    assert_eq!(latest.input["metrics"].as_array().unwrap().len(), 6);
    assert!(!latest.breakdown.as_array().unwrap().is_empty());
    assert_eq!(
        params::get_calculation(&db, &higher).unwrap().output["rows"][0]["offPeak"]
            ["baseFulfillment"]["amount"],
        "2.2"
    );
    assert!(rates::impact(&mut db, &request).unwrap().items.is_empty());
    assert!(rates::recalculate(&mut db, &human(), &request, &preview.token).is_err());
    assert_eq!(n(&db), 4);
}

#[test]
fn external_agents_can_submit_raw_quotes_but_cannot_activate_or_impersonate() {
    let mut db = db();
    let tx = db.transaction().unwrap();
    migrate_rates(&tx).unwrap();
    tx.commit().unwrap();
    let task_id = task(&mut db);
    let lease = claim(&mut db, &task_id);
    let args = json!({
      "taskId":task_id,"leaseId":lease["leaseId"],
      "originalText":"示例货代海运美西，起运 20 kg 以上每公斤 9 元，时效 25 天，包税。",
      "effectiveFrom":"2026-05-01","forwarder":"示例货代","contact":"",
      "channel":"海运","destination":"美西","period":"both",
      "quote":{"billing":"actual_kg","minimum":"20","bands":[{"from":"20","rate":"9"}],"currency":"CNY",
        "extra_flat":"0","extra_per_carton":"0","extra_rate":"0","transit_days":25,"tax_included":true}
    });
    assert_eq!(
        call(&mut db, &reader(), "quote_draft_submit", args.clone())
            .unwrap_err()
            .code,
        "permission_denied"
    );
    reject(
        &mut db,
        "quote_draft_submit",
        with(args.clone(), json!({"status":"active"})),
        "invalid_arguments",
    );
    reject(
        &mut db,
        "quote_draft_submit",
        with(args.clone(), json!({"actor":"human:local"})),
        "invalid_arguments",
    );
    reject(
        &mut db,
        "quote_draft_submit",
        with(
            args.clone(),
            json!({"quote":["actual_kg","21",[{"from":"21","rate":"9"}],"CNY","0","0","0",16,true]}),
        ),
        "invalid_arguments",
    );
    let result = invoke(&mut db, "quote_draft_submit", args);
    let query = json!({"channel":"示例货代|海运|美西","season":"peak","shipOn":"2026-05-01"});
    reject(&mut db, "quote_get", query.clone(), "quote_unavailable");
    let library = crate::rates::library(&db, &LocalKey, "2026-05-01".parse().unwrap()).unwrap();
    assert_eq!(library.entries.len(), 1);
    assert_eq!(library.entries[0].source.entered_by, "agent:a1");
    assert_eq!(library.entries[0].id, result["id"]);
    crate::rates::bind(&mut db, &human(), &LocalKey).unwrap();
    crate::rates::confirm(
        &mut db,
        &human(),
        &LocalKey,
        &serde_json::from_value(result).unwrap(),
    )
    .unwrap();
    assert_eq!(
        invoke(&mut db, "quote_get", query)["quote"]["data"]["bands"][0]["rate"],
        "9"
    );
}

#[test]
fn shared_delivery_rates_compare_the_last_success_for_each_channel_independently() {
    use crate::rates::{self, ImpactRequest};
    let mut db = db();
    let tx = db.transaction().unwrap();
    migrate_rates(&tx).unwrap();
    tx.commit().unwrap();
    rates::bind(&mut db, &human(), &LocalKey).unwrap();
    cost_parameters(&mut db);
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let evidence = product_evidence(&mut db, &id);
    let candidate = priced(&mut db, &lease, &evidence);
    let run = |db: &mut Connection, day: &str| {
        invoke(
            db,
            "cost_estimate",
            json!({"candidateId":candidate,"shipOn":day}),
        )["calculationId"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    db.execute_batch("UPDATE ops_params SET effective_to='2026-05-10' WHERE table_name='fba_fulfillment_fee' AND param_key='general/standard/off_peak_usd';
        UPDATE ops_params SET effective_to='2026-05-10' WHERE table_name='freight_quote' AND param_key LIKE 'sea/%';
        UPDATE ops_params SET effective_to='2026-05-09' WHERE table_name='freight_quote' AND param_key LIKE 'air/%';").unwrap();
    let original = run(&mut db, "2026-05-01");
    let incomplete = run(&mut db, "2026-05-09");
    assert_ne!(original, incomplete);
    // 只剩空派能参与 5 月 10 日的计算，不能用 5 月 9 日海运的配送费引用掩盖它。
    db.execute_batch("UPDATE ops_params SET effective_to='2026-07-01' WHERE table_name='freight_quote' AND param_key LIKE 'air/%';").unwrap();
    let draft = serde_json::from_value(
        json!({"effectiveFrom":"2026-05-10","effectiveTo":"2026-06-01",
        "detail":{"kind":"fulfillment","period":"offPeak","group":"general","tier":"standard",
            "bands":[{"max_lb":"20","low_usd":"3.90","regular_usd":"6.00","high_usd":"5"}]}}),
    )
    .unwrap();
    let source = rates::Source {
        name: "fba.txt".into(),
        tool: "text".into(),
        content: b"synthetic delivery".to_vec(),
        mapping: None,
    };
    let r = rates::submit(&mut db, &human(), source, vec![draft])
        .unwrap()
        .remove(0);
    rates::confirm(&mut db, &human(), &LocalKey, &r).unwrap();
    let request = ImpactRequest {
        rate_id: r.id,
        ship_on: "2026-05-10".into(),
    };
    let preview = rates::impact(&mut db, &request).unwrap();
    let item = &preview.items[0];
    assert_eq!(item.previous_id, original);
    assert_eq!(item.change.as_ref().unwrap().channel, "air");
    assert_eq!(
        rates::recalculate(&mut db, &human(), &request, &preview.token)
            .unwrap()
            .len(),
        1
    );
    assert!(rates::impact(&mut db, &request).unwrap().items.is_empty());
    // 5 月 10 日只有空派成功使用新配送费。海运恢复后应从其 5 月 9 日的旧价继续算。
    db.execute_batch("UPDATE ops_params SET effective_to='2026-07-01' WHERE table_name='freight_quote' AND param_key LIKE 'sea/%';").unwrap();
    let request = ImpactRequest {
        ship_on: "2026-05-11".into(),
        ..request
    };
    let resumed = rates::impact(&mut db, &request).unwrap();
    assert_eq!(resumed.items.len(), 1);
    assert_eq!(resumed.items[0].previous_id, incomplete);
    assert_eq!(resumed.items[0].change.as_ref().unwrap().channel, "sea");
    assert_eq!(
        rates::recalculate(&mut db, &human(), &request, &resumed.token)
            .unwrap()
            .len(),
        1
    );
    assert!(rates::impact(&mut db, &request).unwrap().items.is_empty());
}

#[test]
fn freight_updates_only_reprice_products_whose_last_estimate_used_that_route() {
    use crate::rates::{self, ImpactRequest, Source};
    let mut db = db();
    let tx = db.transaction().unwrap();
    migrate_rates(&tx).unwrap();
    tx.commit().unwrap();
    rates::bind(&mut db, &human(), &LocalKey).unwrap();
    cost_parameters(&mut db);
    db.execute_batch("UPDATE ops_params SET value=json_set(value,'$.channels',json('[\"demo|express|sea1\",\"sea\"]')) WHERE table_name='selection.costPlan';").unwrap();
    let publish = |db: &mut Connection, from: &str, to: &str, price: &str| {
        let draft=serde_json::from_value(json!({"effectiveFrom":from,"effectiveTo":to,
            "detail":{"kind":"freight","forwarder":"DEMO","contact":"","channel":"Express","destination":"SEA1","period":"both",
            "quote":{"billing":"actual_kg","minimum":"0","bands":[{"from":"0","rate":price}],"currency":"CNY","extra_flat":"0","extra_per_carton":"0","extra_rate":"0","transit_days":2,"tax_included":true}}})).unwrap();
        let source = Source {
            name: "rate.txt".into(),
            tool: "text".into(),
            content: price.as_bytes().to_vec(),
            mapping: None,
        };
        let r = rates::submit(db, &human(), source, vec![draft])
            .unwrap()
            .remove(0);
        rates::confirm(db, &human(), &LocalKey, &r).unwrap();
        r.id
    };
    publish(&mut db, "2026-05-01", "2026-05-09", "20");
    let run = |db: &mut Connection, ship: &str, cid: &str| {
        invoke(
            db,
            "cost_estimate",
            json!({"candidateId":cid,"shipOn":ship}),
        )["calculationId"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let mut candidates = Vec::new();
    for _ in 0..2 {
        let id = task(&mut db);
        let lease = claim(&mut db, &id);
        let eid = product_evidence(&mut db, &id);
        let cid = priced(&mut db, &lease, &eid);
        run(&mut db, "2026-05-01", &cid);
        candidates.push(cid);
    }
    // 第二个产品的最新记录只用海运，不应让更早的记录把它带回重算清单。
    db.execute_batch("UPDATE ops_params SET value=json_set(value,'$.channels',json('[\"sea\"]')) WHERE table_name='selection.costPlan';").unwrap();
    run(&mut db, "2026-05-01", &candidates[1]);
    db.execute_batch("UPDATE ops_params SET value=json_set(value,'$.channels',json('[\"demo|express|sea1\",\"sea\"]')) WHERE table_name='selection.costPlan';").unwrap();
    // 第一个产品仍在使用快递，但过期当天只能成功计算海运。补齐新价后应能与上次成功的快递价格比较。
    let incomplete = run(&mut db, "2026-05-09", &candidates[0]);
    let request = ImpactRequest {
        rate_id: publish(&mut db, "2026-05-10", "2026-06-01", "10"),
        ship_on: "2026-05-10".into(),
    };
    let preview = rates::impact(&mut db, &request).unwrap();
    assert_eq!(preview.items.len(), 1);
    let item = &preview.items[0];
    assert_ne!(item.previous_id, incomplete);
    assert_eq!(item.previous_on, "2026-05-01");
    let change = item.change.as_ref().unwrap();
    assert_eq!(change.channel, "demo|express|sea1");
    assert!(change.delta_usd.starts_with('-'));
    assert_eq!(item.previous_params.len(), 2);
    // 数值相同但原始证据的时间发生变化，必须重新预览。
    db.execute_batch("UPDATE ops_evidence SET fetched_at='2026-05-08T00:00:00.000Z'")
        .unwrap();
    assert!(rates::recalculate(&mut db, &human(), &request, &preview.token).is_err());
    let preview = rates::impact(&mut db, &request).unwrap();
    db.execute_batch("UPDATE ops_params SET value='6.50' WHERE table_name='exchange_rate' AND param_key='USD_CNY';").unwrap();
    assert!(rates::recalculate(&mut db, &human(), &request, &preview.token).is_err());
    assert_eq!(count(&db, "SELECT count(*) FROM ops_calculations"), 4);
    let preview = rates::impact(&mut db, &request).unwrap();
    assert_eq!(
        rates::recalculate(&mut db, &human(), &request, &preview.token)
            .unwrap()
            .len(),
        1
    );
    assert!(rates::impact(&mut db, &request).unwrap().items.is_empty());
}
