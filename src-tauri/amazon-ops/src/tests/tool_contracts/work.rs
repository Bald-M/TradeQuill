use super::*;

#[test]
fn priority_and_reassignment_immediately_revoke_an_active_run() {
    let mut db = db();
    let other = task(&mut db);
    let assigned = task(&mut db);
    action(
        &mut db,
        &assigned,
        Action::Assign {
            assignee: None,
            agent: Some("甲".into()),
        },
    );
    let first = invoke(&mut db, "task_claim", json!({}));
    assert_eq!(first["taskId"], assigned);
    action(
        &mut db,
        &assigned,
        Action::Assign {
            assignee: None,
            agent: Some("a2".into()),
        },
    );
    let next = Caller {
        id: "a2".into(),
        unique_name: None,
        can_submit: true,
    };
    let second = call(&mut db, &next, "task_claim", json!({})).unwrap();
    assert_eq!(second["taskId"], assigned);
    assert_ne!(first["leaseId"], second["leaseId"]);
    assert_eq!(invoke(&mut db, "task_claim", json!({}))["taskId"], other);
    assert_eq!(
        tasks::list_runs(&db, &assigned).unwrap()[0].outcome,
        "failed"
    );
}

#[test]
fn a_paused_and_resumed_or_rerun_task_never_revives_an_old_lease() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    action(&mut db, &id, Action::Pause);
    reject(&mut db, "task_claim", json!({}), "no_task");
    action(&mut db, &id, Action::Resume);
    reject(&mut db, "task_progress", lease.clone(), "lease_invalid");
    let fresh = claim(&mut db, &id);
    assert_ne!(lease, fresh);
    action(&mut db, &id, Action::Rerun);
    reject(&mut db, "task_progress", fresh, "lease_invalid");
    assert_eq!(tasks::get(&db, &id).unwrap().status, Stage::Pending);
    claim(&mut db, &id);
}

#[test]
fn progress_renews_the_lease_but_cannot_skip_stages_or_bypass_human_decisions() {
    let mut db = db();
    let id = task(&mut db);
    let mut args = claim(&mut db, &id);
    let renewed = invoke(&mut db, "task_progress", args.clone());
    assert_eq!(renewed["stage"], "screening");
    assert_eq!(renewed["leaseId"], args["leaseId"]);
    assert_eq!(tasks::list_runs(&db, &id).unwrap()[0].version, 2);
    for to in ["kept", "dropped", "reviewing", "reporting", "finalized"] {
        args["to"] = json!(to);
        assert!(call(&mut db, &writer(), "task_progress", args.clone()).is_err());
    }
    assert_eq!(tasks::get(&db, &id).unwrap().status, Stage::Screening);
    args["to"] = json!("pricing");
    reject(&mut db, "task_progress", args.clone(), "candidate_missing");
    expire(&db, &args);
    reject(&mut db, "task_progress", args.clone(), "lease_invalid");
    let next = claim(&mut db, &id);
    assert_ne!(next["leaseId"], args["leaseId"]);
    reject(&mut db, "task_progress", args, "lease_invalid");
}

#[test]
fn playbook_versions_effective_rules_and_quota_are_chosen_by_the_platform() {
    let mut db = db();
    let id = task(&mut db);
    let obsolete = params::save(&mut db, &human(), param(None, 1, "0.9", Status::Active)).unwrap();
    params::save(
        &mut db,
        &human(),
        param(Some(&obsolete.id), 2, "0.5", Status::Active),
    )
    .unwrap();
    let mut input = param(None, 1, "0", Status::Active);
    input.table = "selection.playbook".into();
    input.key = "screening".into();
    input.content = Content::Json(json!({"goal":"检查合成样本","steps":["rules_get"],
        "quotaBudget":3,"outputRequirements":"列出依据"}));
    let guide = params::save(&mut db, &human(), input).unwrap();
    let result = invoke(&mut db, "task_claim", json!({"taskId":id}));
    assert_eq!(result["playbook"]["id"], guide.id);
    assert_eq!(result["playbook"]["quotaBudget"], 3);
    let rules = invoke(&mut db, "rules_get", json!({}));
    assert_eq!(rules["rules"].as_array().unwrap().len(), 1);
    assert_eq!(rules["rules"][0]["version"], 2);
    assert_eq!(rules["rules"][0]["content"]["value"], "0.5");
    reject(
        &mut db,
        "rules_get",
        json!({"sql":"select"}),
        "invalid_arguments",
    );
}

