//! 循环与本机的假服务对话：服务按顺序返回准备好的回复，工具由假宿主执行。

use super::*;
use crate::ai::{
    chat::STOPPED,
    ledger::{save_policy, save_price, Ledger, Policy, PriceInput, Purpose},
    tests::{http, serve},
    Provider,
};
use protocol::tests::{call_chunk, calls_tools, chunk, ending, finished, one_call, sse};
use std::{cell::RefCell, net::TcpStream, path::Path, thread};
use tauri::async_runtime::block_on;

mod background;
mod end_to_end;

const KEY: &str = "sk-agent-secret";
const ARGUMENTS: &str = r#"{"candidateId":"SAMPLE-1"}"#;

fn plan(provider: Provider) -> TestPlan {
    TestPlan {
        provider,
        endpoint: String::new(),
        model: "test-model".into(),
        key: KEY.into(),
        ledger: Ledger::untracked(),
    }
}

/// 记账的 DeepSeek 计划，单价为每百万 token 1 美元。
fn metered(dir: &Path, cap: Option<&str>) -> TestPlan {
    let price = PriceInput {
        provider: Provider::Deepseek,
        model: "test-model".into(),
        input: "1".into(),
        output: "1".into(),
        effective_from: "2020-01-01".into(),
    };
    save_price(dir, price).unwrap();
    let policy = Policy {
        monthly_cap: cap.map(Into::into),
        revision: 1,
    };
    save_policy(dir, policy).unwrap();
    TestPlan {
        ledger: Ledger::new(dir, Purpose::Chat),
        ..plan(Provider::Deepseek)
    }
}

/// 账本里的请求，如 `chat settled 123/42`。
fn ledger_rows(dir: &Path) -> Vec<String> {
    crate::agents::store::open(dir)
        .unwrap()
        .prepare(
            "SELECT printf('%s %s %s/%s',purpose,status,ifnull(input_tokens,'-'),
                ifnull(output_tokens,'-')) FROM model_requests ORDER BY id",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn question(content: &str) -> Turn {
    Turn {
        role: "user",
        content: content.into(),
    }
}

/// DeepSeek 的一轮：正文，再是若干调用；没有调用就是答完了。
fn round(text: &str, calls: &[(&str, &str)]) -> String {
    let mut events = vec![chunk(json!({ "content": text }))];
    for (index, (name, arguments)) in calls.iter().enumerate() {
        let id = format!("call_{index}");
        events.push(call_chunk(index as u64, &id, name, arguments));
    }
    let reason = if calls.is_empty() {
        "stop"
    } else {
        "tool_calls"
    };
    http(
        "200 OK",
        &(sse(&events) + &ending(Provider::Deepseek, reason)),
    )
}

/// 带一个有出处的数字：到岸成本 1.357 美元。
fn landed() -> Value {
    json!({ "calculationId": "k1", "calculatedAt": "2026-12-31T08:00:00.000Z",
        "output": { "landed": { "amount": "1.357", "currency": "USD" } } })
}

fn failure(code: &'static str) -> Result<Value, ToolError> {
    Err(ToolError::new(code, "合成的失败说明。"))
}

struct Host<F> {
    tools: Vec<ToolSpec>,
    answer: F,
    /// 实际执行的调用。
    calls: RefCell<Vec<(String, Value)>>,
}

impl<F: Fn(&str) -> Result<Value, ToolError>> ToolHost for Host<F> {
    fn system(&self) -> &str {
        "只引用平台数字"
    }

    fn tools(&self) -> &[ToolSpec] {
        &self.tools
    }

    async fn call(&self, name: &str, arguments: Map<String, Value>) -> Result<Value, ToolError> {
        let call = (name.to_string(), arguments.into());
        self.calls.borrow_mut().push(call);
        (self.answer)(name)
    }
}

/// 一次回复里能观察到的全部内容。
struct Talk {
    answer: Answer,
    /// 推给界面的事件。
    events: Vec<Value>,
    /// 每次请求的路径和请求体。
    requests: Vec<(String, Value)>,
    calls: Vec<(String, Value)>,
}

impl Talk {
    fn text(&self) -> &str {
        self.answer.reply.as_ref().map_or("", |reply| &reply.text)
    }

    fn status(&self) -> Option<Status> {
        self.answer.reply.as_ref().map(|reply| reply.status)
    }

    fn error(&self) -> &str {
        self.answer.error.as_deref().unwrap_or("")
    }

    /// 工具事件，如 `rules_get failed unknown_tool`。
    fn trace(&self) -> Vec<String> {
        let tools = self.events.iter().filter(|event| event["kind"] == "tool");
        tools
            .map(|event| {
                let part = |key: &str| event[key].as_str();
                let code = part("code").map(|code| format!(" {code}"));
                let (name, state) = (part("name").unwrap(), part("state").unwrap());
                format!("{name} {state}{}", code.unwrap_or_default())
            })
            .collect()
    }

