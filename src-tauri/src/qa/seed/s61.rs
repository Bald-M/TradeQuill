//! s61：首批方案要用的候选和证据、本机 MCP 请求，以及定款。
//!
//! 只有证据由种子直接写入（真实来源是卖家精灵），领取、提交候选和采购价、测算与读取方案
//! 都用已登记 Agent 的令牌发真实的 MCP 请求。界面还没有定款按钮，定款直接调用任务流转函数。

use super::super::{connect, logged, StepError, DATABASES};
use amazon_ops::{
    candidates,
    evidence::{self, NewEvidence},
    tasks::{self, Stage, Task},
    Actor,
};
use reqwest::redirect::Policy;
use rmcp::{
    model::CallToolRequestParams,
    transport::{
        streamable_http_client::StreamableHttpClientTransportConfig, StreamableHttpClientTransport,
    },
    ServiceExt,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{error::Error, path::Path};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// 场景用这两个关键词建任务：主流程一个，定款关口单独一个。
const MAIN: &str = "厨房沥水垫";
const GATE: &str = "关口核对";
/// 市场销量证据后来才补录的候选。
const LATE: &str = "合成样品 后补市场证据";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "首批方案数据准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    match step {
        "evidence" => sourced(dir)?,
        "price" => repriced(dir)?,
        "market" => surveyed(dir)?,
        "simulate" => return candidate_call(dir, "replenish_simulate", json!({})),
        "simulate-few" => {
            let options = json!({"orderUnits":305,"depositShare":"0.5"});
            return candidate_call(dir, "replenish_simulate", json!({ "options": options }));
        }
        "plan" => return candidate_call(dir, "replenish_plan_get", json!({})),
        "report" => return Ok(Some(report(dir)?.to_string())),
        "finalize" => return Ok(Some(finalize(dir)?)),
        _ => return Err("没有这个种子。".into()),
    }
    Ok(None)
}

fn open(dir: &Path) -> Outcome<Connection> {
    connect(dir, DATABASES[0]).map_err(|error| format!("{error:?}").into())
}

/// 场景里登记的 Agent 和它的令牌。平台自带的内置 Agent 没有令牌，不能用来连接。
fn agent(dir: &Path) -> Outcome<(String, String)> {
    let db = crate::agents::store::open(dir)?;
    let agent = crate::agents::store::list_agents(&db)?
        .into_iter()
        .find(|agent| agent.client == crate::agents::Client::Codex)
        .ok_or("还没有登记 Agent。")?;
    let token = crate::agents::registry::get_token(&crate::agent_keys(), &agent.id)?
        .ok_or("Agent 没有令牌。")?;
    Ok((agent.id, token))
}

/// 和外部客户端一样连本机服务调用一次工具，原样返回结果文字。
fn call(dir: &Path, tool: &'static str, args: Value) -> Outcome<Value> {
    let (_, token) = agent(dir)?;
    let port = crate::agents::server::load_settings(dir)?.port;
    let args = args.as_object().cloned().ok_or("参数应为对象。")?;
    let request = CallToolRequestParams::new(tool).with_arguments(args);
    tauri::async_runtime::block_on(send(port, token, request))
}

async fn send(port: u16, token: String, request: CallToolRequestParams) -> Outcome<Value> {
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
    let result = client.call_tool(request).await;
    let _ = client.cancel().await;
    let result = result?;
    let text = result.content.iter().find_map(|part| part.as_text());
    Ok(serde_json::from_str(
        &text.ok_or("工具没有返回内容。")?.text,
    )?)
}

/// 准备数据时的调用必须成功，失败原因只进 stderr。
fn done(dir: &Path, tool: &'static str, args: Value) -> Outcome<Value> {
    let reply = call(dir, tool, args)?;
    if reply["ok"] != true {
        return Err(format!("{tool}：{}", reply["error"]).into());
    }
    Ok(reply["data"].clone())
}

fn find(db: &Connection, keyword: &str) -> Outcome<Task> {
    let mut tasks = tasks::list(db)?.into_iter();
    Ok(tasks
        .find(|task| task.input["value"] == keyword)
        .ok_or("还没有这个任务。")?)
}