#[test]
fn permissions_and_expired_leases_are_checked_for_the_entire_registry() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = submit(&mut db, &lease, &eid);
    let anonymous = Caller {
        id: "".into(),
        ..writer()
    };
    let other = Caller {
        id: "a2".into(),
        unique_name: None,
        ..writer()
    };
    let mut submissions = Vec::new();
    for tool in TOOLS {
        assert_eq!(
            tool.call(&mut db, &anonymous, json!({})).unwrap_err().code,
            "permission_denied",
            "{}",
            tool.name
        );
        let schema = (tool.input_schema)();
        assert_eq!(schema["additionalProperties"], false, "{}", tool.name);
        if tool.allowed(&reader()) {
            reject(
                &mut db,
                tool.name,
                json!({"leaseId":"spoofed","agentId":"a1"}),
                "invalid_arguments",
            );
            continue;
        }
        let args = with(
            lease.clone(),
            match tool.name {
                "candidates_submit" => json!({"items":[{"asin":"B0TEST0001","evidenceId":eid}]}),
                "price_1688_submit" => {
                    json!({"candidateId":cid,"evidenceId":eid,"url":"https://detail.1688.com/offer/123.html","moq":1,"priceCny":"2"})
                }
                "report_section_submit" => {
                    json!({"candidateId":cid,"section":"cost","analysis":"需核实","evidenceIds":[eid]})
                }
                "quote_draft_submit" => {
                    json!({"originalText":"合成报价","forwarder":"示例","contact":"",
                    "effectiveFrom":"2026-05-01","channel":"示例","destination":"美西","period":"both","quote":{}})
                }
                "task_progress" => json!({}),
                "task_fail" => json!({"reason":"sourceError","note":"数据源不可用"}),
                _ => panic!("uncovered submit tool {}", tool.name),
            },
        );
        assert_eq!(
            tool.call(&mut db, &reader(), args.clone())
                .unwrap_err()
                .code,
            "permission_denied",
            "{}",
            tool.name
        );
        assert_eq!(
            tool.call(&mut db, &other, args.clone()).unwrap_err().code,
            "lease_invalid",
            "{}",
            tool.name
        );
        submissions.push((tool.name, args));
    }
    assert_eq!(submissions.len(), 6);
    expire(&db, &lease);
    for (name, args) in submissions {
        reject(&mut db, name, args, "lease_invalid");
    }
    assert_eq!(tasks::get(&db, &id).unwrap().status, Stage::Screening);
    assert!(suggestions::list(&db).unwrap().is_empty());
}

#[test]
fn playbook_limits_tools_by_stage_and_identity_and_explains_the_next_transition() {
    let mut db = db();
    let id = task(&mut db);
    let result = invoke(&mut db, "task_claim", json!({}));
    let lease = json!({"taskId":id,"leaseId":result["leaseId"]});
    let tools = result["playbook"]["allowedTools"].as_array().unwrap();
    assert!(tools.contains(&json!("candidates_submit")));
    assert!(!tools.contains(&json!("report_section_submit")));
    assert_eq!(
        result["playbook"]["nextStages"],
        json!(["pricing", "shortlisted"])
    );
    let eid = product_evidence(&mut db, &id);
    priced(&mut db, &lease, &eid);
    for to in ["pricing", "shortlisted", "reporting"] {
        let r = invoke(
            &mut db,
            "task_progress",
            with(lease.clone(), json!({"to":to})),
        );
        let tools = r["playbook"]["allowedTools"].as_array().unwrap();
        assert!(!tools.contains(&json!("candidates_submit")));
        assert_eq!(
            tools.contains(&json!("report_section_submit")),
            to == "reporting"
        );
        assert_eq!(tools.contains(&json!("price_1688_submit")), to == "pricing");
    }
    let second = task(&mut db);
    let read = call(&mut db, &reader(), "task_claim", json!({"taskId":second})).unwrap();
    assert_eq!(read["playbook"]["nextStages"], json!([]));
    assert!(!read["playbook"]["allowedTools"]
        .as_array()
        .unwrap()
        .contains(&json!("task_progress")));
    let rules = invoke(&mut db, "rules_get", json!({}));
    assert_eq!(
        rules["reportTemplate"]["checks"].as_array().unwrap().len(),
        6
    );
    assert_eq!(
        rules["reportTemplate"]["prompts"]["ip"],
        "商标库结果和需要人工核查的专利。"
    );
}