    /// 第几次请求里带回的工具结果，按顺序。
    fn results(&self, request: usize) -> Vec<Value> {
        let messages = self.requests[request].1["messages"].as_array().unwrap();
        let results = messages.iter().filter(|message| message["role"] == "tool");
        results
            .map(|message| serde_json::from_str(message["content"].as_str().unwrap()).unwrap())
            .collect()
    }
}

struct Setup {
    plan: TestPlan,
    replies: Vec<String>,
    /// 最后一次应答写完后不断开，直到循环自己停下。
    hold: bool,
    /// 代替正式的 10 分钟时限。
    limit: Option<Duration>,
    /// 出现这个工具状态或正文事件时手动停止；`start` 是一开始就停止。
    stop_at: &'static str,
}

fn setup(replies: Vec<String>) -> Setup {
    Setup {
        plan: plan(Provider::Deepseek),
        replies,
        hold: false,
        limit: None,
        stop_at: "",
    }
}

fn talk(replies: Vec<String>, answer: impl Fn(&str) -> Result<Value, ToolError>) -> Talk {
    run(setup(replies), answer)
}

fn run(setup: Setup, answer: impl Fn(&str) -> Result<Value, ToolError>) -> Talk {
    let schema = json!({ "type": "object", "properties": {} });
    let host = Host {
        tools: ["cost_estimate", "rules_get"]
            .map(|name| ToolSpec {
                name,
                description: "合成工具",
                schema: schema.as_object().unwrap().clone(),
            })
            .into(),
        answer,
        calls: RefCell::default(),
    };
    let (url, server) = serve(setup.replies, setup.hold);
    let plan = TestPlan {
        endpoint: url.clone(),
        ..setup.plan
    };
    let (stop, mut cancelled) = oneshot::channel();
    let mut stop = Some(stop);
    let mut reached = |point: &str| {
        if let Some(stop) = stop.take_if(|_| point == setup.stop_at) {
            stop.send(()).unwrap();
        }
    };
    reached("start");
    let mut events = Vec::new();
    let mut on_event = |event| {
        let event = json!(event);
        reached(event["state"].as_str().unwrap_or("text"));
        events.push(event);
    };
    let turns = [question("SAMPLE-1 的到岸成本是多少？")];
    let answer = match setup.limit {
        None => block_on(reply(&plan, &turns, &host, &mut cancelled, &mut on_event)),
        Some(limit) => {
            let interrupt = Interrupt {
                cancelled: &mut cancelled,
                deadline: Some(tokio::time::Instant::now() + limit),
            };
            block_on(converse(&plan, &turns, &host, interrupt, &mut on_event))
        }
    };
    Talk {
        answer,
        events,
        requests: received(&url, server),
        calls: host.calls.into_inner(),
    }
}

/// 假服务收到的请求：路径和请求体。
fn received(url: &str, server: thread::JoinHandle<Vec<String>>) -> Vec<(String, Value)> {
    // 循环少发了请求时，用空连接让服务线程结束，由请求数的断言报错。
    let address = url.trim_start_matches("http://").trim_end_matches("/v1");
    while !server.is_finished() {
        let _ = TcpStream::connect(address);
        thread::sleep(Duration::from_millis(5));
    }
    let requests = server.join().unwrap();
    let requests = requests.iter().filter_map(|raw| {
        let (head, body) = raw.split_once("\r\n\r\n")?;
        assert!(!body.contains(KEY));
        let path = head.split(' ').nth(1).unwrap().to_string();
        Some((path, serde_json::from_str(body).unwrap()))
    });
    requests.collect()
}

