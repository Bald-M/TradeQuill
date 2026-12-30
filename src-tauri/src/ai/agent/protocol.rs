//! 内置 Agent 与三家模型接口之间的工具调用协议：构造请求体，把流式回复逐行解析成一轮结果。
//! 只处理数据，不发网络请求。字段、事件和停止原因以官方文档为准（2026-12-31 核对）：
//! - Anthropic Messages：<https://platform.claude.com/docs/en/build-with-claude/streaming>
//! - OpenAI Responses：<https://developers.openai.com/api/reference/resources/responses/streaming-events>
//! - DeepSeek Chat Completions：<https://api-docs.deepseek.com/guides/thinking_mode>

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::ai::{chat::Reader, ledger::Reported, redact, Provider, TestPlan, MAX_MODEL_LEN};

/// 一轮流式数据的上限，防止异常服务占满内存。正常回复受请求里的输出上限约束，远小于它。
const MAX_ROUND_BYTES: usize = 16 * 1024 * 1024;

/// 向模型声明的一个平台工具。
pub(super) struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Map<String, Value>,
}

/// 模型要求执行的一次调用。
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, PartialEq)]
pub(super) struct ToolCall {
    pub id: String,
    pub name: String,
    /// 参数不是 JSON 对象时为错误说明，应作为工具错误回给模型。
    pub arguments: Result<Map<String, Value>, String>,
}

pub(super) struct ToolResult {
    pub call_id: String,
    pub content: String,
    pub is_error: bool,
}

/// 发给模型的对话内容，只在末尾追加。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) enum Item {
    User(String),
    /// `raw` 是本轮内模型的输出，原样回传。以前的回答只存了正文，`raw` 为 Null。
    Assistant {
        text: String,
        raw: Value,
    },
    /// 一轮调用的全部结果，每个调用都要有一条。
    Results(Vec<ToolResult>),
}

/// 一轮正常结束的原因，只有 `Tools` 可以执行调用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    Done,
    Tools,
    Truncated,
    Refused,
}

/// 一轮回复。
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, PartialEq)]
pub(super) struct Round {
    /// 出错或截断时是已收到的部分；拒绝时为空，已显示的内容也要撤下。
    pub text: String,
    /// 只在停止原因是 `Tools` 时给出。
    pub calls: Vec<ToolCall>,
    /// 供 `Item::Assistant` 回传；截断、拒绝或出错时为 Null。
    pub raw: Value,
    /// 没有正常结束时为可以直接显示的错误说明。
    pub stop: Result<Stop, String>,
    pub model: Option<String>,
    /// 服务没有报告用量时为 None，不能当作 0。
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

/// 接在接口地址后的路径。OpenAI 自 GPT-5.4 起，Chat Completions 开启推理就不能调用工具，
/// 部分模型只在 Responses 提供工具，所以带工具的请求走 Responses。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn path(provider: Provider) -> &'static str {
    match provider {
        Provider::Anthropic => "/v1/messages",
        Provider::Openai => "/responses",
        Provider::Deepseek => "/chat/completions",
    }
}

/// 每轮的输出上限，含思考内容。OpenAI 的推理指南建议至少给推理和输出预留 25,000 token。
fn max_output(provider: Provider) -> u32 {
    match provider {
        Provider::Openai => 25_000,
        Provider::Anthropic | Provider::Deepseek => 16_000,
    }
}

