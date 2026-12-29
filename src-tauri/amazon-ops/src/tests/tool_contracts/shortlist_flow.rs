//! 从 Agent 的原始证据与采购摘录一路读到桌面简化表，避免两个入口各自约定字段。
use super::*;

fn read(db: &Connection, id: &str, when: &str) -> Value {
    json!(shortlist::view(db, id, date(when)).unwrap())
}

fn ready() -> (Connection, String, String) {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    let cid = priced(&mut db, &lease, &eid);
    activate_rules(&mut db);
    cost::cost_parameters(&mut db);
    (db, id, cid)
}

#[test]
fn shortlist_uses_the_same_cost_plan_and_both_seasonal_rates_without_writing_on_read() {
    let (db, id, _) = ready();
    let writes = db.total_changes();
    let view = read(&db, &id, "2026-05-01");
    let row = &view["rows"][0];
    assert_eq!(view["channels"], json!(["air", "sea"]));
    assert_eq!(
        row["product"]["offerUrl"],
        "https://detail.1688.com/offer/123.html"
    );
    let c = &row["cost"];
    assert_eq!(c["plannedSeason"], "offPeak");
    assert_eq!(c["channel"], "air");
    assert_eq!(c["dailySales"], "2");
    assert_eq!(
        c["offPeak"]["values"]["freight"],
        json!({"amount":"1.8","currency":"CNY","equivalent":{"amount":"0.2571428571428571428571428571","currency":"USD"}})
    );
    assert_eq!(c["peak"]["values"]["freight"]["amount"], "2.4");
    assert_eq!(c["offPeak"]["values"]["fulfillment"]["amount"], "4.2");
    assert_eq!(
        c["offPeak"]["values"]["fulfillment"]["equivalent"],
        json!({"amount":"29.4","currency":"CNY"})
    );
    assert_eq!(c["peak"]["values"]["fulfillment"]["amount"], "4.4");
    assert_eq!(c["offPeak"]["values"]["sizeTier"], "standard");
    assert_eq!(c["offPeak"]["values"]["cashTied"]["amount"], "839.2");
    assert_eq!(c["offPeak"]["values"]["duty"]["amount"], "0");
    assert_eq!(c["offPeak"]["values"]["months"][0]["month"], "2026-05");
    for name in ["landed", "storage", "purchaseCeiling"] {
        assert!(c["offPeak"]["values"][name]["amount"].is_string());
    }
    for name in ["roi", "grossMargin"] {
        assert!(c["peak"]["values"][name].is_string());
    }
    let lines = c["peak"]["lines"].as_array().unwrap();
    let refs = |key| {
        lines
            .iter()
            .flat_map(|l| l["params"].as_array().unwrap())
            .any(|p| p["key"] == key && p["version"] == 1)
    };
    assert!(refs("air/peak") && refs("US/B0TEST0001") && refs("general/standard/peak_usd"));
    assert!(!refs("air/off_peak"));
    assert_eq!(db.total_changes(), writes);
}

#[test]
fn invalid_channels_cannot_be_hidden_by_previewing_only_the_first_one() {
    let (mut db, task, candidate) = ready();
    for second in ["air", " sea", "sea "] {
        db.execute(
            "UPDATE ops_params SET value=json_set(value,'$.channels',json_array('air',?1))
             WHERE table_name='selection.costPlan' AND param_key='US/B0TEST0001'",
            [second],
        )
        .unwrap();

        let view = read(&db, &task, "2026-05-01");
        assert_eq!(view["channels"], json!([]));
        for season in ["offPeak", "peak"] {
            assert_eq!(view["rows"][0]["cost"][season]["status"], "unavailable");
        }
        reject(
            &mut db,
            "cost_estimate",
            json!({"candidateId":candidate, "shipOn":"2026-05-01"}),
            "cost_plan_unavailable",
        );
    }
}