#[test]
fn every_vendor_gets_the_results_and_answers_from_them() {
    let _serial = crate::storage::TEST_DATA_GATE.blocking_lock();
    let dir = tempfile::tempdir().unwrap();
    for provider in Provider::ALL {
        let asks = one_call(provider, ARGUMENTS) + &ending(provider, calls_tools(provider));
        let answers = finished(provider, "到岸成本 1.36 美元。");
        let talk = run(
            Setup {
                plan: TestPlan {
                    ledger: Ledger::new(dir.path(), Purpose::Chat),
                    ..plan(provider)
                },
                ..setup(vec![http("200 OK", &asks), http("200 OK", &answers)])
            },
            |_| Ok(landed()),
        );
        assert_eq!(talk.answer.error, None, "{provider:?}");
        let reply = talk.answer.reply.as_ref().unwrap();
        assert_eq!(reply.text, "我来试算。\n\n到岸成本 1.36 美元。");
        assert_eq!(reply.status, Status::Complete);
        assert_eq!(
            (reply.provider, reply.model.as_str()),
            (provider, "test-model")
        );
        // 用量是两次请求的合计。
        assert_eq!(
            (reply.input_tokens, reply.output_tokens),
            (Some(246), Some(84)),
            "{provider:?}"
        );
        assert_eq!(talk.answer.requests.len(), 2);

        // 每轮的正文各成一段，分隔也在事件里，界面直接拼接就是保存的正文。
        assert_eq!(
            talk.events,
            [
                json!({ "kind": "text", "text": "我来试算。" }),
                json!({ "kind": "tool", "name": "cost_estimate", "state": "running" }),
                json!({ "kind": "tool", "name": "cost_estimate", "state": "done" }),
                json!({ "kind": "text", "text": "\n\n到岸成本 1.36 美元。" }),
            ]
        );
        let arguments = json!({ "candidateId": "SAMPLE-1" });
        assert_eq!(talk.calls, [("cost_estimate".to_string(), arguments)]);
        let [run] = talk.answer.tools.as_slice() else {
            panic!("{:?}", talk.answer.tools);
        };
        assert_eq!((run.tool.as_str(), run.error_code), ("cost_estimate", None));
        assert!(run.called_at.ends_with('Z'), "{}", run.called_at);
        chrono::DateTime::parse_from_rfc3339(&run.called_at).unwrap();

        // 第二次请求只在末尾追加，其余字段与第一次完全相同。
        let field = match provider {
            Provider::Openai => "input",
            _ => "messages",
        };
        let [(first_path, mut first), (second_path, mut second)] =
            <[_; 2]>::try_from(talk.requests).unwrap();
        for path in [first_path, second_path] {
            assert!(path.ends_with(protocol::path(provider)), "{path}");
        }
        let (sent, items) = (first[field].take(), second[field].take());
        assert_eq!(first, second, "{provider:?}");
        assert!(first["tools"].is_array());
        let (sent, items) = (sent.as_array().unwrap(), items.as_array().unwrap());
        assert!(items.starts_with(sent) && items.len() > sent.len());
        let result = json!({ "ok": true, "data": landed() }).to_string();
        let result = json!(result).to_string();
        assert!(items.last().unwrap().to_string().contains(&result));

        let facts = &talk.answer.facts;
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].value.to_string(), "1.357");
    }
    assert_eq!(ledger_rows(dir.path()), ["chat settled 123/42"; 6]);
}

#[test]
fn an_answer_without_tools_takes_one_request() {
    let talk = talk(vec![round("需要先附带候选。", &[])], |_| unreachable!());
    assert_eq!(talk.text(), "需要先附带候选。");
    assert_eq!(talk.status(), Some(Status::Complete));
    assert_eq!(talk.requests.len(), 1);
    assert!(talk.answer.tools.is_empty() && talk.answer.facts.is_empty());
    assert_eq!(
        talk.answer.reply.unwrap().reported_model.as_deref(),
        Some("reported-model")
    );
}

#[test]
fn the_last_round_may_only_answer() {
    let ask = || round("", &[("rules_get", "{}")]);
    let mut replies: Vec<_> = (0..7).map(|_| ask()).collect();
    replies.push(round("结论", &[]));
    let done = talk(replies, |_| Ok(json!({})));
    assert_eq!(done.text(), "结论");
    assert_eq!(done.status(), Some(Status::Complete));
    assert_eq!((done.requests.len(), done.calls.len()), (8, 7));
    for (index, (_, body)) in done.requests.iter().enumerate() {
        let choice = (index == 7).then(|| json!("none"));
        assert_eq!(body.get("tool_choice"), choice.as_ref(), "{index}");
    }
    let messages = done.requests[7].1["messages"].as_array().unwrap();
    let [.., result, closing] = messages.as_slice() else {
        panic!("{messages:?}");
    };
    assert_eq!(result["role"], "tool");
    assert_eq!(closing, &json!({ "role": "user", "content": CLOSING }));
    assert!(CLOSING.contains("请根据已有结果作答"));

    // 不许调用仍要调用，就到此为止。
    let mut replies: Vec<_> = (0..7).map(|_| ask()).collect();
    replies.push(round("还要再查", &[("rules_get", "{}")]));
    let limited = talk(replies, |_| Ok(json!({})));
    assert_eq!(limited.text(), "还要再查");
    assert_eq!(limited.status(), Some(Status::Truncated));
    assert_eq!(limited.error(), LIMIT);
    assert_eq!((limited.requests.len(), limited.calls.len()), (8, 7));
    assert_eq!(limited.trace().len(), 14);
}