/// 构造一轮请求体。同一轮对话内 `system`、`tools` 和已发送的 `items` 不能改动，
/// 否则回传的思考内容会失效。收尾轮保留工具声明，只用 `tool_choice` 禁止调用。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn body(
    plan: &TestPlan,
    system: &str,
    tools: &[ToolSpec],
    items: &[Item],
    tools_allowed: bool,
) -> Value {
    let max_output = max_output(plan.provider);
    let tools: Vec<Value> = tools
        .iter()
        .map(|tool| declaration(plan.provider, tool))
        .collect();
    let messages = messages(plan.provider, system, items);
    let mut body = match plan.provider {
        Provider::Anthropic => json!({
            "model": plan.model,
            "max_tokens": max_output,
            "stream": true,
            "system": system,
            "tools": tools,
            "messages": messages,
        }),
        // `store` 默认开启，会把对话留在 OpenAI 至少 30 天。
        Provider::Openai => json!({
            "model": plan.model,
            "max_output_tokens": max_output,
            "stream": true,
            "store": false,
            "tools": tools,
            "input": messages,
        }),
        Provider::Deepseek => json!({
            "model": plan.model,
            "max_tokens": max_output,
            "stream": true,
            "stream_options": { "include_usage": true },
            "tools": tools,
            "messages": messages,
        }),
    };
    // DeepSeek 思考时，带工具的请求要附上此前每条回答的思考内容，缺一条就返回 400。以前的回答
    // 只存了正文，历史里有它们就整轮关闭思考。本轮的回答都带 `raw`，开关中途不会变。
    let unsaved = |item: &Item| matches!(item, Item::Assistant { raw, .. } if raw.is_null());
    if plan.provider == Provider::Deepseek && items.iter().any(unsaved) {
        body["thinking"] = json!({ "type": "disabled" });
    }
    if !tools_allowed {
        body["tool_choice"] = match plan.provider {
            Provider::Anthropic => json!({ "type": "none" }),
            Provider::Openai | Provider::Deepseek => json!("none"),
        };
    }
    body
}

fn declaration(provider: Provider, tool: &ToolSpec) -> Value {
    match provider {
        Provider::Anthropic => json!({
            "name": tool.name,
            "description": tool.description,
            "input_schema": tool.schema,
        }),
        // 不写 `strict` 时服务会改写参数结构；参数由平台工具校验。
        Provider::Openai => json!({
            "type": "function",
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.schema,
            "strict": false,
        }),
        Provider::Deepseek => json!({
            "type": "function",
            "function": {
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.schema,
            },
        }),
    }
}

fn messages(provider: Provider, system: &str, items: &[Item]) -> Vec<Value> {
    let mut messages = match provider {
        Provider::Anthropic => Vec::new(),
        Provider::Openai => vec![json!({ "role": "developer", "content": system })],
        Provider::Deepseek => vec![json!({ "role": "system", "content": system })],
    };
    for item in items {
        match item {
            Item::User(text) => {
                // Anthropic 的工具结果也是用户消息，补充说明要并进同一条，排在结果后面。
                let results = messages
                    .last_mut()
                    .filter(|message| message["role"] == "user")
                    .and_then(|message| message["content"].as_array_mut());
                match results {
                    Some(content) => content.push(json!({ "type": "text", "text": text })),
                    None => messages.push(json!({ "role": "user", "content": text })),
                }
            }
            Item::Assistant { text, raw } => match raw {
                Value::Null => messages.push(json!({ "role": "assistant", "content": text })),
                Value::Array(output) => messages.extend(output.iter().cloned()),
                message => messages.push(message.clone()),
            },
            Item::Results(results) => match provider {
                Provider::Anthropic => {
                    let content: Vec<Value> = results
                        .iter()
                        .map(|result| {
                            json!({
                                "type": "tool_result",
                                "tool_use_id": result.call_id,
                                "content": result.content,
                                "is_error": result.is_error,
                            })
                        })
                        .collect();
                    messages.push(json!({ "role": "user", "content": content }));
                }
                Provider::Openai => messages.extend(results.iter().map(|result| {
                    json!({
                        "type": "function_call_output",
                        "call_id": result.call_id,
                        "output": result.content,
                    })
                })),
                Provider::Deepseek => messages.extend(results.iter().map(|result| {
                    json!({
                        "role": "tool",
                        "tool_call_id": result.call_id,
                        "content": result.content,
                    })
                })),
            },
        }
    }
    messages
}