#[test]
fn failed_instructions_roll_back_claim_and_prevent_implicit_downgrade() {
    let mut db = db();
    let id = task(&mut db);
    let mut input = param(None, 1, "0", Status::Active);
    input.table = "selection.playbook".into();
    input.key = "screening".into();
    input.content = Content::Json(json!({"goal":"初筛","steps":["写入"],
        "quotaBudget":0,"outputRequirements":"提交","allowedTools":["place_order"]}));
    params::save(&mut db, &human(), input).unwrap();
    reject(&mut db, "task_claim", json!({}), "playbook_unavailable");
    assert_eq!(tasks::get(&db, &id).unwrap().status, Stage::Pending);
    assert!(tasks::list_runs(&db, &id).unwrap().is_empty());
}

#[test]
fn a_platform_release_frees_the_task_without_an_exception_or_a_wait() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    submit(&mut db, &lease, &eid);
    invoke(
        &mut db,
        "task_progress",
        with(lease.clone(), json!({"to":"pricing"})),
    );
    let run = lease["leaseId"].as_str().unwrap();
    let other = Caller {
        id: "a2".into(),
        unique_name: None,
        ..writer()
    };
    // 编号不对或不是持有者，都不能结束这次领取。
    for (caller, run) in [(&writer(), "missing"), (&other, run)] {
        let error = tools::release(&mut db, caller, &id, run, "已停止").unwrap_err();
        assert_eq!(error.code, "lease_invalid");
    }
    invoke(&mut db, "task_progress", lease.clone());

    tools::release(&mut db, &writer(), &id, run, "负责人停止了内置 Agent").unwrap();
    let after = tasks::get(&db, &id).unwrap();
    assert_eq!(after.status, Stage::Pricing);
    assert_eq!((after.hold, after.exception), (None, None));
    let ended = tasks::list_runs(&db, &id).unwrap().remove(0);
    assert_eq!(ended.outcome, "failed");
    assert_eq!(ended.error.as_deref(), Some("负责人停止了内置 Agent"));
    assert_eq!(ended.runner, "agent:a1");
    reject(&mut db, "task_progress", lease.clone(), "lease_invalid");
    let error = tools::release(&mut db, &writer(), &id, run, "再停一次").unwrap_err();
    assert_eq!(error.code, "lease_invalid");

    // 不必等十五分钟，也不用先处理异常；已提交的候选还在。
    let next = call(&mut db, &other, "task_claim", json!({"taskId":id})).unwrap();
    assert_eq!(next["stage"], "pricing");
    assert_eq!(candidates::list(&db, &id).unwrap().len(), 1);
}

#[test]
fn an_expired_or_held_task_has_nothing_to_release() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let run = lease["leaseId"].as_str().unwrap();
    expire(&db, &lease);
    let error = tools::release(&mut db, &writer(), &id, run, "已停止").unwrap_err();
    assert_eq!(error.code, "lease_invalid");
    let lease = claim(&mut db, &id);
    let run = lease["leaseId"].as_str().unwrap();
    invoke(
        &mut db,
        "task_fail",
        with(
            lease.clone(),
            json!({"reason":"dataMissing","note":"没有样本"}),
        ),
    );
    let error = tools::release(&mut db, &writer(), &id, run, "已停止").unwrap_err();
    assert_eq!(error.code, "lease_invalid");
    let task = tasks::get(&db, &id).unwrap();
    assert_eq!(task.hold, Some(Hold::Exception));
    assert_eq!(task.hold_note.as_deref(), Some("没有样本"));
}

/// Agent 只提交待确认的数据。留砍、定款、放行、确认报价、改参数和下单只能由人操作；
/// 平台自己用的释放也不对 Agent 开放。新增工具时先确认不属于这几类，再改这份清单。
#[test]
fn agents_can_only_call_the_listed_tools() {
    let names: Vec<_> = TOOLS.iter().map(|tool| tool.name).collect();
    assert_eq!(
        names,
        [
            "task_claim",
            "rules_get",
            "rules_evaluate",
            "cache_lookup",
            "source_query",
            "cost_estimate",
            "replenish_simulate",
            "replenish_plan_get",
            "quote_get",
            "quote_draft_submit",
            "data_query",
            "metrics_summary",
            "candidates_submit",
            "price_1688_submit",
            "report_section_submit",
            "task_progress",
            "task_fail",
        ]
    );
}
