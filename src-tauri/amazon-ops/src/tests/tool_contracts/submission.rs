use super::*;

#[test]
fn json_decimals_in_raw_source_evidence_are_preserved_without_float_conversion() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let response = r#"{"data":{"items":[{
        "asin":"B0TEST0001","title":"原始金额","price":12.345678901234567891,"rating":null
    }]}}"#;
    let eid = evidence::record(
        &mut db,
        &agent(),
        NewEvidence {
            task_id: Some(id),
            source: "sellersprite".into(),
            tool: "asin_detail".into(),
            arguments: json!({"marketplace":"US","asins":["B0TEST0001"]}),
            response: response.into(),
            device: "fixture".into(),
            quota_used: 0,
        },
    )
    .unwrap();
    let cid = submit(&mut db, &lease, &eid);
    let metrics = invoke(
        &mut db,
        "data_query",
        json!({"scope":{"candidateId":cid},"kind":"metrics"}),
    );
    assert_eq!(metrics["items"].as_array().unwrap().len(), 1);
    assert_eq!(metrics["items"][0]["value"], "12.345678901234567891");
    assert_eq!(metrics["items"][0]["origin"]["evidenceId"], eid);
}

#[test]
fn a_detail_response_for_a_different_requested_asin_does_not_authorize_submission() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let e = evidence::record(
        &mut db,
        &agent(),
        NewEvidence {
            task_id: Some(id),
            source: "sellersprite".into(),
            tool: "asin_detail".into(),
            arguments: json!({"marketplace":"US","asins":["B0TEST0002"]}),
            response: json!({"asin":"B0TEST0001","title":"错误的商品","price":"1"}).to_string(),
            device: "fixture".into(),
            quota_used: 0,
        },
    )
    .unwrap();
    let args = with(
        lease,
        json!({"items":[{"asin":"B0TEST0001","evidenceId":e}]}),
    );
    reject(&mut db, "candidates_submit", args, "evidence_missing");
}

#[test]
fn candidate_batch_rejects_invented_numbers_wrong_asin_and_foreign_evidence_atomically() {
    let mut db = db();
    let id = task(&mut db);
    let other = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let foreign = product_evidence(&mut db, &other);
    let valid = json!({"asin":"B0TEST0001","evidenceId":eid});
    let before = audit::list(&db).unwrap().len();
    for bad in [
        json!({"asin":"B0TEST0002","price":"1","evidenceId":eid}),
        json!({"asin":"B0TEST0002","evidenceId":foreign}),
        json!({"asin":"B0TEST0002"}),
        json!({"asin":"B0TEST0002","evidenceId":"missing"}),
        json!({"asin":"B0TEST0003","evidenceId":eid}),
        json!({"asin":"B0TEST9999","evidenceId":eid}),
        valid.clone(),
    ] {
        let args = with(lease.clone(), json!({"items":[valid,bad]}));
        assert!(call(&mut db, &writer(), "candidates_submit", args).is_err());
        assert!(candidates::list(&db, &id).unwrap().is_empty());
        assert_eq!(audit::list(&db).unwrap().len(), before);
    }
    let candidate_id = submit(&mut db, &lease, &eid);
    let candidate = candidates::list(&db, &id).unwrap().pop().unwrap();
    assert_eq!(candidate.id, candidate_id);
    assert_eq!(candidate.updated_by, "agent:a1");
    let price = candidate
        .metrics
        .iter()
        .find(|m| m.name == "price")
        .unwrap();
    assert_eq!((&*price.value, &*price.unit), ("12.39", "USD"));
    assert_eq!(price.evidence_id.as_ref(), Some(&eid));
    assert!(candidate
        .metrics
        .iter()
        .any(|m| m.name == "weight" && m.value == "120.5" && m.unit == "g"));
    assert_eq!(submit(&mut db, &lease, &eid), candidate_id);
    assert_eq!(
        tasks::board(&db)
            .unwrap()
            .iter()
            .find(|c| c.task.id == id)
            .unwrap()
            .candidates,
        1
    );
}