#[test]
fn calls_run_in_order_and_the_extra_ones_are_refused_one_by_one() {
    let arguments: Vec<_> = (0..10).map(|n| json!({ "page": n }).to_string()).collect();
    let calls: Vec<_> = arguments
        .iter()
        .map(|a| ("rules_get", a.as_str()))
        .collect();
    let talk = talk(vec![round("", &calls), round("结论", &[])], |_| {
        Ok(json!({}))
    });
    let pages: Vec<_> = talk.calls.iter().map(|(_, a)| a["page"].clone()).collect();
    assert_eq!(pages, (0..8).map(|n| json!(n)).collect::<Vec<_>>());
    // 每个调用都有一条结果，编号与调用对应。
    let messages = talk.requests[1].1["messages"].as_array().unwrap();
    let ids: Vec<_> = messages
        .iter()
        .filter_map(|message| message["tool_call_id"].as_str())
        .collect();
    let expected: Vec<_> = (0..10).map(|n| format!("call_{n}")).collect();
    assert_eq!(ids, expected);
    let results = talk.results(1);
    assert!(results[..8].iter().all(|result| result["ok"] == true));
    for result in &results[8..] {
        assert_eq!(result["ok"], false);
        assert_eq!(result["error"]["code"], "too_many_calls");
    }
    let mut trace = ["rules_get running", "rules_get done"].repeat(8);
    trace.extend(["rules_get running", "rules_get failed too_many_calls"].repeat(2));
    assert_eq!(talk.trace(), trace);
    let codes: Vec<_> = talk.answer.tools.iter().map(|run| run.error_code).collect();
    assert_eq!(
        codes[7..],
        [None, Some("too_many_calls"), Some("too_many_calls")]
    );
}

/// 交给模型时正好占这么多字节的结果。
fn sized(bytes: usize) -> Value {
    let wrapper = json!({ "ok": true, "data": "" }).to_string().len();
    json!("x".repeat(bytes - wrapper))
}

#[test]
fn a_result_over_the_limit_becomes_an_error_instead_of_a_cut_one() {
    let calls = [("rules_get", "{}"), ("cost_estimate", ARGUMENTS)];
    let talk = talk(vec![round("", &calls), round("结论", &[])], |name| {
        Ok(match name {
            "rules_get" => sized(32 * 1024),
            _ => json!({ "calculationId": "k1", "price": "12.39", "data": sized(32 * 1024) }),
        })
    });
    let [whole, refused] = <[_; 2]>::try_from(talk.results(1)).unwrap();
    assert_eq!(whole.to_string().len(), 32 * 1024);
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["error"]["code"], "result_too_large");
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(message.contains("page") && message.contains("pageSize"));
    // 模型没有看到的结果，不能拿来证明数字有出处。
    assert!(talk.answer.facts.is_empty());
    assert_eq!(talk.answer.tools[1].error_code, Some("result_too_large"));
    assert_eq!(talk.status(), Some(Status::Complete));
}

#[test]
fn a_complete_sixteen_channel_cost_estimate_reaches_the_model() {
    let (cost, _) = provenance::tests::Platform::with_channels(16).cost();
    assert_eq!(cost["output"]["rows"].as_array().unwrap().len(), 16);
    assert!(cost.to_string().len() > MAX_RESULT_BYTES);
    let requests = vec![
        round("", &[("cost_estimate", ARGUMENTS)]),
        round("结论", &[]),
    ];
    let talk = talk(requests, |_| Ok(cost.clone()));
    let results = talk.results(1);
    assert_eq!(results[0]["data"]["calculationId"], cost["calculationId"]);
    assert_eq!(results[0]["data"]["output"]["rows"], cost["output"]["rows"]);
    assert!(!talk.answer.facts.is_empty());

    // 历史试算即使按页只读一条也超过 32 KiB，整轮上限仍要遵守。
    let page = json!({ "items": [cost], "hasMore": false });
    let mut calls = Calls::default();
    assert!(calls
        .admit("data_query", page.clone(), REPLY.total_bytes)
        .is_ok());
    assert!(calls
        .admit("cache_lookup", page.clone(), REPLY.total_bytes)
        .is_err());
    calls.bytes = REPLY.total_bytes - MAX_RESULT_BYTES;
    assert!(calls.admit("data_query", page, REPLY.total_bytes).is_err());
    assert!(calls.full);
}

#[test]
fn results_stop_at_the_total_and_the_next_round_answers() {
    let full = [("rules_get", "{}"); 8];
    let replies = vec![
        round("", &full),
        round("", &[("rules_get", "{}")]),
        round("结论", &[]),
    ];
    let talk = talk(replies, |_| Ok(sized(32 * 1024)));
    assert_eq!(talk.status(), Some(Status::Complete));
    let results = talk.results(2);
    assert!(results[..8].iter().all(|result| result["ok"] == true));
    assert_eq!(results[8]["error"]["code"], "result_too_large");
    let choices: Vec<_> = talk
        .requests
        .iter()
        .map(|(_, body)| body.get("tool_choice").is_some())
        .collect();
    assert_eq!(choices, [false, false, true]);
}