/// 逐行解析一轮流式回复。
#[derive(Default)]
pub(super) struct Parser {
    provider: Provider,
    key: String,
    received: usize,
    text: String,
    /// DeepSeek 的思考内容，关闭思考时没有。
    reasoning: Option<String>,
    /// Anthropic 的内容块或 OpenAI 的输出项，按服务给出的序号保存，用于回传。
    blocks: BTreeMap<u64, Map<String, Value>>,
    calls: BTreeMap<u64, PendingCall>,
    usage: BTreeMap<String, u64>,
    model: Option<String>,
    stop: Option<Stop>,
    error: Option<String>,
    /// 已到结尾或已出错，不必再读。
    finished: bool,
}

/// 接收中的调用，参数是还没解析的 JSON 文本。
#[derive(Default)]
struct PendingCall {
    id: String,
    name: String,
    arguments: String,
}

impl Parser {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn new(plan: &TestPlan) -> Self {
        Self {
            provider: plan.provider,
            key: plan.key.clone(),
            ..Self::default()
        }
    }
}

impl Reader for Parser {
    fn feed(&mut self, buffer: &mut Vec<u8>, on_text: &mut impl FnMut(&str)) {
        if self.received + buffer.len() > MAX_ROUND_BYTES {
            self.fail("回复超过应用的长度上限，已停止接收。".into());
        }
        while !self.finished {
            let Some(end) = buffer.iter().position(|b| *b == b'\n') else {
                return;
            };
            let line: Vec<u8> = buffer.drain(..=end).collect();
            self.received += line.len();
            let line = String::from_utf8_lossy(&line);
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            if let Some(text) = self.apply(data.trim()).filter(|text| !text.is_empty()) {
                self.text.push_str(&text);
                on_text(&text);
            }
        }
    }

    fn finished(&self) -> bool {
        self.finished
    }

    fn reported(&self) -> Reported {
        let count = |name: &str| self.usage.get(name).copied();
        Reported {
            model: self.model.clone(),
            // Anthropic 的 input_tokens 不含缓存部分。
            input: count("input_tokens")
                .or(count("prompt_tokens"))
                .map(|input| {
                    input
                        .saturating_add(count("cache_creation_input_tokens").unwrap_or(0))
                        .saturating_add(count("cache_read_input_tokens").unwrap_or(0))
                }),
            output: count("output_tokens").or(count("completion_tokens")),
        }
    }
}

impl Parser {
    /// 收尾。`error` 是网络层的错误，例如超时或手动停止。
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn end(mut self, error: Option<String>) -> Round {
        let mut stop = match (error.or(self.error.take()), self.stop) {
            (Some(error), _) => Err(error),
            (None, Some(stop)) if self.finished => Ok(stop),
            _ => Err("连接中断，回复不完整。".into()),
        };
        let incomplete = |call: &PendingCall| call.id.is_empty() || call.name.is_empty();
        if stop == Ok(Stop::Tools) && (self.calls.is_empty() || self.calls.values().any(incomplete))
        {
            stop = Err("服务返回的工具调用不完整。".into());
        }
        if stop != Ok(Stop::Tools) {
            self.calls.clear();
        }
        let raw = match stop {
            Ok(Stop::Done | Stop::Tools) => self.raw(),
            _ => Value::Null,
        };
        if stop == Ok(Stop::Refused) {
            self.text.clear();
        }
        let reported = self.reported();
        Round {
            raw,
            stop,
            input_tokens: reported.input,
            output_tokens: reported.output,
            text: self.text,
            model: reported.model,
            calls: self
                .calls
                .into_values()
                .map(|call| ToolCall {
                    arguments: arguments(&call.arguments),
                    id: call.id,
                    name: call.name,
                })
                .collect(),
        }
    }