#[test]
fn purchase_quotes_keep_the_exact_tiers_the_source_and_a_typed_price_metric() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let candidate = submit(&mut db, &lease, &eid);
    let price = json!({"candidateId":candidate,"evidenceId":eid,
        "url":"https://detail.1688.com/offer/123456.html","priceCny":"8.25","moq":10,
        "tiers":[{"minQuantity":100,"priceCny":"7.99"}]});
    let args = with(lease.clone(), price);
    let next = with(lease.clone(), json!({"to":"shortlisted"}));
    reject(&mut db, "task_progress", next.clone(), "price_missing");
    for bad in [
        json!({"url":"https://detail.1688.com.evil.example/offer/123.html"}),
        json!({"url":"https://detail.1688.com/offer/123.html?auth=private"}),
        json!({"moq":0}),
        json!({"priceCny":"-5"}),
        json!({"priceCny":8.25}),
        json!({"tiers":[{"minQuantity":9,"priceCny":"7"}]}),
        json!({"evidenceId":"missing"}),
        json!({"candidateId":"missing"}),
    ] {
        assert!(call(
            &mut db,
            &writer(),
            "price_1688_submit",
            with(args.clone(), bad)
        )
        .is_err());
    }
    let result = invoke(&mut db, "price_1688_submit", args);
    let evidence = evidence::get(&db, result["evidenceId"].as_str().unwrap()).unwrap();
    assert_eq!(evidence.source, "1688");
    assert_eq!(evidence.requested_by, "agent:a1");
    let body: Value = serde_json::from_str(&evidence.response).unwrap();
    assert_eq!(body["tiers"][0]["priceCny"], "7.99");
    assert_eq!(body["moq"], 10);
    let row = candidates::list(&db, &id).unwrap().pop().unwrap();
    let purchase = row
        .metrics
        .iter()
        .find(|m| m.name == "purchase_price")
        .unwrap();
    assert_eq!(purchase.evidence_id.as_ref(), Some(&evidence.id));
    assert_eq!((&*purchase.value, &*purchase.unit), ("8.25", "CNY"));
    db.execute(
        "UPDATE ops_evidence SET response='altered' WHERE uid=?1",
        [&evidence.id],
    )
    .unwrap();
    reject(&mut db, "task_progress", next.clone(), "evidence_missing");
    db.execute(
        "UPDATE ops_evidence SET response=?1 WHERE uid=?2",
        [&evidence.response, &evidence.id],
    )
    .unwrap();
    assert_eq!(
        invoke(&mut db, "task_progress", next)["stage"],
        "shortlisted"
    );
    reject(
        &mut db,
        "price_1688_submit",
        with(
            lease,
            json!({
        "candidateId":candidate,"evidenceId":eid,"priceCny":"8","moq":10,
        "url":"https://detail.1688.com/offer/123456.html","tiers":[] }),
        ),
        "stage_invalid",
    );
}

#[test]
fn retries_do_not_create_extra_metrics_purchase_evidence_or_report_drafts() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = priced(&mut db, &lease, &eid);
    let rows = audit::list(&db).unwrap().len();
    assert_eq!(priced(&mut db, &lease, &eid), cid);
    assert_eq!(audit::list(&db).unwrap().len(), rows);
    for to in ["shortlisted", "reporting"] {
        invoke(
            &mut db,
            "task_progress",
            with(lease.clone(), json!({"to":to})),
        );
    }
    let args = with(
        lease,
        json!({"candidateId":cid,"section":"ip","analysis":"等待人工核查","evidenceIds":[eid]}),
    );
    let draft = invoke(&mut db, "report_section_submit", args.clone());
    assert_eq!(
        invoke(&mut db, "report_section_submit", args.clone()),
        draft
    );
    assert_eq!(suggestions::list(&db).unwrap().len(), 1);
    // 修改后又改回原文是一次新修订。不能把已被替换的旧稿作为这次提交的结果。
    invoke(
        &mut db,
        "report_section_submit",
        with(args.clone(), json!({"analysis":"新增核查安排"})),
    );
    let restored = invoke(&mut db, "report_section_submit", args.clone());
    assert_ne!(restored, draft);
    assert_eq!(invoke(&mut db, "report_section_submit", args), restored);
    assert_eq!(suggestions::list(&db).unwrap().len(), 3);
}

