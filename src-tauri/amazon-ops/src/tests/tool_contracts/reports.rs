use super::*;

#[test]
fn incomplete_unsupported_or_unsourced_report_cannot_reach_review() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = priced(&mut db, &lease, &eid);
    let other = task(&mut db);
    let foreign = product_evidence(&mut db, &other);
    let mut args = with(
        lease.clone(),
        json!({"candidateId":cid,"section":"product",
        "analysis":"产品需要继续核实","evidenceIds":[eid],"checks":reasons()}),
    );
    reject(
        &mut db,
        "report_section_submit",
        args.clone(),
        "stage_invalid",
    );
    for to in ["shortlisted", "reporting"] {
        invoke(
            &mut db,
            "task_progress",
            with(lease.clone(), json!({"to":to})),
        );
    }
    for bad in [
        json!({"section":"approval"}),
        json!({"analysis":"毛利率 85%"}),
        json!({"analysis":"利润９元"}),
        json!({"evidenceIds":[]}),
        json!({"evidenceIds":[foreign]}),
        json!({"checks":{}}),
        json!({"analysis":" "}),
        json!({"score":99}),
    ] {
        assert!(call(
            &mut db,
            &writer(),
            "report_section_submit",
            with(args.clone(), bad)
        )
        .is_err());
    }
    assert!(suggestions::list(&db).unwrap().is_empty());
    invoke(&mut db, "report_section_submit", args.clone());
    args.as_object_mut().unwrap().remove("checks");
    let review = with(lease.clone(), json!({"to":"reviewing"}));
    reject(
        &mut db,
        "task_progress",
        review.clone(),
        "report_incomplete",
    );
    args["section"] = json!("cost");
    reject(
        &mut db,
        "report_section_submit",
        args.clone(),
        "calculation_missing",
    );
    super::cost::cost_parameters(&mut db);
    // 一条渠道缺旺季报价，不影响引用其他可用的试算。
    db.execute(
        "UPDATE ops_params SET status='voided' WHERE table_name='freight_quote' AND param_key='sea/peak'",
        [],
    ).unwrap();
    let calc = invoke(
        &mut db,
        "cost_estimate",
        json!({"candidateId":cid,"shipOn":"2026-05-01"}),
    );
    let cost_section = with(
        args.clone(),
        json!({"calculationIds":[calc["calculationId"]]}),
    );
    invoke(&mut db, "report_section_submit", cost_section.clone());
    for section in ["competition", "lifecycle", "ip", "reviews"] {
        args["section"] = json!(section);
        invoke(&mut db, "report_section_submit", args.clone());
    }
    // 旧数据中每个渠道都缺少费率的矩阵，也不能用来交审。
    let invalid = json!({"rows":[{"offPeak":{"error":{}},"peak":{"error":{}}}]});
    db.execute(
        "UPDATE ops_calculations SET output=?1",
        [invalid.to_string()],
    )
    .unwrap();
    reject(
        &mut db,
        "report_section_submit",
        cost_section,
        "calculation_missing",
    );
    reject(
        &mut db,
        "task_progress",
        review.clone(),
        "calculation_missing",
    );
    db.execute(
        "UPDATE ops_calculations SET output=?1",
        [calc["output"].to_string()],
    )
    .unwrap();
    db.execute("UPDATE ops_evidence SET deleted=1 WHERE uid=?1", [&eid])
        .unwrap();
    reject(&mut db, "task_progress", review.clone(), "evidence_missing");
    assert_eq!(tasks::get(&db, &id).unwrap().status, Stage::Reporting);
    db.execute("UPDATE ops_evidence SET deleted=0 WHERE uid=?1", [&eid])
        .unwrap();
    let result = invoke(&mut db, "task_progress", review);
    assert_eq!(result["stage"], "reviewing");
    assert!(result["leaseId"].is_null());
    let runs = tasks::list_runs(&db, &id).unwrap();
    assert_eq!(runs[0].outcome, "succeeded");
    assert_eq!(runs[0].quota_used, 2);
    let reports = invoke(
        &mut db,
        "data_query",
        json!({"kind":"reports","scope":{"candidateId":cid}}),
    );
    assert_eq!(reports["items"].as_array().unwrap().len(), 6);
    assert!(reports["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|item| item["draft"]["trust"] == "untrusted"
            && item["basis"]["evidence"][0] == eid
            && item["status"] == "pending"));
    reject(&mut db, "report_section_submit", args, "lease_invalid");
    reject(&mut db, "task_claim", json!({"taskId":id}), "no_task");
    action(&mut db, &id, Action::Rerun);
    let next = claim(&mut db, &id);
    for to in ["shortlisted", "reporting"] {
        invoke(
            &mut db,
            "task_progress",
            with(next.clone(), json!({"to":to})),
        );
    }
    reject(
        &mut db,
        "task_progress",
        with(next, json!({"to":"reviewing"})),
        "report_incomplete",
    );
}

