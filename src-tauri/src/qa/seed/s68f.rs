//! s68f：定款（#68 第二阶段）要用的任务、候选、证据、参数和首批方案。
//!
//! 与 s68 各建各的库：方案要算到最后一批卖完，这里的费率和仓储费都长期有效。主流程只准备到待评审，
//! 评分、结论、清单、方案和定款由场景在页面上完成；其余任务由产品自己的函数走到排雷中并保存方案，
//! 再由场景逐项改动后提交。证据和参数直接写入，Agent 的步骤调用它用的工具注册表，`mcp-` 步骤用
//! 登记过的令牌发真实请求。

use super::super::{connect, logged, StepError, DATABASES};
use amazon_ops::{
    candidates::{self, MetricInput, Provenance},
    evidence::{self, NewEvidence},
    params::{self, Content, ParamInput, Status},
    rates::OwnerStore,
    replenish, reports,
    shortlist::{self, OverrideInput},
    tasks::{self, Module, NewTask, Stage},
    tools::{Caller, TOOLS},
    Actor,
};
use chrono::{Datelike, Duration, Local, Months, NaiveDate};
use reqwest::redirect::Policy;
use rmcp::{
    model::CallToolRequestParams,
    transport::{
        streamable_http_client::StreamableHttpClientTransportConfig, StreamableHttpClientTransport,
    },
    ServiceExt,
};
use rusqlite::Connection;
use serde_json::{from_value, json, Map, Value};
use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
};

type Outcome<T> = Result<T, Box<dyn Error>>;

const AGENT: &str = "sample-agent";
const FIXTURE: &str = include_str!("../../../amazon-ops/src/tests/fixtures/agent_cost.json");
/// 参数的起始日，相对今天。
const START: i64 = -400;
/// 资金上限，元。
const CAP: &str = "23500";
/// 从这天起是旺季，相对今天。三天前下单推荐海运，今天下单推荐空运，两种都在上限以内，
/// 见 tests/tool_contracts/replenish.rs 里换走法的用例。
const PEAK: i64 = 46;
/// 六个维度的得分，合计 87。
const SCORES: [&str; 6] = ["18", "13", "13", "17", "17", "9"];

/// 六段分析文字。Agent 不能在文字里写数字。
const SECTIONS: [(&str, &str); 6] = [
    ("product", "单一功能的台面用品，体积小，材质常见。"),
    ("cost", "两个渠道的毛利都为正，旺季费用上升后仍有余量。"),
    (
        "competition",
        "头部没有明显垄断，腰部和尾部仍有销量，价格带集中。",
    ),
    ("lifecycle", "日常消耗，没有明显的节日属性。"),
    (
        "ip",
        "名称是通用词，外观常见。仍须人工查询商标和外观专利后再下单。",
    ),
    ("reviews", "差评集中在包装破损和尺寸说明不清。"),
];

/// 一个候选产品。ASIN 须在类目前 100 名的样本里，即 B0TEST0001 到 B0TEST0100。
struct Item {
    asin: String,
    name: String,
    english: String,
    /// 成本试算的发货日，相对今天。报告用它作计划发货日。
    ship: i64,
    /// 提交时标一条 P1 风险，写报告前由人放行。
    released: bool,
}

fn item(number: u32, name: &str, english: &str) -> Item {
    Item {
        asin: format!("B0TEST{number:04}"),
        name: name.into(),
        english: english.into(),
        ship: 30,
        released: false,
    }
}

impl Item {
    /// 不写类目的销量：报告从第 5 名月销量的出处找竞品样本，这里写了就会换掉那份出处。
    fn product(&self) -> Value {
        json!({
            "asin": self.asin, "title": self.english, "titleZh": self.name,
            "titleEn": self.english, "category": "家居厨房", "price": "12.39",
            "monthlyUnits": 800, "weightG": "120.5", "lengthCm": "18", "widthCm": "12",
            "heightCm": "2", "rating": "4.6", "bsr": 123, "coreKeywordCpcUsd": "0.61",
            "listingTop3Units": 3000, "listingTop100Units": 10000,
            "brandTop3Units": 3000, "brandTop100Units": 10000,
            "sellerTop3Units": 3000, "sellerTop100Units": 10000,
            "amazonRetailTop5": 0, "amazonBasicsInHead": 0, "vcInHead": 0,
        })
    }
}

