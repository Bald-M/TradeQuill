//! 内置 Agent：对话附带任务资料时，模型经平台工具取数后作答。
//! 循环只管轮次、上限和记录；能调用什么、能看哪些资料由工具宿主决定。

pub(super) mod host;
pub(crate) mod job;
mod protocol;
pub(super) mod provenance;

use std::{collections::BTreeMap, time::Duration};

use amazon_ops::{candidates::Candidate, tools::ToolError};
use chrono::{SecondsFormat, Utc};
use serde::Serialize;
use serde_json::{json, Map, Value};
use tokio::sync::oneshot;

use super::{
    chat::{self, Interrupt, Reply, Status, Turn},
    ledger, TestPlan,
};
use protocol::{Item, Parser, Stop, ToolCall, ToolResult, ToolSpec};
use provenance::{Citation, Fact};

// 单次回复的安全边界。
const REPLY: Limits = Limits {
    rounds: 8,
    total_bytes: 256 * 1024,
    answers: true,
};
/// 每轮执行的调用数，超出的逐个返回错误。
const MAX_CALLS: usize = 8;
const MAX_RESULT_BYTES: usize = 32 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(10 * 60);
/// 同一工具连续几轮以同一原因失败就停止。
const MAX_SAME_FAILURES: u32 = 3;
/// 模型可能给出不存在的工具名，只留可以显示和保存的长度。
const MAX_NAME: usize = 64;

/// 内置 Agent 已停用。这个错误不交给模型，整条回复停在这里。
const AGENT_DISABLED: &str = "AGENT_DISABLED";

const CLOSING: &str = "工具调用已到上限，请根据已有结果作答；还缺数据就直接说明缺什么。";
const LIMIT: &str = "已达到单次回复的工具调用上限，回复可能不完整。可以缩小问题后再问。";
const REFUSED: &str = "模型拒绝了这次请求。";

/// 给循环提供工具的一方，负责资料范围、权限和审计。
pub(crate) trait ToolHost {
    fn system(&self) -> &str;
    fn tools(&self) -> &[ToolSpec];
    /// 名称和参数由模型给出，未经检查。
    async fn call(&self, name: &str, arguments: Map<String, Value>) -> Result<Value, ToolError>;
    /// 资料里的候选，用来说明回复里的数字属于谁。
    fn candidates(&self) -> &[Candidate] {
        &[]
    }

    // 以下只有后台任务改写，对话用默认值。
    fn limits(&self) -> Limits {
        REPLY
    }
    /// 每次请求之前调用，`completed` 是已完成的轮数。返回错误就停在这里，不再请求。
    async fn before_round(&self, _completed: u32) -> Result<(), ToolError> {
        Ok(())
    }
    /// 模型一轮要求了几个调用。返回错误就一个都不执行，每个都答复这个错误。
    fn accepts(&self, _calls: usize) -> Result<(), ToolError> {
        Ok(())
    }
    /// 刚才的调用失败时，随错误一起交给模型的补充说明。
    fn detail(&self) -> Option<Value> {
        None
    }
    /// 每次调用之后检查。已经有了结果就停下，同一轮剩下的调用也不执行。
    fn finished(&self) -> bool {
        false
    }
}

/// 一次运行的边界。每轮的调用数和单个结果的大小都一样，不在这里。
pub(crate) struct Limits {
    pub rounds: u32,
    /// 交给模型的全部结果合计，用完就只作答。
    pub total_bytes: usize,
    /// 最后一轮只作答、不调用工具。后台任务的结果由工具提交，不需要正文。
    pub answers: bool,
}

/// 生成过程中推给界面的事件。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Event {
    /// 依次拼接就是保存的正文。
    Text { text: String },
    /// 每次调用先是 running，再是一次 done 或 failed。
    Tool {
        name: String,
        state: ToolState,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<&'static str>,
    },
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ToolState {
    Running,
    Done,
    Failed,
}

/// 一次工具调用的记录，按执行顺序排列。参数和结果不保存，耗时在审计里。
#[derive(Debug)]
pub(crate) struct ToolRun {
    pub tool: String,
    /// 成功时为空。
    pub error_code: Option<&'static str>,
    pub called_at: String,
}

