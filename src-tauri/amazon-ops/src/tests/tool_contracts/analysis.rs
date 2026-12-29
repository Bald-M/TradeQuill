use super::*;

#[test]
fn queries_intersect_task_category_and_candidate_and_return_untrusted_text_with_sources() {
    let mut db = db();
    let id = category(&mut db, "示例类目");
    let other = category(&mut db, "其他类目");
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = submit(&mut db, &lease, &eid);
    let unrelated = product_evidence(&mut db, &other);
    let other_lease = claim(&mut db, &other);
    submit(&mut db, &other_lease, &unrelated);
    let calculation_id = params::record_calculation(
        &mut db,
        &Actor::Platform,
        Some(id.clone()),
        "cost.estimate",
        &json!({"candidateId":cid}),
        &calculation(Vec::new()),
    )
    .unwrap();
    let audit_before = audit::list(&db).unwrap().len();
    for scope in [
        json!({"taskId":id}),
        json!({"category":"示例类目"}),
        json!({"candidateId":cid}),
    ] {
        let mut query = |kind: &str| {
            call(
                &mut db,
                &reader(),
                "data_query",
                json!({"kind":kind,"scope":scope}),
            )
            .unwrap()
        };
        let snapshot = query("snapshots");
        assert_eq!(snapshot["items"].as_array().unwrap().len(), 1);
        assert_eq!(snapshot["items"][0]["candidateId"], cid);
        assert_eq!(snapshot["items"][0]["title"]["trust"], "untrusted");
        assert_eq!(snapshot["items"][0]["asin"], "B0TEST0001");
        let evidence = query("evidence");
        assert_eq!(evidence["items"].as_array().unwrap().len(), 1);
        assert_eq!(evidence["items"][0]["evidenceId"], eid);
        assert_eq!(evidence["items"][0]["response"]["trust"], "untrusted");
        assert!(evidence["items"][0]["response"]["data"]
            .as_str()
            .unwrap()
            .contains("确认订单"));
        let metrics = query("metrics");
        let metric = &metrics["items"][0];
        assert_eq!(metric["origin"]["evidenceId"], eid);
        assert_eq!(metric["origin"]["requestedBy"], "agent:a1");
        assert!(metric["origin"]["fetchedAt"].is_string());
        let costs = query("costs");
        assert_eq!(costs["items"][0]["calculationId"], calculation_id);
        assert_eq!(costs["items"][0]["output"], "10.10");
        assert_eq!(costs["items"][0]["calculatedBy"], "platform");
    }
    for kind in ["snapshots", "metrics", "evidence", "costs"] {
        let args = json!({"kind":kind,"scope":{"candidateId":cid,"taskId":other}});
        assert_eq!(invoke(&mut db, "data_query", args)["items"], json!([]));
        reject(
            &mut db,
            "data_query",
            json!({"kind":kind,"scope":{}}),
            "invalid_arguments",
        );
    }
    assert_eq!(audit::list(&db).unwrap().len(), audit_before);
}

#[test]
fn aggregate_decimal_mean_distribution_and_competition_rank_keep_all_underlying_references() {
    let mut db = db();
    let id = category(&mut db, "示例类目");
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    invoke(
        &mut db,
        "candidates_submit",
        with(
            lease,
            json!({"items":[
        {"asin":"B0TEST0001","evidenceId":eid},{"asin":"B0TEST0002","evidenceId":eid}]}),
        ),
    );
    let another = category(&mut db, "示例类目");
    let another_lease = claim(&mut db, &another);
    let eid2 = product_evidence(&mut db, &another);
    let cid = submit(&mut db, &another_lease, &eid2);
    let args = json!({"scope":{"category":"示例类目"},"metric":"price"});
    let result = call(&mut db, &reader(), "metrics_summary", args.clone()).unwrap();
    assert_eq!(result["calculatedBy"], "agent:a1");
    assert!(result["calculatedAt"].is_string());
    assert_eq!(result["tool"], "metrics_summary");
    assert_eq!(result["unit"], "USD");
    assert_eq!(result["count"], 3);
    assert_eq!(result["mean"], "12.93");
    assert_eq!(
        result["distribution"],
        json!([{"value":"12.39","count":2},{"value":"14.01","count":1}])
    );
    assert_eq!(result["ranking"][0]["value"], "14.01");
    assert_eq!(result["ranking"][0]["rank"], 1);
    assert_eq!(result["ranking"][1]["rank"], 2);
    assert_eq!(result["ranking"][2]["rank"], 2);
    let second = invoke(
        &mut db,
        "metrics_summary",
        with(args.clone(), json!({"page":2,"pageSize":1})),
    );
    assert_eq!(second["mean"], result["mean"]);
    assert_eq!(second["count"], 3);
    assert_eq!(second["ranking"], json!([result["ranking"][1]]));
    assert_eq!(second["distribution"], json!([result["distribution"][1]]));
    assert_eq!(second["hasMore"], true);
    assert_eq!(result["ranking"][0]["origin"]["evidenceId"], eid);
    assert!(result["ranking"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["origin"]["evidenceId"] == eid2));
    let one = invoke(
        &mut db,
        "metrics_summary",
        json!({"scope":{"candidateId":cid},"metric":"price"}),
    );
    assert_eq!(one["count"], 1);
    assert_eq!(one["mean"], "12.39");
    let empty = invoke(
        &mut db,
        "metrics_summary",
        json!({"scope":{"taskId":id},"metric":"absent"}),
    );
    assert_eq!(empty["count"], 0);
    assert!(empty["mean"].is_null());
    db.execute(
        "UPDATE ops_metrics SET unit='CNY' WHERE candidate_id=? AND name='price'",
        [&cid],
    )
    .unwrap();
    reject(&mut db, "metrics_summary", args.clone(), "unit_mismatch");
    db.execute("UPDATE ops_evidence SET deleted=1 WHERE uid=?", [&eid2])
        .unwrap();
    reject(&mut db, "metrics_summary", args, "evidence_missing");
    reject(
        &mut db,
        "metrics_summary",
        json!({"scope":{"taskId":id},"metric":"price","mean":99}),
        "invalid_arguments",
    );
}

