//! 首批方案从 Agent 的证据和负责人维护的参数开始，一直走到保存、过期、Agent 工具、
//! 报告引用和定款关口。
//!
//! 合成样本：第 5 名月销 1000 × 1.05 ÷ 30 = 目标日销 35 件，按 0.3、0.6、1 爬坡；每箱 10 件。
use super::*;
use crate::replenish::{self as plans, Finalizable, FirstBatch, Options, Origin, Phase};
use crate::shortlist;
use chrono::{Datelike, Days, NaiveDate};
use rust_decimal::Decimal;

const TODAY: &str = "2026-03-02";

fn today() -> NaiveDate {
    date(TODAY)
}

/// 看板、简化表和 Agent 工具按真实日期判断过期，经过它们的用例也用真实日期保存。
fn real_today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// 合成费率长期有效，月仓储费铺到几年以后：方案要一直算到最后一批卖完。
fn rates(db: &mut Connection) {
    let mut records = cost::sample_parameters();
    let months = &mut records["storage_monthly"]["standard"]["per_ft3_usd"];
    for year in 2026..=chrono::Local::now().year() + 3 {
        for month in 1..=12 {
            months[format!("{year}-{month:02}")] = json!("0.70");
        }
    }
    cost::load_parameters(db, &records, None);
}

struct Case {
    db: Connection,
    task: String,
    lease: Value,
    evidence: String,
    candidate: String,
    today: NaiveDate,
}

/// 有商品证据和 1688 采购价的候选，还没有任何参数。
fn sourced() -> Case {
    let mut db = db();
    let task = task(&mut db);
    let lease = claim(&mut db, &task);
    let evidence = product_evidence(&mut db, &task);
    let candidate = priced(&mut db, &lease, &evidence);
    Case {
        db,
        task,
        lease,
        evidence,
        candidate,
        today: today(),
    }
}

fn ready() -> Case {
    let mut case = sourced();
    rates(&mut case.db);
    shortlist::load_default_rules(&mut case.db, &human(), date("2026-01-01")).unwrap();
    case
}

impl Case {
    fn preview(&mut self, options: &Options) -> Result<FirstBatch, plans::Error> {
        plans::preview(&mut self.db, &self.candidate, options, self.today)
    }

    fn save(&mut self, actor: &Actor) -> FirstBatch {
        self.save_with(actor, &Options::default())
    }

    fn save_with(&mut self, actor: &Actor, options: &Options) -> FirstBatch {
        plans::record(&mut self.db, actor, &self.candidate, options, self.today).unwrap()
    }

    fn detail(&mut self) -> plans::Detail {
        plans::detail(&mut self.db, &self.candidate, self.today).unwrap()
    }

    fn stale_reason(&mut self) -> Option<String> {
        self.detail().latest.unwrap().stale_reason
    }

    /// 界面和报告显示的能否定款。
    fn finalizable(&self) -> Result<(), String> {
        let standing =
            plans::require_finalizable(&self.db, &self.task, &self.candidate, self.today).unwrap();
        match standing {
            None => Err(plans::MISSING.into()),
            Some(standing) => standing.refusal().map_or(Ok(()), Err),
        }
    }

    /// 定款关口：按当天重算。
    fn check(&mut self) -> Result<Finalizable, plans::Error> {
        Finalizable::check(&mut self.db, &self.task, &self.candidate, self.today)
    }

    fn refused(&mut self) -> plans::Error {
        self.check().err().expect("应当不能定款")
    }

    fn confirm(&mut self, checked: &Finalizable) -> Result<String, plans::Error> {
        let tx = self.db.transaction().unwrap();
        checked.confirm(&tx, self.today)
    }

    fn calculations(&self) -> i64 {
        count(&self.db, "SELECT count(*) FROM ops_calculations")
    }
}

/// 参数换一个新版本，没有就新建。
fn set(db: &mut Connection, table: &str, key: &str, content: Content) {
    let current = params::list(db)
        .unwrap()
        .into_iter()
        .filter(|p| p.table == table && p.key == key)
        .max_by_key(|p| p.version);
    let mut input = param(None, 1, "0", Status::Active);
    if let Some(current) = current {
        (input.id, input.version) = (Some(current.id), current.version + 1);
    }
    (input.table, input.key, input.content) = (table.into(), key.into(), content);
    params::save(db, &human(), input).unwrap();
}

fn number(value: &str) -> Content {
    Content::Number(value.into())
}

/// 负责人作废一条参数。
fn void(db: &mut Connection, table: &str, key: &str) {
    let current = params::list(db).unwrap().into_iter();
    let current = current
        .filter(|p| p.table == table && p.key == key)
        .max_by_key(|p| p.version)
        .unwrap();
    let mut input = param(None, current.version + 1, "0", Status::Voided);
    (input.table, input.key, input.content) = (current.table, current.key, current.content);
    (input.id, input.effective_from) = (Some(current.id), current.effective_from);
    params::save(db, &human(), input).unwrap();
}

/// 从某天起换到旺季，之前是淡季。
fn peak_from(db: &mut Connection, day: &str) {
    let end = "UPDATE ops_params SET effective_to=?1 WHERE param_key='season'";
    assert_eq!(db.execute(end, [day]).unwrap(), 1);
    let mut input = param(None, 1, "0", Status::Active);
    (input.table, input.key) = ("cost_rule".into(), "season".into());
    input.content = Content::Json(json!("peak"));
    input.effective_from = day.into();
    params::save(db, &human(), input).unwrap();
}

/// 某渠道现在的报价到 `from` 为止，之后换成每公斤 `rate` 元的下一段。
fn next_quote(db: &mut Connection, key: &str, from: &str, rate: &str) {
    let end = "UPDATE ops_params SET effective_to=?1 WHERE param_key=?2 AND effective_to IS NULL";
    assert_eq!(db.execute(end, [from, key]).unwrap(), 1);
    let mut quote = cost::sample_parameters()["freight_quote"][key].clone();
    quote["bands"][0]["rate"] = json!(rate);
    let mut input = param(None, 1, "0", Status::Active);
    (input.table, input.key) = ("freight_quote".into(), key.into());
    (input.content, input.effective_from) = (Content::Json(quote), from.into());
    params::save(db, &human(), input).unwrap();
}

/// 海运报价改为不含税，成本方案写上税号和申报货值。税率还没有录入，海运暂时算不出来。
fn taxed_sea(db: &mut Connection) {
    let sample = cost::sample_parameters();
    let mut plan = sample["selection.costPlan"]["US/B0TEST0001"].clone();
    plan["customs"] = json!({"hts": "3926.90", "valueUsd": "2"});
    let content = Content::Json(plan);
    set(db, "selection.costPlan", "US/B0TEST0001", content);
    for key in ["sea/off_peak", "sea/peak"] {
        let mut quote = sample["freight_quote"][key].clone();
        quote["tax_included"] = json!(false);
        set(db, "freight_quote", key, Content::Json(quote));
    }
}

/// 微小市场的财务假设，首批优先用里面的单件广告费。
fn micro_plan(ad_cost: &str) -> Content {
    Content::Json(
        json!({"netSalesUsd":"11","adCostUsd":ad_cost,"returnRate":"0.01",
        "lossPerReturnUsd":"1","paybackDays":"55","investmentCny":"15000"}),
    )
}

fn reference<'a>(calc: &'a params::CalculationRecord, table: &str, key: &str) -> &'a Value {
    let mut refs = calc.param_refs.as_array().unwrap().iter();
    refs.find(|r| r["table"] == table && r["key"] == key)
        .unwrap_or_else(|| panic!("没有引用 {table}/{key}"))
}

// ---------- 参数与缺口 ----------

#[test]
fn loading_defaults_only_fills_missing_rules_and_never_replaces_a_confirmed_one() {
    let mut case = sourced();
    rates(&mut case.db);
    // 老用户已载入过选品规则，负责人还自己定了资金上限。
    activate_rules(&mut case.db);
    set(
        &mut case.db,
        "replenish_rule",
        "funding_cap_cny",
        number("70000"),
    );
    let before = params::list(&case.db).unwrap();
    let detail = case.detail();
    assert!(detail.can_load_rules);
    assert_eq!(detail.missing, ["缺少首批补货参数"]);
    // 简化表用不到补货参数，不能在那里提示载入：选品规则已经齐了，载入也解决不了它的问题。
    let view = shortlist::view(&case.db, &case.task, today()).unwrap();
    assert!(!view.can_load_defaults);

    assert!(shortlist::load_default_rules(&mut case.db, &agent(), today()).is_err());
    assert_eq!(params::list(&case.db).unwrap(), before);
    let loaded = shortlist::load_default_rules(&mut case.db, &human(), today()).unwrap();
    assert_eq!(loaded, 20, "21 条补货参数里已有 1 条");
    let after = params::list(&case.db).unwrap();
    assert!(before.iter().all(|rule| after.contains(rule)));
    let added: Vec<_> = after.iter().filter(|rule| !before.contains(rule)).collect();
    assert!(added.iter().all(|rule| rule.table == "replenish_rule"
        && rule.effective_from == TODAY
        && rule.confirmed_by.as_deref() == Some("human:local")));

    let detail = case.detail();
    assert!(!detail.can_load_rules && detail.missing.is_empty());
    let plan = case.preview(&Options::default()).unwrap();
    assert_eq!(plan.outcome.cap.amount, "70000");
    let again = shortlist::load_default_rules(&mut case.db, &human(), today()).unwrap();
    assert_eq!(again, 0);
}

/// 参数记录里的出处要能追到数字：需求文档给了数的写章节，没给的照实写是建议值。
#[test]
fn default_rules_cite_a_section_only_when_the_requirement_gives_the_number() {
    let mut case = sourced();
    shortlist::load_default_rules(&mut case.db, &human(), today()).unwrap();
    let cited: Vec<_> = params::list(&case.db)
        .unwrap()
        .into_iter()
        .filter(|rule| rule.table == "replenish_rule")
        .map(|rule| (rule.key, rule.document.unwrap()))
        .collect();
    assert_eq!(cited.len(), 21);
    let suggested = "【建议】值，需求文档未给出，见 docs/first-batch-plan.md";
    let mut without: Vec<_> = cited
        .iter()
        .filter(|(_, document)| document == suggested)
        .map(|(key, _)| key.as_str())
        .collect();
    without.sort_unstable();
    assert_eq!(
        without,
        [
            "ad_cost_share",
            "fba_cover_max_days_peak",
            "first_order_cover_days",
            "handover_days",
            "own_warehouse_days",
            "split_options",
        ]
    );
    let document = |key: &str| &cited.iter().find(|(name, _)| name == key).unwrap().1;
    assert_eq!(document("funding_cap_cny"), "总览第 3 节启动资金");
    assert_eq!(document("safety_days"), "需求-04 第 4.2 节");
    assert!(cited
        .iter()
        .filter(|(_, document)| document != suggested)
        .all(|(_, document)| document.contains(" 节")));
}

#[test]
fn every_gap_is_listed_at_once_and_nothing_is_filled_in() {
    let mut case = sourced();
    // 第二个候选只有售价，没有重量、尺寸和采购价。
    let items = json!({"items":[{"asin":"B0TEST0002","evidenceId":case.evidence}]});
    let submitted = invoke(
        &mut case.db,
        "candidates_submit",
        with(case.lease.clone(), items),
    );
    let complete = std::mem::replace(
        &mut case.candidate,
        submitted["candidateIds"][0].as_str().unwrap().into(),
    );
    let detail = case.detail();
    assert_eq!(
        detail.missing,
        [
            "缺少商品重量证据",
            "缺少商品长度证据",
            "缺少商品宽度证据",
            "缺少商品高度证据",
            "缺少采购价证据",
            "缺少首批补货参数",
            "缺少选品规则参数：screen_rule/top5_target_factor、\
             screen_rule/scenario_upside_factor、screen_rule/scenario_conservative_factor",
            "缺少已生效的成本方案（装箱、渠道和日销），或内容需要负责人核对",
            "2026-03-02 没有已生效的参数 cost_rule/season",
        ]
        .map(String::from)
    );
    assert!(detail.can_load_rules && detail.latest.is_none());
    assert_eq!(detail.defaults, plans::Defaults::default());
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "evidence_missing");
    assert!(detail
        .missing
        .iter()
        .all(|reason| error.message.contains(reason)));

    // 证据齐了，只缺参数。
    case.candidate = complete;
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "rules_unavailable");
    rates(&mut case.db);
    shortlist::load_default_rules(&mut case.db, &human(), today()).unwrap();
    assert!(case.preview(&Options::default()).is_ok());

    // 一条渠道缺报价时跳过它并说明，全部缺失才不能算。
    let quotes = "UPDATE ops_params SET status='voided' WHERE table_name='freight_quote'";
    case.db
        .execute(&format!("{quotes} AND param_key LIKE 'sea/%'"), [])
        .unwrap();
    let plan = case.preview(&Options::default()).unwrap().outcome;
    assert!(plan.plan.batches.iter().all(|batch| batch.channel == "air"));
    assert!(plan
        .skipped
        .iter()
        .any(|reason| reason.contains("渠道 sea")));
    case.db.execute(quotes, []).unwrap();
    assert_eq!(case.detail().missing, ["缺少有效的头程报价（air、sea）"]);
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "rate_unavailable");
    assert_eq!(case.calculations(), 0);
}

