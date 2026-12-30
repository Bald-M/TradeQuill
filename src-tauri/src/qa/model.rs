//! 场景用的回环模型服务，由 `tests/sprint4.rs` 启动。只回固定的合成内容，不联网。
//! 每个请求的方法和路径按行记进 `model-requests.txt`，页面用步骤 `requests` 读取。

use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Result, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    time::Duration,
};

pub fn start(dir: &Path) -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let log = dir.join("model-requests.txt");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if let Err(error) = answer(stream, &log) {
                eprintln!("QA 模型服务：{error}");
            }
        }
    });
    Ok(port)
}

fn answer(mut stream: TcpStream, log: &Path) -> Result<()> {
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
    writeln!(
        fs::OpenOptions::new().create(true).append(true).open(log)?,
        "{request}"
    )?;

    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let (status, reply) = respond(&request, &body);
    let reply = reply.to_string();
    write!(
        stream,
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    )
}

/// OpenAI / DeepSeek 与 Anthropic 两种格式的最小回复。
fn respond(request: &str, body: &Value) -> (&'static str, Value) {
    let model = &body["model"];
    match request.split('?').next().unwrap_or_default() {
        "POST /chat/completions" => (
            "200 OK",
            json!({
                "model": model,
                "choices": [{ "index": 0, "finish_reason": "stop",
                    "message": { "role": "assistant", "content": "OK" } }],
                "usage": { "prompt_tokens": 12, "completion_tokens": 1 },
            }),
        ),
        "POST /v1/messages" => (
            "200 OK",
            json!({
                "model": model,
                "role": "assistant",
                "stop_reason": "end_turn",
                "content": [{ "type": "text", "text": "OK" }],
                "usage": { "input_tokens": 12, "output_tokens": 1 },
            }),
        ),
        "GET /models" | "GET /v1/models" => (
            "200 OK",
            json!({ "data": [{ "id": "qa-model" }], "has_more": false }),
        ),
        _ => (
            "404 Not Found",
            json!({ "error": { "message": "unknown qa path" } }),
        ),
    }
}