/// 市场样本里第几名的月销量：第 5 名 1000 件，100 名合计 40123 件，和产品测试里换走法的用例相同。
fn monthly_sales(rank: i64) -> i64 {
    match rank {
        1..=5 => 1125 - 25 * rank,
        6 => 704,
        _ => 738 - 7 * rank,
    }
}

/// 本机没有绑定负责人，和场景里的应用一样。
struct Unbound;
impl OwnerStore for Unbound {
    fn register(&self, _: &str) -> Result<String, String> {
        Err("这里不绑定负责人。".into())
    }
    fn identity(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
}

struct Lab {
    db: Connection,
    file: PathBuf,
    /// `{today, tasks: {名: {task, lease, evidence, candidates}}}`，各步骤之间要记下来。
    state: Value,
    today: NaiveDate,
}

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "定款数据准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    if let Some(name) = step.strip_prefix("facts-") {
        let task = Lab::open(open(dir)?, dir)?.found(name, 0)?.0;
        return facts(&open(dir)?, &task).map(Some);
    }
    if let Some(task) = step.strip_prefix("mcp-finalize-") {
        return finalize_by_agent(dir, task).map(Some);
    }
    match step {
        "counts" => return counts(&open(dir)?).map(Some),
        "mcp-tools" => return Ok(Some(ask(dir, None)?.to_string())),
        _ => {}
    }
    let mut lab = Lab::open(crate::storage::open(dir.to_path_buf())?, dir)?;
    match step {
        "params" => lab.params()?,
        "main" => {
            let pair = [
                item(1, "示例硅胶烘焙垫", "Sample silicone baking mat"),
                item(2, "示例食品密封夹", "Sample food bag clip"),
            ];
            lab.build("main", "123:456", &pair)?;
        }
        "walk" => lab.walk()?,
        // 第一个放行过一条 P1 风险，留给「产品被排除」。两个都已勾完清单并保存方案。
        "refuse" => {
            let pair = [
                Item {
                    released: true,
                    ..item(21, "示例桌面收纳盒", "Sample desk organizer")
                },
                item(22, "示例杯刷", "Sample cup brush"),
            ];
            lab.build("refuse", "220:221", &pair)?;
            lab.ready("refuse", 0)?;
            lab.ready("refuse", 1)?;
        }
        // 前天给的「留」，计划昨天发货。
        "past" => {
            let only = [Item {
                ship: -1,
                ..item(31, "示例抹布晾架", "Sample dish cloth rack")
            }];
            lab.build("past", "230:231", &only)?;
            lab.vet("past", 0, lab.day(-2))?;
            lab.save_plan("past", 0, &replenish::Options::default(), lab.today)?;
        }
        "pair" => {
            let pair = [
                item(41, "示例防滑垫", "Sample non-slip mat"),
                item(42, "示例冰格", "Sample ice tray"),
            ];
            lab.build("pair", "240:241", &pair)?;
            lab.ready("pair", 0)?;
        }
        "busy" => {
            let three = [
                item(51, "示例保鲜盖", "Sample reusable lid"),
                item(52, "示例锅具隔热垫", "Sample pot holder"),
                item(53, "示例吸管刷", "Sample straw brush"),
            ];
            lab.build("busy", "250:251", &three)?;
            for index in 0..three.len() {
                lab.ready("busy", index)?;
            }
        }
        "keys" => {
            let only = [item(
                61,
                &"示例可折叠加厚多用途台面沥水收纳隔热防滑垫".repeat(3),
                &"SampleUnbrokenProductName".repeat(6),
            )];
            lab.build("keys", "260:261", &only)?;
        }
        "chat" => {
            let only = [item(71, "示例台面灯座", "Sample lamp base")];
            lab.build("chat", "270:271", &only)?;
        }
        // 重新取数后商品评分变了，报告的数字不再是最新的。方案没有用到这项证据。
        "rating" => lab.requery("refuse", 1, ("rating", "4.5", "星"))?,
        // 定款之后，方案用过的售价证据变了。
        "price" => lab.requery("main", 0, ("price", "11.99", "USD"))?,
        // 只读状态。
        "state" => {}
        _ => return Err("没有这个步骤。".into()),
    }
    let state = lab.state.to_string();
    fs::write(&lab.file, &state)?;
    Ok(Some(state))
}