#[test]
fn a_missing_cost_plan_is_the_only_gap_when_nothing_else_is_missing() {
    let mut case = ready();
    void(&mut case.db, "selection.costPlan", "US/B0TEST0001");
    assert_eq!(
        case.detail().missing,
        ["缺少已生效的成本方案（装箱、渠道和日销），或内容需要负责人核对"]
    );
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "cost_plan_unavailable");
}

#[test]
fn only_the_screen_rules_a_plan_reads_can_block_it() {
    // 选品门槛用的规则与首批无关。
    let mut case = ready();
    void(&mut case.db, "screen_rule", "concentration_review_max");
    let detail = case.detail();
    assert!(detail.missing.is_empty() && !detail.can_load_rules);
    assert!(case.preview(&Options::default()).is_ok());

    // 情景系数缺了就算不了，写出是哪一条。
    let mut case = ready();
    void(&mut case.db, "screen_rule", "scenario_upside_factor");
    let detail = case.detail();
    assert_eq!(
        detail.missing,
        ["缺少选品规则参数：screen_rule/scenario_upside_factor"]
    );
    assert!(detail.can_load_rules);
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "rules_unavailable");

    // 市场分级只在推算日销时读，缺了可以自己填日销。
    let mut case = ready();
    void(&mut case.db, "screen_rule", "market_small_min_units");
    let detail = case.detail();
    assert!(detail.missing.is_empty() && detail.can_load_rules);
    let source = &detail.defaults.sales_source;
    assert!(
        source.contains("screen_rule/market_small_min_units"),
        "{source}"
    );
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "rules_unavailable");
    let manual = Options {
        sales: Some(vec![Phase {
            from_day: 0,
            daily_units: "20".into(),
        }]),
        ..Options::default()
    };
    assert!(case.preview(&manual).is_ok());
}

#[test]
fn an_invalid_rule_is_named_instead_of_being_replaced_by_the_default() {
    let mut case = ready();
    set(&mut case.db, "replenish_rule", "safety_days", number("-1"));
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "rate_unavailable");
    assert!(error.message.contains("replenish_rule/safety_days"));
    assert!(case.detail().missing[0].contains("replenish_rule/safety_days"));
}

/// 旺季到某天为止，之后又是淡季。
fn peak_until(db: &mut Connection, day: &str) {
    let end =
        "UPDATE ops_params SET effective_to=?1 WHERE param_key='season' AND effective_to IS NULL";
    assert_eq!(db.execute(end, [day]).unwrap(), 1);
    let mut input = param(None, 1, "0", Status::Active);
    (input.table, input.key) = ("cost_rule".into(), "season".into());
    input.content = Content::Json(json!("off_peak"));
    input.effective_from = day.into();
    params::save(db, &human(), input).unwrap();
}

/// 只留一个时段的报价，另一个时段的全部作废。
fn only_quotes(db: &Connection, season: &str) {
    let sql = "UPDATE ops_params SET status=CASE WHEN param_key LIKE '%/' || ?1 THEN 'active'
               ELSE 'voided' END WHERE table_name='freight_quote'";
    assert_eq!(db.execute(sql, [season]).unwrap(), 4);
}

/// 9 月底下单，生产完已经是旺季。只有旺季报价也能算，不能因为下单那天还是淡季就说缺报价。
#[test]
fn a_quote_for_the_season_the_batches_ship_in_is_enough() {
    let mut case = ready();
    case.today = date("2026-09-28");
    peak_from(&mut case.db, "2026-10-01");
    only_quotes(&case.db, "peak");
    assert_eq!(case.detail().missing, [""; 0]);
    let trial = case.preview(&Options::default()).unwrap();
    let saved = case.save(&human());
    assert_eq!(saved.outcome, trial.outcome);
    let shipped = saved.outcome.plan.batches.iter().map(|b| &b.ship_on);
    assert!(shipped.min().unwrap().as_str() >= "2026-10-01");
    // 过期判断、列表摘要和定款核对用的是同一套取数。
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    assert!(!case.detail().entry.latest.unwrap().stale);
    let checked = case.check().unwrap();
    assert_eq!(Some(case.confirm(&checked).unwrap()), saved.calculation_id);
}

/// 默认生产周期赶不上淡季，缩短后能赶上。不能因为默认值排不出方案就把表单藏起来。
#[test]
fn a_shorter_manual_lead_time_can_use_the_current_season() {
    let mut case = ready();
    case.today = date("2026-09-01");
    peak_from(&mut case.db, "2026-10-01");
    only_quotes(&case.db, "off_peak");
    set(
        &mut case.db,
        "replenish_rule",
        "production_days",
        number("40"),
    );
    let detail = case.detail();
    assert!(detail.missing.is_empty(), "{:?}", detail.missing);
    assert_eq!(detail.defaults.options.production_days, Some(40));
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "rate_unavailable");
    assert!(error.message.contains("旺季头程报价"));
    let earlier = Options {
        production_days: Some(0),
        order_units: Some(20),
        ..Options::default()
    };
    let saved = case.save_with(&human(), &earlier);
    assert!(saved
        .outcome
        .plan
        .batches
        .iter()
        .all(|b| b.ship_on.as_str() < "2026-10-01"));
    assert!(!case.detail().latest.unwrap().stale);
}

#[test]
fn a_peak_order_can_ship_off_peak_and_goes_stale_when_that_quote_disappears() {
    let mut case = ready();
    peak_from(&mut case.db, "2026-10-01");
    case.today = date("2026-12-19");
    peak_until(&mut case.db, "2027-01-01");
    only_quotes(&case.db, "off_peak");
    assert!(case.detail().missing.is_empty());
    // 生产 0 天、到仓 3 天、质检 7 天、贴标 2 天、交货 1 天，最早发出日正好是换季日。
    let first_day = Options {
        production_days: Some(0),
        order_units: Some(20),
        ..Options::default()
    };
    let saved = case.save_with(&human(), &first_day);
    assert_eq!(saved.outcome.plan.batches[0].ship_on, "2027-01-01");
    assert!(!case.detail().latest.unwrap().stale);
    only_quotes(&case.db, "peak");
    assert!(case.stale_reason().is_some());
    assert_eq!(case.refused().code, "first_batch_blocked");
}

/// 3 月 2 日下单，即使当天完工也要到 3 月 15 日才能发出。报价结束日不含当天。
#[test]
fn a_future_quote_must_overlap_a_possible_dispatch_day() {
    let mut case = ready();
    void(&mut case.db, "freight_quote", "air/off_peak");
    let quote = |db: &Connection, from: &str, until: &str| {
        let sql = "UPDATE ops_params SET effective_from=?1, effective_to=?2
                   WHERE table_name='freight_quote' AND param_key='sea/off_peak'";
        assert_eq!(db.execute(sql, [from, until]).unwrap(), 1);
    };
    let missing = "缺少有效的头程报价（air、sea）";
    quote(&case.db, "2026-03-03", "2026-03-15");
    assert_eq!(case.detail().missing, [missing]);
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "rate_unavailable");
    assert_eq!(error.message, format!("还不能测算：{missing}。"));

    // 只覆盖最早一天的报价也不能挡住人调整生产周期。
    quote(&case.db, "2026-03-15", "2026-03-16");
    assert!(case.detail().missing.is_empty());

    // 下单日有效的报价即便发货前到期，仍可作为同时段的估算依据。
    quote(&case.db, TODAY, "2026-03-03");
    assert!(case.detail().missing.is_empty());
    assert!(case.preview(&Options::default()).is_ok());

    // 淡季报价只在旺季有效，旺季过后又会是淡季，也没有一天可以用。
    let mut case = ready();
    peak_from(&mut case.db, "2026-04-01");
    peak_until(&mut case.db, "2026-06-01");
    only_quotes(&case.db, "off_peak");
    void(&mut case.db, "freight_quote", "air/off_peak");
    quote(&case.db, "2026-04-01", "2026-06-01");
    assert_eq!(case.detail().missing, [missing]);
    quote(&case.db, "2026-04-01", "2026-06-02");
    assert!(case.detail().missing.is_empty());
}

/// 旧数据可能有重叠的有效期。冲突段不可用，但不应遮住后面已经明确的那段。
#[test]
fn a_unique_quote_after_a_conflict_can_be_saved_and_checked_again() {
    let mut case = ready();
    void(&mut case.db, "freight_quote", "air/off_peak");
    next_quote(&mut case.db, "sea/off_peak", "2026-03-07", "5");
    let overlap = "UPDATE ops_params SET effective_from='2026-03-03',effective_to=?1
                   WHERE param_key='sea/off_peak' AND effective_to IS NOT NULL";
    assert_eq!(case.db.execute(overlap, ["2026-03-10"]).unwrap(), 1);
    assert!(case.detail().missing.is_empty());
    let saved = case.save(&human());
    assert_eq!(saved.outcome.plan.batches[0].ship_on, "2026-03-23");
    let calc = params::get_calculation(&case.db, &saved.calculation_id.unwrap()).unwrap();
    let used = calc.param_refs.as_array().unwrap();
    // 报价自 7 日生效，直到 10 日才没有冲突。展示的生效期仍来自原始报价。
    assert!(used
        .iter()
        .any(|q| q["key"] == "sea/off_peak" && q["effectiveFrom"] == "2026-03-07"));
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));

    // 把冲突延长到可发货日后，旧方案必须重新核对，不能继续定款。
    assert_eq!(case.db.execute(overlap, ["2026-04-01"]).unwrap(), 1);
    assert!(case.stale_reason().is_some());
    assert!(case.finalizable().is_err());
}

/// 两份未来报价都在能发货前生效，但只有冲突段能和发货期重叠。
#[test]
fn overlapping_days_do_not_qualify_as_a_dispatch_window() {
    let mut case = ready();
    void(&mut case.db, "freight_quote", "air/off_peak");
    next_quote(&mut case.db, "sea/off_peak", "2026-03-12", "5");
    let sql = "UPDATE ops_params SET effective_from=MAX(effective_from, '2026-03-03'),
               effective_to='2026-04-01' WHERE param_key='sea/off_peak'";
    assert_eq!(case.db.execute(sql, []).unwrap(), 2);
    assert_eq!(case.detail().missing, ["缺少有效的头程报价（air、sea）"]);
}

/// 模拟旧数据里完全落在长期海运报价内的第二份报价。两份报价都有的日子不能走海运。
fn nested_quote(db: &mut Connection, from: &str, until: Option<&str>) {
    next_quote(db, "sea/off_peak", from, "5");
    let sql = "UPDATE ops_params SET effective_to=CASE WHEN effective_from=?1 THEN ?2 END
               WHERE table_name='freight_quote' AND param_key='sea/off_peak'";
    assert_eq!(db.execute(sql, (from, until)).unwrap(), 2);
}

#[test]
fn a_quote_nested_on_the_saved_dispatch_day_blocks_finalization() {
    let mut case = ready();
    void(&mut case.db, "freight_quote", "air/off_peak");
    let options = Options {
        order_units: Some(100),
        ..Options::default()
    };
    let saved = case.save_with(&human(), &options);
    assert!(case.check().is_ok());
    let day = &saved.outcome.plan.batches[0].ship_on;
    let next = date(day).succ_opt().unwrap().to_string();
    nested_quote(&mut case.db, day, Some(&next));
    assert!(case.stale_reason().is_some());
    assert!(case.finalizable().is_err());
    // 隔天下单绕过了冲突日，但仍须重新确认原来保存的发货安排。
    case.today = date("2026-03-03");
    assert_eq!(case.refused().code, "first_batch_blocked");
}