#[test]
fn pending_risk_prevents_automatic_promotion_to_a_report() {
    use shortlist::P2Decision::*;
    for final_decision in [Exclude, ContinueWithConditions] {
        let mut db = db();
        let id = task(&mut db);
        let lease = claim(&mut db, &id);
        let eid = product_evidence(&mut db, &id);
        let cid = priced(&mut db, &lease, &eid);
        suggestions::create(
            &mut db,
            &agent(),
            NewSuggestion {
                task_id: Some(id.clone()),
                kind: tasks::P2_REVIEW_KIND.into(),
                params: json!({"candidateId":cid}),
                basis: Basis {
                    evidence: vec![eid.clone()],
                    calculations: vec![],
                },
            },
        )
        .unwrap();
        reject(
            &mut db,
            "task_progress",
            with(lease.clone(), json!({"to":"shortlisted"})),
            "human_review_required",
        );
        assert_eq!(tasks::get(&db, &id).unwrap().status, Stage::Screening);
        let pending = json!(shortlist::view(&db, &id, date("2026-05-01")).unwrap());
        assert_eq!(pending["legacyP2"][0]["candidateId"], cid);
        assert_eq!(pending["legacyP2"][0]["evidenceId"], eid);
        let decide = |db: &mut Connection, actor: &Actor, sid: &str, cid: &str, decision| {
            shortlist::decide_legacy_p2(
                db,
                actor,
                shortlist::P2DecisionInput {
                    risk_id: sid.to_owned(),
                    version: 1,
                    decision,
                    reason: "核对历史依据".into(),
                },
                cid,
            )
        };
        let sid = pending["legacyP2"][0]["id"].as_str().unwrap();
        assert!(decide(&mut db, &agent(), sid, &cid, Exclude).is_err());
        assert!(decide(&mut db, &human(), sid, "wrong", Exclude).is_err());
        // 已有归属的旧单不能改指同任务内另一候选。
        let other = invoke(
            &mut db,
            "candidates_submit",
            with(
                lease.clone(),
                json!({"items":[{"asin":"B0TEST0002","evidenceId":eid}]}),
            ),
        );
        let other_id = other["candidateIds"][0].as_str().unwrap();
        assert!(decide(&mut db, &human(), sid, other_id, Exclude).is_err());
        decide(&mut db, &human(), sid, &cid, NeedMoreInfo).unwrap();
        assert_eq!(tasks::board(&db).unwrap()[0].p2_pending, 1);
        assert!(shortlist::report_exclusions(&db, &id).is_err());
        assert!(decide(&mut db, &human(), sid, &cid, ContinueWithConditions).is_err());
        let next = shortlist::view(&db, &id, date("2026-05-01"))
            .unwrap()
            .legacy_p2
            .remove(0);
        decide(&mut db, &human(), &next.id, &cid, final_decision).unwrap();
        assert_eq!(tasks::board(&db).unwrap()[0].p2_pending, 0);
        if final_decision == Exclude {
            let excluded = shortlist::report_exclusions(&db, &id).unwrap();
            assert!(excluded.contains(&cid));
            assert!(!excluded.contains(other_id));
            let view = shortlist::view(&db, &id, date("2026-05-01")).unwrap();
            let row = view.rows.iter().find(|r| r.id == cid).unwrap();
            assert_eq!(row.rules.risk.status, "exclude");
            // 导入库中的终判被错误关联时，不得把另一商品排除或让任务放行。
            db.execute(
                "UPDATE ops_suggestions SET final_params=json_set(final_params,'$.candidateId',?1) WHERE uid=?2",
                [other_id, &next.id],
            ).unwrap();
            assert_eq!(tasks::board(&db).unwrap()[0].p2_pending, 1);
            let conflict = json!(shortlist::view(&db, &id, date("2026-05-01")).unwrap());
            assert_eq!(conflict["legacyP2"][0]["inconsistent"], true);
            assert!(conflict["legacyP2"][0]["candidateId"].is_null());
            assert!(shortlist::report_exclusions(&db, &id).is_err());
            continue;
        }
        invoke(
            &mut db,
            "price_1688_submit",
            with(
                lease.clone(),
                json!({"candidateId":other_id,"evidenceId":eid,
                "url":"https://detail.1688.com/offer/456.html","priceCny":"8.99","moq":10}),
            ),
        );
        invoke(
            &mut db,
            "task_progress",
            with(lease, json!({"to":"shortlisted"})),
        );
    }
}

