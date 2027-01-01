//! 报告版本、综合评分、评审、结论和定款（#68）。从 Agent 写完段落走到负责人定款。
use super::cost::LocalKey;
use super::*;
use crate::rates::OwnerStore;
use crate::replenish;
use crate::reports::{
    self, CompetitorInput, ConcludeInput, DimensionInput, FinalizeInput, ReportOptions,
    ReviewInput, ScoreInput, Verdict, VettingInput,
};

const CATEGORY: &str = "123:456";
const SHIP: &str = "2026-05-01";
/// 测试里的今天，正式入口由 IPC 传入本地日期。
const TODAY: &str = SHIP;
/// 空运淡季的单件利润用到的全部参数：选时段、装箱和日销方案、各项费率、汇率，以及财务假设。
const UNIT_COST_PARAMS: [&str; 15] = [
    "cost_rule/capital_monthly_rate",
    "cost_rule/fuel_rate",
    "cost_rule/high_price_above_usd",
    "cost_rule/low_price_below_usd",
    "cost_rule/season",
    "exchange_rate/USD_CNY",
    "fba_fulfillment_fee/general/standard/off_peak_usd",
    "fba_size/us",
    "freight_quote/air/off_peak",
    "inbound_placement/standard/optimized_usd",
    "low_inventory/standard_usd",
    "referral_rate/sample",
    "selection.costPlan/US/B0TEST0001",
    "selection.microPlan/US/B0TEST0001",
    "storage_monthly/standard",
];
/// 进入单件利润的六项冲击。销量冲击只进月利润。
const UNIT_SHOCKS: [&str; 6] = [
    "sensitivity_ad_change",
    "sensitivity_first_leg_change",
    "sensitivity_fx_change",
    "sensitivity_price_change",
    "sensitivity_purchase_change",
    "sensitivity_return_rate_pp",
];
const SECTIONS: [&str; 6] = [
    "product",
    "cost",
    "competition",
    "lifecycle",
    "ip",
    "reviews",
];

struct Case {
    db: Connection,
    task: String,
    lease: Value,
    evidence: String,
    candidates: [String; 2],
}

fn source(db: &mut Connection, task: &str, arguments: Value, response: Value) -> String {
    let input = NewEvidence {
        task_id: Some(task.into()),
        source: "sellersprite".into(),
        tool: "asin_list".into(),
        arguments,
        response: response.to_string(),
        device: "test-device".into(),
        quota_used: 1,
    };
    evidence::record(db, &agent(), input).unwrap()
}

fn configure(db: &mut Connection, table: &str, key: &str, value: Value) {
    let mut input = param(None, 1, "0", Status::Active);
    input.table = table.into();
    input.key = key.into();
    input.content = Content::Json(value);
    params::save(db, &human(), input).unwrap();
}

/// 参数按 `表/键` 另存一个新版本，生效期不变。
fn renew(case: &mut Case, name: &str, edit: impl FnOnce(&mut Content)) {
    let rule = params::list(&case.db)
        .unwrap()
        .into_iter()
        .find(|rule| format!("{}/{}", rule.table, rule.key) == name)
        .unwrap();
    let mut next = param(Some(&rule.id), rule.version + 1, "0", Status::Active);
    (next.table, next.key, next.content) = (rule.table, rule.key, rule.content);
    (next.effective_from, next.effective_to) = (rule.effective_from, rule.effective_to);
    edit(&mut next.content);
    params::save(&mut case.db, &human(), next).unwrap();
}

fn progress(db: &mut Connection, lease: &Value, to: &str) {
    invoke(db, "task_progress", with(lease.clone(), json!({"to":to})));
}

fn write_sections(db: &mut Connection, lease: &Value, candidate: &str, evidence: &str) {
    let trial = json!({"candidateId":candidate,"shipOn":SHIP});
    let trial = invoke(db, "cost_estimate", trial);
    for section in SECTIONS {
        let mut args = with(
            lease.clone(),
            json!({"candidateId":candidate,"section":section,
                "analysis":format!("{section} 段落的分析文字"),"evidenceIds":[evidence]}),
        );
        match section {
            "product" => args["checks"] = reasons(),
            "cost" => args["calculationIds"] = json!([trial["calculationId"]]),
            _ => {}
        }
        invoke(db, "report_section_submit", args);
    }
}

/// 两个数据齐全、门槛都通过的候选，报告段落已写完，等待提交评审。
fn drafted() -> Case {
    drafted_with(|_| {}, |_, _| {})
}

/// 只给第一件产品补充证据，方便核对同一份原文里另一件产品的数字不会串用。
fn drafted_with(
    product_fields: impl Fn(&mut Value),
    sample_fields: impl Fn(usize, &mut Value),
) -> Case {
    let mut db = test_database(true);
    activate_rules(&mut db);
    // 首批方案还要用补货参数，月仓储费要录到最后一批卖完。
    shortlist::load_default_rules(&mut db, &human(), date("2026-01-01")).unwrap();
    let mut fixture = cost::sample_parameters();
    for month in 7..=12 {
        fixture["storage_monthly"]["standard"]["per_ft3_usd"][format!("2026-{month:02}")] =
            json!("0.70");
    }
    cost::load_parameters(&mut db, &fixture, Some("2026-07-01"));
    let plan = fixture["selection.costPlan"]["US/B0TEST0001"].clone();
    configure(&mut db, "selection.costPlan", "US/B0TEST0002", plan);
    for asin in ["US/B0TEST0001", "US/B0TEST0002"] {
        let assumptions = json!({"netSalesUsd":"11","adCostUsd":"1","returnRate":"0.01",
            "lossPerReturnUsd":"1","paybackDays":"55","investmentCny":"15000"});
        configure(&mut db, "selection.microPlan", asin, assumptions);
    }
    // 给换版测试留出新一段费率的生效日期。
    db.execute(
        "UPDATE ops_params SET effective_to='2026-05-10'
         WHERE table_name='fba_fulfillment_fee' AND param_key='general/standard/off_peak_usd'",
        [],
    )
    .unwrap();
    let task = category(&mut db, CATEGORY);
    let lease = claim(&mut db, &task);
    let product = |asin: &str| {
        json!({"asin":asin,"title":format!("候选 {asin}"),"price":"12.39","monthlyUnits":800,
            "weightG":"120.5","lengthCm":"18","widthCm":"12","heightCm":"2","rating":"4.6","bsr":123,
            "coreKeywordCpcUsd":"0.61","listingTop3Units":3000,"listingTop100Units":10000,
            "brandTop3Units":3000,"brandTop100Units":10000,"sellerTop3Units":3000,
            "sellerTop100Units":10000,"amazonRetailTop5":0,"amazonBasicsInHead":0,"vcInHead":0})
    };
    let mut first = product("B0TEST0001");
    product_fields(&mut first);
    let evidence = source(
        &mut db,
        &task,
        json!({"marketplace":"US","keyword":"kitchen"}),
        json!({"items":[first, product("B0TEST0002")]}),
    );
    let rows: Vec<Value> = (1..=100)
        .map(|n| {
            let mut item = json!({"asin":format!("B0TEST{n:04}"),"title":format!("样本 {n}"),
                "price":format!("{}.5", 10 + n % 5),"nodeIdPath":CATEGORY,
                "monthlySales":1000 - 9 * (n - 1),"monthlySalesScope":"representative_variant"});
            sample_fields(n, &mut item);
            item
        })
        .collect();
    let sample = source(
        &mut db,
        &task,
        json!({"marketplace":"US","categoryId":CATEGORY,"categoryIdExact":true,
            "orderField":"total_units","desc":true,"bestSellingVariant":true,
            "page":{"size":100,"cursor":0}}),
        json!({"dataMode":"NEAR_30_DAYS","items":rows,
            "page":{"cursor":0,"size":100,"truncated":false}}),
    );
    let candidates = ["B0TEST0001", "B0TEST0002"].map(|asin| {
        let mut id = String::new();
        for eid in [&sample, &evidence] {
            let items = json!({"items":[{"asin":asin,"evidenceId":eid}]});
            let result = invoke(&mut db, "candidates_submit", with(lease.clone(), items));
            id = result["candidateIds"][0].as_str().unwrap().into();
        }
        let quote = json!({"candidateId":id,"evidenceId":evidence,"moq":10,"priceCny":"7.99",
            "url":"https://detail.1688.com/offer/123.html"});
        invoke(&mut db, "price_1688_submit", with(lease.clone(), quote));
        id
    });
    progress(&mut db, &lease, "shortlisted");
    progress(&mut db, &lease, "reporting");
    for candidate in &candidates {
        write_sections(&mut db, &lease, candidate, &evidence);
    }
    Case {
        db,
        task,
        lease,
        evidence,
        candidates,
    }
}

fn reviewing() -> Case {
    let mut case = drafted();
    progress(&mut case.db, &case.lease, "reviewing");
    case
}