#[test]
fn removing_a_nested_quote_requires_a_fresh_plan() {
    let mut case = ready();
    nested_quote(&mut case.db, "2026-03-20", Some("2026-04-01"));
    case.save(&human());
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    let sql = "UPDATE ops_params SET status='voided'
               WHERE param_key='sea/off_peak' AND effective_from='2026-03-20'";
    assert_eq!(case.db.execute(sql, []).unwrap(), 1);
    assert!(case.stale_reason().is_some());
    assert!(case.finalizable().is_err());
}

#[test]
fn an_elapsed_conflict_alone_does_not_invalidate_a_saved_plan() {
    let mut case = ready();
    nested_quote(&mut case.db, "2026-03-04", Some("2026-03-06"));
    case.save(&human());
    case.today = date("2026-03-06");
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
}

#[test]
fn an_estimate_must_not_replace_conflicting_quotes_at_dispatch() {
    let mut case = ready();
    void(&mut case.db, "freight_quote", "air/off_peak");
    nested_quote(&mut case.db, "2026-03-12", None);
    assert_eq!(case.detail().missing, ["缺少有效的头程报价（air、sea）"]);
}

/// 最早发出日以后的时段一份报价都没有才算缺。能不能排上要算了才知道，排不上时写明渠道和时段。
#[test]
fn quotes_that_no_batch_can_use_do_not_count_and_the_reason_names_the_season() {
    let missing = "缺少有效的旺季头程报价（air、sea）";
    let refused = |case: &mut Case, options: &Options| {
        let error = case.preview(options).unwrap_err();
        assert_eq!(error.code, "rate_unavailable");
        error.message
    };
    let mut case = ready();
    peak_from(&mut case.db, "2026-10-01");
    only_quotes(&case.db, "off_peak");
    let gap = format!("还不能测算：{missing}。");
    // 即使当天完工也要等 13 天，10 月才发得出，之后不再有淡季。
    for ordered in ["2026-09-18", "2026-09-20", "2026-09-28"] {
        case.today = date(ordered);
        assert_eq!(case.detail().missing, [missing]);
        assert_eq!(refused(&mut case, &Options::default()), gap);
    }

    // 提前一天下单，生产天数可改成 0，最早 9 月 30 日发。填 20 天就进了旺季。
    case.today = date("2026-09-17");
    assert_eq!(case.detail().missing, [""; 0]);
    let slow = Options {
        production_days: Some(20),
        ..Options::default()
    };
    assert_eq!(refused(&mut case, &slow), gap);
    // 按规则也要先到自己仓库、质检和贴标，第 1 批 10 月才发。
    let unquoted = |day: &str| {
        format!(
            "渠道 air：{day} 没有已生效的旺季头程报价；渠道 sea：{day} 没有已生效的旺季头程报价"
        )
    };
    let reason = refused(&mut case, &Options::default());
    assert_eq!(reason, unquoted("2026-09-17"));

    // 旺季之后还有淡季，后面的批次可能用得上，不算缺。
    peak_until(&mut case.db, "2027-01-15");
    case.today = date("2026-09-28");
    assert_eq!(case.detail().missing, [""; 0]);
    let reason = refused(&mut case, &Options::default());
    assert_eq!(reason, unquoted("2026-09-28"));
    // 只有一个渠道时也写明渠道，不给参数键名；报价过期同样写明。
    let sea = "UPDATE ops_params SET status='voided' WHERE param_key LIKE 'sea/%'";
    case.db.execute(sea, []).unwrap();
    let mut plan = cost::sample_parameters()["selection.costPlan"]["US/B0TEST0001"].take();
    plan["channels"] = json!(["air"]);
    set(
        &mut case.db,
        "selection.costPlan",
        "US/B0TEST0001",
        Content::Json(plan),
    );
    let reason = refused(&mut case, &Options::default());
    assert_eq!(reason, "渠道 air：2026-09-28 没有已生效的旺季头程报价");
    let expired = "UPDATE ops_params SET status='active', effective_to='2026-09-01'
                   WHERE param_key='air/peak'";
    assert_eq!(case.db.execute(expired, []).unwrap(), 1);
    let reason = refused(&mut case, &Options::default());
    assert_eq!(
        reason,
        "渠道 air：旺季头程报价已于 2026-09-01 结束，2026-09-28 没有可用版本"
    );
    let future = "UPDATE ops_params SET effective_from='2027-10-01', effective_to=NULL
                  WHERE param_key='air/peak'";
    assert_eq!(case.db.execute(future, []).unwrap(), 1);
    let reason = refused(&mut case, &Options::default());
    assert_eq!(
        reason,
        "渠道 air：旺季头程报价自 2027-10-01 起生效，2026-09-28 尚未生效"
    );
}

// ---------- 试算与保存 ----------

#[test]
fn a_missing_comparison_quote_does_not_block_a_priced_split() {
    let mut case = ready();
    // 分两批时首批 450 件在 3 月 24 日发，下一批 4 月才发。
    // 一次贴完 900 件要多两天，3 月 26 日只缺这一天所处的旺季报价。
    peak_from(&mut case.db, "2026-03-25");
    peak_until(&mut case.db, "2026-04-01");
    only_quotes(&case.db, "off_peak");
    set(
        &mut case.db,
        "replenish_rule",
        "split_options",
        Content::Json(json!([["0.5", "0.5"]])),
    );
    let options = Options {
        order_units: Some(900),
        sales: Some(vec![Phase {
            from_day: 0,
            daily_units: "10".into(),
        }]),
        ..Options::default()
    };
    let preview = case.preview(&options).unwrap();
    let saved = case.save_with(&human(), &options);
    assert_eq!(saved.outcome, preview.outcome);
    let batches = &saved.outcome.plan.batches;
    assert_eq!(batches[0].ship_on, "2026-03-24");
    assert!(batches[1].ship_on.as_str() >= "2026-04-01");
    assert!(saved.outcome.baseline.is_none());
    assert!(saved
        .outcome
        .skipped
        .iter()
        .any(|reason| reason.contains("一次全部发出") && reason.contains("旺季头程报价")));
    assert_eq!(case.stale_reason(), None);
    case.db
        .execute(
            "UPDATE ops_params SET status='active' WHERE param_key='air/peak'",
            [],
        )
        .unwrap();
    assert!(case.stale_reason().is_some());
    let restored = case.preview(&options).unwrap();
    assert!(restored.outcome.baseline.is_some());
}

#[test]
fn a_season_assumption_counts_before_ranking_channels() {
    let mut case = ready();
    set(
        &mut case.db,
        "replenish_rule",
        "split_options",
        Content::Json(json!([["1"]])),
    );
    let options = Options {
        order_units: Some(100),
        ..Options::default()
    };
    let first = case.preview(&options).unwrap();
    assert_eq!(first.outcome.plan.batches[0].channel, "sea");
    // 3 月 22 日发货，空运 3 月 31 日上架，较便宜的海运 4 月 21 日上架。
    let sql = "UPDATE ops_params SET effective_to='2026-04-01' WHERE param_key='season'";
    assert_eq!(case.db.execute(sql, []).unwrap(), 1);
    let trial = case.preview(&options).unwrap();
    assert_eq!(trial.outcome.plan.batches[0].channel, "air");
    let comparison = trial.outcome.baseline.unwrap();
    assert_eq!(comparison.batches[0].channel, "sea");
    assert!(comparison.issues.iter().any(|i| i.code == "season_assumed"));
}

#[test]
fn repeating_daily_sales_do_not_add_a_carton_or_a_sell_out_day() {
    let mut case = ready();
    set(
        &mut case.db,
        "replenish_rule",
        "split_options",
        Content::Json(json!([["1"]])),
    );
    set(
        &mut case.db,
        "replenish_rule",
        "sales_ramp",
        Content::Json(json!([{"fromDay":0,"share":"1"}])),
    );
    for (factor, units) in [("1.1", 3300), ("1", 3000)] {
        set(
            &mut case.db,
            "screen_rule",
            "top5_target_factor",
            number(factor),
        );
        // 1,000 件 × 系数 ÷ 30 × 90 恰好是整箱，日销循环小数往上或往下舍入都会算错。
        let trial = case.preview(&Options::default()).unwrap();
        assert_eq!(trial.outcome.plan.units, units);
        assert_eq!(trial.outcome.plan.batches[0].days_to_sell, 90);
        assert!(trial.outcome.finalizable);
    }
}

#[test]
fn a_saved_plan_keeps_the_evidence_and_parameter_versions_behind_every_number() {
    let mut case = ready();
    let writes = case.db.total_changes();
    let trial = case.preview(&Options::default()).unwrap();
    assert_eq!(case.db.total_changes(), writes, "试算不写库");
    assert!(trial.calculation_id.is_none() && trial.calculated_by.is_none());
    // 14 × 10.5 + 14 × 21 + 62 × 35 = 2611 件，凑整箱 2620；货款 2620 × 7.99。
    let plan = &trial.outcome.plan;
    assert_eq!(plan.units, 2620);
    assert_eq!(plan.batches.iter().map(|b| b.units).sum::<u32>(), 2620);
    let paid: Vec<_> = trial.outcome.events.iter().take(2).collect();
    assert_eq!(
        paid.iter().map(|e| e.amount.as_str()).collect::<Vec<_>>(),
        ["-6280.14", "-14653.66"]
    );
    // 全部货款加前三批的国内处理费（0.7 元/件）和海运（0.8 元/件）：20933.8 + 1570 × 1.5。
    assert_eq!(plan.peak.amount, "23288.8");
    assert_eq!(plan.peak_on, "2026-04-19");
    assert_eq!(trial.outcome.cap.amount, "50000");
    assert!(trial.outcome.finalizable);

    let params_before = count(&case.db, "SELECT count(*) FROM ops_params");
    let audits = audit::list(&case.db).unwrap().len();
    let saved = case.save(&human());
    assert_eq!(saved.outcome, trial.outcome);
    assert_eq!(saved.inputs, trial.inputs);
    assert_eq!(saved.calculated_by.as_deref(), Some("human:local"));
    assert!(!saved.stale && saved.stale_reason.is_none());
    let id = saved.calculation_id.unwrap();
    let calc = params::get_calculation(&case.db, &id).unwrap();
    assert_eq!(calc.kind, "replenish.firstBatch");
    assert_eq!(calc.task_id.as_ref(), Some(&case.task));
    assert_eq!(calc.as_of, TODAY);
    assert_eq!(calc.input["candidateId"], case.candidate);
    assert_eq!(calc.output, json!(saved.outcome));
    // 六项成本数据和两项市场数据都能追到证据，采购价来自单独的 1688 摘录。
    let metrics = calc.input["metrics"].as_array().unwrap();
    assert_eq!(metrics.len(), 8);
    assert!(metrics.iter().all(|m| m["origin"]["fetchedAt"].is_string()
        && m["origin"]["requestedBy"] == "agent:a1"
        && (m["origin"]["evidenceId"] == case.evidence) == (m["name"] != "purchase_price")));
    for (table, key) in [
        ("replenish_rule", "funding_cap_cny"),
        ("replenish_rule", "split_options"),
        ("replenish_rule", "sales_ramp"),
        ("screen_rule", "top5_target_factor"),
        ("screen_rule", "scenario_conservative_factor"),
        ("selection.costPlan", "US/B0TEST0001"),
        ("freight_quote", "sea/off_peak"),
        ("storage_monthly", "standard"),
        ("exchange_rate", "USD_CNY"),
    ] {
        assert_eq!(reference(&calc, table, key)["version"], 1, "{table}/{key}");
    }
    let lines = calc.breakdown.as_array().unwrap();
    assert_eq!(lines.len(), saved.lines.len());
    assert!(lines
        .iter()
        .any(|line| line["item"] == "资金上限" && line["params"][0]["key"] == "funding_cap_cny"));

    let entries = audit::list(&case.db).unwrap();
    assert_eq!(entries.len(), audits + 1);
    let entry = entries.iter().find(|e| e.entity_id == id).unwrap();
    assert_eq!(entry.actor, "human:local");
    let params_after = count(&case.db, "SELECT count(*) FROM ops_params");
    assert_eq!(params_after, params_before);
}