#[test]
fn the_same_failure_in_three_rounds_running_stops_the_reply() {
    // 每轮各调用一次，依次给出这些结果；空字符串是成功。
    let play = |outcomes: &'static [&'static str]| {
        let calls = [("cost_estimate", ARGUMENTS), ("rules_get", "{}")];
        let mut replies: Vec<_> = outcomes
            .iter()
            .map(|_| round("再试一次。", &calls))
            .collect();
        if outcomes.len() > 3 {
            replies.push(round("结论", &[]));
        }
        let next = RefCell::new(outcomes.iter());
        talk(replies, move |name| match name {
            // 别的工具成功，不影响这个工具连续失败。
            "rules_get" => Ok(json!({})),
            _ => match *next.borrow_mut().next().unwrap() {
                "" => Ok(json!({})),
                code => failure(code),
            },
        })
    };
    let stopped = play(&["rate_unavailable"; 3]);
    assert_eq!(stopped.status(), Some(Status::Interrupted));
    assert!(stopped.error().contains("连续 3 次"), "{}", stopped.error());
    assert!(stopped.error().ends_with("合成的失败说明。"));
    assert_eq!(stopped.text(), "再试一次。\n\n再试一次。\n\n再试一次。");
    assert_eq!(stopped.requests.len(), 3);
    // 停在第三次失败，同一轮后面的调用不再执行。
    assert_eq!(
        stopped.trace().last().unwrap(),
        "cost_estimate failed rate_unavailable"
    );
    assert_eq!(stopped.calls.len(), 5);

    // 中间成功过一次，或原因不同，都不算连续。
    for outcomes in [
        &[
            "evidence_missing",
            "evidence_missing",
            "",
            "evidence_missing",
            "evidence_missing",
        ],
        &[
            "evidence_missing",
            "evidence_missing",
            "scope_denied",
            "evidence_missing",
            "scope_denied",
        ],
    ] {
        let talk = play(outcomes);
        assert_eq!(talk.status(), Some(Status::Complete), "{outcomes:?}");
        assert_eq!(talk.answer.error, None);
    }

    // 只读其他工具的一轮打断连续失败。
    let fail = round("", &[("cost_estimate", ARGUMENTS)]);
    let skip = round("", &[("rules_get", "{}")]);
    let skipped = talk(
        vec![
            fail.clone(),
            skip.clone(),
            fail.clone(),
            skip,
            fail,
            round("结论", &[]),
        ],
        |name| {
            if name == "rules_get" {
                Ok(json!({}))
            } else {
                failure("rate_unavailable")
            }
        },
    );
    assert_eq!(skipped.status(), Some(Status::Complete));
    // 同一轮里并行的失败只算一次，模型还没有机会改正。
    let calls = [("cost_estimate", ARGUMENTS); 4];
    let parallel = talk(
        vec![round("", &calls), round("缺少汇率。", &[])],
        |_| failure("rate_unavailable"),
    );
    assert_eq!(parallel.text(), "缺少汇率。");
    assert_eq!(parallel.calls.len(), 4);
}

#[test]
fn a_disabled_agent_stops_the_reply_at_once() {
    let calls = [("cost_estimate", ARGUMENTS), ("rules_get", "{}")];
    let talk = talk(vec![round("先查成本。", &calls)], |_| {
        failure(AGENT_DISABLED)
    });
    assert_eq!(talk.text(), "先查成本。");
    assert_eq!(talk.status(), Some(Status::Interrupted));
    assert_eq!(talk.error(), "合成的失败说明。");
    assert_eq!((talk.requests.len(), talk.calls.len()), (1, 1));
    assert_eq!(
        talk.trace(),
        [
            "cost_estimate running",
            "cost_estimate failed AGENT_DISABLED"
        ]
    );
    assert_eq!(talk.answer.tools.len(), 1);
}

#[test]
fn wrong_calls_are_answered_with_errors_and_the_reply_goes_on() {
    let long = "工具".repeat(100);
    let calls = [
        ("cost_estimate", "[1]"),
        (long.as_str(), "{}"),
        ("task_claim", "{}"),
        ("rules_get", ""),
    ];
    let talk = talk(
        vec![round("", &calls), round("结论", &[])],
        |name| match name {
            "rules_get" => Ok(json!({})),
            "task_claim" => failure("scope_denied"),
            _ => failure("unknown_tool"),
        },
    );
    assert_eq!(talk.status(), Some(Status::Complete));
    let results = talk.results(1);
    let codes: Vec<_> = results
        .iter()
        .map(|r| r["error"]["code"].as_str())
        .collect();
    assert_eq!(
        codes,
        [
            Some("invalid_arguments"),
            Some("unknown_tool"),
            Some("scope_denied"),
            None
        ]
    );
    assert_eq!(results[3], json!({ "ok": true, "data": {} }));
    // 参数不成形的没有执行，其余都交给宿主判断。
    let called: Vec<_> = talk.calls.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(called, [long.as_str(), "task_claim", "rules_get"]);
    let shown = "工具".repeat(32);
    assert_eq!(
        talk.trace(),
        [
            "cost_estimate running".to_string(),
            "cost_estimate failed invalid_arguments".into(),
            format!("{shown} running"),
            format!("{shown} failed unknown_tool"),
            "task_claim running".into(),
            "task_claim failed scope_denied".into(),
            "rules_get running".into(),
            "rules_get done".into(),
        ]
    );
    assert_eq!(talk.answer.tools[1].tool, shown);
}