#[test]
fn query_pagination_is_stable_and_does_not_leak_other_modules() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    submit(&mut db, &lease, &eid);
    let args = json!({"kind":"metrics","scope":{"taskId":id},"pageSize":1});
    let first = invoke(&mut db, "data_query", args.clone());
    let next = invoke(&mut db, "data_query", with(args.clone(), json!({"page":2})));
    assert_eq!(first["page"], 1);
    assert_eq!(first["hasMore"], true);
    assert_ne!(first["items"][0]["metricId"], next["items"][0]["metricId"]);
    for bad in [
        json!({"page":0}),
        json!({"pageSize":51}),
        json!({"kind":"customers"}),
    ] {
        reject(
            &mut db,
            "data_query",
            with(args.clone(), bad),
            "invalid_arguments",
        );
    }
    db.execute(
        "UPDATE ops_tasks SET module='competitor' WHERE uid=?",
        [&id],
    )
    .unwrap();
    assert_eq!(invoke(&mut db, "data_query", args)["items"], json!([]));
}

#[test]
fn rule_evaluation_has_no_model_numbers_and_only_uses_confirmed_versions() {
    let mut db = db();
    let task_id = task(&mut db);
    let lease = claim(&mut db, &task_id);
    let eid = product_evidence(&mut db, &task_id);
    let cid = submit(&mut db, &lease, &eid);
    let args = json!({"candidateId":cid,"rule":"market"});
    reject(&mut db, "rules_evaluate", args.clone(), "rules_unavailable");
    activate_rules(&mut db);
    let market = call(&mut db, &reader(), "rules_evaluate", args.clone()).unwrap();
    assert_eq!(market["calculatedBy"], "agent:a1");
    assert!(market["calculatedAt"].is_string());
    assert_eq!(market["tool"], "rules_evaluate");
    assert_eq!(market["output"]["tier"], "small");
    assert_eq!(market["output"]["targetMonthlyUnits"], "1050");
    assert_eq!(market["inputs"][0]["origin"]["evidenceId"], eid);
    assert!(market["breakdown"][0]["params"][0]["id"].is_string());
    assert_eq!(market["breakdown"][0]["params"][0]["version"], 1);
    let cpc = invoke(
        &mut db,
        "rules_evaluate",
        json!({"candidateId":cid,"rule":"cpc"}),
    );
    assert_eq!(cpc["output"]["multiple"], "6.1");
    assert_eq!(cpc["output"]["status"], "pass");
    reject(
        &mut db,
        "rules_evaluate",
        with(args.clone(), json!({"price":30})),
        "invalid_arguments",
    );
    reject(
        &mut db,
        "rules_evaluate",
        with(args.clone(), json!({"rule":"concentration"})),
        "evidence_missing",
    );
    db.execute(
        "UPDATE ops_params SET status='voided' WHERE param_key='top5_target_factor'",
        [],
    )
    .unwrap();
    reject(&mut db, "rules_evaluate", args, "rules_unavailable");
}

#[test]
fn snapshots_include_metrics_and_usage_only_follows_a_matching_evidence_link() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = priced(&mut db, &lease, &eid);
    let records = invoke(
        &mut db,
        "data_query",
        json!({"kind":"snapshots","scope":{"taskId":id}}),
    );
    assert!(records["items"][0]["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["origin"]["evidenceId"] == eid));
    let rows = call(
        &mut db,
        &reader(),
        "data_query",
        json!({"kind":"usage","scope":{"candidateId":cid}}),
    )
    .unwrap();
    assert_eq!(rows["items"].as_array().unwrap().len(), 2);
    assert!(rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["quotaUsed"] == 2 && e["usedBy"] == "agent:a1"));
    let query = json!({"kind":"usage","scope":{"candidateId":"missing"}});
    assert_eq!(invoke(&mut db, "data_query", query)["items"], json!([]));
}