#[test]
fn manual_inputs_apply_to_this_plan_only_and_are_marked_as_manual() {
    let mut case = ready();
    let params_before = params::list(&case.db).unwrap();
    let options = Options {
        order_units: Some(305),
        production_days: Some(20),
        minimum_order: Some(300),
        deposit_share: Some("0.5".into()),
        ad_cost_usd: Some("1.25".into()),
        sales: Some(vec![Phase {
            from_day: 0,
            daily_units: "5".into(),
        }]),
    };
    let plan = case.save_with(&human(), &options);
    // 305 件凑整 31 箱；3 月 2 日 + 生产 20 + 到仓 3 + 质检 7；定金 310 × 7.99 × 0.5。
    assert_eq!(plan.outcome.plan.units, 310);
    assert_eq!(plan.outcome.ready_on, "2026-04-01");
    assert_eq!(plan.outcome.events[0].amount, "-1238.45");
    // 界面按这些名称和写法核对哪些值还没有填回，改动时要和 `PlanForm.tsx` 一起改。
    let manual: Vec<_> = plan
        .inputs
        .iter()
        .filter(|input| input.origin == Origin::Manual)
        .map(|input| (input.label.as_str(), input.value.as_str()))
        .collect();
    assert_eq!(
        manual,
        [
            ("上架后第 0 天起日销", "5"),
            ("起订量", "300"),
            ("下单件数", "305"),
            ("生产天数", "20"),
            ("定金比例", "50"),
            ("单件广告费", "1.25"),
        ]
    );
    let id = plan.calculation_id.unwrap();
    let calc = params::get_calculation(&case.db, &id).unwrap();
    assert_eq!(calc.input["options"], json!(options));
    assert_eq!(calc.calculated_by, "human:local");
    // 不写回参数表；重新打开仍是平台默认值，已存方案里能看出哪些是人填的。
    assert_eq!(params::list(&case.db).unwrap(), params_before);
    let detail = case.detail();
    assert_eq!(detail.defaults.options.order_units, Some(2620));
    assert_eq!(detail.latest.unwrap().inputs, plan.inputs);
}

/// 乐观日销 10.5 × 1.3 ÷ 1.05 正好是 13 件，第 14 天起 26 件：第 1 批 260 件在第 17 天卖完。
/// 倍数取整会让每天少一点点，卖完日和第 2 批的最晚发出日都晚一天，安全天数就不够了。
#[test]
fn later_batches_are_scheduled_with_the_exact_sales_multiples() {
    let mut case = ready();
    case.today = date("2026-12-31");
    let options = Options {
        production_days: Some(10),
        minimum_order: Some(100),
        deposit_share: Some("0.4".into()),
        ad_cost_usd: Some("2.5".into()),
        ..Options::default()
    };
    let saved = case.save_with(&human(), &options);
    let batches = &saved.outcome.plan.batches;
    let units: Vec<_> = batches.iter().map(|b| b.units).collect();
    assert_eq!(units, [260, 530, 780, 1050]);
    // 2 月 23 日上架，第 17 天是 3 月 12 日；提前 7 天上架，再减上架 7 天和海运 23 天。
    assert_eq!(batches[0].shelf_on, "2027-02-23");
    let latest: Vec<_> = batches
        .iter()
        .map(|b| b.latest_ship_on.as_deref())
        .collect();
    assert_eq!(
        latest,
        [
            None,
            Some("2027-02-03"),
            Some("2027-02-20"),
            Some("2027-03-10")
        ]
    );

    // 输入和明细都留完整的商，按记录能复算出同样的日期。
    let id = saved.calculation_id.unwrap();
    let calc = params::get_calculation(&case.db, &id).unwrap();
    for (label, value) in [
        ("乐观销量倍数", "1.2380952380952380952380952381"),
        ("保守销量倍数", "0.6666666666666666666666666667"),
    ] {
        let named = |list: &Value, key: &str| -> Vec<String> {
            let rows = list.as_array().unwrap().iter();
            rows.filter(|row| row[key].as_str().unwrap().starts_with(label))
                .map(|row| row["value"].as_str().unwrap().into())
                .collect()
        };
        assert_eq!(named(&calc.input["inputs"], "label"), [value]);
        assert_eq!(named(&calc.breakdown, "item"), [value, value]);
    }
}

#[test]
fn defaults_name_their_source_and_prefer_the_more_specific_one() {
    let mut case = ready();
    let phases = |values: [&str; 3]| {
        let days = [0, 14, 28].into_iter().zip(values);
        Some(
            days.map(|(from_day, units)| Phase {
                from_day,
                daily_units: units.into(),
            })
            .collect(),
        )
    };
    let detail = case.detail();
    let expected = Options {
        order_units: Some(2620),
        production_days: Some(7),
        minimum_order: Some(10),
        deposit_share: Some("0.3".into()),
        // 售价 12.39 × 广告费占比 0.2。
        ad_cost_usd: Some("2.478".into()),
        sales: phases(["10.5", "21", "35"]),
    };
    assert_eq!(detail.defaults.options, expected);
    assert_eq!(
        detail.defaults.sales_source,
        "第 5 名月销 1000 件 × 目标系数 1.05 ÷ 30 = 每天 35 件，再按上架后的爬坡比例分段。"
    );

    // 微小市场财务假设里的广告费优先于通用比例。
    set(
        &mut case.db,
        "selection.microPlan",
        "US/B0TEST0001",
        micro_plan("1.1"),
    );
    let plan = case.preview(&Options::default()).unwrap();
    let ads = |plan: &FirstBatch| {
        let mut inputs = plan.inputs.iter();
        let ads = inputs.find(|input| input.label == "单件广告费").unwrap();
        (
            ads.value.clone(),
            ads.origin,
            ads.reference.as_ref().map(|r| r.table.clone()),
        )
    };
    assert_eq!(
        ads(&plan),
        (
            "1.1".into(),
            Origin::Param,
            Some("selection.microPlan".into())
        )
    );
    let manual = Options {
        ad_cost_usd: Some("0.9".into()),
        ..Options::default()
    };
    let plan = case.preview(&manual).unwrap();
    assert_eq!(ads(&plan), ("0.9".into(), Origin::Manual, None));

    // 没有市场证据时退回成本方案的日销 2 件，并写明依据。
    case.db
        .execute(
            "UPDATE ops_metrics SET deleted=1 WHERE name='rank5_monthly_units'",
            [],
        )
        .unwrap();
    let detail = case.detail();
    assert_eq!(detail.defaults.options.sales, phases(["0.6", "1.2", "2"]));
    assert!(detail
        .defaults
        .sales_source
        .starts_with("缺市场证据，按成本方案的日销每天 2 件"));
}

#[test]
fn malformed_options_are_refused_with_a_reason_before_anything_is_read_or_written() {
    let mut case = ready();
    let phase = |from_day, units: &str| Phase {
        from_day,
        daily_units: units.into(),
    };
    let none = Options::default;
    #[rustfmt::skip]
    let cases = [
        (Options { order_units: Some(0), ..none() }, "下单件数"),
        (Options { minimum_order: Some(10_000_000), ..none() }, "起订量"),
        (Options { production_days: Some(366), ..none() }, "生产天数"),
        (Options { deposit_share: Some("1.01".into()), ..none() }, "定金比例"),
        (Options { deposit_share: Some("30%".into()), ..none() }, "定金比例"),
        (Options { deposit_share: Some("0.12345".into()), ..none() }, "定金比例"),
        (Options { ad_cost_usd: Some("-1".into()), ..none() }, "单件广告费"),
        (Options { ad_cost_usd: Some("1e3".into()), ..none() }, "单件广告费"),
        (Options { ad_cost_usd: Some("1.23456".into()), ..none() }, "单件广告费"),
        (Options { sales: Some(vec![]), ..none() }, "日销"),
        (Options { sales: Some(vec![phase(0, "1"); 21]), ..none() }, "日销"),
        (Options { sales: Some(vec![phase(1, "5")]), ..none() }, "日销"),
        (Options { sales: Some(vec![phase(0, "5"), phase(0, "6")]), ..none() }, "日销"),
        (Options { sales: Some(vec![phase(0, "5"), phase(730, "6")]), ..none() }, "日销"),
        (Options { sales: Some(vec![phase(0, "0")]), ..none() }, "日销"),
        (Options { sales: Some(vec![phase(0, "1.2345")]), ..none() }, "日销"),
        (Options { sales: Some(vec![phase(0, "NaN")]), ..none() }, "日销"),
    ];
    for (options, field) in cases {
        let error = case.preview(&options).unwrap_err();
        assert_eq!(error.code, "first_batch_invalid", "{options:?}");
        assert!(error.message.contains(field), "{options:?} {error:?}");
        let candidate = case.candidate.clone();
        let saved = plans::record(&mut case.db, &human(), &candidate, &options, today());
        assert_eq!(saved.unwrap_err(), error);
    }
    // 格式合法但排不出方案时，也给出原因。
    let low = Options {
        order_units: Some(20),
        minimum_order: Some(500),
        ..none()
    };
    let error = case.preview(&low).unwrap_err();
    assert_eq!(error.code, "first_batch_invalid");
    assert!(error.message.contains("起订量"));
    assert_eq!(case.calculations(), 0);
}

#[test]
fn nothing_is_saved_when_the_inputs_change_while_the_plan_is_being_computed() {
    let mut case = ready();
    let options = Options::default();
    let mut attempt = |change: &dyn Fn(&mut Connection)| {
        let draft = plans::compute(&mut case.db, &case.candidate, &options, today()).unwrap();
        // 计算期间没有占着事务，别的写入可以照常完成。
        change(&mut case.db);
        let tx = case.db.transaction().unwrap();
        let saved = draft.save(&tx, &human(), today());
        tx.commit().unwrap();
        saved.map_err(|error| error.code)
    };
    assert!(attempt(&|_| {}).is_ok());
    let cap = |db: &mut Connection| set(db, "replenish_rule", "funding_cap_cny", number("40000"));
    assert_eq!(attempt(&cap), Err("first_batch_changed"));
    let price = |db: &mut Connection| {
        db.execute(
            "UPDATE ops_metrics SET value='11.99' WHERE name='price'",
            [],
        )
        .unwrap();
    };
    assert_eq!(attempt(&price), Err("first_batch_changed"));
    // 早已失效的报价和淡旺季不在当天的快照里，但倒推到今天之前的日期会用到。
    for (table, key) in [("freight_quote", "sea/off_peak"), ("cost_rule", "season")] {
        let lapsed = |db: &mut Connection| {
            let mut old = param(None, 1, "0", Status::Active);
            old.content = Content::Json(cost::sample_parameters()[table][key].clone());
            (old.table, old.key) = (table.into(), key.into());
            (old.effective_from, old.effective_to) =
                ("2025-01-01".into(), Some("2025-06-01".into()));
            params::save(db, &human(), old).unwrap();
        };
        assert_eq!(attempt(&lapsed), Err("first_batch_changed"), "{key}");
    }
    let evidence = |db: &mut Connection| {
        db.execute("UPDATE ops_evidence SET deleted=1 WHERE source='1688'", [])
            .unwrap();
    };
    assert_eq!(attempt(&evidence), Err("first_batch_changed"));
    assert_eq!(case.calculations(), 1);
}

// ---------- 最近方案、过期与定款 ----------

#[test]
fn only_plans_saved_by_a_person_count_as_the_latest() {
    let mut case = ready();
    case.save(&agent());
    assert!(case.detail().latest.is_none());
    assert!(case.detail().entry.latest.is_none());
    assert_eq!(case.finalizable().unwrap_err(), "还没有人保存过首批方案");
    let first = case.save(&human());
    let second = case.save(&human());
    assert_ne!(first.calculation_id, second.calculation_id);
    case.save(&agent());
    let detail = case.detail();
    let brief = detail.entry.latest.unwrap();
    assert_eq!(Some(&brief.calculation_id), second.calculation_id.as_ref());
    assert_eq!(
        (brief.units, brief.batches),
        (2620, second.outcome.plan.batches.len())
    );
    assert_eq!(brief.peak, second.outcome.plan.peak);
    assert_eq!(
        brief.complete_per_unit,
        second.outcome.plan.complete_per_unit
    );
    assert!(brief.finalizable && !brief.stale);
    assert_eq!(detail.latest, Some(second));
    assert_eq!(case.calculations(), 4, "历史方案都保留");
}