/// 领取任务。上一次领取还没到期时会被拒绝，接着用那一次。
fn leased(dir: &Path, keyword: &str) -> Outcome<(String, Value)> {
    let task = find(&open(dir)?, keyword)?.id;
    let claimed = call(dir, "task_claim", json!({ "taskId": task }))?;
    let lease = match claimed["data"]["leaseId"].as_str() {
        Some(id) => id.to_owned(),
        None => {
            let mut runs = tasks::list_runs(&open(dir)?, &task)?.into_iter();
            let running = runs.find(|run| run.outcome == "running");
            running.ok_or("没有可用的领取记录。")?.id
        }
    };
    let lease = json!({"taskId":task,"leaseId":lease});
    Ok((task, lease))
}

fn with(lease: &Value, extra: Value) -> Value {
    let mut args = lease.clone();
    if let (Some(args), Value::Object(extra)) = (args.as_object_mut(), extra) {
        args.extend(extra);
    }
    args
}

/// 一次商品查询：请求参数和返回的商品。
type Shot = (Value, Value);

fn kitchen() -> Shot {
    (
        json!({"marketplace":"US","keyword":"sink mat"}),
        json!({"items":[
            {"asin":"B0TEST0001","title":"合成样品 厨房台面硅胶沥水垫 加厚防滑可折叠 灰色两片装","price":"12.39","monthlyUnits":800,
             "weightG":"120.5","lengthCm":"18","widthCm":"12","heightCm":"2","rating":"4.6","bsr":123,
             "coreKeywordCpcUsd":"0.61","top100MonthlyUnits":40123,"rank5MonthlyUnits":1000},
            {"asin":"B0TEST0002","title":"合成样品 还缺证据","price":"14.01","monthlyUnits":200},
            {"asin":"B0TEST0004","title":LATE,"price":"12.39","monthlyUnits":800,
             "weightG":"120.5","lengthCm":"18","widthCm":"12","heightCm":"2","rating":"4.4","bsr":222,
             "coreKeywordCpcUsd":"0.61"}
        ]}),
    )
}

fn gate() -> Shot {
    (
        json!({"marketplace":"US","keyword":"gate check"}),
        json!({"items":[
            {"asin":"B0TEST0003","title":"合成样品 关口核对","price":"12.39","monthlyUnits":800,
             "weightG":"120.5","lengthCm":"18","widthCm":"12","heightCm":"2","rating":"4.5","bsr":321,
             "coreKeywordCpcUsd":"0.61","top100MonthlyUnits":40123,"rank5MonthlyUnits":1000}
        ]}),
    )
}

/// 按数据源返回的样子存一份证据，记在 Agent 名下。
fn record(dir: &Path, task: &str, tool: &str, (arguments, response): Shot) -> Outcome<String> {
    let actor = Actor::Agent(agent(dir)?.0);
    let input = NewEvidence {
        task_id: Some(task.into()),
        source: "sellersprite".into(),
        tool: tool.into(),
        arguments,
        response: response.to_string(),
        device: "SAMPLE-DEVICE".into(),
        quota_used: 1,
    };
    Ok(evidence::record(&mut open(dir)?, &actor, input)?)
}

fn candidate(dir: &Path, task: &str, asin: &str) -> Outcome<String> {
    let mut all = candidates::list(&open(dir)?, task)?.into_iter();
    let found = all.find(|entry| entry.asin == asin);
    Ok(found.ok_or("还没有这个候选。")?.id)
}

/// 采购价，引用任务里已有的商品证据。
fn offer(candidate: &str, evidence: &str) -> Value {
    json!({
        "candidateId":candidate,"evidenceId":evidence,"priceCny":"7.99","moq":10,
        "url":"https://detail.1688.com/offer/123.html",
    })
}

/// 两个任务的候选和证据。B0TEST0002 只有售价，没有重量、尺寸和采购价。
fn sourced(dir: &Path) -> Outcome<()> {
    let main = ["B0TEST0001", "B0TEST0002", "B0TEST0004"];
    for (keyword, shot, asins) in [
        (MAIN, kitchen(), &main[..]),
        (GATE, gate(), &["B0TEST0003"][..]),
    ] {
        let (task, lease) = leased(dir, keyword)?;
        let shot = record(dir, &task, "asin_list", shot)?;
        let items: Vec<_> = asins
            .iter()
            .map(|asin| json!({"asin":asin,"evidenceId":shot}))
            .collect();
        let items = json!({ "items": items });
        done(dir, "candidates_submit", with(&lease, items))?;
        for asin in asins.iter().filter(|asin| **asin != "B0TEST0002") {
            let offer = offer(&candidate(dir, &task, asin)?, &shot);
            done(dir, "price_1688_submit", with(&lease, offer))?;
        }
    }
    Ok(())
}

