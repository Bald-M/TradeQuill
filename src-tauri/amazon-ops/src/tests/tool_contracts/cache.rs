use super::*;

#[test]
fn cache_uses_the_effective_lifetime_exact_query_and_automatic_zero_cost_usage() {
    let mut db = db();
    let id = task(&mut db);
    let other = task(&mut db);
    let evidence_id = product_evidence(&mut db, &id);
    product_evidence(&mut db, &other);
    let args = json!({"taskId":id,"source":"keyword","value":"kitchen"});
    let hits = invoke(&mut db, "cache_lookup", args.clone());
    assert_eq!(hits["items"].as_array().unwrap().len(), 1);
    assert_eq!(hits["items"][0]["evidenceId"], evidence_id);
    assert_eq!(hits["items"][0]["response"]["trust"], "untrusted");
    assert_eq!(hits["items"][0]["requestedBy"], "agent:a1");
    let hit = invoke(
        &mut db,
        "cache_lookup",
        json!({"taskId":id,"source":"category","value":"aa:bb"}),
    );
    assert_eq!(hit["items"][0]["evidenceId"], evidence_id);
    let miss = invoke(
        &mut db,
        "cache_lookup",
        json!({"taskId":id,"source":"keyword","value":"kit"}),
    );
    assert_eq!(miss["items"], json!([]));
    let quota: (u32, u32) = db
        .query_row(
            "SELECT sum(quota_used),sum(cached) FROM ops_usage WHERE task_id=?1",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(quota, (2, 2));
    reject(
        &mut db,
        "cache_lookup",
        with(args.clone(), json!({"quotaUsed":99})),
        "invalid_arguments",
    );
    db.execute("UPDATE ops_evidence SET fetched_at=strftime('%Y-%m-%dT%H:%M:%SZ','now','-2 days') WHERE uid=?1",[&evidence_id]).unwrap();
    let mut limit = param(None, 1, "1", Status::Active);
    limit.table = "selection.cache".into();
    limit.key = "days".into();
    params::save(&mut db, &human(), limit).unwrap();
    assert_eq!(invoke(&mut db, "cache_lookup", args)["items"], json!([]));
}

#[test]
fn suspect_credentials_or_tampered_responses_never_reach_agents_or_business_logs() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = submit(&mut db, &lease, &eid);
    for note in [
        "Bearer example-test-token",
        "secret-key: example",
        "tq_mock_only_0123456789",
        "模型报错 sk-synthetic-only-example",
        "x-api-key: synthetic",
        r#"{"apiKey":"synthetic"}"#,
        r#"{"Authorization":"synthetic"}"#,
        "Authorization: Basic synthetic",
        "Authorization = synthetic",
        "Bearer abc",
    ] {
        let args = with(lease.clone(), json!({"note":note,"reason":"sourceError"}));
        reject(&mut db, "task_fail", args, "invalid_arguments");
        assert!(!format!("{:?}", audit::list(&db).unwrap()).contains(note));
    }
    db.execute(
        "UPDATE ops_evidence SET response='corrupted' WHERE uid=?1",
        [&eid],
    )
    .unwrap();
    reject(
        &mut db,
        "metrics_summary",
        json!({"scope":{"candidateId":cid},"metric":"price"}),
        "evidence_missing",
    );
    reject(
        &mut db,
        "data_query",
        json!({"scope":{"candidateId":cid},"kind":"evidence"}),
        "evidence_missing",
    );
    evidence::record(
        &mut db,
        &agent(),
        NewEvidence {
            task_id: Some(id.clone()),
            source: "sellersprite".into(),
            tool: "asin_detail".into(),
            arguments: json!({"marketplace":"US","asin":"B0TEST0001"}),
            response: "Bearer synthetic-key".into(),
            device: "test-device".into(),
            quota_used: 1,
        },
    )
    .unwrap();
    reject(
        &mut db,
        "cache_lookup",
        json!({"taskId":id,"source":"asin","value":"B0TEST0001"}),
        "evidence_missing",
    );
    let note = "Missing authorization，mask-holder 和 desk-organizer 的商品资料缺失";
    let result = invoke(
        &mut db,
        "task_fail",
        with(lease, json!({"note":note,"reason":"dataMissing"})),
    );
    assert_eq!(result["reason"], "dataMissing");
}