#[test]
fn an_empty_answer_is_an_error_and_keeps_earlier_text() {
    let empty = talk(vec![round(" \n", &[])], |_| unreachable!());
    assert!(empty.answer.reply.is_none());
    assert_eq!(empty.error(), chat::EMPTY);

    let ask = round("先查规则。", &[("rules_get", "{}")]);
    let talk = talk(vec![ask, round("", &[])], |_| Ok(json!({})));
    assert_eq!(talk.text(), "先查规则。");
    assert_eq!(talk.status(), Some(Status::Interrupted));
    assert_eq!(talk.error(), chat::EMPTY);
}

#[test]
fn a_refusal_withdraws_everything_shown() {
    let refused =
        sse(&[chunk(json!({ "content": "这个" }))]) + &ending(Provider::Deepseek, "content_filter");
    let ask = round("先查规则。", &[("rules_get", "{}")]);
    let talk = talk(vec![ask, http("200 OK", &refused)], |_| Ok(landed()));
    // 查过的工具留着，说过的话不留。
    assert_eq!(
        (talk.text(), talk.status()),
        ("", Some(Status::Interrupted))
    );
    assert_eq!(talk.error(), REFUSED);
    assert_eq!(talk.answer.tools.len(), 1);
    assert_eq!(talk.answer.citations(Vec::new(), &[]), []);
}

#[test]
fn only_a_finished_round_runs_its_calls() {
    let text = "先查规则。";
    let events = [
        chunk(json!({ "content": text })),
        call_chunk(0, "call_0", "rules_get", "{}"),
    ];
    let received = sse(&events);
    let truncated = received.clone() + &ending(Provider::Deepseek, "length");
    let failed =
        received.clone() + &sse(&[json!({ "error": { "message": format!("bad {KEY}") } })]);
    let closed = format!("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n{received}");
    let cut = format!("HTTP/1.1 200 OK\r\ncontent-length: 9999\r\n\r\n{received}");
    for (reply, status, error) in [
        (http("200 OK", &truncated), Status::Truncated, ""),
        (
            http("200 OK", &failed),
            Status::Interrupted,
            "服务在生成中途返回错误",
        ),
        (closed, Status::Interrupted, "连接中断"),
        (cut, Status::Interrupted, "网络请求失败"),
    ] {
        let talk = talk(vec![reply], |_| unreachable!());
        assert_eq!(talk.text(), text, "{error}");
        assert_eq!(talk.status(), Some(status), "{error}");
        assert_eq!(talk.error().is_empty(), error.is_empty());
        assert!(talk.error().starts_with(error), "{}", talk.error());
        assert!(!talk.error().contains(KEY));
        assert!(talk.trace().is_empty() && talk.answer.tools.is_empty());
    }
    // 截断时还没有任何正文，要说明原因。
    let silent = sse(&[chunk(json!({ "reasoning_content": "想了很久" }))])
        + &ending(Provider::Deepseek, "length");
    let silent = talk(vec![http("200 OK", &silent)], |_| unreachable!());
    assert!(silent.answer.reply.is_none());
    assert_eq!(silent.error(), chat::EMPTY);
}

#[test]
fn a_failed_later_request_keeps_the_text_and_the_records() {
    let ask = round("先查成本。", &[("cost_estimate", ARGUMENTS)]);
    let body = json!({ "error": { "message": format!("bad key {KEY}") } }).to_string();
    let denied = http("401 Unauthorized", &body);
    let talk = talk(vec![ask, denied], |_| Ok(landed()));
    assert_eq!(talk.text(), "先查成本。");
    assert_eq!(talk.status(), Some(Status::Interrupted));
    assert!(talk.error().contains("凭据无效"), "{}", talk.error());
    assert!(!talk.error().contains(KEY));
    assert_eq!(talk.answer.tools.len(), 1);
    assert_eq!(talk.answer.facts.len(), 1);
}

#[test]
fn the_last_line_may_come_without_a_newline() {
    let whole = round("结论", &[]);
    let (_, body) = whole.split_once("\r\n\r\n").unwrap();
    let cut = http("200 OK", body.trim_end());
    let talk = talk(vec![cut], |_| unreachable!());
    assert_eq!(talk.text(), "结论");
    assert_eq!(talk.answer.error, None);
}

#[test]
fn a_missing_count_leaves_the_total_unknown() {
    let _serial = crate::storage::TEST_DATA_GATE.blocking_lock();
    let dir = tempfile::tempdir().unwrap();
    let mut events = vec![call_chunk(0, "call_0", "rules_get", "{}")];
    events.push(
        json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }],
        "usage": { "prompt_tokens": 5 } }),
    );
    let asks = http("200 OK", &(sse(&events) + "data: [DONE]\n\n"));
    let setup = Setup {
        plan: metered(dir.path(), None),
        ..setup(vec![asks, round("结论", &[])])
    };
    let reply = run(setup, |_| Ok(json!({}))).answer.reply.unwrap();
    assert_eq!((reply.input_tokens, reply.output_tokens), (Some(128), None));
    assert_eq!(
        ledger_rows(dir.path()),
        ["chat unknown 5/-", "chat settled 123/42"]
    );
}

