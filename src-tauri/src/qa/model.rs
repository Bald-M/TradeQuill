//! 场景用的回环模型服务，由 `tests/sprint4.rs` 启动。只回合成内容，不联网。
//! 每个请求的方法和路径按行记进 `model-requests.txt`，页面用步骤 `requests` 读取。
//! 每个 POST 的正文按行记进 `model-bodies.jsonl`（不进证据包），用步骤 `bodies-<n>` 读最近 n 个。
//!
//! 怎样回答由步骤 `model-<行为>` 决定，它写进 `model-behavior` 文件，对之后收到的 POST 生效，重启后仍在。
//! 三家厂商共用，请求里有 `"stream": true` 就用流式回复：
//!
//! - `ok`（默认）、`nousage`：正常回复；后者不带用量。
//! - `length`：正文照常发完，结束原因是达到输出上限，按三家各自的写法给出。
//! - `cut`、`hang`：流式回复到一半，断开或者不再继续。
//! - `silent`、`drop`：收下请求，一直不回应，或者直接断开。
//! - 状态码，如 `401`、`500`：返回错误。`400-limit`、`400-filter` 是已经开始生成才返回的 400。
//! - `tls`：模型地址变成 https，收下连接但不回应握手，记一行 `TLS`。
//! - `script`：带工具的请求按 `model-script.json` 逐轮回答，见 `Round`；其余请求照 `ok` 回答。
//!   有 `model-script-job.json` 时，后台任务的请求按它回答，对话仍用前一份。
//!
//! 前三行的行为后面可以写用量，如 `ok-1234-56` 是输入 1234、输出 56；不写是 12 和 1。

use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, BufReader, Read, Result, Write},
    net::{Shutdown, TcpListener, TcpStream},
    path::Path,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

/// 请求和回复的格式，按路径区分。
#[derive(Clone, Copy)]
enum Format {
    /// `/chat/completions`：DeepSeek，以及 OpenAI 不带工具的请求。
    Completions,
    /// `/responses`：OpenAI 带工具的请求，只有流式。
    Responses,
    /// `/v1/messages`：Claude。
    Messages,
}

/// 脚本里的一轮，`model-script.json` 是它的数组。请求里已经有几轮工具结果就回答第几轮（从 0 数），
/// 超出时重复最后一轮，所以换一个问题会从头开始。
///
/// 文字和调用参数里可以写 `{{工具名 JSON指针 小数位}}`，换成请求里这个工具最近一次结果的值，
/// 小数位可以不写。例如 `{{cost_estimate /data/output/rows/0/offPeak/landed/amount 2}}`。
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Round {
    /// 流式回复时逐段发送。没有文字也没有调用时用默认的那句话。
    text: Vec<String>,
    calls: Vec<Call>,
    /// 回答之前等待的毫秒数。
    delay: u64,
    /// 之后再等步骤 `open-<名>` 放行，最多两分钟。放行一直有效，所以每处用不同的名字。
    gate: String,
    /// 怎样结束，写法和 `model-<行为>` 相同，如 `ok-2000-300`、`cut`、`500`；不写是 `ok`。
    end: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    #[serde(skip)]
    id: String,
    name: String,
    #[serde(default)]
    arguments: Map<String, Value>,
}

/// 一次回复，和厂商格式无关。
struct Reply {
    model: Value,
    text: Vec<String>,
    calls: Vec<Call>,
    /// 输入和输出的 token 数。
    usage: Option<[u64; 2]>,
    /// 停在输出上限，不是正常结束。
    limited: bool,
}

pub fn start(dir: &Path) -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let dir = dir.to_owned();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let dir = dir.clone();
            // 一个连接一个线程，没有回应的请求不挡住后面的。
            std::thread::spawn(move || {
                if let Err(error) = stream.try_clone().and_then(|stream| answer(stream, &dir)) {
                    eprintln!("QA 模型服务：{error}");
                }
                // 等对方读完、断开后再关闭。直接关闭时，Windows 偶尔会重置连接，已发出的内容也读不到。
                let _ = stream.shutdown(Shutdown::Write);
                let _ = wait_for_close(stream);
            });
        }
    });
    Ok(port)
}