#[test]
fn competition_rules_evaluate_the_three_separate_scopes_and_retail_risks() {
    let mut db = db();
    let id = task(&mut db);
    activate_rules(&mut db);
    let lease = claim(&mut db, &id);
    let e = evidence::record(
        &mut db,
        &agent(),
        NewEvidence {
            task_id: Some(id.clone()),
            source: "sellersprite".into(),
            tool: "asin_detail".into(),
            arguments: json!({"marketplace":"US","asin":"B0TEST0001"}),
            response: json!({"asin":"B0TEST0001","title":"合成样品",
                "listingTop3Units":300, "listingTop100Units":1000,
                "brandTop3Units":400, "brandTop100Units":1000,
                "sellerTop3Units":550, "sellerTop100Units":1000,
                "amazonRetailTop5":2,"amazonBasicsInHead":0,"vcInHead":1
            })
            .to_string(),
            device: "test".into(),
            quota_used: 1,
        },
    )
    .unwrap();
    let cid = submit(&mut db, &lease, &e);
    let args = json!({"candidateId":cid,"rule":"concentration"});
    let metrics = invoke(&mut db, "rules_evaluate", args);
    assert_eq!(
        metrics["output"],
        json!({"status":"review","listing":"0.3","brand":"0.4","seller":"0.55"})
    );
    assert_eq!(metrics["inputs"].as_array().unwrap().len(), 6);
    let retail = invoke(
        &mut db,
        "rules_evaluate",
        json!({"candidateId":cid,"rule":"amazonRetail"}),
    );
    assert_eq!(retail["output"]["status"], "exclude");
    assert_eq!(retail["inputs"][0]["origin"]["evidenceId"], e);
}

#[test]
fn replacing_product_metrics_and_prices_keeps_previous_sources_in_the_candidate_history() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let first = product_evidence(&mut db, &id);
    let cid = priced(&mut db, &lease, &first);
    let old_price = candidates::metric(&db, &cid, "purchase_price")
        .unwrap()
        .unwrap()
        .evidence_id
        .unwrap();
    let second = product_evidence(&mut db, &id);
    assert_eq!(submit(&mut db, &lease, &second), cid);
    let changed = invoke(
        &mut db,
        "price_1688_submit",
        with(
            lease.clone(),
            json!({
                "candidateId":cid,"evidenceId":second,"priceCny":"6.75","moq":10,
                "url":"https://detail.1688.com/offer/789.html"
            }),
        ),
    );
    let other = invoke(
        &mut db,
        "candidates_submit",
        with(
            lease,
            json!({
                "items":[{"asin":"B0TEST0002","evidenceId":second}]
            }),
        ),
    )["candidateIds"][0]
        .clone();
    for kind in ["evidence", "usage"] {
        let rows = invoke(
            &mut db,
            "data_query",
            json!({"kind":kind,"scope":{"candidateId":cid}}),
        );
        let ids = rows["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["evidenceId"].clone())
            .collect::<Vec<_>>();
        for source in [
            json!(first),
            json!(second),
            json!(old_price),
            changed["evidenceId"].clone(),
        ] {
            assert!(ids.contains(&source), "{kind} 缺少 {source}");
        }
        let peers = invoke(
            &mut db,
            "data_query",
            json!({"kind":kind,"scope":{"candidateId":other}}),
        );
        assert_eq!(peers["items"].as_array().unwrap().len(), 1);
        assert_eq!(peers["items"][0]["evidenceId"], second);
    }
}

#[test]
fn an_invalid_row_on_the_next_page_does_not_hide_valid_current_results() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let older = product_evidence(&mut db, &id);
    let newer = product_evidence(&mut db, &id);
    submit(&mut db, &lease, &newer);
    invoke(
        &mut db,
        "candidates_submit",
        with(
            lease,
            json!({
                "items":[{"asin":"B0TEST0002","evidenceId":older}]
            }),
        ),
    );
    db.execute(
        "UPDATE ops_evidence SET response='corrupt' WHERE uid=?1",
        [&older],
    )
    .unwrap();
    let n: u32 = db
        .query_row(
            "SELECT count(*) FROM ops_metrics WHERE evidence_id=?1",
            [&newer],
            |r| r.get(0),
        )
        .unwrap();
    for (kind, size) in [("evidence", 1), ("snapshots", 1), ("metrics", n)] {
        let args = json!({"kind":kind,"scope":{"taskId":id},"pageSize":size});
        let first = invoke(&mut db, "data_query", args.clone());
        assert_eq!(first["items"].as_array().unwrap().len(), size as usize);
        assert_eq!(first["hasMore"], true);
        reject(
            &mut db,
            "data_query",
            with(args, json!({"page":2})),
            "evidence_missing",
        );
    }
}