/// 停下来的原因。对话只看 [`Answer::error`] 里的说明，后台任务按它决定结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum End {
    /// 模型不再调用工具。
    Answered,
    /// 输出到了上限。
    Truncated,
    Refused,
    /// 工具调用到了上限。
    Limit,
    /// 同一工具连续几轮失败，附最后一次的错误码。
    Repeated(&'static str),
    /// 没有走完：停止、超时、没有获准发送、服务出错，或宿主要求停下。
    Interrupted,
}

/// 一次回复的全部结果，供保存。
#[derive(Debug)]
pub(crate) struct Answer {
    /// 正文、状态、模型和合计用量。没有正文时标为已中断；连工具也没有执行过才为空。
    pub reply: Option<Reply>,
    /// 没有正常答完的原因，可以直接显示。
    pub error: Option<String>,
    pub end: End,
    /// 已完成的轮数，出错的那一轮不算。
    pub rounds: u32,
    /// 可能已经计费的请求在账本里的编号，这条回复的费用按它们合计。
    pub requests: Vec<String>,
    pub tools: Vec<ToolRun>,
    /// 平台工具给出的数字。
    pub facts: Vec<Fact>,
}

impl Answer {
    /// 核对正文里的数字。`earlier` 是同一会话之前回复的核对结果，`turns` 是这次发送的对话。
    pub(crate) fn citations(&self, earlier: Vec<Citation>, turns: &[Turn]) -> Vec<Citation> {
        let Some(reply) = &self.reply else {
            return Vec::new();
        };
        let earlier: Vec<_> = earlier.iter().filter_map(Citation::fact).collect();
        let entered = turns.iter().filter(|turn| turn.role == "user");
        let entered: Vec<_> = entered.map(|turn| turn.content.as_str()).collect();
        provenance::cite_with_history(&reply.text, &self.facts, &earlier, &entered.join("\n"))
    }
}

/// 附带资料的一次回复。模型要求工具时执行并交回结果，直到作答或到达上限。
/// 停止、出错和到达上限时保留已收到的正文。
pub(crate) async fn reply(
    plan: &TestPlan,
    turns: &[Turn],
    host: &impl ToolHost,
    cancelled: &mut oneshot::Receiver<()>,
    on_event: &mut impl FnMut(Event),
) -> Answer {
    let interrupt = Interrupt {
        cancelled,
        deadline: Some(tokio::time::Instant::now() + TIME_LIMIT),
    };
    converse(plan, turns, host, interrupt, on_event).await
}