#[test]
fn an_expired_season_does_not_hide_the_other_quote_or_fall_back_to_the_old_rate() {
    let (db, id, _) = ready();
    db.execute("UPDATE ops_params SET effective_to='2026-05-02' WHERE table_name='freight_quote' AND param_key='air/peak'",[]).unwrap();
    assert_eq!(
        read(&db, &id, "2026-05-01")["rows"][0]["cost"]["peak"]["status"],
        "ready"
    );
    let v = read(&db, &id, "2026-05-02");
    let c = &v["rows"][0]["cost"];
    assert_eq!(c["peak"]["status"], "expired");
    assert!(c["peak"]["values"].is_null());
    assert!(c["peak"]["message"]
        .as_str()
        .unwrap()
        .contains("2026-05-02"));
    assert_eq!(c["offPeak"]["values"]["freight"]["amount"], "1.8");
    db.execute("UPDATE ops_evidence SET deleted=1 WHERE source='1688'", [])
        .unwrap();
    let v = read(&db, &id, "2026-05-01");
    assert!(v["rows"][0]["product"]["offerUrl"].is_null());
    assert_eq!(v["rows"][0]["cost"]["offPeak"]["status"], "unavailable");
}

#[test]
fn micro_finance_uses_both_margins_and_a_separate_confirmed_investment_limit() {
    let (mut db, id, _) = ready();
    db.execute(
        "UPDATE ops_metrics SET value='24000' WHERE name='top100_monthly_units'",
        [],
    )
    .unwrap();
    assert_eq!(
        read(&db, &id, "2026-05-01")["rows"][0]["rules"]["finance"]["status"],
        "pending"
    );
    let mut input = param(None, 1, "0", Status::Active);
    input.table = "selection.microPlan".into();
    input.key = "US/B0TEST0001".into();
    input.content = Content::Json(
        json!({"netSalesUsd":"11","adCostUsd":"1","returnRate":"0.01",
        "lossPerReturnUsd":"1","paybackDays":"55","investmentCny":"18001"}),
    );
    params::save(&mut db, &human(), input).unwrap();
    let v = read(&db, &id, "2026-05-01");
    let finance = &v["rows"][0]["rules"]["finance"];
    assert_eq!(finance["status"], "review");
    assert_eq!(finance["details"]["investmentCny"], "18001");
    assert_eq!(finance["details"]["paybackDays"], "55");
    assert!(finance["details"]["workflowGross"].is_string());
    assert!(finance["details"]["breakEvenNet"].is_string());
    assert!(finance["lines"]
        .as_array()
        .unwrap()
        .iter()
        .any(|line| line["params"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["key"] == "micro_investment_review_above_cny")));
}

#[test]
fn agent_checks_and_risks_are_available_before_reporting_and_do_not_bypass_p2() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    activate_rules(&mut db);
    let args = with(
        lease.clone(),
        json!({"items":[{
            "asin":"B0TEST0001","evidenceId":eid,"checks":reasons(),
            "risks":[{"code":"liquid_paste_powder","note":"需核实包装内液体"}]
        }]}),
    );
    invoke(&mut db, "candidates_submit", args.clone());
    invoke(&mut db, "candidates_submit", args);
    priced(&mut db, &lease, &eid);
    let v = read(&db, &id, "2026-05-01");
    assert_eq!(v["rows"][0]["checks"].as_array().unwrap().len(), 6);
    assert_eq!(v["rows"][0]["risks"][0]["level"], "P2");
    assert_eq!(tasks::board(&db).unwrap()[0].p2_pending, 1);
    reject(
        &mut db,
        "task_progress",
        with(lease.clone(), json!({"to":"shortlisted"})),
        "human_review_required",
    );
    let risk_id = v["rows"][0]["risks"][0]["id"].as_str().unwrap();
    for (version, decision) in [
        (1, shortlist::P2Decision::NeedMoreInfo),
        (2, shortlist::P2Decision::ContinueWithConditions),
    ] {
        shortlist::decide_p2(
            &mut db,
            &human(),
            shortlist::P2DecisionInput {
                risk_id: risk_id.into(),
                version,
                decision,
                reason: "检查包装".into(),
            },
            date("2026-05-01"),
        )
        .unwrap();
        if version == 1 {
            reject(
                &mut db,
                "task_progress",
                with(lease.clone(), json!({"to":"shortlisted"})),
                "human_review_required",
            );
        }
    }
    for to in ["shortlisted", "reporting"] {
        invoke(
            &mut db,
            "task_progress",
            with(lease.clone(), json!({"to":to})),
        );
    }
}

