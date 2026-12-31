//! 场景用的回环模型服务，由 `tests/sprint4.rs` 启动。只回固定的合成内容，不联网。
//! 每个请求的方法和路径按行记进 `model-requests.txt`，页面用步骤 `requests` 读取。
//!
//! 怎样回答由步骤 `model-<行为>` 决定，它写进 `model-behavior` 文件，对之后收到的 POST 生效，重启后仍在。
//! 三家厂商共用，请求里有 `"stream": true` 就用流式回复：
//!
//! - `ok`（默认）、`nousage`：正常回复；后者不带用量。
//! - `cut`、`hang`：流式回复到一半，断开或者不再继续。
//! - `silent`：收下请求，一直不回应。
//! - 状态码，如 `401`、`500`：返回错误。`400-limit`、`400-filter` 是已经开始生成才返回的 400。
//! - `tls`：模型地址变成 https，收下连接但不回应握手，记一行 `TLS`。
//!
//! 前两行的行为后面可以写用量，如 `ok-1234-56` 是输入 1234、输出 56；不写是 12 和 1。

use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Result, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    time::Duration,
};

/// 一次回复，和厂商格式无关。要加工具调用时在这里加字段，再写进 `whole` 和 `events`。
struct Reply {
    model: Value,
    /// 流式回复时逐段发送。
    text: [&'static str; 2],
    /// 输入和输出的 token 数。
    usage: Option<[u64; 2]>,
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
                if let Err(error) = answer(stream, &dir) {
                    eprintln!("QA 模型服务：{error}");
                }
            });
        }
    });
    Ok(port)
}

fn behavior(dir: &Path) -> String {
    fs::read_to_string(dir.join("model-behavior")).unwrap_or_else(|_| "ok".into())
}

fn record(dir: &Path, line: &str) -> Result<()> {
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("model-requests.txt"))?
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
        record(dir, "TLS")?;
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
    record(dir, &request)?;

    let anthropic = match request.split('?').next().unwrap_or_default() {
        "POST /chat/completions" => false,
        "POST /v1/messages" => true,
        "GET /models" | "GET /v1/models" => {
            let models = json!({ "data": [{ "id": "qa-model" }], "has_more": false });
            return send(&mut stream, 200, &models);
        }
        _ => return refuse(&mut stream, 404, "unknown qa path"),
    };
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let behavior = behavior(dir);
    let (name, detail) = behavior.split_once('-').unwrap_or((behavior.as_str(), ""));
    if let Ok(status) = name.parse::<u16>() {
        return refuse(&mut stream, status, reason(status, detail));
    }
    let tokens: Vec<u64> = detail.split('-').flat_map(str::parse::<u64>).collect();
    let reply = Reply {
        model: body["model"].clone(),
        text: ["这是验收用的", "合成回复。"],
        usage: (name != "nousage").then(|| <[u64; 2]>::try_from(tokens).unwrap_or([12, 1])),
    };
    match name {
        "silent" => return wait_for_close(stream),
        "ok" | "nousage" if body["stream"] != true => {
            return send(&mut stream, 200, &whole(anthropic, &reply));
        }
        "ok" | "nousage" | "cut" | "hang" => {}
        _ => return refuse(&mut stream, 404, "unknown qa behavior"),
    }

    write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n"
    )?;
    let (first, rest) = events(anthropic, &reply);
    let mut emit = |batch: &[Value]| {
        batch.iter().try_for_each(|event| {
            // Anthropic 的事件另有名称，OpenAI 的没有。
            if let Some(kind) = event["type"].as_str() {
                writeln!(stream, "event: {kind}")?;
            }
            writeln!(stream, "data: {event}\n")
        })
    };
    emit(&first)?;
    match name {
        "cut" => Ok(()),
        "hang" => wait_for_close(stream),
        _ => {
            emit(&rest)?;
            if anthropic {
                return Ok(());
            }
            writeln!(stream, "data: [DONE]\n")
        }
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

/// 完整回复，用于没有要求流式的请求。
fn whole(anthropic: bool, reply: &Reply) -> Value {
    let text = reply.text.concat();
    if anthropic {
        json!({
            "model": reply.model,
            "role": "assistant",
            "stop_reason": "end_turn",
            "content": [{ "type": "text", "text": text }],
            "usage": reply.usage.map(|[input, output]| {
                json!({ "input_tokens": input, "output_tokens": output })
            }),
        })
    } else {
        json!({
            "model": reply.model,
            "choices": [{ "index": 0, "finish_reason": "stop",
                "message": { "role": "assistant", "content": text } }],
            "usage": openai_usage(reply),
        })
    }
}

fn openai_usage(reply: &Reply) -> Option<Value> {
    reply
        .usage
        .map(|[input, output]| json!({ "prompt_tokens": input, "completion_tokens": output }))
}

/// 流式回复的事件：到第一段文字为止，和其余部分。
fn events(anthropic: bool, reply: &Reply) -> (Vec<Value>, Vec<Value>) {
    let [first, second] = reply.text;
    if anthropic {
        let [input, output] = reply.usage.map_or([None; 2], |usage| usage.map(Some));
        let text = |text: &str| {
            json!({ "type": "content_block_delta", "index": 0,
                "delta": { "type": "text_delta", "text": text } })
        };
        (
            vec![
                json!({ "type": "message_start", "message": { "model": reply.model,
                    "role": "assistant", "content": [], "usage": { "input_tokens": input } } }),
                json!({ "type": "content_block_start", "index": 0,
                    "content_block": { "type": "text", "text": "" } }),
                text(first),
            ],
            vec![
                text(second),
                json!({ "type": "content_block_stop", "index": 0 }),
                json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" },
                    "usage": { "output_tokens": output } }),
                json!({ "type": "message_stop" }),
            ],
        )
    } else {
        let choice = |delta: Value, finish: Option<&str>| {
            json!({ "model": reply.model,
                "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] })
        };
        (
            vec![
                choice(json!({ "role": "assistant", "content": "" }), None),
                choice(json!({ "content": first }), None),
            ],
            vec![
                choice(json!({ "content": second }), None),
                choice(json!({}), Some("stop")),
                json!({ "model": reply.model, "choices": [], "usage": openai_usage(reply) }),
            ],
        )
    }
}