#[test]
fn legacy_p2_keeps_the_human_assignment_when_original_fields_are_untyped() {
    for params in [
        json!({"candidateId":123}),
        json!({"candidateId":false,"code":42}),
        json!({"candidateId":"  ","code":true}),
        json!({"code":[]}),
    ] {
        let mut db = db();
        let id = task(&mut db);
        let lease = claim(&mut db, &id);
        let eid = product_evidence(&mut db, &id);
        let cid = priced(&mut db, &lease, &eid);
        suggestions::create(
            &mut db,
            &agent(),
            NewSuggestion {
                task_id: Some(id.clone()),
                kind: tasks::P2_REVIEW_KIND.into(),
                params,
                basis: Basis {
                    evidence: vec![eid],
                    calculations: vec![],
                },
            },
        )
        .unwrap();
        assert_eq!(tasks::board(&db).unwrap()[0].p2_pending, 1);
        let pending = shortlist::view(&db, &id, date("2026-05-01"))
            .unwrap()
            .legacy_p2
            .remove(0);
        assert_eq!(pending.candidate_id, None);
        assert_eq!(json!(pending)["inconsistent"], false);
        assert_eq!(pending.label, "未记录分类");
        shortlist::decide_legacy_p2(
            &mut db,
            &human(),
            shortlist::P2DecisionInput {
                risk_id: pending.id,
                version: pending.version,
                decision: shortlist::P2Decision::Exclude,
                reason: "人工核对原始依据后排除".into(),
            },
            &cid,
        )
        .unwrap();
        let view = shortlist::view(&db, &id, date("2026-05-01")).unwrap();
        assert_eq!(view.legacy_p2.len(), 1);
        assert_eq!(view.legacy_p2[0].candidate_id.as_ref(), Some(&cid));
        assert_eq!(view.rows[0].rules.risk.status, "exclude");
        assert!(shortlist::report_exclusions(&db, &id).is_err());
    }
}

#[test]
fn only_review_evidence_for_the_same_asin_can_support_a_report() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = priced(&mut db, &lease, &eid);
    let mut reviews = |asin| {
        evidence::record(
            &mut db,
            &agent(),
            NewEvidence {
                task_id: Some(id.clone()),
                source: "sellersprite".into(),
                tool: "asin_review_list".into(),
                arguments: json!({"marketplace":"US","asin":asin}),
                response: "一段外部评论".into(),
                device: "test-device".into(),
                quota_used: 1,
            },
        )
        .unwrap()
    };
    let matching = reviews("B0TEST0001");
    let other = reviews("B0TEST0002");
    let items = invoke(
        &mut db,
        "data_query",
        json!({"scope":{"candidateId":cid},"kind":"evidence"}),
    );
    let items = items["items"].as_array().unwrap();
    assert!(items
        .iter()
        .any(|e| e["evidenceId"] == matching && e["response"]["trust"] == "untrusted"));
    assert!(!items.iter().any(|e| e["evidenceId"] == other));
    for to in ["shortlisted", "reporting"] {
        invoke(
            &mut db,
            "task_progress",
            with(lease.clone(), json!({"to":to})),
        );
    }
    let args = with(
        lease,
        json!({"candidateId":cid,"section":"reviews","analysis":"待确认评价口径","evidenceIds":[matching]}),
    );
    reject(
        &mut db,
        "report_section_submit",
        with(args.clone(), json!({"evidenceIds":[other]})),
        "evidence_missing",
    );
    invoke(&mut db, "report_section_submit", args);
}
