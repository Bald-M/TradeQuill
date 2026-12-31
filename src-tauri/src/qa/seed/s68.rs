//! s68：选品任务、候选、证据、已确认的参数，以及报告页各种状态要用的数据。
//!
//! 证据和参数直接写入。领取、提交候选、采购价、成本试算、分析段落和推进阶段都在进程内调用
//! Agent 用的工具注册表，报告由平台在任务进入待评审时生成。日期全部按运行当天推算。

use super::super::{logged, StepError};
use amazon_ops::{
    candidates::{self, MetricInput, Provenance},
    evidence::{self, NewEvidence},
    params::{self, Content, ParamInput, Status},
    reports::{self, ReportOptions},
    shortlist::{self, NewRisk, OverrideInput},
    tasks::{self, Module, NewTask, Stage},
    tools::{Caller, TOOLS},
    Actor,
};
use chrono::{Datelike, Duration, Local, Months, NaiveDate};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

type Outcome<T> = Result<T, Box<dyn Error>>;

const AGENT: &str = "sample-agent";
const FIXTURE: &str = include_str!("../../../amazon-ops/src/tests/fixtures/agent_cost.json");
/// 参数的起始日，相对今天。
const START: i64 = -400;

/// 六段分析文字。Agent 不能在文字里写数字。
const SECTIONS: [(&str, &str); 6] = [
    (
        "product",
        "单一功能的台面用品，体积小，材质常见，样品图片与文字描述一致。",
    ),
    (
        "cost",
        "空运时效稳定，海运单件费用更低。两个渠道的毛利都为正，旺季费用上升后仍有余量。",
    ),
    (
        "competition",
        "头部没有明显垄断，腰部和尾部仍有销量，价格带集中，可以用更实在的数量切入。",
    ),
    (
        "lifecycle",
        "日常消耗，没有明显的节日属性，发货日主要受运输时效限制。",
    ),
    (
        "ip",
        "名称是通用词，外观常见。仍须人工查询商标和外观专利后再下单。",
    ),
    (
        "reviews",
        "差评集中在包装破损和尺寸说明不清，都可以在打样阶段改善。",
    ),
];

/// 一个候选产品。ASIN 须在本类目前 100 名的样本里，即 B0TEST0001 到 B0TEST0100。
pub(super) struct Item {
    asin: String,
    name: String,
    english: String,
    /// 配送费组。主流程用 general，重算费率时其他任务的产品不受影响。
    group: &'static str,
    /// 提交时标一条 P1 风险。
    risky: bool,
    /// 进入报告阶段前由人放行这条风险。
    released: bool,
    /// 多一个铁路渠道，它只有淡季报价。
    rail: bool,
    /// 替换商品证据里的字段，空值等于数据源没有返回。
    data: Value,
}

pub(super) fn item(asin: &str, name: &str, english: &str) -> Item {
    Item {
        asin: asin.into(),
        name: name.into(),
        english: english.into(),
        group: "other",
        risky: false,
        released: false,
        rail: false,
        data: json!({}),
    }
}

/// 标了 P1 风险、已经由人放行的产品。
fn released(asin: &str, name: &str, english: &str) -> Item {
    Item {
        risky: true,
        released: true,
        ..item(asin, name, english)
    }
}

/// 失败与重试用的两个产品。
fn spare() -> [Item; 2] {
    [
        item("B0TEST0091", "示例保鲜盖", "Sample reusable lid"),
        item("B0TEST0092", "示例锅具隔热垫", "Sample pot holder"),
    ]
}

impl Item {
    fn product(&self) -> Value {
        let product = json!({
            "asin": self.asin, "title": self.english, "titleZh": self.name,
            "titleEn": self.english, "category": "家居厨房", "price": "12.39",
            "monthlyUnits": 800, "weightG": "120.5", "lengthCm": "18", "widthCm": "12",
            "heightCm": "2", "rating": "4.6", "bsr": 123, "coreKeywordCpcUsd": "0.61",
            "listingTop3Units": 3000, "listingTop100Units": 10000,
            "brandTop3Units": 3000, "brandTop100Units": 10000,
            "sellerTop3Units": 3000, "sellerTop100Units": 10000,
            "amazonRetailTop5": 0, "amazonBasicsInHead": 0, "vcInHead": 0,
        });
        with(&product, self.data.clone())
    }
}