#[test]
fn changed_titles_refresh_candidate_metadata_once_and_keep_an_audit_trail() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let first = product_evidence(&mut db, &id);
    let cid = submit(&mut db, &lease, &first);
    let e = evidence::record(
        &mut db,
        &agent(),
        NewEvidence {
            task_id: Some(id.clone()),
            source: "sellersprite".into(),
            tool: "asin_detail".into(),
            arguments: json!({"marketplace":"US","asin":"B0TEST0001"}),
            response: json!({"asin":"B0TEST0001","title":"更新后的标题","price":"14.5"})
                .to_string(),
            device: "fixture".into(),
            quota_used: 0,
        },
    )
    .unwrap();
    for _ in 0..2 {
        assert_eq!(submit(&mut db, &lease, &e), cid);
    }
    let after = candidates::list(&db, &id).unwrap().pop().unwrap();
    assert_eq!(after.version, 2);
    assert_eq!(after.title, "更新后的标题");
    assert_eq!(after.updated_by, "agent:a1");
    let logs = audit::list(&db).unwrap();
    let change = logs
        .iter()
        .find(|l| l.entity_id == cid && l.action == "update")
        .unwrap();
    assert_eq!(
        change.detail.as_ref().unwrap()["after"]["title"],
        after.title
    );
}

// 回放美国站 MCP 的裁剪响应，替换标识、文案和经营数字。保留字段、单位和缺失值。
#[test]
fn recorded_list_uses_package_measurements_and_preserves_raw_evidence() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let raw = include_str!("../fixtures/source_list.json");
    let eid = evidence::record(
        &mut db,
        &agent(),
        NewEvidence {
            task_id: Some(id),
            source: "sellersprite".into(),
            tool: "asin_list".into(),
            arguments: json!({"marketplace":"US","keyword":"kitchen"}),
            response: raw.into(),
            device: "test".into(),
            quota_used: 1,
        },
    )
    .unwrap();
    let cid = submit(&mut db, &lease, &eid);
    let metric =
        |name: &str| {
            db.query_row(
        "SELECT value FROM ops_metrics WHERE candidate_id=?1 AND evidence_id=?2 AND name=?3",
        rusqlite::params![cid,eid,name],|r|r.get::<_,String>(0)).unwrap()
        };
    assert_eq!(metric("length"), "25.4");
    assert_eq!(metric("width"), "10.16");
    assert_eq!(metric("height"), "2.54");
    assert_eq!(metric("weight"), "226.796");
    assert_eq!(metric("representative_monthly_units"), "275");
    assert_eq!(evidence::get(&db, &eid).unwrap().response, raw);
}

#[test]
fn recorded_detail_does_not_turn_item_weight_or_variant_sales_into_packaged_metrics() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = evidence::record(
        &mut db,
        &agent(),
        NewEvidence {
            task_id: Some(id),
            source: "sellersprite".into(),
            tool: "asin_detail".into(),
            arguments: json!({"marketplace":"US","asins":["B0TEST0001"]}),
            response: include_str!("../fixtures/source_detail.json").into(),
            device: "test".into(),
            quota_used: 1,
        },
    )
    .unwrap();
    let cid = submit(&mut db, &lease, &eid);
    let names: Vec<String> = db
        .prepare("SELECT name FROM ops_metrics WHERE candidate_id=?1 ORDER BY name")
        .unwrap()
        .query_map([cid], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(names, ["bsr", "price", "rating"]);
}