async fn converse(
    plan: &TestPlan,
    turns: &[Turn],
    host: &impl ToolHost,
    mut interrupt: Interrupt<'_>,
    on_event: &mut impl FnMut(Event),
) -> Answer {
    let history = |turn: &Turn| match turn.role {
        "assistant" => Item::Assistant {
            text: turn.content.clone(),
            raw: Value::Null,
        },
        _ => Item::User(turn.content.clone()),
    };
    let mut items: Vec<Item> = turns.iter().map(history).collect();
    let mut reply = Reply {
        provider: plan.provider,
        model: plan.model.clone(),
        text: String::new(),
        status: Status::Interrupted,
        reported_model: None,
        input_tokens: Some(0),
        output_tokens: Some(0),
    };
    let mut requests = Vec::new();
    let limits = host.limits();
    let mut calls = Calls::default();
    let mut rounds = 0;
    let (end, error) = loop {
        if let Err(error) = host.before_round(rounds).await {
            break (End::Interrupted, Some(error.message.into()));
        }
        let round = rounds + 1;
        let closing = limits.answers && (round == limits.rounds || calls.full);
        if closing {
            items.push(Item::User(CLOSING.into()));
        }
        let body = protocol::body(plan, host.system(), host.tools(), &items, !closing);
        let mut parser = Parser::new(plan);
        // 每轮的正文各成一段。
        let mut separate = !reply.text.trim().is_empty();
        let mut show = |part: &str| {
            let gap = if std::mem::take(&mut separate) {
                "\n\n"
            } else {
                ""
            };
            let text = format!("{gap}{part}");
            reply.text.push_str(&text);
            on_event(Event::Text { text });
        };
        let path = protocol::path(plan.provider);
        let (request, error) =
            chat::send(plan, path, &body, &mut parser, &mut interrupt, &mut show).await;
        let error = error.map(|error| match error.strip_suffix(ledger::NOTHING_SENT) {
            Some(reason) if round > 1 => format!("{reason}已停在这里，后续请求没有发送。"),
            _ => error,
        });
        let received = parser.end(error);
        if let Some(request) = request {
            requests.push(request);
            // 任一次没有返回用量，合计就不完整，记为未知。
            let add = |sum: Option<u64>, count: Option<u64>| Some(sum?.saturating_add(count?));
            reply.input_tokens = add(reply.input_tokens, received.input_tokens);
            reply.output_tokens = add(reply.output_tokens, received.output_tokens);
        }
        reply.reported_model = received.model.or(reply.reported_model.take());
        let stop = match received.stop {
            Err(error) => break (End::Interrupted, Some(error)),
            Ok(stop) => stop,
        };
        rounds = round;
        match stop {
            Stop::Refused => {
                reply.text.clear();
                break (End::Refused, Some(REFUSED.into()));
            }
            Stop::Truncated if reply.text.trim().is_empty() => {
                break (End::Truncated, Some(chat::EMPTY.into()))
            }
            Stop::Truncated => break (End::Truncated, None),
            Stop::Done if received.text.trim().is_empty() => {
                break (End::Answered, Some(chat::EMPTY.into()))
            }
            Stop::Done => break (End::Answered, None),
            Stop::Tools if closing => break (End::Limit, Some(LIMIT.into())),
            Stop::Tools => {}
        }
        items.push(Item::Assistant {
            text: received.text,
            raw: received.raw,
        });
        match calls
            .execute(received.calls, round, host, &mut interrupt, on_event)
            .await
        {
            Ok(results) => items.push(Item::Results(results)),
            Err(stopped) => break stopped,
        }
        if round == limits.rounds {
            break (End::Limit, Some(LIMIT.into()));
        }
    };
    let silent = reply.text.trim().is_empty();
    if silent {
        reply.text.clear();
    }
    reply.status = match end {
        _ if silent => Status::Interrupted,
        End::Answered if error.is_none() => Status::Complete,
        End::Truncated | End::Limit => Status::Truncated,
        _ => Status::Interrupted,
    };
    Answer {
        reply: (!silent || !calls.runs.is_empty()).then_some(reply),
        error,
        end,
        rounds,
        requests,
        tools: calls.runs,
        facts: calls.facts,
    }
}