#[test]
fn source_headers_and_json_credentials_are_not_exposed_or_recorded_as_cache_hits() {
    for response in [
        r#"{"headers":{"X-API-Key":"synthetic"}}"#,
        r#"{"error":"authentication failed: sk-synthetic-only"}"#,
        r#"{"auth":{"access_token":"synthetic"}}"#,
        r#"{"auth":{"api\u004bey":"synthetic"}}"#,
        r#"{"error":"\u0073k-synthetic-example"}"#,
        r#"{"error":"upstream failed\nsk-synthetic-only"}"#,
        r#"{"errors":[{"message":"failed\tsk-synthetic-only"}]}"#,
        r#"{"message":"failed\nBearer abc"}"#,
        r#"{"errors":[{"authori\u007aation":"synthetic"}]}"#,
    ] {
        let mut db = db();
        let id = task(&mut db);
        evidence::record(
            &mut db,
            &agent(),
            NewEvidence {
                task_id: Some(id.clone()),
                source: "sellersprite".into(),
                tool: "asin_detail".into(),
                arguments: json!({"marketplace":"US","asin":"B0TEST0001"}),
                response: response.into(),
                device: "test-device".into(),
                quota_used: 0,
            },
        )
        .unwrap();
        reject(
            &mut db,
            "cache_lookup",
            json!({"taskId":id,"source":"asin","value":"B0TEST0001"}),
            "evidence_missing",
        );
        let hits: i64 = db
            .query_row("SELECT count(*) FROM ops_usage WHERE cached=1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(hits, 0);
    }
}

#[test]
fn ordinary_product_and_error_text_is_not_treated_as_an_authorization_header() {
    let mut db = db();
    let id = task(&mut db);
    let response = json!({"title":"Wedding ring bearer pillow", "message":"Missing authorization"})
        .to_string();
    evidence::record(
        &mut db,
        &agent(),
        NewEvidence {
            task_id: Some(id.clone()),
            source: "sellersprite".into(),
            tool: "asin_detail".into(),
            arguments: json!({"marketplace":"US","asin":"B0TEST0001"}),
            response: response.clone(),
            device: "test-device".into(),
            quota_used: 0,
        },
    )
    .unwrap();
    let result = invoke(
        &mut db,
        "cache_lookup",
        json!({"taskId":id,"source":"asin","value":"B0TEST0001"}),
    );
    assert_eq!(result["items"][0]["response"]["data"], response);
}

#[test]
fn source_query_accepts_only_typed_exact_requests_and_accounts_once_on_a_hit() {
    let mut db = db();
    let id = task(&mut db);
    let eid = product_evidence(&mut db, &id);
    let args = json!({"taskId":id,"tool":"asin_list",
        "arguments":{"categoryId":"aa:bb","keyword":"kitchen","marketplace":"US"}});
    let response = call(&mut db, &reader(), "source_query", args.clone()).unwrap();
    assert_eq!(response["evidenceId"], eid);
    assert_eq!(response["response"]["trust"], "untrusted");
    assert_eq!(response["quotaUsed"], 0);
    assert_eq!(response["cached"], true);
    let miss = with(
        args.clone(),
        json!({"arguments":{"marketplace":"US","keyword":"kitchen"}}),
    );
    reject(&mut db, "source_query", miss, "source_unavailable");
    for patch in [
        json!({"tool":"other"}),
        json!({"arguments":{"marketplace":"US","keyword":"kitchen","url":"https://invalid.example"}}),
        json!({"arguments":{"marketplace":"US","asin":"B0TEST0001"}}),
        json!({"arguments":{"marketplace":"US","keyword":" "}}),
        json!({"arguments":{"marketplace":"CA","keyword":"kitchen"}}),
        json!({"quotaUsed":10}),
    ] {
        reject(
            &mut db,
            "source_query",
            with(args.clone(), patch),
            "invalid_arguments",
        );
    }
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM ops_usage WHERE task_id=?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2);
}

#[test]
fn paid_misses_require_a_live_lease_and_canonical_asins() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let request = with(
        lease.clone(),
        json!({"tool":"asin_detail","arguments":{"marketplace":"US","asin":"b0test0001"}}),
    );
    reject(
        &mut db,
        "source_query",
        request.clone(),
        "source_unavailable",
    );
    reject(
        &mut db,
        "source_query",
        with(
            request.clone(),
            json!({"arguments":{"marketplace":"US","asins":["B0TEST0001","b0test0001"]}}),
        ),
        "invalid_arguments",
    );
    expire(&db, &lease);
    reject(&mut db, "source_query", request, "lease_invalid");
}

#[test]
fn quota_hold_releases_lease_instead_of_rolling_back_on_tool_error() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let mut input = param(None, 1, "0", Status::Active);
    input.table = "selection.playbook".into();
    input.key = "screening".into();
    input.content = Content::Json(
        json!({"goal":"缓存","steps":["查缓存"],"quotaBudget":0,"outputRequirements":"记录"}),
    );
    params::save(&mut db, &human(), input).unwrap();
    let request = with(
        lease.clone(),
        json!({"tool":"asin_list","arguments":{"marketplace":"US","keyword":"kitchen"}}),
    );
    reject(&mut db, "source_query", request, "quota_exhausted");
    assert_eq!(
        tasks::get(&db, &id).unwrap().exception,
        Some(ExceptionKind::QuotaExhausted)
    );
    reject(&mut db, "task_progress", lease, "lease_invalid");
}