#[test]
fn the_shortlist_shows_the_saved_plan_and_keeps_its_own_results_unchanged() {
    let mut case = ready();
    case.today = real_today();
    let row = |case: &Case, ship_on: &str| {
        let view = shortlist::view(&case.db, &case.task, date(ship_on)).unwrap();
        json!(view)["rows"][0].clone()
    };
    let before = row(&case, TODAY);
    assert_eq!(before["firstBatch"], Value::Null);
    case.save(&agent());
    assert_eq!(row(&case, TODAY), before, "Agent 的试算不算");
    case.save(&human());
    let mut after = row(&case, TODAY);
    let brief = json!(case.detail().entry.latest);
    assert_eq!(after["firstBatch"].take(), brief);
    assert_eq!(after, before, "成本试算、门槛和结论不受影响");
    // 计划发货日期只影响成本试算；方案是否过期按当天判断。
    assert_eq!(row(&case, "2026-10-08")["firstBatch"], brief);
    set(&mut case.db, "replenish_rule", "safety_days", number("8"));
    assert_eq!(row(&case, TODAY)["firstBatch"]["stale"], true);
}

#[test]
fn a_plan_goes_stale_when_any_parameter_season_or_evidence_it_used_changes() {
    let reason = |change: &dyn Fn(&mut Case)| {
        let mut case = ready();
        case.save(&human());
        change(&mut case);
        let latest = case.detail().latest.unwrap();
        assert_eq!(latest.stale, latest.stale_reason.is_some());
        assert_eq!(latest.stale, case.finalizable().is_err());
        assert_eq!(latest.stale, case.detail().entry.latest.unwrap().stale);
        latest.stale_reason
    };
    // 没有用到的参数和指标不影响。
    let unrelated = |case: &mut Case| {
        set(
            &mut case.db,
            "screen_rule",
            "concentration_review_max",
            number("0.5"),
        );
        case.db
            .execute("UPDATE ops_metrics SET value='1' WHERE name='bsr'", [])
            .unwrap();
    };
    assert_eq!(reason(&unrelated), None);

    let sql = |text: &'static str| {
        move |case: &mut Case| {
            assert!(case.db.execute(text, []).unwrap() > 0);
        }
    };
    let cap = |case: &mut Case| {
        set(
            &mut case.db,
            "replenish_rule",
            "funding_cap_cny",
            number("70000"),
        );
    };
    let quote = "UPDATE ops_params SET effective_to='2026-03-02' WHERE param_key='sea/off_peak'";
    // 旺季从 10 月才开始，对今天的参数快照没有影响，但会改变后面批次的头程和配送费。
    let season = |case: &mut Case| peak_from(&mut case.db, "2026-10-01");
    for (change, expected) in [
        (
            &cap as &dyn Fn(&mut Case),
            "所用参数已更新或失效：replenish_rule/funding_cap_cny。",
        ),
        (
            &sql(quote),
            "所用参数已更新或失效：freight_quote/sea/off_peak。",
        ),
        (&season, "淡旺季参数已更新。"),
        (
            &sql("UPDATE ops_metrics SET value='11.99' WHERE name='price'"),
            "所用证据已更新或失效：售价。",
        ),
        (
            &sql("UPDATE ops_metrics SET value='900' WHERE name='rank5_monthly_units'"),
            "所用证据已更新或失效：第 5 名月销量。",
        ),
        (
            &sql("UPDATE ops_evidence SET deleted=1"),
            "所用证据已更新或失效：商品重量、商品长度、商品宽度、商品高度、售价 等 8 项。",
        ),
    ] {
        assert_eq!(reason(change).as_deref(), Some(expected));
    }
}

/// 保存时用到的都没变，但后来有了更优先的来源，或能用的渠道多了。
#[test]
fn a_plan_goes_stale_when_a_new_source_would_change_it() {
    let nothing = |_: &mut Case| {};
    let sql = |text: &'static str| {
        move |case: &mut Case| {
            assert!(case.db.execute(text, []).unwrap() > 0);
        }
    };
    let assumptions = |case: &mut Case| {
        let table = "selection.microPlan";
        set(&mut case.db, table, "US/B0TEST0001", micro_plan("8"));
    };
    let rank5 = "UPDATE ops_metrics SET deleted=1 WHERE name='rank5_monthly_units'";
    let rank5_back = "UPDATE ops_metrics SET deleted=0 WHERE name='rank5_monthly_units'";
    let sea = "UPDATE ops_params SET status='voided' WHERE param_key LIKE 'sea/%'";
    let sea_back = "UPDATE ops_params SET status='active' WHERE param_key LIKE 'sea/%'";
    type Change<'a> = &'a dyn Fn(&mut Case);
    for (before, after, peaks, reason) in [
        (
            &nothing as Change,
            &assumptions as Change,
            ["23288.8", "55665.62"],
            "保存后有了新的来源：selection.microPlan/US/B0TEST0001。",
        ),
        (
            &sql(rank5),
            &sql(rank5_back),
            ["1333.5", "23288.8"],
            "保存后有了新的来源：Top100 月销量、第 5 名月销量。",
        ),
        (
            &sql(sea),
            &sql(sea_back),
            ["22908.8", "23288.8"],
            "保存后有了新的来源：freight_quote/sea/off_peak、freight_quote/sea/peak。",
        ),
    ] {
        let mut case = ready();
        before(&mut case);
        let saved = case.save(&human()).outcome;
        assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
        after(&mut case);
        let now = case.preview(&Options::default()).unwrap().outcome;
        assert_eq!([saved.plan.peak.amount, now.plan.peak.amount], peaks);
        assert_eq!(case.stale_reason().as_deref(), Some(reason));
        assert!(case.finalizable().unwrap_err().contains("已过期"));
        assert!(case.detail().entry.latest.unwrap().stale);
    }

    // 人工填写的值优先，后来有了别的来源也不受影响。
    let mut case = ready();
    let manual = Options {
        ad_cost_usd: Some("2".into()),
        ..Options::default()
    };
    let saved = case.save_with(&human(), &manual).outcome;
    assumptions(&mut case);
    assert_eq!(case.preview(&manual).unwrap().outcome, saved);
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
}

/// 每批按发出那天的报价算，下单时还没生效的报价也会用到，要能保存，也要盯着它变没变。
#[test]
fn a_quote_that_starts_after_the_order_is_used_cited_and_watched() {
    let sea = "sea/off_peak";
    let next = |db: &mut Connection| next_quote(db, sea, "2026-03-20", "5");
    let mut case = ready();
    next(&mut case.db);
    let saved = case.save(&human());
    // 首批 03-23 发出。海运每件从 0.8 元变成 1 元：20933.8 + 1570 × (0.7 + 1)。
    assert_eq!(saved.outcome.plan.batches[0].ship_on, "2026-03-23");
    assert_eq!(saved.outcome.plan.peak.amount, "23602.8");
    let id = saved.calculation_id.unwrap();
    let calc = params::get_calculation(&case.db, &id).unwrap();
    let refs = calc.param_refs.as_array().unwrap().iter();
    let mut cited: Vec<_> = refs
        .filter(|r| r["key"] == sea)
        .map(|r| r["effectiveFrom"].as_str().unwrap())
        .collect();
    cited.sort_unstable();
    assert_eq!(cited, ["2026-01-01", "2026-03-20"]);

    for day in [TODAY, "2026-03-19"] {
        case.today = date(day);
        assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    }
    // 下单时那份到期，和其他参数到期一样要重新测算。
    case.today = date("2026-03-20");
    let reason = "所用参数已更新或失效：freight_quote/sea/off_peak。";
    assert_eq!(case.stale_reason().as_deref(), Some(reason));

    type Change<'a> = &'a dyn Fn(&mut Connection);
    let void = |db: &mut Connection| {
        let sql = "UPDATE ops_params SET status='voided' WHERE effective_from='2026-03-20'";
        assert_eq!(db.execute(sql, []).unwrap(), 1);
    };
    let another = |db: &mut Connection| next_quote(db, sea, "2026-06-01", "6");
    for (change, reason) in [
        (
            &void as Change,
            "所用参数已更新或失效：freight_quote/sea/off_peak（2026-03-20 起）。",
        ),
        (
            &another,
            "保存后有了新的来源：freight_quote/sea/off_peak（2026-06-01 起）。",
        ),
    ] {
        let mut case = ready();
        next(&mut case.db);
        case.save(&human());
        assert_eq!(case.stale_reason(), None);
        change(&mut case.db);
        assert_eq!(case.stale_reason().as_deref(), Some(reason));
    }
}

/// 下单时没有报价，但首批发出前就会生效，不算缺报价。
#[test]
fn a_quote_only_has_to_be_in_force_when_the_batch_ships() {
    let mut case = ready();
    void(&mut case.db, "freight_quote", "air/off_peak");
    let starts = |case: &Case, day: &str| {
        let sql = "UPDATE ops_params SET effective_from=?1 WHERE param_key='sea/off_peak'";
        assert_eq!(case.db.execute(sql, [day]).unwrap(), 1);
    };
    starts(&case, "2026-03-23");
    let saved = case.save(&human()).outcome.plan;
    assert_eq!(saved.batches[0].channel, "sea");
    assert_eq!(saved.batches[0].ship_on, "2026-03-23");
    // 生效当天它成了现在的报价，还是同一份。
    for day in [TODAY, "2026-03-22", "2026-03-23"] {
        case.today = date(day);
        assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    }
    // 晚一天生效，只能换成首批更多、03-24 才贴完标的拆法。每种拆法都来不及时写明缺哪份报价。
    case.today = today();
    starts(&case, "2026-03-24");
    let later = case.save(&human()).outcome.plan;
    assert_eq!(later.batches[0].ship_on, "2026-03-24");
    assert!(later.batches[0].units > saved.batches[0].units);
    // 03-23 就发的拆法因为缺报价没有比较。那份报价保存时已经知道，生效了也不算新补的。
    case.today = date("2026-03-24");
    assert_eq!(case.stale_reason(), None);
    case.today = today();
    starts(&case, "2026-05-01");
    let error = case.preview(&Options::default()).unwrap_err();
    assert_eq!(error.code, "rate_unavailable");
    assert!(error
        .message
        .contains("渠道 sea：淡季头程报价自 2026-05-01 起生效"));
    assert!(error.message.contains("尚未生效"));
}

/// 来不及的批次最晚发出日早于今天，要按那天的淡旺季和报价倒推，那份报价失效了方案也能保存。
#[test]
fn a_latest_ship_date_before_today_uses_the_season_and_quote_of_that_day() {
    let mut case = ready();
    let db = &mut case.db;
    let waits = ["own_warehouse_days", "qc_days", "labeling_margin_days"];
    for key in waits.into_iter().chain(["handover_days"]) {
        set(db, "replenish_rule", key, number("0"));
    }
    let halves = Content::Json(json!([["0.5", "0.5"]]));
    set(db, "replenish_rule", "split_options", halves);
    // 只有海运。02-28 换季，淡季报价同时失效；旺季要 30 天。
    peak_from(db, "2026-02-28");
    for sql in [
        "UPDATE ops_params SET status='voided' WHERE param_key LIKE 'air/%'",
        "UPDATE ops_params SET effective_to='2026-02-28' WHERE param_key='sea/off_peak'",
        "UPDATE ops_params SET value=json_set(value,'$.transit_days',30) WHERE param_key='sea/peak'",
    ] {
        assert!(db.execute(sql, []).unwrap() > 0);
    }
    // 首批 03-03 发、04-09 上架，当天卖完。第二批最晚 04-03 上架，即 03-27 签收：旺季里要 02-25
    // 发，那时还是淡季；淡季 23 天来得及，最晚是换季前一天。
    let options = Options {
        order_units: Some(20),
        production_days: Some(0),
        sales: Some(vec![Phase {
            from_day: 0,
            daily_units: "1000".into(),
        }]),
        ..Options::default()
    };
    let saved = case.save_with(&human(), &options);
    let [_, second] = &saved.outcome.plan.batches[..] else {
        panic!("应有两批")
    };
    assert_eq!(second.latest_ship_on.as_deref(), Some("2026-02-27"));
    assert_eq!(second.ship_on, "2026-03-03");
    let mut lines = saved.lines.iter();
    let latest = "第 2 批/最晚发货日 2026-02-27 属于淡季，按淡季报价时效 2026-03-22 到仓";
    assert!(lines.any(|line| line.item == latest));
    assert_eq!(case.stale_reason(), None);
}