#[test]
fn product_columns_show_only_the_matching_verified_item_and_no_remote_or_script_images() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = evidence::record(&mut db,&agent(),NewEvidence {
        task_id:Some(id.clone()), source:"sellersprite".into(), tool:"asin_list".into(),
        arguments:json!({"marketplace":"US","keyword":"mat"}), device:"qa".into(),quota_used:1,
        response:json!({"data":{"items":[
            {"asin":"B0TEST0002","title":"无关商品","titleZh":"无关商品","price":"9.9"},
            {"asin":"B0TEST0001","title":"mat","titleZh":"合成垫","titleEn":"Test Mat","category":"Kitchen",
            "image":"data:image/svg+xml;base64,PHN2Zz4=","notes":"可组合","price":"10"}
        ]}}).to_string(),
    }).unwrap();
    submit(&mut db, &lease, &eid);
    let v = read(&db, &id, "2026-05-01");
    let info = &v["rows"][0]["product"];
    assert_eq!(info["titleZh"], "合成垫");
    assert_eq!(info["titleEn"], "Test Mat");
    assert_eq!(info["category"], "Kitchen");
    assert_eq!(info["notes"], "可组合");
    assert!(info["image"].is_null());
    db.execute(
        "UPDATE ops_evidence SET response_hash='damaged' WHERE uid=?1",
        [eid],
    )
    .unwrap();
    let v = read(&db, &id, "2026-05-01");
    assert!(v["rows"][0]["product"]["titleZh"].is_null());
}

#[test]
fn wrong_risk_or_fabricated_decision_rolls_back_the_whole_agent_submission() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    let eid = product_evidence(&mut db, &id);
    activate_rules(&mut db);
    for (risk, code) in [
        (
            json!({"code":"unknown","note":"未核实"}),
            "risk_unavailable",
        ),
        (
            json!({"code":"ppe","note":"需核实","decision":"continueWithConditions"}),
            "invalid_arguments",
        ),
        (
            json!({"code":"ppe","note":"Bearer abcdefghijklmnopqrstuvwx"}),
            "invalid_arguments",
        ),
    ] {
        let args = with(
            lease.clone(),
            json!({"items":[{"asin":"B0TEST0001","evidenceId":eid,"checks":reasons(),"risks":[risk]}]}),
        );
        reject(&mut db, "candidates_submit", args, code);
        assert!(candidates::list(&db, &id).unwrap().is_empty());
        assert_eq!(count(&db, "SELECT count(*) FROM ops_candidate_checks"), 0);
        assert_eq!(tasks::board(&db).unwrap()[0].p2_pending, 0);
    }
}

#[test]
fn only_the_requested_channel_and_sales_scenario_change_without_rewriting_the_confirmed_plan() {
    let (db, id, _) = ready();
    let read_options = |channel: &str, daily_sales: &str| {
        shortlist::view_with_options(
            &db,
            &id,
            date("2026-05-01"),
            &shortlist::Options {
                channel: Some(channel.into()),
                daily_sales: Some(daily_sales.into()),
            },
        )
    };
    let sea = json!(read_options("sea", "3.5").unwrap());
    let cost = &sea["rows"][0]["cost"];
    assert_eq!(cost["channel"], "sea");
    assert_eq!(cost["dailySales"], "3.5");
    assert_eq!(cost["offPeak"]["values"]["cashTied"]["amount"], "1328.6");
    assert_eq!(cost["peak"]["values"]["freight"]["amount"], "1.4");
    assert_eq!(
        read(&db, &id, "2026-05-01")["rows"][0]["cost"]["dailySales"],
        "2"
    );
    let unsupported = json!(read_options("rail", "1").unwrap());
    assert_eq!(
        unsupported["rows"][0]["cost"]["peak"]["status"],
        "unavailable"
    );
    for invalid in ["", "0", "-1", "1e4", "1.0001", "1000000000", "0000000001"] {
        assert!(
            read_options("sea", invalid).is_err(),
            "unexpected valid sales: {invalid}"
        );
    }
}