#[test]
fn online_batch_records_once_then_reuses_exact_response_across_selection_tasks() {
    let mut db = db();
    let tool = TOOLS.iter().find(|t| t.name == "source_query").unwrap();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let args = json!({"tool":"asin_detail","arguments":{"marketplace":"US","asin":"b0test0001"}});
    let request = with(lease, args.clone());
    let raw = include_str!("../fixtures/source_detail.json");
    let first = tool
        .call_with_source(&mut db, &reader(), request.clone(), |conn, q| {
            assert!(conn.is_autocommit());
            assert_eq!(q.arguments["asins"], json!(["B0TEST0001"]));
            assert_eq!(q.estimate, 1);
            Ok(crate::tools::SourceReply {
                device: "test-device".into(),
                raw: raw.into(),
                units: 1,
            })
        })
        .unwrap();
    assert_eq!(first["cached"], false);
    assert_eq!(first["quotaUsed"], 1);
    assert_eq!(first["response"]["data"], raw);
    let again = invoke(&mut db, "source_query", request);
    assert_eq!(again["quotaUsed"], 0);
    assert_eq!(first["evidenceId"], again["evidenceId"]);
    let other = task(&mut db);
    let other_lease = claim(&mut db, &other);
    let reused = invoke(&mut db, "source_query", with(other_lease.clone(), args));
    assert_eq!(reused["cached"], true);
    assert_eq!(reused["quotaUsed"], 0);
    assert_ne!(first["evidenceId"], reused["evidenceId"]);
    assert_eq!(first["fetchedAt"], reused["fetchedAt"]);
    assert_eq!(reused["taskId"], other);
    assert_eq!(
        db.query_row("SELECT count(*) FROM ops_usage", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        3
    );
    submit(
        &mut db,
        &other_lease,
        reused["evidenceId"].as_str().unwrap(),
    );
}

#[test]
fn a_supplied_expired_lease_is_rejected_even_when_a_new_query_has_just_filled_the_cache() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let query = with(
        lease.clone(),
        json!({"tool":"asin_detail","arguments":{"marketplace":"US","asin":"B0TEST0001"}}),
    );
    let tool = TOOLS.iter().find(|t| t.name == "source_query").unwrap();
    let err = tool
        .call_with_source(&mut db, &reader(), query.clone(), |conn, _| {
            expire(conn, &lease);
            Ok(crate::tools::SourceReply {
                raw: include_str!("../fixtures/source_detail.json").into(),
                device: "test".into(),
                units: 1,
            })
        })
        .unwrap_err();
    assert_eq!(err.code, "lease_invalid");
    reject(&mut db, "source_query", query.clone(), "lease_invalid");
    let mut cached = query;
    cached.as_object_mut().unwrap().remove("leaseId");
    assert_eq!(invoke(&mut db, "source_query", cached)["quotaUsed"], 0);
    let summary: (u32, u32) = db
        .query_row(
            "SELECT sum(quota_used),sum(cached) FROM ops_usage",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(summary, (1, 1));
}

#[test]
fn late_receipts_belong_to_the_original_lease_even_after_the_same_agent_reclaims() {
    for rejected_body in [true, false] {
        let mut db = db();
        let id = task(&mut db);
        let lease = claim(&mut db, &id);
        let query = with(
            lease.clone(),
            json!({"tool":"asin_list","arguments":{"marketplace":"US","keyword":"kit"}}),
        );
        let tool = TOOLS.iter().find(|t| t.name == "source_query").unwrap();
        let mut next = Value::Null;
        let err = tool
            .call_with_source(&mut db, &reader(), query, |conn, req| {
                action(conn, &id, Action::Pause);
                action(conn, &id, Action::Resume);
                next = claim(conn, &id);
                if rejected_body {
                    req.record_rejected(conn, &reader(), 1)?;
                    return Err(ToolError::new("invalid_response", "拒绝正文"));
                }
                Ok(crate::tools::SourceReply {
                    raw: r#"{"items":[]}"#.into(),
                    device: "test".into(),
                    units: 1,
                })
            })
            .unwrap_err();
        assert_eq!(
            err.code,
            if rejected_body {
                "invalid_response"
            } else {
                "lease_invalid"
            }
        );
        action(&mut db, &id, Action::Pause);
        let run = |lease: &Value| tasks::get_run(&db, lease["leaseId"].as_str().unwrap()).unwrap();
        let before = run(&lease);
        assert_eq!((before.quota_used, run(&next).quota_used), (1, 0));
        assert_eq!(before.outcome, "failed");
        assert!(before.ended_at.is_some());
        let charged_to: String = db
            .query_row("SELECT run_id FROM ops_usage WHERE quota_used=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(charged_to, before.id);
    }
}

#[test]
fn a_network_miss_rejects_short_nodes_and_urls_or_multiline_search_terms() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    for arguments in [
        json!({"marketplace":"US","categoryId":"123"}),
        json!({"marketplace":"US","categoryId":"123::456"}),
        json!({"marketplace":"US","keyword":"https://example.org/test"}),
        json!({"marketplace":"US","keyword":"desk\nchair"}),
    ] {
        reject(
            &mut db,
            "source_query",
            with(
                lease.clone(),
                json!({"tool":"asin_list","arguments":arguments}),
            ),
            "invalid_arguments",
        );
    }
}