/// 某个候选最新一版的编号和版本号。
fn latest(db: &Connection, candidate: &str) -> (String, i64) {
    db.query_row(
        "SELECT uid, report_no FROM ops_reports WHERE candidate_id=?1
         ORDER BY report_no DESC LIMIT 1",
        [candidate],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn view(db: &mut Connection, report: &str) -> Value {
    view_on(db, report, TODAY)
}

fn view_on(db: &mut Connection, report: &str, today: &str) -> Value {
    json!(reports::get(db, &LocalKey, report, date(today)).unwrap())
}

fn overview(case: &mut Case) -> Value {
    json!(reports::overview(&mut case.db, &LocalKey, &case.task, date(TODAY)).unwrap())
}

fn stage(db: &Connection, task: &str) -> Stage {
    tasks::get(db, task).unwrap().status
}

fn options(ship: &str) -> ReportOptions {
    ReportOptions {
        ship_on: date(ship),
        channel: None,
        daily_sales: None,
        peak_start_on: None,
    }
}

fn array(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap()
}

/// 内容里的全部数字，不论放在哪一段。
fn figures(content: &Value) -> Vec<&Value> {
    fn walk<'a>(value: &'a Value, found: &mut Vec<&'a Value>) {
        match value {
            Value::Object(fields) => {
                if fields.contains_key("key") && fields.contains_key("state") {
                    found.push(value);
                }
                fields.values().for_each(|value| walk(value, found));
            }
            Value::Array(items) => items.iter().for_each(|value| walk(value, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(content, &mut found);
    found
}

fn figure<'a>(content: &'a Value, key: &str) -> &'a Value {
    figures(content)
        .into_iter()
        .find(|figure| figure["key"] == key)
        .unwrap_or_else(|| panic!("missing figure {key}"))
}

/// 明细引用的全部参数版本，按「表/键」排列，相同的只列一次。
fn cited(lines: &Value) -> std::collections::BTreeMap<String, Value> {
    let params = array(lines).iter().flat_map(|line| array(&line["params"]));
    params
        .map(|param| {
            let text = |name: &str| param[name].as_str().unwrap();
            (format!("{}/{}", text("table"), text("key")), param.clone())
        })
        .collect()
}

/// 页面读到的编号，还没有时为空。
fn shown_id(value: &Value) -> Option<String> {
    value.as_str().map(String::from)
}

fn gate(view: &Value, code: &str) -> Value {
    let gates = array(&view["gates"]);
    gates.iter().find(|g| g["gate"] == code).unwrap().clone()
}

const STRONG: [&str; 6] = ["18", "13", "13", "17", "17", "9"];

fn scoring(report: &str, values: [&str; 6]) -> ScoreInput {
    let codes = [
        "market_top5",
        "demand_keywords",
        "competition_entry",
        "product_differentiation",
        "economics_cash",
        "execution_compliance",
    ];
    ScoreInput {
        report_id: report.into(),
        calculation_id: None,
        scores: codes
            .into_iter()
            .zip(values)
            .map(|(code, score)| DimensionInput {
                code: code.into(),
                score: score.into(),
                reason: "按报告数据判断".into(),
            })
            .collect(),
    }
}

/// 照页面现在显示的内容填好的结论输入，包括产品现有的结论。
fn verdict(db: &Connection, task: &str, report: &str, decision: Verdict) -> ConcludeInput {
    let shown = "SELECT max(d.uid) FROM ops_report_decisions d
         JOIN ops_reports r ON r.candidate_id = d.candidate_id WHERE r.uid=?1 AND d.deleted=0";
    ConcludeInput {
        report_id: report.into(),
        decision,
        reason: "按报告结论".into(),
        task_version: tasks::get(db, task).unwrap().version,
        decision_id: db.query_row(shown, [report], |r| r.get(0)).unwrap(),
        owner_confirmed: true,
    }
}

/// 给候选的最新版下结论。
fn conclude(case: &mut Case, index: usize, decision: Verdict) -> Result<(), reports::Error> {
    conclude_on(case, index, decision, TODAY)
}

fn conclude_on(
    case: &mut Case,
    index: usize,
    decision: Verdict,
    today: &str,
) -> Result<(), reports::Error> {
    let (report, _) = latest(&case.db, &case.candidates[index]);
    let input = verdict(&case.db, &case.task, &report, decision);
    reports::conclude(&mut case.db, &LocalKey, &human(), &input, date(today))
}

/// 各表的行数和版本合计，用来确认被拒绝的操作没有写入。
fn fingerprint(db: &Connection) -> Vec<(String, i64, i64)> {
    ops_tables(db)
        .into_iter()
        .map(|table| {
            let rows = count(db, &format!("SELECT count(*) FROM {table}"));
            let versions = format!("SELECT CAST(total(version) AS INTEGER) FROM {table}");
            let versions = count(db, &versions);
            (table, rows, versions)
        })
        .collect()
}

// ---------- AC1：六个部分，数字由平台给出 ----------

#[test]
fn entering_review_saves_one_report_per_open_candidate_in_the_same_transaction() {
    let mut case = drafted();
    let review = with(case.lease.clone(), json!({"to":"reviewing"}));
    let before = fingerprint(&case.db);
    // 第二份报告的审计写不进去时，阶段、报告和计算记录都要一起回滚。
    case.db
        .execute_batch(
            "CREATE TEMP TRIGGER second_report_fails BEFORE INSERT ON ops_audit_log
             WHEN NEW.entity='ops_reports' AND (SELECT count(*) FROM ops_reports) = 2
             BEGIN SELECT RAISE(ABORT,'forced'); END;",
        )
        .unwrap();
    reject(
        &mut case.db,
        "task_progress",
        review.clone(),
        "storage_unavailable",
    );
    assert_eq!(stage(&case.db, &case.task), Stage::Reporting);
    assert_eq!(fingerprint(&case.db), before);
    case.db
        .execute_batch("DROP TRIGGER second_report_fails;")
        .unwrap();

    invoke(&mut case.db, "task_progress", review);
    assert_eq!(stage(&case.db, &case.task), Stage::Reviewing);
    let overview = overview(&mut case);
    assert_eq!(overview["task"]["stage"], "reviewing");
    assert_eq!(overview["access"], "unbound");
    assert_eq!(array(&overview["candidates"]).len(), 2);
    for (index, row) in array(&overview["candidates"]).iter().enumerate() {
        assert_eq!(row["candidateId"], case.candidates[index]);
        assert_eq!(row["excluded"], false);
        assert_eq!(row["finalized"], false);
        assert!(row["decision"].is_null());
        assert_eq!(array(&row["versions"]).len(), 1);
        let version = &row["versions"][0];
        assert_eq!(version["reportNo"], 1);
        assert_eq!(version["origin"], "review");
        assert_eq!(version["shipOn"], SHIP);
        assert_eq!(version["createdBy"], "platform");
        assert_eq!(version["ratings"], 0);
        for empty in ["channel", "dailySales", "averageRating", "total", "band"] {
            assert!(version[empty].is_null(), "{empty}");
        }
        let report = view(&mut case.db, version["id"].as_str().unwrap());
        let sections = array(&report["content"]["sections"]);
        let codes: Vec<_> = sections
            .iter()
            .map(|s| s["code"].as_str().unwrap())
            .collect();
        assert_eq!(codes, SECTIONS);
        // 六项判断取自 Agent 在产品段落里写的理由。
        let checks = array(&report["content"]["checks"]);
        assert_eq!(checks.len(), 6);
        assert!(checks.iter().all(|check| check["passed"] == true
            && check["id"] == sections[0]["analysis"]["draftId"]
            && !check["reason"].as_str().unwrap().is_empty()));
        for section in sections {
            let analysis = &section["analysis"];
            assert_eq!(analysis["updatedBy"], "agent:a1");
            assert_eq!(analysis["evidenceIds"], json!([case.evidence]));
            assert!(analysis["draftId"].is_string());
            assert!(analysis["text"]
                .as_str()
                .unwrap()
                .contains("段落的分析文字"));
        }
        assert!(report["latest"] == true && report["stale"] == false);
        assert!(report["lockedReason"].is_null());
        assert!(report["content"]["gates"].is_null(), "门禁只在顶层返回一份");
    }
}

fn flag_liquid(case: &mut Case, index: usize) {
    let risk = shortlist::NewRisk {
        candidate_id: case.candidates[index].clone(),
        code: "liquid_paste_powder".into(),
        evidence_id: case.evidence.clone(),
        note: None,
    };
    shortlist::flag_risk(&mut case.db, &agent(), risk, date(SHIP)).unwrap();
}

/// 标记液体风险，并由人判定排除。
fn exclude(case: &mut Case, index: usize) {
    judge_liquid(case, index, shortlist::P2Decision::Exclude);
}

fn judge_liquid(case: &mut Case, index: usize, decision: shortlist::P2Decision) {
    flag_liquid(case, index);
    let risk_id: String = case
        .db
        .query_row(
            "SELECT uid FROM ops_candidate_risks
             WHERE code='liquid_paste_powder' AND candidate_id=?1",
            [&case.candidates[index]],
            |r| r.get(0),
        )
        .unwrap();
    let judged = shortlist::P2DecisionInput {
        risk_id,
        version: 1,
        decision,
        reason: "不做液体".into(),
    };
    shortlist::decide_p2(&mut case.db, &human(), judged, date(SHIP)).unwrap();
}

#[test]
fn excluded_candidates_get_no_report() {
    let mut case = drafted();
    exclude(&mut case, 1);
    progress(&mut case.db, &case.lease, "reviewing");
    assert_eq!(count(&case.db, "SELECT count(*) FROM ops_reports"), 1);
    latest(&case.db, &case.candidates[0]);
    let overview = overview(&mut case);
    assert_eq!(overview["candidates"][1]["excluded"], true);
    assert_eq!(overview["candidates"][1]["versions"], json!([]));
    let refused = reports::generate(&mut case.db, &human(), &case.candidates[1], &options(SHIP));
    assert_eq!(refused.unwrap_err().code, "OPS_REPORT_GENERATE_FAILED");
}

#[test]
fn every_number_opens_the_record_it_was_copied_from() {
    let mut case = reviewing();
    let candidate = case.candidates[0].clone();
    let (report, _) = latest(&case.db, &candidate);
    let content = view(&mut case.db, &report)["content"].clone();
    let trial = content["cost"]["calculationId"].as_str().unwrap();
    let trial = params::get_calculation(&case.db, trial).unwrap();
    assert_eq!(trial.kind, "cost.estimate");
    assert_eq!(
        trial.calculated_by, "agent:a1",
        "内容相同时引用 Agent 的试算，不另存"
    );
    let all = figures(&content);
    assert!(all.len() > 80, "{}", all.len());
    let mut keys = std::collections::BTreeSet::new();
    for figure in &all {
        let key = figure["key"].as_str().unwrap();
        assert!(keys.insert(key), "重复的键 {key}");
        let source = &figure["source"];
        if figure["state"] != "ready" {
            assert!(figure["value"].is_null() && source.is_null(), "{key}");
            assert!(!figure["reason"].as_str().unwrap().is_empty(), "{key}");
            continue;
        }
        assert!(figure["value"].is_string(), "{key}");
        match source["kind"].as_str().unwrap() {
            "metric" => {
                let metric = &source["metric"];
                assert_eq!(metric["value"], figure["value"], "{key}");
                let known = count(
                    &case.db,
                    &format!(
                        "SELECT count(*) FROM ops_metrics WHERE uid='{}' AND value='{}'",
                        metric["id"].as_str().unwrap(),
                        metric["value"].as_str().unwrap()
                    ),
                );
                assert_eq!(known, 1, "{key}");
            }
            "calculation" => {
                let id = source["calculationId"].as_str().unwrap();
                params::get_calculation(&case.db, id).unwrap();
            }
            "evidence" => {
                evidence::get(&case.db, source["evidenceId"].as_str().unwrap()).unwrap();
            }
            "rule" => {
                let rule = source["rule"].as_str().unwrap();
                assert!(content["rules"][rule].is_object(), "{key}");
            }
            other => panic!("{other}"),
        }
    }
    // 两季成本与试算输出逐项一致。
    for (index, row) in array(&content["cost"]["rows"]).iter().enumerate() {
        for season in ["offPeak", "peak"] {
            let output = &trial.output["rows"][index][season];
            let shown = array(&row[season]["figures"]);
            assert_eq!(shown.len(), 17);
            for figure in shown {
                let key = figure["key"].as_str().unwrap();
                let expected = match key.rsplit('.').next().unwrap() {
                    "freight" => &output["freight"]["perUnit"],
                    field @ ("transitDays" | "arrivalOn") => &output["freight"][field],
                    field => &output[field],
                };
                let expected = match expected {
                    Value::Object(money) => {
                        assert_eq!(figure["unit"], money["currency"], "{key}");
                        money["amount"].clone()
                    }
                    Value::Number(days) => json!(days.to_string()),
                    other => other.clone(),
                };
                assert_eq!(figure["value"], expected, "{key}");
            }
            assert!(!array(&row[season]["lines"]).is_empty());
        }
    }
    // 三档情景与市场门槛一致，压力后的利润来自同一条计算记录。
    let scenarios = &content["scenarios"];
    let record = scenarios["calculationId"].as_str().unwrap();
    let record = params::get_calculation(&case.db, record).unwrap();
    assert_eq!(record.kind, "selection.scenarios");
    for (index, (code, factor)) in [
        ("conservative", "scenario_conservative_factor"),
        ("target", "top5_target_factor"),
        ("upside", "scenario_upside_factor"),
    ]
    .into_iter()
    .enumerate()
    {
        let units = figure(&content, &format!("scenario.{code}.units"));
        assert_eq!(
            units["value"],
            content["rules"]["market"]["details"]["scenarios"][code]
        );
        for (side, own, other) in [("base", "基准", "压力"), ("stressed", "压力", "基准")] {
            for field in ["unitProfit", "netMargin", "monthlyProfit"] {
                let shown = figure(&content, &format!("scenario.{code}.{side}.{field}"));
                let expected = &record.output["rows"][index][side][field];
                assert_eq!(&shown["value"], expected, "{code} {side} {field}");
                // 单件成本取自哪次试算、用到哪些参数，每个数字和计算记录都能单独说明。
                assert_eq!(
                    shown["source"]["costCalculationId"],
                    content["cost"]["calculationId"]
                );
                let monthly = field == "monthlyProfit";
                let mut used: Vec<_> = UNIT_COST_PARAMS.map(String::from).into();
                if side == "stressed" {
                    used.extend(UNIT_SHOCKS.map(|key| format!("screen_rule/{key}")));
                }
                if monthly {
                    used.push(format!("screen_rule/{factor}"));
                }
                if monthly && side == "stressed" {
                    used.push("screen_rule/sensitivity_volume_change".into());
                }
                used.sort_unstable();
                let cited = cited(&shown["source"]["lines"]);
                let names: Vec<_> = cited.keys().cloned().collect();
                assert_eq!(names, used, "{code} {side} {field}");
                for (name, param) in cited {
                    assert!(array(&record.param_refs).contains(&param), "{name}");
                }
                // 明细只列这一侧的算式和共用的财务假设。
                let items: Vec<_> = array(&shown["source"]["lines"])
                    .iter()
                    .map(|line| line["item"].as_str().unwrap())
                    .collect();
                assert!(items.iter().any(|item| item.contains(own)));
                assert!(items.iter().any(|item| item.starts_with("财务假设：")));
                assert!(!items.iter().any(|item| item.contains(other)), "{items:?}");
            }
        }
        let output = &record.output["rows"][index];
        assert_ne!(
            output["base"]["unitProfit"],
            output["stressed"]["unitProfit"]
        );
    }
    let shocks: Vec<_> = array(&scenarios["shocks"])
        .iter()
        .map(|f| {
            (
                f["label"].as_str().unwrap(),
                f["value"].as_str().unwrap(),
                f["unit"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        shocks,
        [
            ("售价", "-0.05", "比例"),
            ("广告", "0.2", "比例"),
            ("退货率", "2", "个百分点"),
            ("头程", "0.2", "比例"),
            ("采购", "0.1", "比例"),
            ("汇率", "-0.03", "比例"),
            ("销量", "-0.3", "比例"),
        ]
    );
    // 样本价格和竞品来自 Top100 证据。
    assert_eq!(figure(&content, "sample.prices.min")["value"], "10.5");
    assert_eq!(figure(&content, "sample.prices.median")["value"], "12.5");
    assert_eq!(figure(&content, "sample.prices.max")["value"], "14.5");
    let ranks: Vec<_> = array(&content["sample"]["competitors"])
        .iter()
        .map(|c| (c["tier"].as_str().unwrap(), c["rank"].as_i64().unwrap()))
        .collect();
    assert_eq!(
        ranks,
        [
            ("head", 1),
            ("head", 2),
            ("head", 5),
            ("mid", 20),
            ("mid", 30),
            ("tail", 70),
            ("tail", 90)
        ]
    );
    assert_eq!(figure(&content, "sample.5.monthlySales")["value"], "964");
}

#[test]
fn data_without_a_source_is_missing_instead_of_zero() {
    let mut case = reviewing();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    let content = view(&mut case.db, &report)["content"].clone();
    for key in [
        "competition.searchVolume",
        "competition.keywordConcentration",
        "competition.searchResults",
        "cost.searchPriceRange",
        "lifecycle.type",
        "lifecycle.latestShipOn",
    ] {
        let shown = figure(&content, key);
        assert_eq!(shown["state"], "missing", "{key}");
        assert!(shown["value"].is_null(), "{key}");
    }
    let notices = &content["sections"][4]["notices"];
    assert!(notices[0].as_str().unwrap().contains("USPTO"));
    // 内容里不带数据源原文、查询参数和计算输入。
    let text = content.to_string();
    for raw in [
        "\"response\"",
        "\"arguments\"",
        "nodeIdPath",
        "\"metrics\":[",
    ] {
        assert!(!text.contains(raw), "{raw}");
    }
}

// ---------- AC2：综合评分、最低分与门禁 ----------

#[test]
fn scores_are_totalled_by_the_platform_and_never_offset_a_failed_gate() {
    let mut case = reviewing();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    let unscored = view(&mut case.db, &report);
    assert!(unscored["score"].is_null() && unscored["conclusion"].is_null());
    assert_eq!(gate(&unscored, "G8")["status"], "pending");
    assert_eq!(gate(&unscored, "G9")["status"], "notStarted");
    let limits: Vec<_> = array(&unscored["dimensions"])
        .iter()
        .map(|d| {
            (
                d["label"].as_str().unwrap(),
                d["max"].as_str().unwrap(),
                d["min"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        limits,
        [
            ("市场与 Top5", "20", "12"),
            ("需求与关键词", "15", "10"),
            ("竞争与进入", "15", "10"),
            ("产品与差异化", "20", "12"),
            ("经济性与现金流", "20", "12"),
            ("执行与合规", "10", "7"),
        ]
    );
    for code in ["G1", "G2", "G3", "G4", "G5", "G6", "G7"] {
        let gate = gate(&unscored, code);
        assert_eq!(gate["status"], "pass", "{code} {}", gate["reasons"]);
    }

    let mut missing = scoring(&report, STRONG);
    missing.scores.pop();
    let mut twice = scoring(&report, STRONG);
    twice.scores[1].code = "market_top5".into();
    let mut silent = scoring(&report, STRONG);
    silent.scores[0].reason = " ".into();
    let before = fingerprint(&case.db);
    let out_of_range = |first| scoring(&report, [first, "13", "13", "17", "17", "9"]);
    for (bad, field) in [
        (missing, None),
        (twice, None),
        (silent, Some("market_top5-reason")),
        (out_of_range("20.5"), Some("market_top5-score")),
        (out_of_range("-1"), Some("market_top5-score")),
        (out_of_range("12.345"), Some("market_top5-score")),
        (out_of_range(""), Some("market_top5-score")),
    ] {
        let error = reports::score(&mut case.db, &human(), &bad).unwrap_err();
        assert_eq!(error.code, "OPS_INVALID_SCORE");
        assert_eq!(error.field.as_deref(), field, "{}", error.message);
    }
    let by_agent = reports::score(&mut case.db, &agent(), &scoring(&report, STRONG));
    assert_eq!(by_agent.unwrap_err().code, "OPS_INVALID_SCORE");
    assert_eq!(fingerprint(&case.db), before);

    reports::score(&mut case.db, &human(), &scoring(&report, STRONG)).unwrap();
    let scored = view(&mut case.db, &report);
    assert_eq!(scored["score"]["total"], "87");
    assert_eq!(scored["score"]["band"], "strong");
    assert_eq!(scored["score"]["g8Pass"], true);
    assert_eq!(scored["score"]["dimensions"][0]["reason"], "按报告数据判断");
    assert_eq!(scored["score"]["dimensions"][0]["score"], "18");
    assert!(!array(&scored["score"]["lines"]).is_empty());
    assert_eq!(gate(&scored, "G8")["status"], "pass");
    assert_eq!(scored["conclusion"]["band"], "strong");
    assert_eq!(scored["conclusion"]["openGates"], json!(["G9"]));
    assert_eq!(scored["version"]["total"], "87");

    // 总分够高，但一个维度低于最低分。
    let mut low = scoring(&report, ["20", "15", "9", "20", "20", "10"]);
    low.calculation_id = shown_id(&scored["score"]["calculationId"]);
    reports::score(&mut case.db, &human(), &low).unwrap();
    let low = view(&mut case.db, &report);
    assert_eq!(low["score"]["total"], "94");
    assert_eq!(low["score"]["g8Pass"], false);
    assert_eq!(low["score"]["dimensions"][2]["meetsMin"], false);
    assert_eq!(gate(&low, "G8")["status"], "review");
    assert_eq!(
        count(
            &case.db,
            "SELECT count(*) FROM ops_calculations WHERE kind='selection.score'"
        ),
        2
    );

    // 硬门禁不通过时满分也是淘汰，也不能留。
    case.db
        .execute(
            "UPDATE ops_metrics SET value='100000' WHERE name='top100_monthly_units'",
            [],
        )
        .unwrap();
    assert_eq!(view(&mut case.db, &report)["stale"], true);
    let next = reports::generate(&mut case.db, &human(), &case.candidates[0], &options(SHIP));
    let next = next.unwrap();
    assert_eq!((next.report_no, next.created), (2, true));
    let full = scoring(&next.id, ["20", "15", "15", "20", "20", "10"]);
    reports::score(&mut case.db, &human(), &full).unwrap();
    let failed = view(&mut case.db, &next.id);
    assert_eq!(failed["score"]["total"], "100");
    assert_eq!(gate(&failed, "G1")["status"], "exclude");
    assert_eq!(failed["conclusion"]["band"], "eliminated");
    assert_eq!(failed["conclusion"]["failedGates"], json!(["G1"]));
    assert_eq!(failed["version"]["band"], "eliminated");
    assert_eq!(failed["previousScore"]["reportNo"], 1);
    assert_eq!(failed["previousScore"]["scores"][2]["score"], "9");
    let error = conclude(&mut case, 0, Verdict::Keep).unwrap_err();
    assert_eq!(error.code, "OPS_DECISION_REJECTED");
    assert!(error.message.contains("G1"), "{}", error.message);
}

#[test]
fn a_valid_release_opens_its_gate_and_a_stale_one_does_not() {
    let mut case = reviewing();
    case.db
        .execute(
            "UPDATE ops_metrics SET value='100000' WHERE name='top100_monthly_units'",
            [],
        )
        .unwrap();
    let generate = |db: &mut Connection, candidate: &str| {
        let generated = reports::generate(db, &human(), candidate, &options(SHIP)).unwrap();
        assert!(generated.created);
        view(db, &generated.id)
    };
    let candidate = case.candidates[0].clone();
    let failed = generate(&mut case.db, &candidate);
    assert_eq!(gate(&failed, "G1")["status"], "exclude");
    let row = json!(shortlist::view(&case.db, &case.task, date(SHIP)).unwrap());
    let release = shortlist::OverrideInput {
        candidate_id: candidate.clone(),
        rule: "market".into(),
        reason: "负责人同意试做".into(),
        review_key: row["rows"][0]["rules"]["market"]["reviewKey"]
            .as_str()
            .unwrap()
            .into(),
        owner_confirmed: true,
        accessory_confirmed: false,
    };
    shortlist::override_rule(&mut case.db, &human(), release, date(SHIP)).unwrap();
    let released = generate(&mut case.db, &candidate);
    let open = gate(&released, "G1");
    assert_eq!(open["status"], "pass");
    assert!(open["reasons"][0]
        .as_str()
        .unwrap()
        .contains("负责人同意试做"));
    // 放行只对当时的数据有效。
    case.db
        .execute(
            "UPDATE ops_metrics SET value='100001' WHERE name='top100_monthly_units'",
            [],
        )
        .unwrap();
    let stale = generate(&mut case.db, &candidate);
    assert_eq!(gate(&stale, "G1")["status"], "exclude");
}

#[test]
fn each_gate_names_its_own_problem() {
    let mut case = drafted();
    let mut checks = reasons();
    checks["niche"] = json!({"passed":false,"reason":"头部集中"});
    let product = json!({"candidateId":case.candidates[0],"section":"product",
        "analysis":"重新判断","evidenceIds":[case.evidence],"checks":checks});
    let product = with(case.lease.clone(), product);
    invoke(&mut case.db, "report_section_submit", product);
    progress(&mut case.db, &case.lease, "reviewing");
    flag_liquid(&mut case, 0);
    // 广告费只让压力情景亏损，基准仍有利润；任务改为没有类目的来源。
    case.db
        .execute_batch(
            "UPDATE ops_params SET value=json_set(value,'$.adCostUsd','4')
             WHERE table_name='selection.microPlan';
             UPDATE ops_tasks SET input=json_set(input,'$.source','keyword');",
        )
        .unwrap();
    let candidate = case.candidates[0].clone();
    let next = reports::generate(&mut case.db, &human(), &candidate, &options(SHIP));
    let shown = view(&mut case.db, &next.unwrap().id);
    for (side, loss) in [("base", false), ("stressed", true)] {
        let profit = figure(
            &shown["content"],
            &format!("scenario.target.{side}.unitProfit"),
        );
        let profit = profit["value"].as_str().unwrap();
        assert_eq!(profit.starts_with('-'), loss, "{side} {profit}");
    }
    for (code, status, reason) in [
        ("G1", "pass", None),
        ("G2", "pending", Some("缺少类目。")),
        ("G5", "review", Some("偏冷门：未通过，头部集中")),
        ("G6", "pending", Some("P2 液体、膏体或粉末")),
        (
            "G7",
            "review",
            Some("七项压力同时发生时，目标情景的单件利润不为正。"),
        ),
    ] {
        let gate = gate(&shown, code);
        assert_eq!(gate["status"], status, "{code} {}", gate["reasons"]);
        assert_eq!(gate["reasons"][0].as_str(), reason, "{code}");
    }
}

#[test]
fn missing_assumptions_keep_the_economics_gate_open() {
    let mut case = drafted();
    case.db
        .execute(
            "UPDATE ops_params SET status='voided' WHERE table_name='selection.microPlan'",
            [],
        )
        .unwrap();
    progress(&mut case.db, &case.lease, "reviewing");
    let (report, _) = latest(&case.db, &case.candidates[0]);
    let shown = view(&mut case.db, &report);
    assert_eq!(gate(&shown, "G7")["status"], "pending");
    let scenarios = &shown["content"]["scenarios"];
    assert!(scenarios["reason"].as_str().unwrap().contains("财务假设"));
    assert!(scenarios["calculationId"].is_string(), "冲击和销量仍有出处");
    assert_eq!(array(&scenarios["rows"]).len(), 3);
    assert_eq!(scenarios["rows"][0]["stressed"], json!([]));
    assert_eq!(scenarios["rows"][1]["units"]["state"], "ready");

    // 计划时段的费率到期后照常出报告，只标出算不了的那一格，原因不重复。
    let candidate = case.candidates[0].clone();
    let next = reports::generate(&mut case.db, &human(), &candidate, &options("2026-05-11"));
    let shown = view(&mut case.db, &next.unwrap().id);
    let row = &shown["content"]["cost"]["rows"][0];
    assert!(row["offPeak"]["error"].is_string() && row["peak"]["error"].is_null());
    let economics = gate(&shown, "G7");
    let unavailable = array(&economics["reasons"])
        .iter()
        .filter(|reason| reason.as_str().unwrap().contains("成本不可用"));
    assert_eq!(unavailable.count(), 1, "{}", economics["reasons"]);
}

// ---------- AC3：版本 ----------

#[test]
fn identical_content_is_not_saved_twice_and_saved_reports_cannot_change() {
    let mut case = reviewing();
    let candidate = case.candidates[0].clone();
    let (report, _) = latest(&case.db, &candidate);
    let before = fingerprint(&case.db);
    let same = reports::generate(&mut case.db, &human(), &candidate, &options(SHIP)).unwrap();
    assert_eq!(
        (same.id.as_str(), same.report_no, same.created),
        (report.as_str(), 1, false)
    );
    assert_eq!(fingerprint(&case.db), before);
    let by_agent = reports::generate(&mut case.db, &agent(), &candidate, &options("2026-05-02"));
    assert_eq!(by_agent.unwrap_err().code, "OPS_REPORT_GENERATE_FAILED");
    let mut unknown = options(SHIP);
    unknown.channel = Some("rail".into());
    let refused = reports::generate(&mut case.db, &human(), &candidate, &unknown);
    let refused = refused.unwrap_err();
    assert_eq!(refused.code, "OPS_REPORT_GENERATE_FAILED");
    assert_eq!(refused.field.as_deref(), Some("channel"));
    assert_eq!(fingerprint(&case.db), before);
    for sql in [
        "UPDATE ops_reports SET content='{}'",
        "DELETE FROM ops_reports",
    ] {
        let error = case.db.execute(sql, []).unwrap_err().to_string();
        assert!(error.contains("append-only"), "{sql}");
    }

    // 人选的渠道、日销和旺季日期只影响新版本。
    let chosen = ReportOptions {
        ship_on: date(SHIP),
        channel: Some("sea".into()),
        daily_sales: Some("3".into()),
        peak_start_on: Some(date("2026-07-07")),
    };
    let second = reports::generate(&mut case.db, &human(), &candidate, &chosen).unwrap();
    assert_eq!((second.report_no, second.created), (2, true));
    let old = view(&mut case.db, &report);
    assert_eq!(old["latest"], false);
    assert_eq!(old["stale"], false);
    assert!(old["lockedReason"].as_str().unwrap().contains("不是最新版"));
    let new = view(&mut case.db, &second.id);
    assert_eq!(new["version"]["origin"], "manual");
    assert_eq!(new["version"]["createdBy"], "human:local");
    assert_eq!(new["version"]["channel"], "sea");
    assert_eq!(new["stale"], false, "按本版的条件核对是否过期");
    let content = &new["content"];
    assert_eq!(content["dailySales"], "3");
    let latest_ship = figure(content, "lifecycle.sea.latestShipOn");
    assert_eq!(latest_ship["value"], "2026-06-07");
    let trial = content["cost"]["calculationId"].as_str().unwrap();
    let trial = params::get_calculation(&case.db, trial).unwrap();
    assert_eq!(trial.kind, "selection.reportCost");
    assert_eq!(trial.input["dailySales"], "3");
    // 旧版不能再评分、评审或下结论。
    let stale_score = reports::score(&mut case.db, &human(), &scoring(&report, STRONG));
    assert_eq!(stale_score.unwrap_err().code, "OPS_REPORT_CHANGED");
    let stale_verdict = verdict(&case.db, &case.task, &report, Verdict::Drop);
    let refused = reports::conclude(
        &mut case.db,
        &LocalKey,
        &human(),
        &stale_verdict,
        date(TODAY),
    );
    assert_eq!(refused.unwrap_err().code, "OPS_REPORT_CHANGED");

    // 参数出了新版本，数值没变也算有变化：旧报告引用的已不是现行版本。
    let rules = params::list(&case.db).unwrap();
    let rule = rules
        .into_iter()
        .find(|rule| rule.key == "concentration_acceptable_max");
    let rule = rule.unwrap();
    let mut renewed = param(Some(&rule.id), 2, "0", Status::Active);
    (renewed.key, renewed.content) = (rule.key, rule.content);
    params::save(&mut case.db, &human(), renewed).unwrap();
    assert_eq!(view(&mut case.db, &second.id)["stale"], true);
    let third = reports::generate(&mut case.db, &human(), &candidate, &chosen).unwrap();
    assert_eq!((third.report_no, third.created), (3, true));
}

#[test]
fn confirmed_rate_changes_append_a_comparable_version() {
    use crate::rates::{self, ImpactRequest};
    let mut case = reviewing();
    let candidate = case.candidates[0].clone();
    let (first, _) = latest(&case.db, &candidate);
    let stored = |db: &Connection, id: &str| -> (String, String) {
        db.query_row(
            "SELECT content, content_hash FROM ops_reports WHERE uid=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    let original = stored(&case.db, &first);
    // 已砍的产品不再生成新版本。
    conclude(&mut case, 1, Verdict::Drop).unwrap();

    rates::bind(&mut case.db, &human(), &LocalKey).unwrap();
    let draft = serde_json::from_value(
        json!({"effectiveFrom":"2026-05-10","effectiveTo":"2026-07-01",
        "detail":{"kind":"fulfillment","period":"offPeak","group":"general","tier":"standard",
            "bands":[{"max_lb":"20","low_usd":"3.90","regular_usd":"5.20","high_usd":"6"}]}}),
    )
    .unwrap();
    let file = rates::Source {
        name: "rate.txt".into(),
        tool: "text".into(),
        content: b"5.20".to_vec(),
        mapping: None,
    };
    let rate = rates::submit(&mut case.db, &human(), file, vec![draft])
        .unwrap()
        .remove(0);
    rates::confirm(&mut case.db, &human(), &LocalKey, &rate).unwrap();
    let request = ImpactRequest {
        rate_id: rate.id.clone(),
        ship_on: "2026-05-10".into(),
    };
    let preview = rates::impact(&mut case.db, &request).unwrap();
    assert_eq!(preview.items.len(), 2);
    assert_eq!(latest(&case.db, &candidate).1, 1, "预览不生成报告");
    // 报告存不下时，重算也不能留下。
    let before = fingerprint(&case.db);
    case.db
        .execute_batch(
            "CREATE TEMP TRIGGER report_fails BEFORE INSERT ON ops_audit_log
             WHEN NEW.entity='ops_reports' BEGIN SELECT RAISE(ABORT,'forced'); END;",
        )
        .unwrap();
    assert!(rates::recalculate(&mut case.db, &human(), &request, &preview.token).is_err());
    assert_eq!(fingerprint(&case.db), before);
    case.db.execute_batch("DROP TRIGGER report_fails;").unwrap();
    rates::recalculate(&mut case.db, &human(), &request, &preview.token).unwrap();

    let (second, number) = latest(&case.db, &candidate);
    assert_eq!(number, 2);
    assert_eq!(latest(&case.db, &case.candidates[1]).1, 1);
    assert_eq!(stored(&case.db, &first), original, "旧版原样保留");
    let updated = view(&mut case.db, &second);
    assert_eq!(updated["version"]["origin"], "rateUpdate");
    assert_eq!(updated["version"]["shipOn"], "2026-05-10");
    assert_eq!(updated["version"]["createdBy"], "human:local");

    let diff = json!(reports::compare(&mut case.db, &first, &second).unwrap());
    let find = |key: &str| array(&diff["figures"]).iter().find(|f| f["key"] == key);
    let fee = find("cost.air.offPeak.fulfillment").unwrap();
    assert_eq!(fee["group"], "成本结构 · air · 淡季");
    assert_eq!(fee["before"]["value"], "4.2");
    assert_eq!(fee["after"]["value"], "5.2");
    // 三档情景的利润也因为配送费变化，和成本表一样写明换了哪一段、从哪天起。
    let profits = array(&diff["figures"])
        .iter()
        .filter(|f| f["key"].as_str().unwrap().starts_with("scenario."));
    let changed: Vec<_> = profits.chain([fee]).collect();
    assert_eq!(changed.len(), 3 * 2 * 3 + 1);
    for figure in changed {
        for (side, from) in [("before", "2026-01-01"), ("after", "2026-05-10")] {
            let used: Vec<_> = array(&figure[side]["params"])
                .iter()
                .map(|p| json!([p["table"], p["key"], p["version"], p["effectiveFrom"]]))
                .collect();
            let segment = "general/standard/off_peak_usd";
            let expected = json!(["fba_fulfillment_fee", segment, 1, from]);
            assert_eq!(used, [expected], "{} {side}", figure["key"]);
        }
    }
    assert_eq!(
        find("options.shipOn").unwrap()["after"]["value"],
        "2026-05-10"
    );
    assert!(
        find("cost.air.peak.fulfillment").is_none(),
        "旺季费率没有变"
    );
    assert!(find("cost.air.offPeak.freight").is_none());
    assert!(find("product.price").is_none());
    assert!(diff["unchanged"].as_u64().unwrap() > 20);
    assert!(array(&diff["texts"]).is_empty());
    let (other, _) = latest(&case.db, &case.candidates[1]);
    assert!(reports::compare(&mut case.db, &first, &other).is_err());
}

#[test]
fn a_rerun_appends_the_next_version_and_keeps_the_old_one() {
    let mut case = reviewing();
    let candidate = case.candidates[0].clone();
    let (first, _) = latest(&case.db, &candidate);
    action(&mut case.db, &case.task, Action::Rerun);
    assert_eq!(
        view(&mut case.db, &first)["lockedReason"],
        "任务还没有进入评审。"
    );
    let lease = claim(&mut case.db, &case.task);
    progress(&mut case.db, &lease, "shortlisted");
    progress(&mut case.db, &lease, "reporting");
    let evidence = case.evidence.clone();
    for id in case.candidates.clone() {
        write_sections(&mut case.db, &lease, &id, &evidence);
    }
    let retitled = with(
        lease.clone(),
        json!({"candidateId":candidate,"section":"competition","analysis":"重跑后改写的分析",
            "evidenceIds":[evidence]}),
    );
    invoke(&mut case.db, "report_section_submit", retitled);
    progress(&mut case.db, &lease, "reviewing");
    let (second, number) = latest(&case.db, &candidate);
    assert_eq!(number, 2);
    let rounds = "SELECT count(DISTINCT round) FROM ops_reports";
    assert_eq!(count(&case.db, rounds), 2);
    let diff = json!(reports::compare(&mut case.db, &first, &second).unwrap());
    assert!(array(&diff["figures"]).is_empty());
    assert_eq!(
        diff["texts"],
        json!([{"section":"competition","title":"需求与竞争",
            "before":"competition 段落的分析文字","after":"重跑后改写的分析"}])
    );
    let old = view(&mut case.db, &first);
    assert_eq!(
        old["content"]["sections"][2]["analysis"]["text"],
        "competition 段落的分析文字"
    );
}

// ---------- AC4：评审、结论与定款 ----------

#[test]
fn reviewers_rate_separately_and_update_only_the_version_they_read() {
    let mut case = reviewing();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    let rating = |reviewer: &str, rating: i64, version: Option<i64>| ReviewInput {
        report_id: report.clone(),
        reviewer: reviewer.into(),
        rating,
        comment: " 可以试 ".into(),
        version,
    };
    let before = fingerprint(&case.db);
    let long = "长".repeat(81);
    let mut rambling = rating("甲", 3, None);
    rambling.comment = "长".repeat(1001);
    for (bad, field) in [
        (rating("甲", 0, None), "rating"),
        (rating("甲", 6, None), "rating"),
        (rating("  ", 3, None), "reviewer"),
        (rating("甲\n乙", 3, None), "reviewer"),
        (rating(&long, 3, None), "reviewer"),
        (rambling, "comment"),
    ] {
        let error = reports::review(&mut case.db, &human(), &bad).unwrap_err();
        assert_eq!(error.code, "OPS_INVALID_REVIEW_INPUT");
        assert_eq!(error.field.as_deref(), Some(field), "{}", error.message);
    }
    let by_agent = reports::review(&mut case.db, &agent(), &rating("甲", 4, None));
    assert_eq!(by_agent.unwrap_err().code, "OPS_INVALID_REVIEW_INPUT");
    assert_eq!(fingerprint(&case.db), before);

    reports::review(&mut case.db, &human(), &rating("甲", 4, None)).unwrap();
    reports::review(&mut case.db, &human(), &rating(" 乙 ", 3, None)).unwrap();
    // 同一个名字再次提交须带读到的版本，避免覆盖别人的评分。
    // 重名可以换个名字，版本不对只能刷新。
    for (version, field) in [(None, Some("reviewer")), (Some(2), None)] {
        let error = reports::review(&mut case.db, &human(), &rating("甲", 5, version));
        let error = error.unwrap_err();
        assert_eq!(error.code, "OPS_REPORT_CHANGED");
        assert_eq!(error.field.as_deref(), field, "{}", error.message);
    }
    reports::review(&mut case.db, &human(), &rating("甲", 5, Some(1))).unwrap();
    reports::review(&mut case.db, &human(), &rating("甲", 5, Some(2))).unwrap();
    let shown = view(&mut case.db, &report);
    let rows: Vec<_> = array(&shown["reviews"])
        .iter()
        .map(|r| {
            (
                r["reviewer"].as_str().unwrap(),
                r["rating"].as_i64().unwrap(),
                r["version"].as_i64().unwrap(),
                r["comment"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(rows, [("甲", 5, 2, "可以试"), ("乙", 3, 1, "可以试")]);
    assert_eq!(shown["averageRating"], "4");
    assert_eq!(shown["version"]["ratings"], 2);
    let audits = "SELECT count(*) FROM ops_audit_log WHERE entity='ops_report_reviews'";
    assert_eq!(count(&case.db, audits), 3, "内容没变时不写入");
    reports::review(&mut case.db, &human(), &rating("丙", 3, None)).unwrap();
    assert_eq!(view(&mut case.db, &report)["averageRating"], "3.67");
}

struct OtherKey(Result<Option<String>, String>);

impl OwnerStore for OtherKey {
    fn register(&self, _: &str) -> Result<String, String> {
        unreachable!()
    }
    fn identity(&self, _: &str) -> Result<Option<String>, String> {
        self.0.clone()
    }
}

#[test]
fn only_the_owner_concludes_and_an_unbound_computer_needs_confirmation() {
    let mut case = reviewing();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    let mut input = verdict(&case.db, &case.task, &report, Verdict::Undecided);
    let by_agent = reports::conclude(&mut case.db, &LocalKey, &agent(), &input, date(TODAY));
    assert_eq!(by_agent.unwrap_err().code, "OPS_DECISION_REJECTED");
    input.owner_confirmed = false;
    let unconfirmed = reports::conclude(&mut case.db, &LocalKey, &human(), &input, date(TODAY));
    let unconfirmed = unconfirmed.unwrap_err();
    assert_eq!(unconfirmed.code, "OPS_OWNER_REQUIRED");
    assert_eq!(unconfirmed.field.as_deref(), Some("ownerConfirmed"));
    let mut silent = verdict(&case.db, &case.task, &report, Verdict::Undecided);
    silent.reason = " ".into();
    let silent = reports::conclude(&mut case.db, &LocalKey, &human(), &silent, date(TODAY));
    assert_eq!(silent.unwrap_err().field.as_deref(), Some("reason"));
    crate::rates::bind(&mut case.db, &human(), &LocalKey).unwrap();
    let before = fingerprint(&case.db);
    for (key, access) in [
        (Ok(Some("other".to_string())), "member"),
        (Ok(None), "member"),
        (Err("locked".to_string()), "unavailable"),
    ] {
        let store = OtherKey(key);
        let shown = json!(reports::get(&mut case.db, &store, &report, date(TODAY)).unwrap());
        assert_eq!(shown["access"], access);
        input.owner_confirmed = true;
        let refused = reports::conclude(&mut case.db, &store, &human(), &input, date(TODAY));
        let refused = refused.unwrap_err();
        assert_eq!(refused.code, "OPS_OWNER_REQUIRED");
        assert_eq!(refused.field, None, "勾选也没有用");
        let finalize = FinalizeInput {
            report_id: report.clone(),
            task_version: input.task_version,
            plan_calculation_id: String::new(),
            competitors: Vec::new(),
            reason: "定款".into(),
            owner_confirmed: true,
        };
        let today = || date(TODAY);
        let refused = reports::finalize(&mut case.db, &store, &human(), &finalize, today);
        assert_eq!(refused.unwrap_err().code, "OPS_OWNER_REQUIRED");
    }
    assert_eq!(fingerprint(&case.db), before);
    input.owner_confirmed = false;
    reports::conclude(&mut case.db, &LocalKey, &human(), &input, date(TODAY)).unwrap();
    let shown = view(&mut case.db, &report);
    assert_eq!(shown["access"], "owner");
    assert_eq!(shown["decision"]["decision"], "undecided");
    assert_eq!(shown["decision"]["decidedBy"], "human:local");
}

#[test]
fn the_board_moves_only_after_every_open_candidate_has_a_verdict() {
    use Verdict::*;
    for (first, second, expected) in [
        (Keep, Drop, Stage::Vetting),
        (Drop, Keep, Stage::Vetting),
        (Keep, Undecided, Stage::Vetting),
        (Drop, Undecided, Stage::Undecided),
        (Drop, Drop, Stage::Dropped),
    ] {
        let mut case = reviewing();
        conclude(&mut case, 0, first).unwrap();
        assert_eq!(stage(&case.db, &case.task), Stage::Reviewing);
        conclude(&mut case, 1, second).unwrap();
        assert_eq!(
            stage(&case.db, &case.task),
            expected,
            "{first:?} {second:?}"
        );
        if expected == Stage::Dropped {
            let error = conclude(&mut case, 0, Keep).unwrap_err();
            assert_eq!(error.code, "OPS_REPORT_CHANGED");
        }
    }
}

#[test]
fn a_candidate_excluded_during_review_cannot_be_kept_and_does_not_hold_the_board() {
    let mut case = reviewing();
    exclude(&mut case, 1);
    let error = conclude(&mut case, 1, Verdict::Keep).unwrap_err();
    assert_eq!(error.code, "OPS_DECISION_REJECTED");
    assert_eq!(error.field.as_deref(), Some("decision"));
    assert!(error.message.contains("排除"), "{}", error.message);
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Vetting);

    // 先有结论、后被排除时，排除的同时任务就往下走。再提交一次同样的结论不会另存。
    let mut case = reviewing();
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    exclude(&mut case, 1);
    assert_eq!(stage(&case.db, &case.task), Stage::Vetting);
    let before = fingerprint(&case.db);
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    assert_eq!(fingerprint(&case.db), before);
}

#[test]
fn keeping_creates_the_checklist_once_and_a_changed_verdict_keeps_its_history() {
    let mut case = reviewing();
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    let (report, _) = latest(&case.db, &case.candidates[0]);
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Vetting);
    let kept = view(&mut case.db, &report);
    let items = array(&kept["vetting"]).clone();
    let codes: Vec<_> = items.iter().map(|i| i["code"].as_str().unwrap()).collect();
    assert_eq!(
        codes,
        [
            "trialListing",
            "samples",
            "negotiate",
            "recalculate",
            "ipCheck"
        ]
    );
    assert!(items.iter().all(|i| i["done"] == false && i["note"] == ""));
    // 重复提交同一结论不会再建一份清单。
    let before = fingerprint(&case.db);
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    assert_eq!(fingerprint(&case.db), before);
    // 任务已被别人推进时拒绝。
    let mut old = verdict(&case.db, &case.task, &report, Verdict::Undecided);
    old.task_version -= 1;
    let refused = reports::conclude(&mut case.db, &LocalKey, &human(), &old, date(TODAY));
    assert_eq!(refused.unwrap_err().code, "OPS_REPORT_CHANGED");

    let tick = |item: &Value, version: i64, note: &str| VettingInput {
        id: item["id"].as_str().unwrap().into(),
        version,
        done: true,
        note: note.into(),
    };
    let by_agent = reports::update_vetting(&mut case.db, &agent(), &tick(&items[0], 1, ""));
    assert_eq!(by_agent.unwrap_err().code, "OPS_VETTING_REJECTED");
    for (item, note) in [(3, " ".into()), (0, "长".repeat(1001))] {
        let refused =
            reports::update_vetting(&mut case.db, &human(), &tick(&items[item], 1, &note));
        let refused = refused.unwrap_err();
        assert_eq!(refused.code, "OPS_VETTING_REJECTED");
        assert_eq!(refused.field.as_deref(), Some("note"));
    }
    let conflict = reports::update_vetting(&mut case.db, &human(), &tick(&items[0], 2, ""));
    assert_eq!(conflict.unwrap_err().code, "OPS_REPORT_CHANGED");
    reports::update_vetting(&mut case.db, &human(), &tick(&items[0], 1, "已观察三天")).unwrap();
    let note = "按第 1 版核对";
    reports::update_vetting(&mut case.db, &human(), &tick(&items[3], 1, note)).unwrap();

    // 改为待定后任务回到待定；在新版上重新留时带上做过的项，重算利润除外。
    conclude(&mut case, 0, Verdict::Undecided).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Undecided);
    let undecided = view(&mut case.db, &report);
    assert_eq!(undecided["vetting"], json!([]));
    assert_eq!(undecided["history"][0]["decision"], "keep");
    assert_eq!(undecided["history"][0]["decidedBy"], "human:local");
    let gone = reports::update_vetting(&mut case.db, &human(), &tick(&items[1], 1, ""));
    assert_eq!(gone.unwrap_err().code, "OPS_REPORT_CHANGED");
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    // 还是同一版，中间改过待定也不用重做。
    let again = view(&mut case.db, &report);
    let finished: Vec<_> = array(&again["vetting"])
        .iter()
        .map(|i| &i["done"])
        .collect();
    assert_eq!(finished, [true, false, false, true, false]);
    assert_eq!(again["vetting"][3]["note"], note);
    let next = reports::generate(
        &mut case.db,
        &human(),
        &case.candidates[0],
        &options("2026-05-02"),
    )
    .unwrap();
    let blocked = view(&mut case.db, &next.id);
    let codes = blockers(&blocked);
    assert!(codes.contains(&"notKept".to_string()), "{codes:?}");
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    let carried = view(&mut case.db, &next.id);
    assert_eq!(carried["vetting"][0]["done"], true);
    assert_eq!(carried["vetting"][0]["note"], "已观察三天");
    assert_eq!(carried["vetting"][3]["done"], false);
    assert_eq!(array(&carried["history"]).len(), 3);
    let active = "SELECT count(*) FROM ops_report_decisions WHERE deleted=0";
    assert_eq!(count(&case.db, active), 2);
}

fn blockers(view: &Value) -> Vec<String> {
    array(&view["blockers"])
        .iter()
        .map(|b| b["code"].as_str().unwrap().into())
        .collect()
}

/// 只差定款的候选，首批方案已经保存。另一个候选已砍。
fn vetted() -> (Case, String) {
    let mut case = reviewing();
    let report = vet(&mut case, 0);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    (case, report)
}

/// 评分、选「留」、完成排雷清单，并由人保存首批方案。
fn vet(case: &mut Case, index: usize) -> String {
    let report = check_off(case, index);
    save_plan(case, index);
    report
}

/// 评分、选「留」并完成排雷清单，还没有首批方案。
fn check_off(case: &mut Case, index: usize) -> String {
    let (report, _) = latest(&case.db, &case.candidates[index]);
    reports::score(&mut case.db, &human(), &scoring(&report, STRONG)).unwrap();
    conclude(case, index, Verdict::Keep).unwrap();
    for item in array(&view(&mut case.db, &report)["vetting"]) {
        let tick = VettingInput {
            id: item["id"].as_str().unwrap().into(),
            version: 1,
            done: true,
            note: "已核对第 1 版".into(),
        };
        reports::update_vetting(&mut case.db, &human(), &tick).unwrap();
    }
    report
}

/// 人按默认项保存一份首批方案，返回计算编号。
fn save_plan(case: &mut Case, index: usize) -> String {
    let plan = plan_by(case, &human(), index).unwrap();
    plan.calculation_id.unwrap()
}

fn plan_by(
    case: &mut Case,
    actor: &Actor,
    index: usize,
) -> Result<replenish::FirstBatch, replenish::Error> {
    let (candidate, options) = (&case.candidates[index], replenish::Options::default());
    replenish::record(&mut case.db, actor, candidate, &options, date(TODAY))
}

/// 照页面现在显示的内容填好的定款输入，包括最近保存的方案。
fn finalizing(case: &Case, report: &str, asins: &[&str]) -> FinalizeInput {
    let candidate = "SELECT candidate_id FROM ops_reports WHERE uid=?1";
    let candidate: String = case
        .db
        .query_row(candidate, [report], |r| r.get(0))
        .unwrap();
    let plan = replenish::latest(&case.db, &candidate, date(TODAY)).unwrap();
    FinalizeInput {
        report_id: report.into(),
        task_version: tasks::get(&case.db, &case.task).unwrap().version,
        plan_calculation_id: plan.and_then(|p| p.calculation_id).unwrap_or_default(),
        competitors: asins
            .iter()
            .map(|asin| CompetitorInput {
                asin: (*asin).into(),
                reason: "同款同价位".into(),
            })
            .collect(),
        reason: "首批小单试卖".into(),
        owner_confirmed: true,
    }
}

const COMPETITORS: [&str; 3] = ["B0TEST0001", "B0TEST0005", "B0TEST0020"];

/// 从正式入口提交一次定款；拒绝时返回信息并确认没有写入。
fn finalize(case: &mut Case, input: &FinalizeInput) -> Result<(), reports::Error> {
    finalize_by(case, &human(), input, TODAY)
}

fn finalize_by(
    case: &mut Case,
    actor: &Actor,
    input: &FinalizeInput,
    today: &str,
) -> Result<(), reports::Error> {
    let before = fingerprint(&case.db);
    let today = || date(today);
    let result = reports::finalize(&mut case.db, &LocalKey, actor, input, today);
    if result.is_err() {
        assert_eq!(fingerprint(&case.db), before);
    }
    result
}

#[test]
fn each_unmet_condition_alone_blocks_finalization() {
    let (mut case, report) = vetted();
    let input = finalizing(&case, &report, &COMPETITORS);
    let shown = view(&mut case.db, &report);
    assert_eq!(shown["blockers"], json!([]));
    assert_eq!(shown["handoff"]["competitorMin"], 3);
    assert_eq!(shown["handoff"]["competitorMax"], 7);

    // 竞品数量、来源、重复和理由。
    let eight = [
        "B0TEST0001",
        "B0TEST0002",
        "B0TEST0005",
        "B0TEST0020",
        "B0TEST0030",
        "B0TEST0070",
        "B0TEST0090",
        "B0TEST0003",
    ];
    for (asins, expected) in [
        (&COMPETITORS[..2], "3 到 7 个"),
        (&eight[..], "3 到 7 个"),
        (
            &["B0TEST0001", "B0TEST0005", "B0TEST0003"][..],
            "不在本版的样本里",
        ),
        (&["B0TEST0001", "B0TEST0005", "B0TEST0001"][..], "不能重复"),
    ] {
        let input = finalizing(&case, &report, asins);
        let error = finalize(&mut case, &input).unwrap_err();
        assert!(error.message.contains(expected), "{}", error.message);
        assert_eq!(error.field.as_deref(), Some("competitors"));
    }
    let mut silent = finalizing(&case, &report, &COMPETITORS);
    silent.competitors[1].reason = " ".into();
    let silent = finalize(&mut case, &silent).unwrap_err();
    assert_eq!(silent.field.as_deref(), Some("B0TEST0005-reason"));
    let mut silent = finalizing(&case, &report, &COMPETITORS);
    silent.reason = String::new();
    let silent = finalize(&mut case, &silent).unwrap_err();
    assert_eq!(silent.field.as_deref(), Some("reason"));
    let mut outdated = finalizing(&case, &report, &COMPETITORS);
    outdated.task_version -= 1;
    let error = finalize(&mut case, &outdated).unwrap_err();
    assert_eq!(error.code, "OPS_REPORT_CHANGED");

    // 报告自身的条件：逐项破坏再恢复。
    for (broken, restored, expected) in [
        (
            "UPDATE ops_vetting_items SET done=0 WHERE code='samples'",
            "UPDATE ops_vetting_items SET done=1 WHERE code='samples'",
            "排雷清单还有 1 项未完成",
        ),
        (
            "UPDATE ops_metrics SET value='124' WHERE name='bsr'",
            "UPDATE ops_metrics SET value='123' WHERE name='bsr'",
            "请先生成新版本",
        ),
        (
            "UPDATE ops_tasks SET status='reviewing'",
            "UPDATE ops_tasks SET status='vetting'",
            "还没有进入排雷",
        ),
        (
            "UPDATE ops_tasks SET hold='paused'",
            "UPDATE ops_tasks SET hold=NULL",
            "任务已暂停",
        ),
        (
            "UPDATE ops_calculations SET deleted=1 WHERE kind='selection.score'",
            "UPDATE ops_calculations SET deleted=0 WHERE kind='selection.score'",
            "尚未综合评分",
        ),
        (
            "UPDATE ops_calculations SET output=json_set(output,'$.g8Pass',json('false'),
                '$.dimensions[0].meetsMin',json('false')) WHERE kind='selection.score'",
            "UPDATE ops_calculations SET output=json_set(output,'$.g8Pass',json('true'),
                '$.dimensions[0].meetsMin',json('true')) WHERE kind='selection.score'",
            "低于最低分",
        ),
    ] {
        case.db.execute(broken, []).unwrap();
        let error = finalize(&mut case, &input).unwrap_err();
        assert_eq!(error.code, "OPS_FINALIZE_BLOCKED");
        assert_eq!(error.field, None, "不是哪个输入框的问题");
        assert!(error.message.contains(expected), "{}", error.message);
        case.db.execute(restored, []).unwrap();
    }
    finalize(&mut case, &input).unwrap();
}

#[test]
fn open_or_failed_gates_block_finalization() {
    for (metric, expected) in [
        // 缺指标是待处理，超出上限是未通过。
        (
            "DELETE FROM ops_metrics WHERE name='core_keyword_cpc'",
            "门禁待处理：G3 需求与关键词",
        ),
        (
            "UPDATE ops_metrics SET value='2' WHERE name='amazon_retail_top5'",
            "门禁未通过：G4 竞品",
        ),
    ] {
        let (mut case, _) = vetted();
        case.db.execute(metric, []).unwrap();
        let next =
            reports::generate(&mut case.db, &human(), &case.candidates[0], &options(SHIP)).unwrap();
        assert_eq!(next.report_no, 2);
        let input = finalizing(&case, &next.id, &COMPETITORS);
        let error = finalize(&mut case, &input).unwrap_err();
        assert!(error.message.contains(expected), "{}", error.message);
        assert!(error.message.contains("第 1 版"), "{}", error.message);
    }
}

#[test]
fn finalizing_stores_the_handoff_and_closes_the_task_once() {
    let (mut case, report) = vetted();
    let input = finalizing(&case, &report, &COMPETITORS);
    let plan = view(&mut case.db, &report)["handoff"]["plan"].clone();
    // 单步推进不能绕过核对。
    let version = tasks::get(&case.db, &case.task).unwrap().version;
    let advanced = tasks::advance(
        &mut case.db,
        &human(),
        &case.task,
        version,
        Stage::Finalized,
    );
    assert!(advanced.is_err());
    finalize(&mut case, &input).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Finalized);
    let shown = view(&mut case.db, &report);
    let handoff = &shown["finalization"];
    assert_eq!(handoff["reportId"], report);
    assert_eq!(handoff["reportNo"], 1);
    assert_eq!(handoff["reason"], "首批小单试卖");
    assert_eq!(handoff["finalizedBy"], "human:local");
    assert_eq!(handoff["plan"], plan);
    assert_eq!(
        handoff["competitors"][1],
        json!({"asin":"B0TEST0005","title":"样本 5","reason":"同款同价位"})
    );
    assert_eq!(shown["stale"], false);
    assert!(shown["lockedReason"].as_str().unwrap().contains("已定款"));
    let again = finalizing(&case, &report, &COMPETITORS);
    let error = finalize(&mut case, &again).unwrap_err();
    assert_eq!(error.code, "OPS_FINALIZE_BLOCKED");
    let error = conclude(&mut case, 0, Verdict::Undecided).unwrap_err();
    assert_eq!(error.code, "OPS_REPORT_CHANGED");
    let refused = reports::generate(
        &mut case.db,
        &human(),
        &case.candidates[0],
        &options("2026-05-03"),
    );
    assert_eq!(refused.unwrap_err().code, "OPS_REPORT_GENERATE_FAILED");
}

#[test]
fn a_finalized_candidate_waits_for_the_undecided_one() {
    let (mut case, report) = vetted();
    conclude(&mut case, 1, Verdict::Undecided).unwrap();
    let input = finalizing(&case, &report, &COMPETITORS);
    finalize(&mut case, &input).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Vetting);
    let overview = overview(&mut case);
    assert_eq!(overview["candidates"][0]["finalized"], true);
    assert_eq!(overview["candidates"][1]["finalized"], false);
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    assert_eq!(stage(&case.db, &case.task), Stage::Finalized);
}

#[test]
fn a_configured_checklist_replaces_the_builtin_one_and_a_broken_one_is_reported() {
    let mut case = reviewing();
    conclude(&mut case, 1, Verdict::Drop).unwrap();
    let ranks = json!({"head":[1,2],"mid":[20],"tail":[90]});
    let template = json!({"items":[{"code":"samples","label":"至少 5 家供应商拿样"}],
        "competitorMin":2,"competitorMax":4,"sampleRanks":ranks});
    configure(&mut case.db, "selection.vetting", "checklist", template);
    let next = reports::generate(&mut case.db, &human(), &case.candidates[0], &options(SHIP));
    let next = next.unwrap();
    assert!(next.created, "抽样名次变化要另存一版");
    conclude(&mut case, 0, Verdict::Keep).unwrap();
    let kept = view(&mut case.db, &next.id);
    assert_eq!(array(&kept["vetting"]).len(), 1);
    assert_eq!(kept["vetting"][0]["label"], "至少 5 家供应商拿样");
    assert_eq!(kept["handoff"]["competitorMin"], 2);
    assert_eq!(array(&kept["content"]["sample"]["competitors"]).len(), 4);
    case.db
        .execute(
            "UPDATE ops_params SET value=json_set(value,'$.competitorMin',9)
             WHERE table_name='selection.vetting'",
            [],
        )
        .unwrap();
    let broken = view(&mut case.db, &next.id);
    assert!(blockers(&broken).contains(&"template".to_string()));
}

mod content;
mod finalize;
mod stages;