    /// 拼出要原样回传的模型输出：一条消息，或 OpenAI 的一组输出项。
    fn raw(&mut self) -> Value {
        match self.provider {
            Provider::Anthropic => {
                for (index, call) in &self.calls {
                    if let Some(block) = self.blocks.get_mut(index) {
                        let input = arguments(&call.arguments).unwrap_or_default();
                        block.insert("input".into(), input.into());
                    }
                }
                // 接口不接受空白的 text 块；思考块即使没有文字也要保留。
                let is_blank = |block: &&Map<String, Value>| {
                    block
                        .get("text")
                        .and_then(Value::as_str)
                        .is_some_and(|text| text.trim().is_empty())
                };
                let content: Vec<_> = self.blocks.values().filter(|b| !is_blank(b)).collect();
                json!({ "role": "assistant", "content": content })
            }
            Provider::Openai => self.blocks.values().cloned().collect(),
            Provider::Deepseek => {
                let mut message = json!({ "role": "assistant", "content": self.text });
                if let Some(reasoning) = &self.reasoning {
                    message["reasoning_content"] = json!(reasoning);
                }
                if !self.calls.is_empty() {
                    message["tool_calls"] = self
                        .calls
                        .values()
                        .map(|call| {
                            json!({
                                "id": call.id,
                                "type": "function",
                                "function": { "name": call.name, "arguments": call.arguments },
                            })
                        })
                        .collect();
                }
                message
            }
        }
    }

    /// 处理一条 `data:` 内容，返回新增的可见正文。
    fn apply(&mut self, data: &str) -> Option<String> {
        if data == "[DONE]" {
            self.finished = true;
            return None;
        }
        let Ok(event) = serde_json::from_str::<Value>(data) else {
            // 丢掉一行可能让工具参数缺一段，不能跳过。
            self.fail("服务返回了无法识别的内容，回复不完整。".into());
            return None;
        };
        let kind = event["type"].as_str().unwrap_or_default();
        if matches!(kind, "error" | "response.failed") || !event["error"].is_null() {
            self.absorb(&event["response"]["usage"]);
            let detail = ["/error/message", "/message", "/response/error/message"]
                .iter()
                .find_map(|path| event.pointer(path)?.as_str())
                .unwrap_or("未知错误");
            self.fail(format!(
                "服务在生成中途返回错误：{}",
                redact(detail, Some(&self.key))
            ));
            return None;
        }
        match self.provider {
            Provider::Anthropic => self.apply_anthropic(kind, &event),
            Provider::Openai => self.apply_openai(kind, &event),
            Provider::Deepseek => self.apply_deepseek(&event),
        }
    }