/// 只有头程报价按发货日选，其他参数要在计算日期生效；已经失效的都不能引用。
#[test]
fn only_freight_quotes_may_start_after_the_calculation() {
    let mut db = db();
    rates(&mut db);
    let mut cited = |key: &str, from: &str, to: Option<&str>| {
        let sql = "UPDATE ops_params SET effective_from=?1, effective_to=?2 WHERE param_key=?3";
        assert_eq!(db.execute(sql, (from, to, key)).unwrap(), 1);
        let found = params::list(&db).unwrap();
        let found = found.into_iter().find(|p| p.key == key).unwrap();
        let source = ParamRef {
            id: found.id,
            version: found.version,
            key: ParamKey::new(found.table, found.key),
            effective_from: date(from),
            effective_to: to.map(date),
        };
        // 计算日期是 2026-06-01。
        let calc = calculation(vec![source]);
        let by = Actor::Platform;
        params::record_calculation(&mut db, &by, None, "screen", &json!({}), &calc).is_ok()
    };
    assert!(cited("sea/off_peak", "2026-06-02", None));
    assert!(!cited("sea/off_peak", "2026-01-01", Some("2026-06-01")));
    assert!(!cited("USD_CNY", "2026-06-02", None));
    assert!(cited("USD_CNY", "2026-06-01", None));
}

/// 缺税率或配送费的渠道保存时没有参与比较。补齐以后推荐可能不同，旧方案要重新测算。
#[test]
fn a_plan_goes_stale_once_a_rate_missing_when_it_was_saved_is_filled_in() {
    let sea = |plan: &plans::Plan| plan.batches.iter().filter(|b| b.channel == "sea").count();
    let mut case = ready();
    taxed_sea(&mut case.db);
    let saved = case.save(&human()).outcome;
    let missing = "渠道 sea：2026-03-02 没有已生效的参数 duty_rate/3926.90";
    assert_eq!(saved.skipped, [missing]);
    assert_eq!((sea(&saved.plan), saved.plan.batches.len()), (0, 4));
    // 录入别的税号不影响。
    set(&mut case.db, "duty_rate", "0000.00", number("0.05"));
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    assert!(case.check().is_ok());

    set(&mut case.db, "duty_rate", "3926.90", number("0.05"));
    let now = case.preview(&Options::default()).unwrap().outcome;
    assert_eq!((sea(&now.plan), now.skipped.len()), (4, 0));
    assert_eq!(now.plan.peak.amount, "23841.8");
    let reason = "保存后补齐了参数：duty_rate/3926.90";
    assert_eq!(case.stale_reason(), Some(format!("{reason}。")));
    assert!(case.detail().entry.latest.unwrap().stale);
    let refused = format!("首批方案已过期（{reason}）");
    assert_eq!(case.finalizable(), Err(refused.clone()));
    assert_eq!(case.refused().message, refused);
    case.save(&human());
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));

    // 取值录错时也会跳过，没有改动时不算过期，改正以后要重新测算。
    let mut case = ready();
    taxed_sea(&mut case.db);
    let text = Content::Json(json!("0.05"));
    set(&mut case.db, "duty_rate", "3926.90", text);
    let saved = case.save(&human()).outcome;
    assert!(saved.skipped[0].contains("参数 duty_rate/3926.90 的值无效"));
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    set(&mut case.db, "duty_rate", "3926.90", number("0.05"));
    assert_eq!(
        case.stale_reason().as_deref(),
        Some("所用参数已更新或失效：duty_rate/3926.90。")
    );
}

/// 反过来逐个拿掉参数再保存：补回来以后结果不同的，已保存的也必须算过期。
#[test]
fn any_parameter_filled_in_later_that_changes_the_result_makes_the_saved_plan_stale() {
    let mut case = ready();
    taxed_sea(&mut case.db);
    set(&mut case.db, "duty_rate", "3926.90", number("0.05"));
    peak_from(&mut case.db, "2026-04-15");
    let options = Options::default();
    let complete = case.preview(&options).unwrap().outcome;
    let rules = params::list(&case.db).unwrap();
    let mut changed = Vec::new();
    for rule in &rules {
        let newer = |other: &params::ParamView| other.id == rule.id && other.version > rule.version;
        if rules.iter().any(newer) {
            continue;
        }
        let name = format!("{}/{}", rule.table, rule.key);
        let put = |case: &Case, status: &str| {
            let sql = "UPDATE ops_params SET status=?1 WHERE uid=?2 AND version=?3";
            let values = rusqlite::params![status, rule.id, rule.version];
            assert_eq!(case.db.execute(sql, values).unwrap(), 1);
        };
        put(&case, "voided");
        let (candidate, today) = (case.candidate.clone(), case.today);
        // 少了就算不出来的参数，保存不了方案，也就没有旧方案。
        let saved = plans::record(&mut case.db, &human(), &candidate, &options, today);
        if saved.is_ok() {
            assert_eq!(case.stale_reason(), None, "{name}");
        }
        put(&case, "active");
        if saved.is_ok_and(|saved| saved.outcome != complete) {
            let reason = case.stale_reason();
            assert!(reason.is_some(), "{name} 补齐了，方案却没有过期");
            changed.push(name);
        }
    }
    for key in [
        "duty_rate/3926.90",
        "fba_fulfillment_fee/general/standard/peak_usd",
        "freight_quote/air/peak",
        "freight_quote/sea/off_peak",
    ] {
        assert!(changed.iter().any(|name| name == key), "{key} 没有改到结果");
    }
}

/// 参数和证据一个字都没改，只是日子过去了。
#[test]
fn a_plan_goes_stale_once_the_season_turns_or_its_first_ship_date_passes() {
    let mut case = ready();
    let saved = case.save(&human()).outcome;
    assert_eq!(saved.plan.batches[0].ship_on, "2026-03-23");
    case.today = date("2026-03-23");
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    case.today = date("2026-03-24");
    let reason = "首批发出日 2026-03-23 已过。";
    assert_eq!(case.stale_reason().as_deref(), Some(reason));
    assert!(case.finalizable().unwrap_err().contains("已过"));

    let mut case = ready();
    peak_from(&mut case.db, "2026-03-10");
    case.save(&human());
    case.today = date("2026-03-09");
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    case.today = date("2026-03-10");
    let reason = "淡旺季已换段，现在是旺季。";
    assert_eq!(case.stale_reason().as_deref(), Some(reason));
    assert!(case.finalizable().unwrap_err().contains("现在是旺季"));
    // 新一段还没有任何报价时，照样只说换季；缺什么在详情的缺口里列出。
    case.db
        .execute(
            "UPDATE ops_params SET status='voided' WHERE param_key LIKE '%/peak'",
            [],
        )
        .unwrap();
    assert!(case.stale_reason().unwrap().contains("现在是旺季"));
}

/// 任务结束后不能再测算，也就没有「重新测算」可做：读到的是最后保存的那份，不再判断过期。
#[test]
fn a_closed_task_keeps_its_last_plan_without_calling_it_stale() {
    let mut case = ready();
    let saved = case.save(&human());
    // 工具和简化表按真实日期判断，那时早过了首批发出日。
    case.today = real_today();
    let read = |case: &mut Case| {
        let id = json!({"candidateId": case.candidate});
        let view = shortlist::view(&case.db, &case.task, today()).unwrap();
        let detail = case.detail();
        assert_eq!(
            json!(detail.entry.latest),
            json!(view)["rows"][0]["firstBatch"]
        );
        let tool = invoke(&mut case.db, "replenish_plan_get", id);
        assert_eq!(tool["calculationId"], json!(saved.calculation_id));
        let latest = detail.latest.unwrap();
        assert_eq!(tool["staleReason"], json!(latest.stale_reason));
        [
            latest.stale,
            detail.entry.latest.unwrap().stale,
            tool["stale"] == true,
        ]
    };
    // 不再提示过期，就要写明已经结束，否则「可定款」会被当成还能定款。
    let closed = |case: &mut Case| {
        let id = json!({"candidateId": case.candidate});
        let reason = json!(case.detail())["closedReason"].clone();
        let tool = invoke(&mut case.db, "replenish_plan_get", id);
        assert_eq!(tool.get("closedReason"), Some(&reason));
        reason
    };
    assert_eq!(read(&mut case), [true; 3]);
    assert_eq!(closed(&mut case), Value::Null);
    for stage in ["finalized", "dropped"] {
        let close = "UPDATE ops_tasks SET status=?1 WHERE uid=?2";
        let done = case.db.execute(close, [stage, case.task.as_str()]);
        assert_eq!(done.unwrap(), 1);
        assert_eq!(read(&mut case), [false; 3], "{stage}");
        assert_eq!(
            closed(&mut case),
            "任务已定款或已淘汰，不能再保存首批方案。"
        );
        assert_eq!(case.stale_reason(), None);
        // 只是不再提示，过期的方案照样不能拿去定款。
        assert!(case.finalizable().unwrap_err().contains("首批发出日"));
        assert!(case.refused().message.contains("首批发出日"));
    }
}

#[test]
fn lowering_the_cap_by_one_cent_uses_a_funded_route_or_refuses_finalization() {
    let mut case = ready();
    let cap = |case: &mut Case, amount| {
        set(
            &mut case.db,
            "replenish_rule",
            "funding_cap_cny",
            number(amount),
        );
    };
    cap(&mut case, "23288.80");
    let exact = case.save(&human());
    assert_eq!(exact.outcome.plan.peak.amount, "23288.8");
    assert!(exact.outcome.finalizable);
    assert_eq!(case.finalizable(), Ok(()));
    let checked = case.check().unwrap();
    assert_eq!(Some(case.confirm(&checked).unwrap()), exact.calculation_id);

    // 低一分时，改走空派仍能满足资金上限。
    cap(&mut case, "23288.79");
    let air = case.save(&human());
    assert!(air.outcome.plan.batches.iter().all(|b| b.channel == "air"));
    assert_eq!(air.outcome.plan.peak.amount, "22908.8");
    let checked = case.check().unwrap();
    assert_eq!(Some(case.confirm(&checked).unwrap()), air.calculation_id);

    // 没有空派报价后只能走海运。定款检查须说明这一分的差额，不能写库。
    void(&mut case.db, "freight_quote", "air/off_peak");
    let sea = case.save(&human());
    assert_eq!(sea.outcome.plan.peak, exact.outcome.plan.peak);
    assert!(!sea.outcome.finalizable);
    let before = case.db.total_changes();
    let refused = case.refused();
    assert_eq!(refused.code, "first_batch_blocked");
    assert!(
        refused.message.contains("超出 0.01 元"),
        "{}",
        refused.message
    );
    assert_eq!(case.db.total_changes(), before);
}

#[test]
fn a_plan_over_the_funding_cap_cannot_be_finalized_until_it_fits() {
    let mut case = ready();
    set(
        &mut case.db,
        "replenish_rule",
        "funding_cap_cny",
        number("10000"),
    );
    let saved = case.save(&human());
    assert!(!saved.outcome.finalizable);
    let blocked = case.finalizable().unwrap_err();
    assert!(
        blocked.contains("超过上限 10,000 元") && blocked.contains("资金占用最高"),
        "{blocked}"
    );
    assert!(!saved.outcome.suggestions.is_empty());

    let units = saved.outcome.affordable_units.unwrap();
    let save = |case: &mut Case, units| {
        let options = Options {
            order_units: Some(units),
            ..Options::default()
        };
        case.save_with(&human(), &options)
    };
    assert!(
        !save(&mut case, units + 1).outcome.finalizable,
        "再多一箱就超"
    );
    assert!(case.finalizable().is_err());
    assert!(save(&mut case, units).outcome.finalizable);
    assert_eq!(case.finalizable(), Ok(()));
}

/// 参数和证据都没变，界面也不显示过期，但推迟下单会让占用越过上限。以当天重算的结果为准。
#[test]
fn finalizing_uses_the_numbers_recomputed_for_the_current_day() {
    // 4 月 1 日换到旺季。按「最多可下」的 1590 件保存，3 月 2 日下单最高占用 14,992.1 元。
    let mut case = ready();
    peak_from(&mut case.db, "2026-04-01");
    set(
        &mut case.db,
        "replenish_rule",
        "funding_cap_cny",
        number("15000"),
    );
    let most = case.preview(&Options::default()).unwrap().outcome;
    let options = Options {
        order_units: most.affordable_units,
        ..Options::default()
    };
    let saved = case.save_with(&human(), &options);
    assert_eq!(saved.outcome.plan.units, 1590);
    assert_eq!(saved.outcome.plan.peak.amount, "14992.1");
    let calculations = case.calculations();
    let checked = case.check().unwrap();
    assert_eq!(Some(case.confirm(&checked).unwrap()), saved.calculation_id);

    // 十天后再下单，后面的批次推迟到了旺季，头程更贵。
    case.today = date("2026-03-12");
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    let refused = case.refused();
    assert_eq!(refused.code, "first_batch_blocked");
    assert_eq!(
        refused.message,
        "首批方案按今天（2026-03-12）重新测算：\
         资金占用最高 15,184.10 元，超过上限 15,000 元，超出 184.10 元"
    );
    // 首批发出日已过、换季以后，不用重算就拒绝。
    for (day, reason) in [("2026-03-24", "首批发出日"), ("2026-04-01", "现在是旺季")] {
        case.today = date(day);
        let refused = case.refused();
        assert_eq!(refused.code, "first_batch_blocked");
        assert!(refused.message.contains(reason), "{}", refused.message);
    }
    assert_eq!(case.calculations(), calculations, "重算不留记录");
}