#[test]
fn excluded_product_stays_visible_but_does_not_require_pricing_or_a_report() {
    for code in ["liquid_paste_powder", "baby", "electronics"] {
        let mut db = db();
        let id = task(&mut db);
        let lease = claim(&mut db, &id);
        activate_rules(&mut db);
        let evidence = product_evidence(&mut db, &id);
        let keep = priced(&mut db, &lease, &evidence);
        let dropped=invoke(&mut db,"candidates_submit",with(lease.clone(),json!({"items":[
            {"asin":"B0TEST0002","evidenceId":evidence,"risks":[{"code":code,"note":"核实产品要求"}]}
        ]})))["candidateIds"][0].as_str().unwrap().to_string();
        let view = shortlist::view(&db, &id, date("2026-05-01")).unwrap();
        let risk = &view.rows.iter().find(|r| r.id == dropped).unwrap().risks[0];
        if risk.level == Some("P2") {
            reject(
                &mut db,
                "task_progress",
                with(lease.clone(), json!({"to":"shortlisted"})),
                "human_review_required",
            );
            shortlist::decide_p2(
                &mut db,
                &human(),
                shortlist::P2DecisionInput {
                    risk_id: risk.id.clone(),
                    version: risk.version,
                    decision: shortlist::P2Decision::Exclude,
                    reason: "包装条件不符合".into(),
                },
                date("2026-05-01"),
            )
            .unwrap();
        }
        for to in ["shortlisted", "reporting"] {
            invoke(
                &mut db,
                "task_progress",
                with(lease.clone(), json!({"to":to})),
            );
        }
        let product = with(
            lease.clone(),
            json!({"candidateId":dropped,"section":"product","analysis":"核实包装","evidenceIds":[evidence],"checks":reasons()}),
        );
        reject(
            &mut db,
            "report_section_submit",
            product,
            "candidate_excluded",
        );
        cost::cost_parameters(&mut db);
        let calc = invoke(
            &mut db,
            "cost_estimate",
            json!({"candidateId":keep,"shipOn":"2026-05-01"}),
        );
        for section in [
            "product",
            "cost",
            "competition",
            "lifecycle",
            "ip",
            "reviews",
        ] {
            let mut args = with(
                lease.clone(),
                json!({"candidateId":keep,"section":section,"analysis":"核实包装","evidenceIds":[evidence]}),
            );
            match section {
                "product" => args["checks"] = reasons(),
                "cost" => args["calculationIds"] = json!([calc["calculationId"]]),
                _ => {}
            }
            invoke(&mut db, "report_section_submit", args);
        }
        invoke(
            &mut db,
            "task_progress",
            with(lease, json!({"to":"reviewing"})),
        );
        assert_eq!(
            shortlist::view(&db, &id, date("2026-05-01"))
                .unwrap()
                .rows
                .len(),
            2
        );
    }
}