/// s68up 也用它在旧库里建任务。
pub(super) struct Lab {
    pub(super) db: Connection,
    file: PathBuf,
    /// `{today, tasks: {名: {task, lease, evidence, candidates}}}`。租约没到期时不能重新领取，
    /// 所以各步骤之间要记下来。
    pub(super) state: Value,
    today: NaiveDate,
}

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "选品报告数据准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    if let Some(who) = step.strip_prefix("identity-") {
        identity(dir, who)?;
        return Ok(None);
    }
    let mut lab = Lab::open(crate::storage::open(dir.to_path_buf())?, dir)?;
    match step {
        "params" => lab.params()?,
        "main" => {
            let mut items = [
                item("B0TEST0001", "示例硅胶烘焙垫", "Sample silicone baking mat"),
                item("B0TEST0002", "示例食品密封夹", "Sample food bag clip"),
                item("B0TEST0003", "示例抹布晾架", "Sample dish cloth rack"),
            ];
            items.iter_mut().for_each(|item| item.group = "general");
            lab.build("main", "123:456", 30, &items, Stage::Reporting)?;
        }
        "main-review" => lab.review("main")?,
        "link" => {
            let pair = [
                item("B0TEST0011", "示例防滑垫", "Sample non-slip mat"),
                released("B0TEST0012", "示例桌面收纳盒", "Sample desk organizer"),
            ];
            lab.build("release", "200:201", 30, &pair, Stage::Reviewing)?;
            let pair = [
                item("B0TEST0021", "示例杯刷", "Sample cup brush"),
                item("B0TEST0022", "示例冰格", "Sample ice tray"),
            ];
            lab.build("judge", "300:301", 30, &pair, Stage::Reviewing)?;
            let only = [released("B0TEST0031", "示例台面灯座", "Sample lamp base")];
            lab.build("only", "400:401", 30, &only, Stage::Reviewing)?;
        }
        // 评审中才发现的 P2 风险，等人在简化表里判定。
        "flag" => {
            let [_, evidence_id, candidate_id] = lab.found("judge", 1)?;
            let risk = NewRisk {
                candidate_id,
                code: "liquid_paste_powder".into(),
                evidence_id,
                note: Some("夹层里有凝胶，须核对".into()),
            };
            shortlist::flag_risk(&mut lab.db, &agent(), risk, lab.today)?;
        }
        "fail" => lab.build("fail", "900:901", 30, &spare(), Stage::Reviewing)?,
        // 重新取数后商品评分变了，第 1 版的数字不再是最新的。
        "stale" => {
            let [task, _, candidate_id] = lab.found("fail", 1)?;
            let product = with(&spare()[1].product(), json!({"rating": "4.5"}));
            let evidence = lab.evidence(
                &task,
                json!({"marketplace": "US", "keyword": "kitchen"}),
                json!({ "items": [product] }),
            )?;
            lab.metric(candidate_id, "rating", "4.5", "星", evidence)?;
        }
        "states" => lab.states()?,
        // 页面读过任务列表之后，候选产品才被删掉。
        "vanish" => {
            let [task, ..] = lab.found("empty", 0)?;
            let sql = "UPDATE ops_candidates SET deleted=1 WHERE task_id=?1";
            lab.db.execute(sql, [task])?;
        }
        "wide" => lab.wide()?,
        // 未保存保护和各个评分档位用的两个产品。
        "draft" => {
            let pair = [
                item("B0TEST0045", "示例隔热手套", "Sample oven mitt"),
                item("B0TEST0046", "示例量勺", "Sample measuring spoon"),
            ];
            lab.build("draft", "450:451", 30, &pair, Stage::Reviewing)?;
        }
        "keys" => {
            let only = [item("B0TEST0081", "示例吸管刷", "Sample straw brush")];
            lab.build("keys", "800:801", 30, &only, Stage::Reviewing)?;
        }
        // 只读状态。
        "state" => {}
        // failures-<阶段>-<数量>：断言没通过时也走完其余阶段，最后一个阶段据此判失败。
        _ => {
            let (phase, count) = step
                .strip_prefix("failures-")
                .and_then(|rest| rest.split_once('-'))
                .ok_or("没有这个步骤。")?;
            lab.state["failures"][phase] = count.parse::<u32>()?.into();
        }
    }
    let state = lab.state.to_string();
    fs::write(&lab.file, &state)?;
    Ok(Some(state))
}