#[test]
fn only_rounds_the_vendor_may_have_processed_count() {
    let _serial = crate::storage::TEST_DATA_GATE.blocking_lock();
    let part = sse(&[chunk(json!({ "content": "再看成本。" }))]);
    let part = format!("HTTP/1.1 200 OK\r\ncontent-length: 9999\r\n\r\n{part}");
    let refused = http("429 Too Many Requests", "{}");
    let failed = http("500 Internal Server Error", "{}");
    let (known, unknown) = ((Some(123), Some(42)), (None, None));
    for (second, stop_at, row, tokens) in [
        // 处理前就被拒绝，没有用量，合计就是第一轮的。
        (refused, "", "chat released -/-", known),
        // 服务可能已经处理，不知道用了多少。
        (failed, "", "chat unknown -/-", unknown),
        (part.clone(), "", "chat unknown -/-", unknown),
        (part, "text", "chat unknown -/-", unknown),
    ] {
        let dir = tempfile::tempdir().unwrap();
        // 要停在第二轮的正文时，第一轮不能有正文。
        let first = if stop_at.is_empty() {
            "先查规则。"
        } else {
            ""
        };
        let setup = Setup {
            plan: metered(dir.path(), None),
            hold: !stop_at.is_empty(),
            stop_at,
            ..setup(vec![round(first, &[("rules_get", "{}")]), second])
        };
        let answer = run(setup, |_| Ok(json!({}))).answer;
        assert_eq!(ledger_rows(dir.path()), ["chat settled 123/42", row]);
        let reply = answer.reply.unwrap();
        assert_eq!((reply.input_tokens, reply.output_tokens), tokens, "{row}");
        let counted = if tokens == known { 1 } else { 2 };
        assert_eq!(answer.requests.len(), counted, "{row}");
    }

    // 还没有发送就停止，预留退回。
    let dir = tempfile::tempdir().unwrap();
    let before = Setup {
        plan: metered(dir.path(), None),
        stop_at: "start",
        ..setup(Vec::new())
    };
    assert!(run(before, |_| unreachable!()).answer.requests.is_empty());
    assert_eq!(ledger_rows(dir.path()), ["chat released -/-"]);
}

#[test]
fn a_later_round_over_the_cap_is_not_sent_and_what_arrived_is_kept() {
    let _serial = crate::storage::TEST_DATA_GATE.blocking_lock();
    let dir = tempfile::tempdir().unwrap();
    // 每次请求按 16,000 个输出加请求体字节预留。第二次带着一万多字节的结果，超过剩余额度。
    let first = Setup {
        plan: metered(dir.path(), Some("0.02")),
        ..setup(vec![round("先查规则。", &[("rules_get", "{}")])])
    };
    let talk = run(first, |_| Ok(sized(10_000)));
    assert_eq!(talk.requests.len(), 1);
    assert_eq!(talk.text(), "先查规则。");
    assert_eq!(talk.status(), Some(Status::Interrupted));
    assert!(talk.error().contains("每月上限只剩"), "{}", talk.error());
    assert!(talk.error().ends_with("已停在这里，后续请求没有发送。"));
    assert!(!talk.error().contains("未发送任何请求"));
    assert_eq!(talk.answer.tools.len(), 1);
    // 没有发出的请求不影响用量和费用。
    let reply = talk.answer.reply.unwrap();
    assert_eq!(
        (reply.input_tokens, reply.output_tokens),
        (Some(123), Some(42))
    );
    assert_eq!(talk.answer.requests.len(), 1);
    assert_eq!(ledger_rows(dir.path()), ["chat settled 123/42"]);

    // 第一轮就不够时，什么都没有发出。
    let none = Setup {
        plan: TestPlan {
            ledger: Ledger::new(dir.path(), Purpose::Chat),
            ..plan(Provider::Deepseek)
        },
        ..setup(Vec::new())
    };
    let policy = Policy {
        monthly_cap: Some("0.01".into()),
        revision: 2,
    };
    save_policy(dir.path(), policy).unwrap();
    let talk = run(none, |_| unreachable!());
    assert!(talk.answer.reply.is_none() && talk.answer.requests.is_empty());
    assert!(
        talk.error().ends_with("未发送任何请求。"),
        "{}",
        talk.error()
    );
}