/// 推迟下单后换了走法：当天能定款的是新走法，定下来的却是保存的那份，不能凭前者放行。
#[test]
fn finalizing_is_refused_when_the_current_day_recommends_another_route() {
    let mut case = ready();
    peak_from(&mut case.db, "2026-04-20");
    set(
        &mut case.db,
        "replenish_rule",
        "funding_cap_cny",
        number("23500"),
    );
    let route = |plan: &plans::Plan| {
        let legs = plan.batches.iter().map(|b| (b.channel.clone(), b.units));
        (legs.collect::<Vec<_>>(), plan.peak.amount.clone())
    };
    let by = |channel: &str| [260, 530, 780, 1050].map(|units| (channel.to_string(), units));
    let saved = case.save(&human());
    let expected = (by("sea").to_vec(), "23288.8".to_string());
    assert_eq!(route(&saved.outcome.plan), expected);
    assert!(case.check().is_ok());

    for day in ["2026-03-03", "2026-03-04", "2026-03-05", "2026-03-09"] {
        case.today = date(day);
        assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
        let now = case.preview(&Options::default()).unwrap().outcome;
        assert!(now.finalizable);
        let expected = (by("air").to_vec(), "22908.8".to_string());
        assert_eq!(route(&now.plan), expected);
        let refused = case.refused();
        assert_eq!(refused.code, "first_batch_blocked");
        assert_eq!(
            refused.message,
            format!(
                "首批方案按今天（{day}）重新测算：推荐方案已变为 2,620 件分 4 批\
                 （air 260 件、air 530 件、air 780 件、air 1,050 件），请重新测算并保存"
            )
        );
    }
    // 按当天重新保存以后，定下来的就是新走法。
    let again = case.save(&human());
    let checked = case.check().unwrap();
    assert_eq!(Some(case.confirm(&checked).unwrap()), again.calculation_id);

    // 渠道和批数都没变，只是各批件数不同，也算换了走法。
    let mut case = ready();
    peak_from(&mut case.db, "2026-04-05");
    let splits = Content::Json(json!([["0.3", "0.7"], ["0.5", "0.5"]]));
    set(&mut case.db, "replenish_rule", "split_options", splits);
    let options = Options {
        order_units: Some(900),
        ..Options::default()
    };
    let saved = case.save_with(&human(), &options);
    let expected = [270, 630].map(|units| ("sea".to_string(), units));
    assert_eq!(route(&saved.outcome.plan).0, expected);
    assert!(case.check().is_ok());
    case.today = date("2026-03-05");
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    assert_eq!(
        case.refused().message,
        "首批方案按今天（2026-03-05）重新测算：推荐方案已变为 900 件分 2 批\
         （sea 450 件、sea 450 件），请重新测算并保存"
    );
}

#[test]
fn finalizing_is_refused_when_the_plan_can_no_longer_be_computed() {
    // 仓储费率只录到 8 月。3 月 2 日下单够用，3 月 20 日下单时有的走法要卖到 9 月。
    let mut case = ready();
    let mut storage = cost::sample_parameters()["storage_monthly"]["standard"].clone();
    storage["per_ft3_usd"] = (3..=8)
        .map(|month| (format!("2026-{month:02}"), json!("0.70")))
        .collect();
    let storage = Content::Json(storage);
    set(&mut case.db, "storage_monthly", "standard", storage);
    case.save(&human());
    assert!(case.check().is_ok());
    case.today = date("2026-03-20");
    assert_eq!((case.stale_reason(), case.finalizable()), (None, Ok(())));
    let refused = case.refused();
    assert_eq!(refused.code, "first_batch_blocked");
    assert_eq!(
        refused.message,
        "首批方案按今天（2026-03-20）重新测算：\
         参数 storage_monthly/standard 的值无效：缺少 2026-09 的月仓储费率"
    );
}

/// 重算不占数据库，所以写入定款前要再核对一遍。
#[test]
fn a_change_between_the_check_and_the_write_stops_finalizing() {
    let mut case = ready();
    assert_eq!(case.refused().message, "还没有人保存过首批方案");
    case.save(&human());
    let mut attempt = |change: &dyn Fn(&mut Case)| {
        let checked = case.check().unwrap();
        change(&mut case);
        case.confirm(&checked).map_err(|error| error.code)
    };
    assert!(attempt(&|_| {}).is_ok());
    // Agent 的试算不影响，人另存一份就要按新的那份来。
    assert!(attempt(&|case| {
        case.save(&agent());
    })
    .is_ok());
    let saved_again = |case: &mut Case| {
        case.save(&human());
    };
    assert_eq!(attempt(&saved_again), Err("first_batch_changed"));
    let next_day = |case: &mut Case| case.today = date("2026-03-03");
    assert_eq!(attempt(&next_day), Err("first_batch_changed"));
    let cap = |case: &mut Case| {
        let table = "replenish_rule";
        set(&mut case.db, table, "funding_cap_cny", number("60000"));
    };
    assert_eq!(attempt(&cap), Err("first_batch_changed"));
}

/// 能否定款由报告模块核对，这里只看定款之后：任务结束，不能再挂起、重跑，也不能换方案。
#[test]
fn a_finalized_task_cannot_be_held_rerun_or_given_another_plan() {
    let mut case = ready();
    let task = case.task.clone();
    for stage in [
        Stage::Shortlisted,
        Stage::Reporting,
        Stage::Reviewing,
        Stage::Kept,
        Stage::Vetting,
    ] {
        advance(&mut case.db, &human(), &task, stage).unwrap();
    }
    case.save(&human());
    let version = tasks::get(&case.db, &task).unwrap().version;
    let done = write(&mut case.db, |tx| {
        tasks::finalize_in(tx, &human(), &task, version)
    })
    .unwrap();
    assert_eq!(done.status, Stage::Finalized);
    assert_eq!(done.updated_by, "human:local");

    assert!(act(&mut case.db, &task, Action::Pause)
        .unwrap_err()
        .contains("已结束"));
    assert!(act(&mut case.db, &task, Action::Cancel).is_err());
    assert!(act(&mut case.db, &task, Action::Rerun)
        .unwrap_err()
        .contains("评审结论"));
    let options = Options::default();
    let refused = plans::record(
        &mut case.db,
        &human(),
        &case.candidate,
        &options,
        case.today,
    );
    assert_eq!(refused.unwrap_err().code, "task_closed");
}

/// 逐个换掉参数：只要方案会因此不同，已保存的就必须算过期，否则定款关口会放过旧数字。
#[test]
fn any_parameter_that_changes_the_plan_makes_the_saved_one_stale() {
    let mut case = ready();
    let saved = case.save(&human()).outcome;
    // 成本方案、报价和费率表各换一处会影响结果的取值，其余数字参数翻倍。
    let edits = [
        ("\"0.20\"", "\"0.90\""),
        ("\"rate\":\"9\"", "\"rate\":\"1\""),
        ("\"rate\":\"4\"", "\"rate\":\"5\""),
        ("\"4.20\"", "\"4.60\""),
        ("\"0.70\"", "\"0.90\""),
        ("\"usd\":\"0\"", "\"usd\":\"0.3\""),
        ("\"exempt_days\":365", "\"exempt_days\":1"),
        ("\"max_lb\":\"50\"", "\"max_lb\":\"1\""),
    ];
    let two = Decimal::from(2);
    let mut changed = Vec::new();
    for rule in params::list(&case.db).unwrap() {
        let content = match &rule.content {
            Content::Number(value) => {
                let value: Decimal = value.parse().unwrap();
                number(&(value * two).max(Decimal::new(1, 1)).to_string())
            }
            Content::Json(value) => Content::Json(match rule.key.as_str() {
                "season" => json!("peak"),
                "peak_months" => json!([3, 4, 5]),
                "split_options" => json!([["0.5", "0.5"]]),
                "sales_ramp" => json!([{"fromDay": 0, "share": "1"}]),
                _ => {
                    let text = edits
                        .iter()
                        .fold(value.to_string(), |text, (from, to)| text.replace(from, to));
                    serde_json::from_str(&text).unwrap()
                }
            }),
        };
        set(&mut case.db, &rule.table, &rule.key, content);
        let name = format!("{}/{}", rule.table, rule.key);
        let now = case.preview(&Options::default());
        if now.map_or(true, |plan| plan.outcome != saved) {
            let latest = case.detail().latest.unwrap();
            assert!(latest.stale, "{name} 变了，方案却没有过期");
            changed.push(name);
        }
        // 每个版本各占一行，删掉新版本就还原了。
        let restore = "DELETE FROM ops_params WHERE uid=?1 AND version=?2";
        let version = rule.version + 1;
        let restored = case
            .db
            .execute(restore, rusqlite::params![rule.id, version]);
        assert_eq!(restored.unwrap(), 1);
    }
    assert!(!case.detail().latest.unwrap().stale);
    for key in [
        "selection.costPlan/US/B0TEST0001",
        "freight_quote/air/off_peak",
        "freight_quote/sea/off_peak",
        "cost_rule/season",
        "replenish_rule/safety_days",
    ] {
        assert!(changed.iter().any(|name| name == key), "{key} 没有改到方案");
    }
}

/// 界面类型在 `src/lib/first-batch.ts`，改字段名要两边一起改。
#[test]
fn plans_serialize_with_the_field_names_the_screen_reads() {
    let mut case = ready();
    case.save(&human());
    let page = json!(plans::list(&mut case.db, 1, today()).unwrap());
    let detail = json!(case.detail());
    let fields = |value: &Value, expected: &str| {
        let mut names: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
        names.sort();
        assert_eq!(names.join(" "), expected);
    };
    fields(&page, "entries page pageSize total");
    assert_eq!(page["entries"][0], detail["entry"]);
    fields(
        &detail,
        "canLoadRules closedReason defaults entry latest missing",
    );
    fields(
        &detail["defaults"],
        "adCostUsd depositShare minimumOrder orderUnits productionDays sales salesSource",
    );
    fields(&detail["defaults"]["sales"][0], "dailyUnits fromDay");
    let entry = &detail["entry"];
    fields(
        entry,
        "asin candidateId latest stage taskId taskTitle title",
    );
    fields(
        &entry["latest"],
        "batches calculatedAt calculationId completePerUnit finalizable peak stale units",
    );
    let latest = &detail["latest"];
    fields(
        latest,
        "affordableUnits alternatives baseline calculatedAt calculatedBy calculationId cap cash \
         events finalizable inputs lines orderOn plan readyOn skipped stale staleReason suggestions",
    );
    for plan in [
        &latest["plan"],
        &latest["alternatives"][0],
        &latest["baseline"],
    ] {
        fields(
            plan,
            "batches completePerUnit conservativePeak issues peak peakOn split stockOutDays \
             storagePerUnit units",
        );
    }
    let plan = &latest["plan"];
    fields(
        &plan["batches"][0],
        "arriveOn billable cartons channel completePerUnit coverDays daysToSell duty freight \
         funds handling labelBy latestShipOn number placement purchase shelfOn shipOn soldOutOn \
         storagePerUnit units",
    );
    fields(&plan["batches"][0]["billable"], "unit value");
    fields(&plan["peak"], "amount currency");
    fields(&plan["stockOutDays"], "conservative expected optimistic");
    fields(&plan["issues"][0], "batch blocking code message");
    fields(&latest["cash"][0], "occupied on");
    fields(&latest["events"][0], "amount kind label on");
    fields(
        &latest["inputs"][0],
        "evidenceId label origin reference unit value",
    );
    fields(&latest["lines"][0], "item params unit value");
    // 失败时只有错误码和原因。
    let error = plans::latest(&case.db, "missing", today()).unwrap_err();
    assert_eq!(
        json!(error),
        json!({"code": "candidate_missing", "message": "没有找到这个候选。"})
    );
}

// ---------- Agent 工具与报告 ----------