/// 换掉本机保存的负责人凭据，模拟另一台电脑；或让凭据文件读不出来，模拟钥匙串不可用。
/// `owner` 换回绑定时的凭据。
fn identity(dir: &Path, who: &str) -> Outcome<()> {
    let (live, bound) = (dir.join("qa-secrets.json"), dir.join("s68-secrets.json"));
    if !bound.is_file() {
        fs::copy(&live, &bound)?;
    }
    let mut items: BTreeMap<String, String> = serde_json::from_slice(&fs::read(&bound)?)?;
    let content = match who {
        "owner" => json!(items).to_string(),
        "member" => {
            for (name, secret) in &mut items {
                if name.starts_with("com.tradequill.desktop.rate-owner/") {
                    *secret = "synthetic-other-computer".into();
                }
            }
            json!(items).to_string()
        }
        "locked" => "locked".into(),
        _ => return Err("没有这个身份。".into()),
    };
    Ok(fs::write(&live, content)?)
}

pub(super) fn agent() -> Actor {
    Actor::Agent(AGENT.into())
}

pub(super) fn text(value: &Value) -> Outcome<String> {
    Ok(value.as_str().ok_or("返回值里没有编号。")?.to_owned())
}

/// 合并两个对象，同名字段取后一个。工具调用都要带领取时得到的任务和租约编号。
fn with(base: &Value, extra: Value) -> Value {
    let mut fields = Map::new();
    for part in [base.clone(), extra] {
        if let Value::Object(part) = part {
            fields.extend(part);
        }
    }
    Value::Object(fields)
}

impl Lab {
    pub(super) fn open(db: Connection, dir: &Path) -> Outcome<Self> {
        let file = dir.join("s68.json");
        let state: Value = if file.is_file() {
            serde_json::from_slice(&fs::read(&file)?)?
        } else {
            json!({"today": Local::now().date_naive().to_string(), "tasks": {}})
        };
        let today = text(&state["today"])?.parse()?;
        Ok(Self {
            db,
            file,
            state,
            today,
        })
    }

    fn day(&self, offset: i64) -> NaiveDate {
        self.today + Duration::days(offset)
    }

    /// 某个任务的编号、商品证据，和第几个候选。
    fn found(&self, name: &str, index: usize) -> Outcome<[String; 3]> {
        let entry = &self.state["tasks"][name];
        Ok([
            text(&entry["task"])?,
            text(&entry["evidence"])?,
            text(&entry["candidates"][index])?,
        ])
    }

    fn call(&mut self, name: &str, arguments: Value) -> Outcome<Value> {
        let tool = TOOLS
            .iter()
            .find(|tool| tool.name == name)
            .ok_or("没有这个工具。")?;
        let caller = Caller {
            id: AGENT.into(),
            unique_name: None,
            can_submit: true,
        };
        tool.call(&mut self.db, &caller, arguments)
            .map_err(|error| format!("{name} {}: {}", error.code, error.message).into())
    }

    fn param(
        &mut self,
        table: &str,
        key: &str,
        value: &Value,
        from: i64,
        to: Option<i64>,
    ) -> Outcome<()> {
        let number = value.as_str().filter(|text| text.parse::<f64>().is_ok());
        let input = ParamInput {
            id: None,
            version: 1,
            table: table.into(),
            key: key.into(),
            content: match number {
                Some(text) => Content::Number(text.into()),
                None => Content::Json(value.clone()),
            },
            effective_from: self.day(from).to_string(),
            effective_to: to.map(|days| self.day(days).to_string()),
            status: Status::Active,
            document: Some("合成样例".into()),
        };
        params::save(&mut self.db, &Actor::local_human(), input)?;
        Ok(())
    }