#[test]
fn unavailable_rule_does_not_mask_other_gates_or_a_completed_p2_decision() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    activate_rules(&mut db);
    let evidence = product_evidence(&mut db, &id);
    invoke(
        &mut db,
        "candidates_submit",
        with(
            lease,
            json!({"items":[
                {"asin":"B0TEST0001","evidenceId":evidence,"risks":[{"code":"liquid_paste_powder","note":"核对运输要求"}]}
            ]}),
        ),
    );
    let as_of = date("2026-05-01");
    let risk = shortlist::view(&db, &id, as_of)
        .unwrap()
        .rows
        .remove(0)
        .risks
        .remove(0);
    shortlist::decide_p2(
        &mut db,
        &human(),
        shortlist::P2DecisionInput {
            risk_id: risk.id,
            version: risk.version,
            decision: shortlist::P2Decision::ContinueWithConditions,
            reason: "补齐说明".into(),
        },
        as_of,
    )
    .unwrap();
    db.execute(
        "UPDATE ops_params SET effective_to='2026-05-01' WHERE param_key='cpc_price_multiple'",
        [],
    )
    .unwrap();
    let v = shortlist::view(&db, &id, as_of).unwrap();
    assert_eq!(v.rules_unavailable.len(), 1);
    assert_eq!(v.rows[0].rules.market.status, "pass");
    assert_eq!(v.rows[0].rules.cpc.status, "unavailable");
    assert_eq!(v.rows[0].risks[0].decision, "continueWithConditions");
    // 同一候选另有一个已被新版本移出分级表的代码，不应抹去已知 P2 的终判。
    let cid = v.rows[0].id.clone();
    shortlist::flag_risk(
        &mut db,
        &agent(),
        shortlist::NewRisk {
            candidate_id: cid,
            evidence_id: evidence,
            code: "head_concentration".into(),
            note: None,
        },
        as_of,
    )
    .unwrap();
    db.execute("UPDATE ops_params SET value=json_set(value,'$.P3',json('[]')) WHERE param_key='risk_levels'",[]).unwrap();
    let row = shortlist::view(&db, &id, as_of).unwrap().rows.remove(0);
    let known = row
        .risks
        .iter()
        .find(|r| r.code == "liquid_paste_powder")
        .unwrap();
    assert_eq!(known.decision, "continueWithConditions");
    assert_eq!(known.status, Some("pass"));
    assert_eq!(known.decided_reason.as_deref(), Some("补齐说明"));
    assert_ne!(row.rules.risk.status, "pass");
    assert!(shortlist::report_exclusions(&db, &id).is_err());

    // 重新分为 P3 后，旧 P2 的理由只保留在审计中，不能充当当前规则的判定。
    db.execute("UPDATE ops_params SET value=json_set(value,'$.P2',json('[]'),'$.P3',json_array('liquid_paste_powder')) WHERE param_key='risk_levels'",[]).unwrap();
    let row = shortlist::view(&db, &id, as_of).unwrap().rows.remove(0);
    let reclassified = row
        .risks
        .iter()
        .find(|r| r.code == "liquid_paste_powder")
        .unwrap();
    assert_eq!(reclassified.level, Some("P3"));
    assert!(reclassified.decided_reason.is_none());
}

#[test]
fn missing_or_corrupted_sources_cannot_be_used_to_pass_gates() {
    let (db, id, _) = ready();
    db.execute(
        "UPDATE ops_evidence SET response_hash='broken' WHERE source='sellersprite'",
        [],
    )
    .unwrap();
    let v = read(&db, &id, "2026-05-01");
    let row = &v["rows"][0];
    assert!(row["metrics"]["price"].is_null());
    assert_eq!(row["rules"]["cpc"]["status"], "missing");
    assert_eq!(row["rules"]["market"]["status"], "missing");
    assert_eq!(row["cost"]["offPeak"]["status"], "unavailable");
    assert_eq!(row["metrics"]["purchase_price"]["value"], "7.99");
}