#[test]
fn stopping_keeps_the_text_and_sends_nothing_more() {
    // 还没有发送。
    let before = Setup {
        stop_at: "start",
        ..setup(Vec::new())
    };
    let talk = run(before, |_| unreachable!());
    assert!(talk.answer.reply.is_none() && talk.answer.requests.is_empty());
    assert_eq!(talk.error(), STOPPED);

    // 正在接收：服务还没说完，连接一直开着。
    let part = sse(&[chunk(json!({ "content": "先查规则。" }))]);
    let part = format!("HTTP/1.1 200 OK\r\ncontent-length: 9999\r\n\r\n{part}");
    let receiving = Setup {
        hold: true,
        stop_at: "text",
        ..setup(vec![part])
    };
    let talk = run(receiving, |_| unreachable!());
    assert_eq!(talk.text(), "先查规则。");
    assert_eq!(talk.status(), Some(Status::Interrupted));
    assert_eq!(talk.error(), STOPPED);

    // 正在执行工具：这个执行完并记录，结果不用；后面的不再执行。
    let calls = [("cost_estimate", ARGUMENTS), ("rules_get", "{}")];
    let running = Setup {
        stop_at: "running",
        ..setup(vec![round("先查成本。", &calls)])
    };
    let talk = run(running, |_| Ok(landed()));
    assert_eq!(talk.text(), "先查成本。");
    assert_eq!(talk.error(), STOPPED);
    assert_eq!(
        talk.trace(),
        ["cost_estimate running", "cost_estimate done"]
    );
    assert_eq!(talk.calls.len(), 1);
    assert_eq!(talk.answer.tools.len(), 1);
    assert!(talk.answer.facts.is_empty());

    // 最后一个工具执行时停止，也不再发下一次请求。
    let last = Setup {
        stop_at: "done",
        ..setup(vec![round("先查规则。", &[("rules_get", "{}")])])
    };
    let talk = run(last, |_| Ok(json!({})));
    assert_eq!((talk.requests.len(), talk.error()), (1, STOPPED));
}

#[test]
fn the_time_limit_covers_the_whole_reply() {
    let expired = Setup {
        limit: Some(Duration::ZERO),
        ..setup(Vec::new())
    };
    let talk = run(expired, |_| unreachable!());
    assert!(talk.answer.reply.is_none() && talk.answer.requests.is_empty());
    assert!(talk.error().contains("时间上限"), "{}", talk.error());

    let part = sse(&[chunk(json!({ "content": "先查规则。" }))]);
    let part = format!("HTTP/1.1 200 OK\r\ncontent-length: 9999\r\n\r\n{part}");
    let slow = Setup {
        hold: true,
        limit: Some(Duration::from_secs(2)),
        ..setup(vec![part])
    };
    let talk = run(slow, |_| unreachable!());
    assert_eq!(talk.text(), "先查规则。");
    assert_eq!(talk.status(), Some(Status::Interrupted));
    assert!(talk.error().contains("时间上限"), "{}", talk.error());
}

#[test]
fn a_slow_error_body_obeys_the_reply_deadline() {
    let slow = Setup {
        hold: true,
        limit: Some(Duration::from_secs(2)),
        ..setup(vec![
            "HTTP/1.1 500 Server Error\r\ncontent-length: 9999\r\n\r\n{".into(),
        ])
    };
    let talk = run(slow, |_| unreachable!());
    assert!(talk.error().contains("时间上限"), "{}", talk.error());
    assert!(talk.answer.reply.is_none());
}

#[test]
fn numbers_are_checked_against_this_reply_earlier_ones_and_the_user() {
    let ask = round("", &[("cost_estimate", ARGUMENTS)]);
    let text = "到岸成本 1.36 美元，毛利率 40.1%，目标 35%，广告费 2.75 美元。";
    let talk = talk(vec![ask, round(text, &[])], |_| Ok(landed()));
    let earlier = provenance::cite(
        "毛利率 40.1%，到岸成本 1.36 美元",
        &provenance::collect(
            "cost_estimate",
            &json!({ "calculationId": "k0", "calculatedAt": "2026-12-30T08:00:00Z",
                "output": { "margin": "0.4012", "landed": { "amount": "1.36", "currency": "USD" } } }),
            &[],
        ),
        "",
    );
    let turns = [
        question("目标毛利率 35%"),
        Turn {
            role: "assistant",
            content: "之前说过广告费 2.75 美元".into(),
        },
        question("成本多少？"),
    ];
    let cited = json!(talk.answer.citations(earlier, &turns));
    let found: Vec<_> = cited.as_array().unwrap().iter().collect();
    let state = |i: usize| (found[i]["text"].as_str(), found[i]["state"].as_str());
    assert_eq!(state(0), (Some("1.36 美元"), Some("sourced")));
    assert_eq!(
        found[0]["source"],
        json!({ "kind": "calculation", "id": "k1" })
    );
    assert_eq!(state(1), (Some("40.1%"), Some("sourced")));
    assert_eq!(
        found[1]["source"],
        json!({ "kind": "calculation", "id": "k0" })
    );
    assert_eq!(state(2), (Some("35%"), Some("user")));
    // 之前的回复自己说的数字不算用户输入。
    assert_eq!(state(3), (Some("2.75 美元"), Some("unverified")));
}