/// 一次回复里的工具调用：记录、取到的数字和累计的上限。
#[derive(Default)]
struct Calls {
    runs: Vec<ToolRun>,
    facts: Vec<Fact>,
    /// 已交给模型的结果大小。
    bytes: usize,
    /// 合计已到上限，下一轮只作答。
    full: bool,
    /// 各工具最近连续失败的错误码、轮数，以及最后一次在第几轮。
    failures: BTreeMap<String, (&'static str, u32, u32)>,
}

impl Calls {
    /// 按顺序执行一轮调用，每个调用都有一条结果。返回错误表示整个回复要停在这里。
    async fn execute(
        &mut self,
        calls: Vec<ToolCall>,
        round: u32,
        host: &impl ToolHost,
        interrupt: &mut Interrupt<'_>,
        on_event: &mut impl FnMut(Event),
    ) -> Result<Vec<ToolResult>, (End, Option<String>)> {
        let halt = |reason: &str| (End::Interrupted, Some(reason.into()));
        let total = host.limits().total_bytes;
        let mut results = Vec::new();
        if let Some(reason) = interrupt.check() {
            return Err(halt(reason));
        }
        let refused = host.accepts(calls.len()).err();
        for (index, call) in calls.into_iter().enumerate() {
            let name: String = call.name.chars().take(MAX_NAME).collect();
            let event = |state, code| Event::Tool {
                name: name.clone(),
                state,
                code,
            };
            on_event(event(ToolState::Running, None));
            let called_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
            let outcome = match (&refused, call.arguments) {
                (Some(error), _) => Err(ToolError::new(error.code, error.message)),
                _ if index >= MAX_CALLS => Err(ToolError::new(
                    "too_many_calls",
                    "一轮最多执行 8 个工具调用，这个没有执行，请在下一轮重新调用。",
                )),
                (None, Err(message)) => Err(ToolError::new("invalid_arguments", message)),
                // 中途停止也等它执行完，审计才完整。
                (None, Ok(arguments)) => host.call(&call.name, arguments).await,
            };
            let stopped = interrupt.check();
            let outcome = outcome.and_then(|data| self.admit(&call.name, data, total));
            let code = outcome.as_ref().err().map(|error| error.code);
            let state = match code {
                None => ToolState::Done,
                Some(_) => ToolState::Failed,
            };
            on_event(event(state, code));
            self.runs.push(ToolRun {
                tool: name.clone(),
                error_code: code,
                called_at,
            });
            if let Some(reason) = stopped {
                return Err(halt(reason));
            }
            if host.finished() {
                return Err((End::Interrupted, None));
            }
            let content = match outcome {
                Ok(content) => {
                    self.failures.remove(&name);
                    let candidates = host.candidates();
                    self.facts.extend(provenance::collect(
                        &call.name,
                        &content["data"],
                        candidates,
                    ));
                    content
                }
                Err(error) => {
                    if matches!(error.code, AGENT_DISABLED | "workspace_changed") {
                        return Err(halt(error.message));
                    }
                    if self.repeated(name, error.code, round) {
                        let reason = format!(
                            "平台工具连续 {MAX_SAME_FAILURES} 次因同一原因失败，已停止。最后一次的说明：{}",
                            error.message
                        );
                        return Err((End::Repeated(error.code), Some(reason)));
                    }
                    let mut content = json!({ "ok": false, "error": error });
                    if let Some(detail) = host.detail() {
                        content["detail"] = detail;
                    }
                    content
                }
            };
            results.push(ToolResult {
                call_id: call.id,
                is_error: code.is_some(),
                content: content.to_string(),
            });
        }
        Ok(results)
    }

    /// 把结果写成交给模型的内容。太大时换成错误，不截断：半截 JSON 会让模型读错。
    fn admit(&mut self, name: &str, data: Value, total: usize) -> Result<Value, ToolError> {
        // 一次试算（最多 16 个渠道、淡旺季各一份）不能再按行分页。只对这一种
        // 平台记录放宽单条限制，仍计入整次回复上限，普通查询和外部证据不变。
        let calculation = match name {
            "cost_estimate" => data["kind"] == "cost.estimate",
            "data_query" => data["items"].as_array().is_some_and(|items| {
                matches!(items.as_slice(), [one] if one["kind"] == "cost.estimate" && one["calculationId"].is_string())
            }),
            _ => false,
        };
        let content = json!({ "ok": true, "data": data });
        let size = content.to_string().len();
        if !calculation && size > MAX_RESULT_BYTES {
            return Err(ToolError::new(
                "result_too_large",
                "结果超过 32 KiB，请用 page、pageSize 分页，或缩小范围后重新调用。",
            ));
        }
        if self.bytes + size > total {
            self.full = true;
            return Err(ToolError::new(
                "result_too_large",
                "本次回复读取的结果合计已到 256 KiB 上限，不能再读取。",
            ));
        }
        self.bytes += size;
        Ok(content)
    }

    /// 记下一次失败，返回是否已连续多轮因同一原因失败。同一轮里并行的失败只算一次：
    /// 模型还没有看到错误，不是在重试。
    fn repeated(&mut self, tool: String, code: &'static str, round: u32) -> bool {
        let last = self.failures.entry(tool).or_insert((code, 0, 0));
        if last.0 != code || round > last.2 + 1 {
            *last = (code, 0, 0);
        }
        if last.2 != round {
            *last = (code, last.1 + 1, round);
        }
        last.1 >= MAX_SAME_FAILURES
    }
}

#[cfg(test)]
mod tests;