#[test]
fn risk_release_cannot_outlive_its_rule_or_a_later_risk_in_the_reporting_path() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    activate_rules(&mut db);
    let evidence = product_evidence(&mut db, &id);
    let cid = priced(&mut db, &lease, &evidence);
    let flag = |db: &mut Connection, code: &str| {
        invoke(
            db,
            "candidates_submit",
            with(
                lease.clone(),
                json!({"items":[{"asin":"B0TEST0001","evidenceId":evidence,"risks":[{"code":code,"note":"须核对适用范围"}]}]}),
            ),
        );
    };
    flag(&mut db, "baby");
    assert!(shortlist::report_exclusions(&db, &id).is_err());
    let as_of = date("2026-05-01");
    let key = shortlist::view(&db, &id, as_of).unwrap().rows[0]
        .rules
        .risk
        .review_key
        .clone();
    shortlist::override_rule(
        &mut db,
        &human(),
        shortlist::OverrideInput {
            candidate_id: cid,
            rule: "risk".into(),
            reason: "复核适用年龄".into(),
            review_key: key,
            owner_confirmed: true,
            accessory_confirmed: false,
        },
        as_of,
    )
    .unwrap();
    assert!(shortlist::report_exclusions(&db, &id).unwrap().is_empty());
    // 旧放行即使保留校验值，缺失 P0 负责人确认也必须在两处同时失效。
    db.execute_batch(
        "SAVEPOINT prior;
         UPDATE ops_rule_overrides SET released=json_remove(released, '$.ownerConfirmed')",
    )
    .unwrap();
    assert!(shortlist::report_exclusions(&db, &id).is_err());
    let row = shortlist::view(&db, &id, as_of).unwrap().rows.remove(0);
    assert!(row.rules.risk.override_.unwrap().stale);
    db.execute_batch("ROLLBACK TO prior; RELEASE prior")
        .unwrap();
    flag(&mut db, "electronics");
    assert!(shortlist::report_exclusions(&db, &id).is_err());
    let row = shortlist::view(&db, &id, as_of).unwrap().rows.remove(0);
    assert!(row.rules.risk.override_.unwrap().stale);
}

#[test]
fn only_an_eligible_candidate_missing_its_first_price_can_be_priced_after_shortlisting() {
    for stage in ["shortlisted", "reporting"] {
        let mut db = db();
        let id = task(&mut db);
        let lease = claim(&mut db, &id);
        activate_rules(&mut db);
        let eid = product_evidence(&mut db, &id);
        let first = priced(&mut db, &lease, &eid);
        let added = invoke(
            &mut db,
            "candidates_submit",
            with(
                lease.clone(),
                json!({"items":[{
                    "asin":"B0TEST0002", "evidenceId":eid, "risks":[{"code":"baby","note":"核对适用年龄"}]
                }]}),
            ),
        );
        let second = added["candidateIds"][0].as_str().unwrap();
        for to in ["shortlisted", "reporting"] {
            invoke(
                &mut db,
                "task_progress",
                with(lease.clone(), json!({"to":to})),
            );
            if to == stage {
                break;
            }
        }
        let price = |candidate: &str| {
            with(
                lease.clone(),
                json!({"candidateId":candidate,
            "evidenceId":eid, "url":"https://detail.1688.com/offer/234.html","priceCny":"6.99","moq":10}),
            )
        };
        reject(&mut db, "price_1688_submit", price(second), "stage_invalid");
        let day = date("2026-05-01");
        let row = shortlist::view(&db, &id, day)
            .unwrap()
            .rows
            .into_iter()
            .find(|r| r.id == second)
            .unwrap();
        shortlist::override_rule(
            &mut db,
            &human(),
            shortlist::OverrideInput {
                candidate_id: second.into(),
                rule: "risk".into(),
                reason: "负责人确认".into(),
                review_key: row.rules.risk.review_key,
                owner_confirmed: true,
                accessory_confirmed: false,
            },
            day,
        )
        .unwrap();
        let renewal = invoke(&mut db, "task_progress", lease.clone());
        assert!(renewal["playbook"]["allowedTools"]
            .as_array()
            .unwrap()
            .contains(&json!("price_1688_submit")));
        reject(&mut db, "price_1688_submit", price(&first), "stage_invalid");
        invoke(&mut db, "price_1688_submit", price(second));
        reject(&mut db, "price_1688_submit", price(second), "stage_invalid");
        assert_eq!(
            candidates::metric(&db, second, "purchase_price")
                .unwrap()
                .unwrap()
                .value,
            "6.99"
        );
        let renewal = invoke(&mut db, "task_progress", lease.clone());
        assert!(!renewal["playbook"]["allowedTools"]
            .as_array()
            .unwrap()
            .contains(&json!("price_1688_submit")));
        if stage == "shortlisted" {
            invoke(
                &mut db,
                "task_progress",
                with(lease, json!({"to":"reporting"})),
            );
        }
    }
}