    /// 默认规则和全部费率。淡季到 T+90，海运淡季报价到 T+60，general 组的淡季配送费到 T+45。
    pub(super) fn params(&mut self) -> Outcome<()> {
        let start = self.day(START);
        shortlist::load_default_rules(&mut self.db, &Actor::local_human(), start)?;
        let mut fixture: Value = serde_json::from_str(FIXTURE)?;
        // 海运旺季比淡季慢，换季前后的最晚发货日才有区别。
        fixture["freight_quote"]["sea/peak"]["transit_days"] = json!(30);
        let first = self.today.with_day(1).ok_or("日期无效。")? - Months::new(2);
        let months: Map<String, Value> = (0..18)
            .map(|n| {
                let month = first + Months::new(n);
                let rate = if month.month() < 10 { "0.78" } else { "2.40" };
                (month.format("%Y-%m").to_string(), json!(rate))
            })
            .collect();
        fixture["storage_monthly"]["standard"]["per_ft3_usd"] = Value::Object(months);
        for (table, entries) in fixture.as_object().ok_or("参数样例无效。")? {
            // 产品方案按候选另存。
            if table == "selection.costPlan" {
                continue;
            }
            for (key, value) in entries.as_object().ok_or("参数样例无效。")? {
                let end = match format!("{table}/{key}").as_str() {
                    "cost_rule/season" => Some(90),
                    "freight_quote/sea/off_peak" => Some(60),
                    "fba_fulfillment_fee/general/standard/off_peak_usd" => Some(45),
                    _ => None,
                };
                self.param(table, key, value, START, end)?;
                if table == "fba_fulfillment_fee" {
                    let other = key.replacen("general", "other", 1);
                    self.param(table, &other, value, START, None)?;
                }
            }
        }
        let mut rail = fixture["freight_quote"]["sea/off_peak"].clone();
        rail["transit_days"] = json!(18);
        self.param("freight_quote", "rail/off_peak", &rail, START, None)?;
        self.param("cost_rule", "season", &json!("peak"), 90, None)
    }

    /// 产品方案和财务假设，按 ASIN 存。
    fn plan(&mut self, item: &Item) -> Outcome<()> {
        let fixture: Value = serde_json::from_str(FIXTURE)?;
        let mut plan = fixture["selection.costPlan"]["US/B0TEST0001"].clone();
        plan["feeGroup"] = json!(item.group);
        if item.rail {
            plan["channels"] = json!(["air", "sea", "rail"]);
        }
        let key = format!("US/{}", item.asin);
        self.param("selection.costPlan", &key, &plan, START, None)?;
        let assumptions = json!({"netSalesUsd": "11", "adCostUsd": "1", "returnRate": "0.01",
            "lossPerReturnUsd": "1", "paybackDays": "55", "investmentCny": "15000"});
        self.param("selection.microPlan", &key, &assumptions, START, None)
    }

    fn evidence(&mut self, task: &str, arguments: Value, response: Value) -> Outcome<String> {
        let input = NewEvidence {
            task_id: Some(task.into()),
            source: "sellersprite".into(),
            tool: "asin_list".into(),
            arguments,
            response: response.to_string(),
            device: "sample-device".into(),
            quota_used: 1,
        };
        Ok(evidence::record(&mut self.db, &agent(), input)?)
    }

    fn metric(
        &mut self,
        candidate_id: String,
        name: &str,
        value: &str,
        unit: &str,
        evidence: String,
    ) -> Outcome<()> {
        let input = MetricInput {
            candidate_id,
            name: name.into(),
            value: value.parse()?,
            unit: unit.into(),
            provenance: Provenance::Evidence(evidence),
        };
        candidates::set_metric(&mut self.db, &agent(), input)?;
        Ok(())
    }