#[test]
fn agents_can_simulate_and_read_a_plan_but_only_people_save_the_one_that_counts() {
    let mut case = ready();
    let id = json!({"candidateId": case.candidate});
    reject(
        &mut case.db,
        "replenish_plan_get",
        id.clone(),
        "plan_unavailable",
    );

    // 只读身份也能试算，和成本试算一样留下记录。
    let options = json!({"options": {"orderUnits": 305, "depositShare": "0.5"}});
    let args = with(id.clone(), options);
    let trial = call(&mut case.db, &reader(), "replenish_simulate", args).unwrap();
    assert_eq!(trial["plan"]["units"], 310, "按整箱凑整");
    assert_eq!(trial["calculatedBy"], "agent:a1");
    assert_eq!(trial["orderOn"], real_today().to_string());
    assert_eq!(trial["cap"], json!({"amount": "50000", "currency": "CNY"}));
    let saved =
        params::get_calculation(&case.db, trial["calculationId"].as_str().unwrap()).unwrap();
    assert_eq!(saved.kind, "replenish.firstBatch");
    assert_eq!(saved.output["plan"], trial["plan"]);
    assert_eq!(saved.input["options"]["orderUnits"], 305);
    // Agent 的试算不算最近方案，人保存后才读得到。
    reject(
        &mut case.db,
        "replenish_plan_get",
        id.clone(),
        "plan_unavailable",
    );
    let candidate = case.candidate.clone();
    let today = real_today();
    let defaults = Options::default();
    let plan = plans::record(&mut case.db, &human(), &candidate, &defaults, today).unwrap();
    let read = call(&mut case.db, &reader(), "replenish_plan_get", id.clone()).unwrap();
    assert_eq!(read["calculationId"], json!(plan.calculation_id));
    assert_eq!(read["calculatedBy"], "human:local");
    assert_eq!(read["plan"], json!(plan.outcome.plan));
    assert_eq!(
        (&read["stale"], &read["finalizable"]),
        (&json!(false), &json!(true))
    );

    // 明细只给行数，逐行分页读；别的任务读不到，成本列表里也没有它。
    assert_eq!(read["breakdownCount"], plan.lines.len());
    assert!(read.get("lines").is_none());
    let lines = json!({"kind": "costLines", "scope": id, "calculationId": read["calculationId"],
        "pageSize": 2});
    let first = invoke(&mut case.db, "data_query", lines.clone());
    assert_eq!(first["items"], json!(plan.lines[..2]));
    assert_eq!(first["hasMore"], true);
    let foreign = with(lines, json!({"scope": {"taskId": task(&mut case.db)}}));
    assert_eq!(
        invoke(&mut case.db, "data_query", foreign)["items"],
        json!([])
    );
    let costs = json!({"kind": "costs", "scope": id});
    assert_eq!(
        invoke(&mut case.db, "data_query", costs)["items"],
        json!([])
    );
}

#[test]
fn a_refused_simulation_names_what_to_fix_and_leaves_no_record() {
    let mut case = sourced();
    let id = json!({"candidateId": case.candidate});
    reject(
        &mut case.db,
        "replenish_simulate",
        id.clone(),
        "rules_unavailable",
    );
    shortlist::load_default_rules(&mut case.db, &human(), date("2026-01-01")).unwrap();
    reject(
        &mut case.db,
        "replenish_simulate",
        id.clone(),
        "cost_plan_unavailable",
    );
    rates(&mut case.db);
    for extra in [
        json!({"units": 100}),
        json!({"options": {"funding": "1"}}),
        json!({"options": {"orderUnits": "305"}}),
        json!({"options": {"orderUnits": 0}}),
        json!({"options": {"sales": [{"fromDay": 0, "dailyUnits": 5}]}}),
        json!({"options": {"orderUnits": 20, "minimumOrder": 500}}),
        json!({"candidateId": ""}),
    ] {
        let args = with(id.clone(), extra);
        reject(
            &mut case.db,
            "replenish_simulate",
            args,
            "invalid_arguments",
        );
    }
    // 提示要点到每个可调项，否则 Agent 会去改没有问题的那几项。
    let args = with(id.clone(), json!({"options": {"productionDays": 366}}));
    let refused = call(&mut case.db, &writer(), "replenish_simulate", args).unwrap_err();
    assert_eq!(refused.code, "invalid_arguments");
    for name in ["件数", "起订量", "生产天数", "定金比例", "广告费", "日销"] {
        assert!(
            refused.message.contains(name),
            "{name}：{}",
            refused.message
        );
    }
    for name in ["replenish_simulate", "replenish_plan_get"] {
        let unknown = json!({"candidateId": "missing"});
        reject(&mut case.db, name, unknown, "evidence_missing");
        reject(&mut case.db, name, json!({}), "invalid_arguments");
    }
    let quotes = "UPDATE ops_params SET status='voided' WHERE table_name='freight_quote'";
    case.db.execute(quotes, []).unwrap();
    reject(
        &mut case.db,
        "replenish_simulate",
        id.clone(),
        "rate_unavailable",
    );
    // 定款或淘汰后不再留下新的测算。资料不全时也先说已经结束，免得去补用不上的资料。
    case.db
        .execute("UPDATE ops_tasks SET status='dropped'", [])
        .unwrap();
    let restore = "UPDATE ops_params SET status='active' WHERE table_name='freight_quote'";
    for restored in [false, true] {
        if restored {
            case.db.execute(restore, []).unwrap();
        }
        reject(
            &mut case.db,
            "replenish_simulate",
            id.clone(),
            "task_closed",
        );
    }
    assert_eq!(case.calculations(), 0);
    case.db
        .execute("UPDATE ops_tasks SET status='screening'", [])
        .unwrap();
    invoke(&mut case.db, "replenish_simulate", id);
    assert_eq!(case.calculations(), 1);
}

/// 工具和简化表按真实日期判断，用的是同一套取数。再过 16 天换到旺季，之后没有别的时段。
#[test]
fn tools_and_the_shortlist_need_quotes_for_the_season_ahead_not_for_today() {
    let mut case = ready();
    case.today = real_today();
    let turn = case.today.checked_add_days(Days::new(16)).unwrap();
    peak_from(&mut case.db, &turn.to_string());
    let id = json!({"candidateId": case.candidate});
    // 只有淡季报价时缺的是资料。无论排期时还是填了生产天数就能发现，都不能说成是参数填错。
    only_quotes(&case.db, "off_peak");
    let slower = with(id.clone(), json!({"options": {"productionDays": 20}}));
    for args in [id.clone(), slower] {
        reject(&mut case.db, "replenish_simulate", args, "rate_unavailable");
    }
    assert_eq!(case.calculations(), 0);
    only_quotes(&case.db, "peak");
    invoke(&mut case.db, "replenish_simulate", id.clone());
    case.save(&human());
    let read = invoke(&mut case.db, "replenish_plan_get", id);
    assert_eq!(read["stale"], false);
    let view = shortlist::view(&case.db, &case.task, case.today).unwrap();
    assert_eq!(json!(view)["rows"][0]["firstBatch"]["stale"], false);
}

#[test]
fn the_cost_section_can_cite_a_plan_and_shows_its_complete_cost() {
    let mut case = ready();
    let today = real_today();
    let id = json!({"candidateId": case.candidate});
    let ship = with(id.clone(), json!({"shipOn": today.to_string()}));
    let estimate = invoke(&mut case.db, "cost_estimate", ship)["calculationId"].clone();
    let trial = invoke(&mut case.db, "replenish_simulate", id.clone())["calculationId"].clone();
    for to in ["shortlisted", "reporting"] {
        let args = with(case.lease.clone(), json!({"to": to}));
        invoke(&mut case.db, "task_progress", args);
    }
    let section = |name: &str, calculations: Value| {
        let mut args = with(case.lease.clone(), id.clone());
        args["section"] = json!(name);
        args["analysis"] = json!("分批发货降低占用");
        args["evidenceIds"] = json!([case.evidence]);
        args["calculationIds"] = calculations;
        args
    };
    // 方案不能代替成本试算，也不能用在其他段落。
    let only_plan = section("cost", json!([trial]));
    let elsewhere = section("reviews", json!([trial]));
    let both = section("cost", json!([estimate, trial]));
    let submit = "report_section_submit";
    reject(&mut case.db, submit, only_plan, "calculation_missing");
    reject(&mut case.db, submit, elsewhere, "evidence_missing");
    invoke(&mut case.db, submit, both.clone());

    let reports = json!({"kind": "reports", "scope": id});
    let row = |db: &mut Connection| {
        let found = invoke(db, "data_query", reports.clone());
        assert_eq!(found["items"].as_array().unwrap().len(), 1);
        found["items"][0]["firstBatch"].clone()
    };
    // 没有人保存过方案时写明尚未测算，不给 0。
    assert_eq!(
        row(&mut case.db),
        json!({"label": "首批方案单件完整成本（含预计在库仓储费）", "status": "missing",
            "message": "尚未测算首批方案"})
    );
    let defaults = Options::default();
    let plan = plans::record(&mut case.db, &human(), &case.candidate, &defaults, today).unwrap();
    let shown = row(&mut case.db);
    assert_eq!(shown["status"], "ready");
    let brief = &shown["plan"];
    assert_eq!(brief["calculationId"], json!(plan.calculation_id));
    let complete = json!(plan.outcome.plan.complete_per_unit);
    assert_eq!(brief["completePerUnit"], complete);
    assert_eq!(brief["stale"], false);

    // 方案自己引用的证据也要复核，不能只看成本试算的。
    let cite = |db: &Connection, evidence: &str| {
        db.execute(
            "UPDATE ops_calculations
             SET input=json_set(input,'$.metrics[0].origin.evidenceId',?1) WHERE uid=?2",
            [evidence, trial.as_str().unwrap()],
        )
        .unwrap();
    };
    let source = params::get_calculation(&case.db, trial.as_str().unwrap()).unwrap();
    let source = source.input["metrics"][0]["origin"]["evidenceId"].clone();
    cite(&case.db, "missing");
    reject(&mut case.db, submit, both.clone(), "evidence_missing");
    cite(&case.db, source.as_str().unwrap());
    invoke(&mut case.db, submit, both.clone());

    // 原始证据失效后，引用它的计算都不能再作依据，保存的方案也过期。
    case.db
        .execute("UPDATE ops_evidence SET deleted=1 WHERE source='1688'", [])
        .unwrap();
    reject(&mut case.db, submit, both, "evidence_missing");
    let shown = row(&mut case.db);
    assert_eq!(shown["plan"]["stale"], true);
    assert_eq!(shown.get("closedReason"), Some(&Value::Null));

    // 任务结束后不再判断过期，这一行也要写明已经结束，不能只剩「可定款」。
    let close = "UPDATE ops_tasks SET status='dropped' WHERE uid=?1";
    case.db.execute(close, [case.task.as_str()]).unwrap();
    let shown = row(&mut case.db);
    assert_eq!(shown["plan"]["stale"], false);
    assert_eq!(
        shown["closedReason"],
        "任务已定款或已淘汰，不能再保存首批方案。"
    );
}

/// 首批方案按下单日计算。成本段同时引用两种计算时，报告仍按成本试算的发货日生成。
#[test]
fn a_cited_plan_does_not_change_the_ship_date_of_the_report() {
    let mut case = ready();
    let id = json!({"candidateId": case.candidate});
    let ship_on = (real_today() + chrono::Days::new(7)).to_string();
    let ship = with(id.clone(), json!({"shipOn": ship_on}));
    let estimate = invoke(&mut case.db, "cost_estimate", ship)["calculationId"].clone();
    // 方案后算，编号更新。
    let trial = invoke(&mut case.db, "replenish_simulate", id.clone())["calculationId"].clone();
    for to in ["shortlisted", "reporting"] {
        let args = with(case.lease.clone(), json!({"to": to}));
        invoke(&mut case.db, "task_progress", args);
    }
    for section in [
        "product",
        "cost",
        "competition",
        "lifecycle",
        "ip",
        "reviews",
    ] {
        let mut args = with(case.lease.clone(), id.clone());
        args["section"] = json!(section);
        args["analysis"] = json!("分批发货降低占用");
        args["evidenceIds"] = json!([case.evidence]);
        match section {
            "product" => args["checks"] = reasons(),
            "cost" => args["calculationIds"] = json!([estimate, trial]),
            _ => {}
        }
        invoke(&mut case.db, "report_section_submit", args);
    }
    let args = with(case.lease.clone(), json!({"to": "reviewing"}));
    invoke(&mut case.db, "task_progress", args);
    let sql = "SELECT group_concat(ship_on) FROM ops_reports";
    let saved: String = case.db.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(saved, ship_on);
}