fn open(dir: &Path) -> Outcome<Connection> {
    connect(dir, DATABASES[0]).map_err(|error| format!("{error:?}").into())
}

/// 每张运营表的行数和版本号之和。提交被拒前后比较，证明什么都没有写入。
fn counts(db: &Connection) -> Outcome<String> {
    let tables: Vec<String> = db
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name GLOB 'ops_*'
             ORDER BY name",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = Map::new();
    for table in tables {
        let versioned: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = 'version')",
            [&table],
            |row| row.get(0),
        )?;
        let versions = if versioned { "total(version)" } else { "0" };
        let sql = format!("SELECT count(*), CAST({versions} AS INTEGER) FROM \"{table}\"");
        let pair: (i64, i64) = db.query_row(&sql, [], |row| Ok((row.get(0)?, row.get(1)?)))?;
        found.insert(table, json!([pair.0, pair.1]));
    }
    Ok(Value::Object(found).to_string())
}

/// 库里和这个任务的定款有关的行：任务、交接记录、两种审计，以及保存过的首批方案。
fn facts(db: &Connection, task: &str) -> Outcome<String> {
    let found = db.query_row(
        "WITH own AS (SELECT uid FROM ops_candidates WHERE task_id = ?1),
              done AS (SELECT * FROM ops_finalizations
                       WHERE candidate_id IN (SELECT uid FROM own))
         SELECT json_object(
           'task', json((SELECT json_object('status', status, 'version', version,
                'by', updated_by) FROM ops_tasks WHERE uid = ?1)),
           'finalizations', json((SELECT json_group_array(json_object('id', uid,
                'candidate', candidate_id, 'report', report_id, 'plan', plan_calculation_id,
                'competitors', json(competitors), 'snapshot', json(plan), 'reason', reason,
                'version', version, 'by', updated_by, 'deleted', deleted)) FROM done)),
           'audits', json((SELECT json_group_array(json_object('entity', entity,
                'id', entity_id, 'action', action, 'by', updated_by, 'detail', json(detail)))
                FROM ops_audit_log WHERE (entity = 'ops_tasks' AND entity_id = ?1)
                  OR (entity = 'ops_finalizations' AND entity_id IN (SELECT uid FROM done)))),
           'plans', json((SELECT json_group_array(json_object('id', uid,
                'candidate', json_extract(input, '$.candidateId'), 'by', updated_by))
                FROM ops_calculations WHERE task_id = ?1 AND kind = 'replenish.firstBatch')))",
        [task],
        |row| row.get(0),
    )?;
    Ok(found)
}

/// 场景里登记的 Agent 的令牌。平台自带的内置 Agent 没有令牌，不能用来连接。
fn token(dir: &Path) -> Outcome<String> {
    let db = crate::agents::store::open(dir)?;
    let agent = crate::agents::store::list_agents(&db)?
        .into_iter()
        .find(|agent| agent.client == crate::agents::Client::Codex)
        .ok_or("还没有登记 Agent。")?;
    let token = crate::agents::registry::get_token(&crate::agent_keys(), &agent.id)?;
    Ok(token.ok_or("Agent 没有令牌。")?)
}