    /// 建一个类目任务，走到 `stop` 为止。`ship` 是成本试算的发货日，相对今天。
    pub(super) fn build(
        &mut self,
        name: &str,
        category: &str,
        ship: i64,
        items: &[Item],
        stop: Stage,
    ) -> Outcome<()> {
        let input = NewTask {
            module: Module::Selection,
            title: String::new(),
            input: json!({"source": "category", "value": category}),
            assignee: None,
            agent: None,
        };
        let task = tasks::create(&mut self.db, &Actor::local_human(), input)?.id;
        let claimed = self.call("task_claim", json!({"taskId": task}))?;
        let lease = json!({"taskId": task, "leaseId": claimed["leaseId"]});
        let products: Vec<Value> = items.iter().map(Item::product).collect();
        let evidence = self.evidence(
            &task,
            json!({"marketplace": "US", "keyword": "kitchen"}),
            json!({"items": products}),
        )?;
        let rows: Vec<Value> = (1..=100)
            .map(|n| {
                json!({"asin": format!("B0TEST{n:04}"), "title": format!("样本 {n}"),
                    "price": format!("{}.5", 10 + n % 5), "nodeIdPath": category,
                    "monthlySales": 1000 - 9 * (n - 1),
                    "monthlySalesScope": "representative_variant"})
            })
            .collect();
        let sample = self.evidence(
            &task,
            json!({"marketplace": "US", "categoryId": category, "categoryIdExact": true,
                "orderField": "total_units", "desc": true, "bestSellingVariant": true,
                "page": {"size": 100, "cursor": 0}}),
            json!({"dataMode": "NEAR_30_DAYS", "items": rows,
                "page": {"cursor": 0, "size": 100, "truncated": false}}),
        )?;
        let mut found = Vec::new();
        for item in items {
            self.plan(item)?;
            // 先取市场样本，再取商品自己的数据，后一次覆盖售价和销量。
            let market = json!({"asin": item.asin, "evidenceId": sample});
            self.call(
                "candidates_submit",
                with(&lease, json!({ "items": [market] })),
            )?;
            let mut entry = json!({"asin": item.asin, "evidenceId": evidence});
            if item.risky {
                entry["risks"] = json!([{"code": "electronics", "note": "说明里提到配套充电底座"}]);
            }
            let saved = self.call(
                "candidates_submit",
                with(&lease, json!({ "items": [entry] })),
            )?;
            let candidate = text(&saved["candidateIds"][0])?;
            if !item.risky || item.released {
                let quote = json!({"candidateId": candidate, "evidenceId": evidence, "moq": 10,
                    "priceCny": "7.99", "url": "https://detail.1688.com/offer/123.html"});
                self.call("price_1688_submit", with(&lease, quote))?;
            }
            if item.released {
                self.release(&task, &candidate)?;
            }
            found.push(candidate);
        }
        self.state["tasks"][name] =
            json!({"task": task, "lease": lease, "evidence": evidence, "candidates": found});
        if stop == Stage::Screening {
            return Ok(());
        }
        for stage in ["shortlisted", "reporting"] {
            self.call("task_progress", with(&lease, json!({ "to": stage })))?;
        }
        let ship = self.day(ship);
        for (item, candidate) in items.iter().zip(&found) {
            // 没有放行的 P1 产品按规则排除，不写报告。
            if !item.risky || item.released {
                self.sections(&lease, candidate, &evidence, ship)?;
            }
        }
        if stop == Stage::Reviewing {
            self.review(name)?;
        }
        Ok(())
    }

    /// 一份成本试算和六段分析文字。
    fn sections(
        &mut self,
        lease: &Value,
        candidate: &str,
        evidence: &str,
        ship: NaiveDate,
    ) -> Outcome<()> {
        let trial = self.call(
            "cost_estimate",
            json!({"candidateId": candidate, "shipOn": ship.to_string()}),
        )?;
        for (section, analysis) in SECTIONS {
            let mut arguments = json!({"candidateId": candidate, "section": section,
                "analysis": analysis, "evidenceIds": [evidence]});
            match section {
                "product" => {
                    let check = json!({"passed": true, "reason": "依据样品资料核对"});
                    arguments["checks"] = json!({"essential": check, "lowPrice": check,
                        "niche": check, "lightSmall": check, "singleFunction": check,
                        "imagination": check});
                }
                "cost" => arguments["calculationIds"] = json!([trial["calculationId"]]),
                _ => {}
            }
            self.call("report_section_submit", with(lease, arguments))?;
        }
        Ok(())
    }