    fn apply_anthropic(&mut self, kind: &str, event: &Value) -> Option<String> {
        match kind {
            "message_start" => {
                self.set_model(&event["message"]["model"]);
                self.absorb(&event["message"]["usage"]);
                // 开头给出的输出数只是占位，以 message_delta 为准。
                self.usage.remove("output_tokens");
            }
            "content_block_start" => {
                let index = event["index"].as_u64()?;
                let block = &event["content_block"];
                if block["type"] == "tool_use" {
                    self.calls.insert(
                        index,
                        PendingCall {
                            id: string(&block["id"]),
                            name: string(&block["name"]),
                            arguments: String::new(),
                        },
                    );
                }
                self.blocks.insert(index, block.as_object()?.clone());
            }
            "content_block_delta" => {
                let index = event["index"].as_u64()?;
                let delta = &event["delta"];
                match delta["type"].as_str()? {
                    "text_delta" => {
                        self.append(index, "text", &delta["text"]);
                        return Some(string(&delta["text"]));
                    }
                    "thinking_delta" => self.append(index, "thinking", &delta["thinking"]),
                    "signature_delta" => self.append(index, "signature", &delta["signature"]),
                    "input_json_delta" => {
                        let call = self.calls.get_mut(&index)?;
                        call.arguments.push_str(delta["partial_json"].as_str()?);
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                self.absorb(&event["usage"]);
                self.set_stop(&event["delta"]["stop_reason"]);
            }
            "message_stop" => self.finished = true,
            _ => {}
        }
        None
    }

    fn apply_openai(&mut self, kind: &str, event: &Value) -> Option<String> {
        let response = &event["response"];
        self.set_model(&response["model"]);
        match kind {
            "response.output_text.delta" => return Some(string(&event["delta"])),
            "response.refusal.delta" | "response.refusal.done" => self.stop = Some(Stop::Refused),
            // 只认完成的输出项：过程中的加密思考可能不完整。
            "response.output_item.done" => {
                let index = event["output_index"].as_u64()?;
                let item = &event["item"];
                if item["type"] == "function_call" {
                    self.calls.insert(
                        index,
                        PendingCall {
                            id: string(&item["call_id"]),
                            name: string(&item["name"]),
                            arguments: string(&item["arguments"]),
                        },
                    );
                }
                self.blocks.insert(index, item.as_object()?.clone());
            }
            "response.completed" | "response.incomplete" => {
                self.absorb(&response["usage"]);
                // 只有提前结束才给原因；已经拒绝的不再改判。
                if self.stop.is_none() {
                    if kind == "response.incomplete" {
                        self.set_stop(&response["incomplete_details"]["reason"]);
                    } else if self.calls.is_empty() {
                        self.stop = Some(Stop::Done);
                    } else {
                        self.stop = Some(Stop::Tools);
                    }
                }
                self.finished = true;
            }
            _ => {}
        }
        None
    }

    fn apply_deepseek(&mut self, event: &Value) -> Option<String> {
        self.set_model(&event["model"]);
        self.absorb(&event["usage"]);
        let choice = &event["choices"][0];
        let delta = &choice["delta"];
        if let Some(part) = delta["reasoning_content"].as_str() {
            self.reasoning.get_or_insert_default().push_str(part);
        }
        for part in delta["tool_calls"].as_array().into_iter().flatten() {
            // 编号和名称只在第一段给出，参数分段到达。
            let call = self.calls.entry(part["index"].as_u64()?).or_default();
            if call.id.is_empty() {
                call.id = string(&part["id"]);
                call.name = string(&part["function"]["name"]);
            }
            call.arguments
                .push_str(part["function"]["arguments"].as_str().unwrap_or_default());
        }
        self.set_stop(&choice["finish_reason"]);
        Some(string(&delta["content"]))
    }

    /// 把增量接到内容块的字符串字段上。
    fn append(&mut self, index: u64, field: &str, delta: &Value) {
        let (Some(block), Some(delta)) = (self.blocks.get_mut(&index), delta.as_str()) else {
            return;
        };
        match block.get_mut(field) {
            Some(Value::String(text)) => text.push_str(delta),
            _ => {
                block.insert(field.into(), delta.into());
            }
        }
    }

    /// 用量是累计值，后到的覆盖先到的。
    fn absorb(&mut self, usage: &Value) {
        for (name, count) in usage.as_object().into_iter().flatten() {
            if let Some(count) = count.as_u64() {
                self.usage.insert(name.clone(), count);
            }
        }
    }

    fn set_model(&mut self, model: &Value) {
        if let Some(model) = model.as_str().filter(|m| {
            !m.is_empty() && m.chars().count() <= MAX_MODEL_LEN && !m.chars().any(char::is_control)
        }) {
            self.model = Some(model.to_string());
        }
    }

    /// 三家的原因名称互不冲突，合用一张表。
    fn set_stop(&mut self, reason: &Value) {
        let Some(reason) = reason.as_str() else {
            return;
        };
        self.stop = match reason {
            "end_turn" | "stop_sequence" | "stop" => Some(Stop::Done),
            "tool_use" | "tool_calls" => Some(Stop::Tools),
            "max_tokens" | "model_context_window_exceeded" | "max_output_tokens" | "length" => {
                Some(Stop::Truncated)
            }
            "refusal" | "content_filter" => Some(Stop::Refused),
            other => {
                self.error = Some(format!(
                    "模型提前结束了回复（{}）。",
                    redact(other, Some(&self.key))
                ));
                None
            }
        };
    }

    fn fail(&mut self, error: String) {
        self.error = Some(error);
        self.finished = true;
    }
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// 没有参数的调用可能只给空字符串。
fn arguments(json: &str) -> Result<Map<String, Value>, String> {
    if json.trim().is_empty() {
        return Ok(Map::new());
    }
    serde_json::from_str(json)
        .map_err(|_| "工具参数不是有效的 JSON 对象，请修正后重新调用。".into())
}

#[cfg(test)]
mod tests;