#[test]
fn p1_release_requires_explicit_eligibility_and_records_it() {
    let (mut db, id, cid) = ready();
    let evidence_id = product_evidence(&mut db, &id);
    let day = date("2026-05-01");
    shortlist::flag_risk(
        &mut db,
        &agent(),
        shortlist::NewRisk {
            candidate_id: cid.clone(),
            evidence_id,
            code: "electronics".into(),
            note: None,
        },
        day,
    )
    .unwrap();
    let key = shortlist::view(&db, &id, day)
        .unwrap()
        .rows
        .remove(0)
        .rules
        .risk
        .review_key;
    let input = |accessory_confirmed| shortlist::OverrideInput {
        candidate_id: cid.clone(),
        rule: "risk".into(),
        reason: "已核对样品".into(),
        review_key: key.clone(),
        owner_confirmed: false,
        accessory_confirmed,
    };
    assert!(
        shortlist::override_rule(&mut db, &human(), input(false), day)
            .unwrap_err()
            .contains("不带电")
    );
    let allowed = shortlist::override_rule(&mut db, &human(), input(true), day).unwrap();
    assert_eq!(allowed.released["accessoryConfirmed"], true);
    assert!(shortlist::report_exclusions(&db, &id).unwrap().is_empty());
    assert_eq!(db.query_row("SELECT count(*) FROM ops_audit_log WHERE entity='ops_rule_overrides' AND json_extract(detail,'$.released.accessoryConfirmed')=1",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    db.execute(
        "UPDATE ops_rule_overrides SET released=json_remove(released,'$.accessoryConfirmed')",
        [],
    )
    .unwrap();
    assert!(shortlist::report_exclusions(&db, &id).is_err());
}

#[test]
fn unrelated_or_damaged_p2_decisions_never_clear_a_candidate() {
    let mut db = db();
    let id = task(&mut db);
    let lease = claim(&mut db, &id);
    activate_rules(&mut db);
    let eid = product_evidence(&mut db, &id);
    invoke(
        &mut db,
        "candidates_submit",
        with(
            lease,
            json!({"items":[
                {"asin":"B0TEST0001","evidenceId":eid,"risks":[{"code":"liquid_paste_powder","note":"待查"}]},
                {"asin":"B0TEST0002","evidenceId":eid,"risks":[{"code":"liquid_paste_powder","note":"待查"}]}
            ]}),
        ),
    );
    let day = date("2026-05-01");
    let rows = shortlist::view(&db, &id, day).unwrap().rows;
    for (i, row) in rows.iter().enumerate() {
        let risk = &row.risks[0];
        shortlist::decide_p2(
            &mut db,
            &human(),
            shortlist::P2DecisionInput {
                risk_id: risk.id.clone(),
                version: risk.version,
                decision: if i == 0 {
                    shortlist::P2Decision::Exclude
                } else {
                    shortlist::P2Decision::ContinueWithConditions
                },
                reason: "核实样品".into(),
            },
            day,
        )
        .unwrap();
    }
    assert!(shortlist::report_exclusions(&db, &id)
        .unwrap()
        .contains(&rows[0].id));
    for mutation in [
        "UPDATE ops_candidate_risks SET suggestion_id=(SELECT suggestion_id FROM ops_candidate_risks ORDER BY candidate_id DESC LIMIT 1)",
        "UPDATE ops_suggestions SET final_params=json_set(final_params,'$.code','ppe')",
        "UPDATE ops_suggestions SET basis=json_set(basis,'$.evidence',json('[]'))",
        "UPDATE ops_suggestions SET decided_by='agent:untrusted'",
    ]{
        db.execute_batch("SAVEPOINT wrong").unwrap();
        db.execute(mutation,[]).unwrap();
        assert!(shortlist::report_exclusions(&db,&id).is_err(),"{mutation}");
        assert!(tasks::board(&db).unwrap()[0].p2_pending>0);
        let view=shortlist::view(&db,&id,day).unwrap();
        assert!(view.rows.iter().any(|r|r.risks[0].decision=="undecided" && r.risks[0].decided_reason.is_none()));
        db.execute_batch("ROLLBACK TO wrong; RELEASE wrong").unwrap();
    }
}