    /// 缺数据、未计算、数据有误，门禁不通过，没有报告和没有候选。
    fn states(&mut self) -> Outcome<()> {
        // 发货日那天海运淡季报价已经失效。
        let mut items = [
            item("B0TEST0041", "示例缺数据样品", "Sample with missing data"),
            item("B0TEST0042", "示例未放行样品", "Sample waiting for release"),
            item("B0TEST0043", "示例大市场样品", "Sample in a large market"),
        ];
        items[0].data = json!({"rating": null, "bsr": null});
        items[1].risky = true;
        items[2].data = json!({"top100MonthlyUnits": 100000});
        items[2].rail = true;
        self.build("states", "600:601", 70, &items, Stage::Reporting)?;
        // 竞价录成了人民币。
        let [_, evidence, candidate] = self.found("states", 0)?;
        self.metric(candidate, "core_keyword_cpc", "0.61", "CNY", evidence)?;
        self.review("states")?;
        let one = [item(
            "B0TEST0051",
            "示例写作中样品",
            "Sample still in writing",
        )];
        self.build("early", "500:501", 30, &one, Stage::Reporting)?;
        let one = [item("B0TEST0052", "示例撤下样品", "Sample taken down")];
        self.build("empty", "510:511", 30, &one, Stage::Screening)
    }

    /// 十二个长名称的候选，第一个有很长的分析文字和十五个版本。
    fn wide(&mut self) -> Outcome<()> {
        let items: Vec<Item> = (61..=72)
            .map(|n| {
                let (name, english) = if n == 61 {
                    (
                        "示例可折叠加厚多用途台面沥水收纳隔热防滑垫".repeat(3),
                        "SampleUnbrokenProductName".repeat(6),
                    )
                } else {
                    (
                        format!("示例可折叠加厚多用途台面沥水收纳垫第 {n} 款"),
                        format!("Sample folding countertop drying mat, extra long name {n}"),
                    )
                };
                item(&format!("B0TEST{n:04}"), &name, &english)
            })
            .collect();
        self.build("wide", "700:701", 30, &items, Stage::Reporting)?;
        let [_, evidence, candidate] = self.found("wide", 0)?;
        let analysis = [
            "买家普遍提到外箱在运输中被压扁，需要加厚外箱并补充缓冲。".repeat(20),
            "SampleUnbrokenAnalysisToken".repeat(8),
        ]
        .concat();
        let lease = self.state["tasks"]["wide"]["lease"].clone();
        let section = json!({"candidateId": candidate, "section": "reviews",
            "analysis": analysis, "evidenceIds": [evidence]});
        self.call("report_section_submit", with(&lease, section))?;
        self.review("wide")?;
        for sales in 1..=14 {
            let options = ReportOptions {
                ship_on: self.day(30),
                channel: None,
                daily_sales: Some(sales.to_string()),
                peak_start_on: None,
            };
            reports::generate(&mut self.db, &Actor::local_human(), &candidate, &options)
                .map_err(|error| error.message)?;
        }
        Ok(())
    }

    /// Agent 推进到待评审，平台在同一事务里为每个候选生成报告。
    fn review(&mut self, name: &str) -> Outcome<()> {
        let lease = self.state["tasks"][name]["lease"].clone();
        self.call("task_progress", with(&lease, json!({"to": "reviewing"})))?;
        Ok(())
    }

    /// 和人在简化表里点「放行」一样。
    fn release(&mut self, task: &str, candidate: &str) -> Outcome<()> {
        let board = json!(shortlist::view(&self.db, task, self.today)?);
        let row = board["rows"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == candidate))
            .ok_or("简化表里没有这个候选。")?;
        let input = OverrideInput {
            candidate_id: candidate.into(),
            rule: "risk".into(),
            reason: "已核实不含充电底座，只是普通配件".into(),
            review_key: text(&row["rules"]["risk"]["reviewKey"])?,
            owner_confirmed: true,
            accessory_confirmed: true,
        };
        shortlist::override_rule(&mut self.db, &Actor::local_human(), input, self.today)?;
        Ok(())
    }
}