fn behavior(dir: &Path) -> String {
    fs::read_to_string(dir.join("model-behavior")).unwrap_or_else(|_| "ok".into())
}

fn record(dir: &Path, file: &str, line: &str) -> Result<()> {
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(file))?
        .write_all(format!("{line}\n").as_bytes())
}

/// 不再回应，等对方断开。
fn wait_for_close(mut stream: TcpStream) -> Result<()> {
    stream.set_read_timeout(None)?;
    // 应用被强制结束时连接会被重置，不算错误。
    let _ = io::copy(&mut stream, &mut io::sink());
    Ok(())
}

fn answer(mut stream: TcpStream, dir: &Path) -> Result<()> {
    if behavior(dir) == "tls" {
        record(dir, "model-requests.txt", "TLS")?;
        return wait_for_close(stream);
    }
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let request = format!(
        "{} {}",
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default()
    );
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    record(dir, "model-requests.txt", &request)?;

    let format = match request.split('?').next().unwrap_or_default() {
        "POST /chat/completions" => Format::Completions,
        "POST /responses" => Format::Responses,
        "POST /v1/messages" => Format::Messages,
        "GET /models" | "GET /v1/models" => {
            let models = json!({ "data": [{ "id": "qa-model" }], "has_more": false });
            return send(&mut stream, 200, &models);
        }
        _ => return refuse(&mut stream, 404, "unknown qa path"),
    };
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let entry = json!({ "request": request, "body": body });
    record(dir, "model-bodies.jsonl", &entry.to_string())?;
    let mut behavior = behavior(dir);
    let mut round = Round::default();
    if behavior == "script" {
        if body["tools"].is_array() {
            round = match script(dir, format, &body) {
                Ok(round) => round,
                Err(reason) => return refuse(&mut stream, 500, &format!("qa script: {reason}")),
            };
        }
        behavior = std::mem::take(&mut round.end);
    }
    if behavior.is_empty() {
        behavior = "ok".into();
    }
    if round.text.is_empty() && round.calls.is_empty() {
        round.text = vec!["这是验收用的".into(), "合成回复。".into()];
    }
    std::thread::sleep(Duration::from_millis(round.delay));
    if !round.gate.is_empty() {
        let gate = dir.join(format!("gate-{}", round.gate));
        for _ in 0..1200 {
            if gate.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let (name, detail) = behavior.split_once('-').unwrap_or((behavior.as_str(), ""));
    if let Ok(status) = name.parse::<u16>() {
        return refuse(&mut stream, status, reason(status, detail));
    }
    let tokens: Vec<u64> = detail.split('-').flat_map(str::parse::<u64>).collect();
    let reply = Reply {
        model: body["model"].clone(),
        text: round.text,
        calls: round.calls,
        usage: (name != "nousage").then(|| <[u64; 2]>::try_from(tokens).unwrap_or([12, 1])),
        limited: name == "length",
    };
    match name {
        "silent" => return wait_for_close(stream),
        "drop" => return Ok(()),
        "ok" | "nousage" | "length" if body["stream"] != true => {
            return send(&mut stream, 200, &whole(format, &reply));
        }
        "ok" | "nousage" | "length" | "cut" | "hang" => {}
        _ => return refuse(&mut stream, 404, "unknown qa behavior"),
    }

    write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n"
    )?;
    let (first, events) = events(format, &reply);
    let sent = match name {
        "cut" | "hang" => first,
        _ => events.len(),
    };
    for event in &events[..sent] {
        // Chat Completions 的事件没有名称。
        if let Some(kind) = event["type"].as_str() {
            writeln!(stream, "event: {kind}")?;
        }
        writeln!(stream, "data: {event}\n")?;
    }
    match (name, format) {
        ("hang", _) => wait_for_close(stream),
        ("ok" | "nousage" | "length", Format::Completions) => {
            writeln!(stream, "data: [DONE]\n")
        }
        _ => Ok(()),
    }
}

type Scripted<T> = std::result::Result<T, String>;

/// 脚本里接下来的一轮，占位符已经换成请求里的工具结果。
fn script(dir: &Path, format: Format, body: &Value) -> Scripted<Round> {
    static CALLS: AtomicU32 = AtomicU32::new(1);
    let job = dir.join("model-script-job.json");
    let file = if for_job(body) && job.is_file() {
        job
    } else {
        dir.join("model-script.json")
    };
    let text = fs::read_to_string(file).map_err(|e| e.to_string())?;
    let mut rounds: Vec<Round> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let (done, results) = history(format, body);
    let last = rounds.len().checked_sub(1).ok_or("empty")?;
    let mut round = rounds.swap_remove(done.min(last));
    for text in &mut round.text {
        *text = fill(text, &results)?;
    }
    for call in &mut round.calls {
        call.id = format!("qa-call-{}", CALLS.fetch_add(1, Ordering::Relaxed));
        for value in call.arguments.values_mut() {
            fill_in(value, &results)?;
        }
    }
    Ok(round)
}

/// 后台任务的请求：声明了对话里没有的提交工具。
fn for_job(body: &Value) -> bool {
    body["tools"].as_array().into_iter().flatten().any(|tool| {
        let name = tool["function"]["name"].as_str().or(tool["name"].as_str());
        matches!(name, Some("task_progress" | "quote_draft_submit"))
    })
}

/// 请求里已有的一次调用或结果。
enum Past {
    Call { id: String, name: String },
    Result { id: String, content: String },
}

/// 已经做过几轮工具调用，和各个结果（工具名、内容），按先后排列。
fn history(format: Format, body: &Value) -> (usize, Vec<(String, Value)>) {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let call = |id: &Value, name: &Value| Past::Call {
        id: text(id),
        name: text(name),
    };
    let result = |id: &Value, content: &Value| Past::Result {
        id: text(id),
        content: text(content),
    };
    let mut past = Vec::new();
    match format {
        Format::Completions => {
            for message in list(&body["messages"]) {
                for part in list(&message["tool_calls"]) {
                    past.push(call(&part["id"], &part["function"]["name"]));
                }
                if message["role"] == "tool" {
                    past.push(result(&message["tool_call_id"], &message["content"]));
                }
            }
        }
        Format::Responses => {
            for item in list(&body["input"]) {
                match item["type"].as_str() {
                    Some("function_call") => past.push(call(&item["call_id"], &item["name"])),
                    Some("function_call_output") => {
                        past.push(result(&item["call_id"], &item["output"]));
                    }
                    _ => {}
                }
            }
        }
        Format::Messages => {
            for message in list(&body["messages"]) {
                for block in list(&message["content"]) {
                    match block["type"].as_str() {
                        Some("tool_use") => past.push(call(&block["id"], &block["name"])),
                        Some("tool_result") => {
                            past.push(result(&block["tool_use_id"], &block["content"]));
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    // 一轮里先是全部调用，再是全部结果。
    let done = past
        .windows(2)
        .filter(|pair| matches!(pair, [Past::Call { .. }, Past::Result { .. }]))
        .count();
    let mut names = BTreeMap::new();
    let mut results = Vec::new();
    for part in past {
        match part {
            Past::Call { id, name } => {
                names.insert(id, name);
            }
            Past::Result { id, content } => {
                let name = names.get(&id).cloned().unwrap_or_default();
                results.push((name, serde_json::from_str(&content).unwrap_or_default()));
            }
        }
    }
    (done, results)
}

fn fill_in(value: &mut Value, results: &[(String, Value)]) -> Scripted<()> {
    match value {
        Value::String(text) => *text = fill(text, results)?,
        Value::Array(items) => {
            for item in items {
                fill_in(item, results)?;
            }
        }
        Value::Object(fields) => {
            for field in fields.values_mut() {
                fill_in(field, results)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn fill(text: &str, results: &[(String, Value)]) -> Scripted<String> {
    let mut filled = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("{{") {
        let (place, after) = after.split_once("}}").ok_or("unclosed placeholder")?;
        filled.push_str(before);
        filled.push_str(&found(place, results)?);
        rest = after;
    }
    filled.push_str(rest);
    Ok(filled)
}

fn found(place: &str, results: &[(String, Value)]) -> Scripted<String> {
    let mut words = place.split_whitespace();
    let tool = words.next().unwrap_or_default();
    let pointer = words.next().unwrap_or_default();
    let value = results
        .iter()
        .rev()
        .find(|(name, _)| name == tool)
        .and_then(|(_, result)| result.pointer(pointer))
        .ok_or_else(|| format!("no value at {place}"))?;
    let value = value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned);
    let Some(digits) = words.next() else {
        return Ok(value);
    };
    match (value.parse::<f64>(), digits.parse::<usize>()) {
        (Ok(number), Ok(digits)) => Ok(format!("{number:.digits$}")),
        _ => Err(format!("not a number at {place}")),
    }
}

fn send(stream: &mut TcpStream, status: u16, reply: &Value) -> Result<()> {
    let reply = reply.to_string();
    write!(
        stream,
        "HTTP/1.1 {status} QA\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    )
}

/// 三家厂商的错误说明都在 `error.message`。
fn refuse(stream: &mut TcpStream, status: u16, message: &str) -> Result<()> {
    let error = json!({ "type": "error", "error": { "type": "qa", "message": message } });
    send(stream, status, &error)
}

fn reason(status: u16, detail: &str) -> &'static str {
    match (status, detail) {
        // OpenAI 在推理用完输出额度时的原文。
        (400, "limit") => {
            "Could not finish the message because max_tokens or model output limit was reached. \
             Please try again with higher max_tokens."
        }
        // Anthropic 过滤已生成内容时的原文。
        (400, "filter") => "Output blocked by content filtering policy",
        (401, _) => "synthetic invalid key",
        _ => "synthetic qa error",
    }
}

/// 完整回复，用于没有要求流式的请求。带工具的请求都是流式的，这里只有文字。
fn whole(format: Format, reply: &Reply) -> Value {
    let text = reply.text.concat();
    match format {
        Format::Messages => json!({
            "model": reply.model,
            "role": "assistant",
            "stop_reason": if reply.limited { "max_tokens" } else { "end_turn" },
            "content": [{ "type": "text", "text": text }],
            "usage": usage(reply, ["input_tokens", "output_tokens"]),
        }),
        Format::Completions | Format::Responses => json!({
            "model": reply.model,
            "choices": [{ "index": 0,
                "finish_reason": if reply.limited { "length" } else { "stop" },
                "message": { "role": "assistant", "content": text } }],
            "usage": usage(reply, ["prompt_tokens", "completion_tokens"]),
        }),
    }
}

fn usage(reply: &Reply, [input, output]: [&str; 2]) -> Option<Value> {
    reply
        .usage
        .map(|[sent, received]| json!({ input: sent, output: received }))
}

/// 流式回复的事件，以及到第一段文字为止有几个；没有文字时算到第一个调用。
fn events(format: Format, reply: &Reply) -> (usize, Vec<Value>) {
    let model = &reply.model;
    // 文字占第 0 个内容块，调用排在后面。
    let blocks = usize::from(!reply.text.is_empty());
    let calls = || (blocks..).zip(&reply.calls);
    let arguments = |call: &Call| Value::from(call.arguments.clone()).to_string();
    let mut events = Vec::new();
    match format {
        Format::Completions => {
            let choice = |delta: Value, finish: Option<&str>| {
                json!({ "model": model,
                    "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] })
            };
            events.push(choice(json!({ "role": "assistant", "content": "" }), None));
            for text in &reply.text {
                events.push(choice(json!({ "content": text }), None));
            }
            for (index, call) in reply.calls.iter().enumerate() {
                let part = json!({ "index": index, "id": call.id, "type": "function",
                    "function": { "name": call.name, "arguments": arguments(call) } });
                events.push(choice(json!({ "tool_calls": [part] }), None));
            }
            let finish = if reply.limited {
                "length"
            } else if reply.calls.is_empty() {
                "stop"
            } else {
                "tool_calls"
            };
            events.push(choice(json!({}), Some(finish)));
            let usage = usage(reply, ["prompt_tokens", "completion_tokens"]);
            events.push(json!({ "model": model, "choices": [], "usage": usage }));
            (2, events)
        }
        Format::Responses => {
            let done = |index: usize, item: Value| {
                json!({ "type": "response.output_item.done",
                    "output_index": index, "item": item })
            };
            events.push(json!({ "type": "response.created", "response": { "model": model } }));
            for text in &reply.text {
                events.push(json!({ "type": "response.output_text.delta", "delta": text }));
            }
            if !reply.text.is_empty() {
                let text = json!({ "type": "output_text", "text": reply.text.concat() });
                let message = json!({ "type": "message", "role": "assistant", "content": [text] });
                events.push(done(0, message));
            }
            for (index, call) in calls() {
                let mut item = json!({ "type": "function_call", "id": format!("fc-{}", call.id) });
                item["call_id"] = json!(call.id);
                item["name"] = json!(call.name);
                item["arguments"] = json!(arguments(call));
                events.push(done(index, item));
            }
            let usage = usage(reply, ["input_tokens", "output_tokens"]);
            let mut response = json!({ "model": model, "usage": usage });
            let mut kind = "response.completed";
            if reply.limited {
                kind = "response.incomplete";
                response["incomplete_details"] = json!({ "reason": "max_output_tokens" });
            }
            events.push(json!({ "type": kind, "response": response }));
            (2, events)
        }
        Format::Messages => {
            let [input, output] = reply.usage.map_or([None; 2], |usage| usage.map(Some));
            let block = |kind: &str, index: usize, field: &str, value: Value| {
                json!({ "type": kind,
                    "index": index, field: value })
            };
            let message = json!({ "model": model, "role": "assistant", "content": [],
                "usage": { "input_tokens": input } });
            events.push(json!({ "type": "message_start", "message": message }));
            if !reply.text.is_empty() {
                let start = json!({ "type": "text", "text": "" });
                events.push(block("content_block_start", 0, "content_block", start));
                for text in &reply.text {
                    let delta = json!({ "type": "text_delta", "text": text });
                    events.push(block("content_block_delta", 0, "delta", delta));
                }
                events.push(json!({ "type": "content_block_stop", "index": 0 }));
            }
            for (index, call) in calls() {
                let start =
                    json!({ "type": "tool_use", "id": call.id, "name": call.name, "input": {} });
                events.push(block("content_block_start", index, "content_block", start));
                let delta = json!({ "type": "input_json_delta", "partial_json": arguments(call) });
                events.push(block("content_block_delta", index, "delta", delta));
                events.push(json!({ "type": "content_block_stop", "index": index }));
            }
            let stop = if reply.limited {
                "max_tokens"
            } else if reply.calls.is_empty() {
                "end_turn"
            } else {
                "tool_use"
            };
            let mut end = json!({ "type": "message_delta", "delta": { "stop_reason": stop } });
            end["usage"] = json!({ "output_tokens": output });
            events.push(end);
            events.push(json!({ "type": "message_stop" }));
            (3, events)
        }
    }
}