/// 和外部客户端一样连本机 MCP 服务：给出请求就调用一次工具，没有就取工具名单。
fn ask(dir: &Path, request: Option<(&'static str, Value)>) -> Outcome<Value> {
    let token = token(dir)?;
    let port = crate::agents::server::load_settings(dir)?.port;
    let request = request.map(|(tool, args)| {
        let args = args.as_object().cloned().unwrap_or_default();
        CallToolRequestParams::new(tool).with_arguments(args)
    });
    tauri::async_runtime::block_on(send(port, token, request))
}

async fn send(port: u16, token: String, request: Option<CallToolRequestParams>) -> Outcome<Value> {
    let url = format!("http://127.0.0.1:{port}/mcp");
    let mut config = StreamableHttpClientTransportConfig::with_uri(url.as_str());
    config.auth_header = Some(token);
    // 应用进程的代理指向没有服务的端口，本机地址要绕开它。
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .build()?;
    let transport = StreamableHttpClientTransport::with_client(http, config);
    let client = ().serve(transport).await?;
    let Some(request) = request else {
        let tools = client.list_all_tools().await;
        let _ = client.cancel().await;
        let names: Vec<String> = tools?.iter().map(|tool| tool.name.to_string()).collect();
        return Ok(json!(names));
    };
    let result = client.call_tool(request).await;
    let _ = client.cancel().await;
    let result = result?;
    let text = result.content.iter().find_map(|part| part.as_text());
    Ok(serde_json::from_str(
        &text.ok_or("工具没有返回内容。")?.text,
    )?)
}

/// 登记过的 Agent 先领取任务，再请求推进到定款。领取不到时用这个任务已有的领取记录。
/// 返回有没有领取到，以及平台对推进请求的回答。
fn finalize_by_agent(dir: &Path, task: &str) -> Outcome<String> {
    let claimed = ask(dir, Some(("task_claim", json!({ "taskId": task }))))?;
    let own = claimed["data"]["leaseId"].as_str();
    let lease = match own {
        Some(id) => id.to_owned(),
        None => tasks::list_runs(&open(dir)?, task)?
            .pop()
            .map(|run| run.id)
            .ok_or("这个任务没有领取记录。")?,
    };
    let args = json!({"taskId": task, "leaseId": lease, "to": "finalized"});
    let reply = ask(dir, Some(("task_progress", args)))?;
    Ok(json!({"claimed": own.is_some(), "claim": claimed["error"], "reply": reply}).to_string())
}

fn text(value: &Value) -> Outcome<String> {
    Ok(value.as_str().ok_or("返回值里没有编号。")?.to_owned())
}

/// 工具调用都要带领取时得到的任务和租约编号。
fn with(lease: &Value, extra: Value) -> Value {
    let mut args = lease.clone();
    if let (Some(args), Value::Object(extra)) = (args.as_object_mut(), extra) {
        args.extend(extra);
    }
    args
}

fn failed(error: reports::Error) -> String {
    format!("{} {}", error.code, error.message)
}

/// 推荐方案各批的渠道和件数。
fn route(plan: &Value) -> Vec<(String, String)> {
    let batches = plan["plan"]["batches"].as_array();
    let legs = batches.into_iter().flatten();
    legs.map(|leg| (leg["channel"].to_string(), leg["units"].to_string()))
        .collect()
}

impl Lab {
    fn open(db: Connection, dir: &Path) -> Outcome<Self> {
        let file = dir.join("s68f.json");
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

    /// 某个任务的编号，和它的第几个候选。
    fn found(&self, name: &str, index: usize) -> Outcome<(String, String)> {
        let entry = &self.state["tasks"][name];
        Ok((text(&entry["task"])?, text(&entry["candidates"][index])?))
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

    /// 资金上限要先写，默认规则只补还没有的参数。费率全部长期有效，仓储费铺三年。
    fn params(&mut self) -> Outcome<()> {
        self.param(
            "replenish_rule",
            "funding_cap_cny",
            &json!(CAP),
            START,
            None,
        )?;
        let start = self.day(START);
        shortlist::load_default_rules(&mut self.db, &Actor::local_human(), start)?;
        let mut fixture: Value = serde_json::from_str(FIXTURE)?;
        let first = self.today.with_day(1).ok_or("日期无效。")? - Months::new(2);
        let months: Map<String, Value> = (0..38)
            .map(|n| (first + Months::new(n)).format("%Y-%m").to_string())
            .map(|month| (month, json!("0.70")))
            .collect();
        fixture["storage_monthly"]["standard"]["per_ft3_usd"] = Value::Object(months);
        for (table, entries) in fixture.as_object().ok_or("参数样例无效。")? {
            // 产品方案按候选另存。
            if table == "selection.costPlan" {
                continue;
            }
            for (key, value) in entries.as_object().ok_or("参数样例无效。")? {
                let end = (table == "cost_rule" && key == "season").then_some(PEAK);
                self.param(table, key, value, START, end)?;
            }
        }
        self.param("cost_rule", "season", &json!("peak"), PEAK, None)
    }

    /// 产品方案和财务假设，按 ASIN 存。
    fn assumptions(&mut self, item: &Item) -> Outcome<()> {
        let fixture: Value = serde_json::from_str(FIXTURE)?;
        let plan = fixture["selection.costPlan"]["US/B0TEST0001"].clone();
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
        let agent = Actor::Agent(AGENT.into());
        Ok(evidence::record(&mut self.db, &agent, input)?)
    }

    /// 重新查询商品后，一项指标换成新值，出处是新的证据。
    fn requery(
        &mut self,
        name: &str,
        index: usize,
        (metric, value, unit): (&str, &str, &str),
    ) -> Outcome<()> {
        let (task, candidate_id) = self.found(name, index)?;
        let asin: String = self.db.query_row(
            "SELECT asin FROM ops_candidates WHERE uid = ?1",
            [&candidate_id],
            |row| row.get(0),
        )?;
        let evidence = self.evidence(
            &task,
            json!({"marketplace": "US", "keyword": "kitchen again"}),
            json!({"items": [{"asin": asin, metric: value}]}),
        )?;
        let input = MetricInput {
            candidate_id,
            name: metric.into(),
            value: value.parse()?,
            unit: unit.into(),
            provenance: Provenance::Evidence(evidence),
        };
        candidates::set_metric(&mut self.db, &Actor::Agent(AGENT.into()), input)?;
        Ok(())
    }

    /// 建一个类目任务，由 Agent 走到待评审，平台随即为每个候选生成报告。
    fn build(&mut self, name: &str, category: &str, items: &[Item]) -> Outcome<()> {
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
            json!({ "items": products }),
        )?;
        let rows: Vec<Value> = (1..=100)
            .map(|n| {
                json!({"asin": format!("B0TEST{n:04}"), "title": format!("样本 {n}"),
                    "price": format!("{}.5", 10 + n % 5), "nodeIdPath": category,
                    "monthlySales": monthly_sales(n),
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
            self.assumptions(item)?;
            // 先取市场样本，再取商品自己的数据，后一次覆盖售价和销量。
            let market = json!({"items": [{"asin": item.asin, "evidenceId": sample}]});
            self.call("candidates_submit", with(&lease, market))?;
            let mut entry = json!({"asin": item.asin, "evidenceId": evidence});
            if item.released {
                entry["risks"] = json!([{"code": "electronics", "note": "说明里提到配套充电底座"}]);
            }
            let saved = self.call(
                "candidates_submit",
                with(&lease, json!({ "items": [entry] })),
            )?;
            let candidate = text(&saved["candidateIds"][0])?;
            let quote = json!({"candidateId": candidate, "evidenceId": evidence, "moq": 10,
                "priceCny": "7.99", "url": "https://detail.1688.com/offer/123.html"});
            self.call("price_1688_submit", with(&lease, quote))?;
            if item.released {
                self.release(&task, &candidate)?;
            }
            found.push(candidate);
        }
        for stage in ["shortlisted", "reporting"] {
            self.call("task_progress", with(&lease, json!({ "to": stage })))?;
        }
        for (item, candidate) in items.iter().zip(&found) {
            self.sections(&lease, candidate, &evidence, self.day(item.ship))?;
        }
        self.call("task_progress", with(&lease, json!({"to": "reviewing"})))?;
        self.state["tasks"][name] = json!({"task": task, "lease": lease, "candidates": found});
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

    /// 评分 87、选「留」、勾完清单，和人在报告页逐步操作时调用的函数相同。`today` 是当时的日期。
    fn vet(&mut self, name: &str, index: usize, today: NaiveDate) -> Outcome<()> {
        let (task, candidate) = self.found(name, index)?;
        let (db, human) = (&mut self.db, Actor::local_human());
        let board = json!(reports::overview(db, &Unbound, &task, today).map_err(failed)?);
        let report = board["candidates"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["candidateId"] == candidate))
            .ok_or("没有这个候选的报告。")?["versions"][0]["id"]
            .clone();
        let id = text(&report)?;
        let view = json!(reports::get(db, &Unbound, &id, today).map_err(failed)?);
        let scores: Vec<Value> = view["dimensions"]
            .as_array()
            .into_iter()
            .flatten()
            .zip(SCORES)
            .map(|(dimension, score)| {
                json!({"code": dimension["code"], "score": score, "reason": "按报告数字判断"})
            })
            .collect();
        let input: reports::ScoreInput = from_value(json!({"reportId": report, "scores": scores}))?;
        reports::score(db, &human, &input).map_err(failed)?;
        let input: reports::ConcludeInput = from_value(json!({
            "reportId": report, "decision": "keep", "reason": "数字都达标。",
            "taskVersion": tasks::get(db, &task)?.version, "ownerConfirmed": true,
        }))?;
        reports::conclude(db, &Unbound, &human, &input, today).map_err(failed)?;
        let view = json!(reports::get(db, &Unbound, &id, today).map_err(failed)?);
        for item in view["vetting"].as_array().into_iter().flatten() {
            let input: reports::VettingInput = from_value(json!({
                "id": item["id"], "version": item["version"], "done": true,
                "note": "已核对第 1 版",
            }))?;
            reports::update_vetting(db, &human, &input).map_err(failed)?;
        }
        Ok(())
    }

    /// 由人保存一份首批方案，不能定款就报错。
    fn save_plan(
        &mut self,
        name: &str,
        index: usize,
        options: &replenish::Options,
        today: NaiveDate,
    ) -> Outcome<Value> {
        let (_, candidate) = self.found(name, index)?;
        let human = Actor::local_human();
        let plan = replenish::record(&mut self.db, &human, &candidate, options, today)
            .map_err(|error| format!("{} {}", error.code, error.message))?;
        let plan = json!(plan);
        if plan["finalizable"] != true {
            return Err(format!("保存的方案不可定款：{}", plan["plan"]["issues"]).into());
        }
        Ok(plan)
    }

    /// 只差定款：清单勾完，方案按今天保存。
    fn ready(&mut self, name: &str, index: usize) -> Outcome<()> {
        self.vet(name, index, self.today)?;
        self.save_plan(name, index, &replenish::Options::default(), self.today)?;
        Ok(())
    }

    /// 三天前保存的方案：参数和证据都没有变，方案不算过期，但今天的推荐换了走法。
    fn walk(&mut self) -> Outcome<()> {
        let only = [item(11, "示例锅铲架", "Sample spatula rest")];
        self.build("walk", "210:211", &only)?;
        self.vet("walk", 0, self.today)?;
        let options = replenish::Options {
            ad_cost_usd: Some("2.478".into()),
            ..replenish::Options::default()
        };
        let before = self.save_plan("walk", 0, &options, self.day(-3))?;
        let (_, candidate) = self.found("walk", 0)?;
        let now = replenish::preview(&mut self.db, &candidate, &options, self.today)
            .map_err(|error| error.message)?;
        let now = json!(now);
        if now["finalizable"] != true || route(&before) == route(&now) {
            return Err(format!(
                "今天的推荐应换成另一种可定款的走法：{:?} {:?}",
                route(&before),
                route(&now)
            )
            .into());
        }
        Ok(())
    }
}