#[test]
fn only_a_full_sorted_category_sample_can_supply_market_inputs() {
    let mut db = db();
    activate_rules(&mut db);
    let category_id = "123:456:789";
    let id = category(&mut db, category_id);
    let lease = claim(&mut db, &id);
    let registry = TOOLS.iter().find(|t| t.name == "source_query").unwrap();
    let request = with(
        lease.clone(),
        json!({"tool":"asin_list",
        "arguments":{"marketplace":"US","categoryId":category_id,"bestSellingVariant":true}}),
    );
    let rows = (1..=100)
        .map(|n| {
            json!({
                "asin":format!("B0TEST{n:04}"),"price":15,"title":"example","nodeIdPath":category_id,
                "monthlySales":101-n,"monthlySalesScope":"representative_variant"
            })
        })
        .collect::<Vec<_>>();
    let first = registry
        .call_with_source(&mut db, &writer(), request, |_, req| {
            assert_eq!(req.arguments["categoryIdExact"], true);
            assert_eq!(req.arguments["page"]["size"], 100);
            assert_eq!(req.arguments["orderField"], "total_units");
            Ok(crate::tools::SourceReply {
                raw: json!({"dataMode":"NEAR_30_DAYS","items":rows,"page":{"cursor":0,"size":100,"truncated":false}})
                    .to_string(),
                device: "sample".into(),
                units: 1,
            })
        })
        .unwrap();
    let cid = submit(&mut db, &lease, first["evidenceId"].as_str().unwrap());
    let metrics = invoke(
        &mut db,
        "data_query",
        json!({"scope":{"candidateId":cid},"kind":"metrics"}),
    );
    let values = metrics["items"].as_array().unwrap();
    assert!(values
        .iter()
        .any(|v| v["name"] == "top100_monthly_units" && v["value"] == "5050"));
    let result = invoke(
        &mut db,
        "rules_evaluate",
        json!({"candidateId":cid,"rule":"market"}),
    );
    assert_eq!(result["output"]["targetMonthlyUnits"], "100.8");
}

#[test]
fn mixed_missing_or_truncated_category_rows_do_not_supply_market_totals() {
    let rows = (1..=100)
        .map(|n| {
            json!({
                "asin":format!("B0TEST{n:04}"),"title":"test","price":12,"nodeIdPath":"123:456",
                "monthlySales":101-n,"monthlySalesScope":"representative_variant"
            })
        })
        .collect::<Vec<_>>();
    for case in [
        "other_task_category",
        "mixed",
        "duplicate",
        "scope",
        "truncated",
        "order",
        "missing",
        "mode",
    ] {
        let mut response = json!({"dataMode":"NEAR_30_DAYS","items":rows,"page":{"cursor":0,"size":100,"truncated":false}});
        match case {
            "other_task_category" => (),
            "mixed" => response["items"][5]["nodeIdPath"] = json!("123:999"),
            "duplicate" => response["items"][5]["asin"] = json!("B0TEST0004"),
            "scope" => response["items"][5]["monthlySalesScope"] = json!("parent"),
            "truncated" => response["page"]["truncated"] = json!(true),
            "order" => response["items"][5]["monthlySales"] = json!(99999),
            "missing" => {
                response["items"].as_array_mut().unwrap().pop();
            }
            "mode" => response["dataMode"] = json!("MONTH"),
            _ => unreachable!(),
        }
        let mut db = db();
        let task = category(
            &mut db,
            if case == "other_task_category" {
                "123:789"
            } else {
                "123:456"
            },
        );
        let lease = claim(&mut db, &task);
        let eid=evidence::record(&mut db,&agent(),NewEvidence{
            task_id:Some(task),source:"sellersprite".into(),tool:"asin_list".into(),
            arguments:json!({"marketplace":"US","categoryId":"123:456","categoryIdExact":true,"orderField":"total_units","bestSellingVariant":true,"desc":true,"page":{"size":100}}),
            response:response.to_string(),device:"sample".into(),quota_used:1
        }).unwrap();
        let cid = submit(&mut db, &lease, &eid);
        let rows:i64=db.query_row("SELECT count(*) FROM ops_metrics WHERE candidate_id=?1 AND name IN ('top100_monthly_units','rank5_monthly_units')",[cid],|r|r.get(0)).unwrap();
        assert_eq!(rows, 0, "{case}");
    }
}