/// 补录原来没有的市场销量证据。
fn surveyed(dir: &Path) -> Outcome<()> {
    let (task, lease) = leased(dir, MAIN)?;
    let shot = (
        json!({"marketplace":"US","keyword":"sink mat market"}),
        json!({"items":[
            {"asin":"B0TEST0004","title":LATE,"top100MonthlyUnits":40123,"rank5MonthlyUnits":1000}
        ]}),
    );
    let shot = record(dir, &task, "asin_list", shot)?;
    let items = json!({"items":[{"asin":"B0TEST0004","evidenceId":shot}]});
    done(dir, "candidates_submit", with(&lease, items))?;
    Ok(())
}

/// Agent 重新查询主候选，只有售价变了。
fn repriced(dir: &Path) -> Outcome<()> {
    let (task, lease) = leased(dir, MAIN)?;
    let title = kitchen().1["items"][0]["title"].clone();
    let shot = (
        json!({"marketplace":"US","asin":"B0TEST0001"}),
        json!({"asin":"B0TEST0001","title":title,"price":"12.99"}),
    );
    let shot = record(dir, &task, "asin_detail", shot)?;
    let items = json!({"items":[{"asin":"B0TEST0001","evidenceId":shot}]});
    done(dir, "candidates_submit", with(&lease, items))?;
    Ok(())
}

/// 对主候选调用一次首批方案的工具，成功和失败都原样交回。
fn candidate_call(dir: &Path, tool: &'static str, args: Value) -> Outcome<Option<String>> {
    let task = find(&open(dir)?, MAIN)?.id;
    let id = json!({"candidateId":candidate(dir, &task, "B0TEST0001")?});
    Ok(Some(call(dir, tool, with(&id, args))?.to_string()))
}

/// Agent 写一段引用成本试算和分批试算的成本分析，再读回报告里的首批方案一行。
fn report(dir: &Path) -> Outcome<Value> {
    let (task, lease) = leased(dir, MAIN)?;
    let id = json!({"candidateId":candidate(dir, &task, "B0TEST0001")?});
    let today = chrono::Local::now().date_naive().to_string();
    let estimate = done(dir, "cost_estimate", with(&id, json!({ "shipOn": today })))?;
    let trial = done(dir, "replenish_simulate", id.clone())?;
    let mut inputs = trial["inputs"].as_array().into_iter().flatten();
    let evidence = inputs.find_map(|input| input["evidenceId"].as_str());
    let evidence = evidence.ok_or("试算没有引用证据。")?;
    // 推进前任务里每个候选都要有采购价，这时才给 B0TEST0002 补上。
    let other = candidate(dir, &task, "B0TEST0002")?;
    let offer = with(&lease, offer(&other, evidence));
    done(dir, "price_1688_submit", offer)?;
    for stage in ["shortlisted", "reporting"] {
        done(dir, "task_progress", with(&lease, json!({ "to": stage })))?;
    }
    let section = json!({
        "section":"cost","analysis":"分批发货可以降低资金占用。",
        "evidenceIds":[evidence],
        "calculationIds":[estimate["calculationId"],trial["calculationId"]],
    });
    let section = with(&with(&lease, id.clone()), section);
    done(dir, "report_section_submit", section)?;
    let found = done(dir, "data_query", json!({ "kind": "reports", "scope": id }))?;
    Ok(found["items"][0]["firstBatch"].clone())
}

/// 把关口任务走到排雷，再尝试定款。返回 `ok` 或平台给出的拒绝原因。
fn finalize(dir: &Path) -> Outcome<String> {
    let (mut db, human) = (open(dir)?, Actor::local_human());
    let mut task = find(&db, GATE)?;
    if task.status == Stage::Screening {
        for stage in [
            Stage::Shortlisted,
            Stage::Reporting,
            Stage::Reviewing,
            Stage::Kept,
            Stage::Vetting,
        ] {
            task = tasks::advance(&mut db, &human, &task.id, task.version, stage)?;
        }
    }
    let done = tasks::advance(&mut db, &human, &task.id, task.version, Stage::Finalized);
    Ok(done.map_or_else(|reason| reason, |_| "ok".into()))
}
