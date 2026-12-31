use super::*;
use crate::ai::Ledger;

const KEY: &str = "sk-agent-secret";
const SYSTEM: &str = "只引用平台数字";
const ARGUMENTS: &str = r#"{"candidateId":"SAMPLE-1","note":"中文"}"#;

fn plan(provider: Provider) -> TestPlan {
    TestPlan {
        provider,
        endpoint: "http://127.0.0.1".into(),
        model: "test-model".into(),
        key: KEY.into(),
        ledger: Ledger::untracked(),
    }
}

pub(in crate::ai::agent) fn sse(events: &[Value]) -> String {
    events
        .iter()
        .map(|event| format!("event: sample\ndata: {event}\n\n"))
        .collect()
}

/// 整段喂入后正常收尾，返回这一轮的结果和逐段显示的正文。
fn read(provider: Provider, stream: &str) -> (Round, String) {
    let mut parser = Parser::new(&plan(provider));
    let mut shown = String::new();
    let mut buffer = stream.as_bytes().to_vec();
    parser.feed(&mut buffer, &mut |text: &str| shown.push_str(text));
    (parser.end(None), shown)
}

pub(in crate::ai::agent) fn chunk(delta: Value) -> Value {
    json!({ "model": "reported-model", "usage": null,
        "choices": [{ "index": 0, "delta": delta, "finish_reason": null }] })
}

/// DeepSeek 一个调用的第一段，编号和名称只在这里给出。
pub(in crate::ai::agent) fn call_chunk(index: u64, id: &str, name: &str, arguments: &str) -> Value {
    let function = json!({ "name": name, "arguments": arguments });
    let call = json!({ "index": index, "id": id, "type": "function", "function": function });
    chunk(json!({ "tool_calls": [call] }))
}

/// 一轮含思考、正文和两个并行调用的回复，第二个调用没有参数。
fn tool_stream(provider: Provider) -> String {
    let (head, tail) = ARGUMENTS.split_at(20);
    match provider {
        Provider::Anthropic => sse(&[
            json!({ "type": "message_start", "message": { "model": "reported-model", "usage": {
                "input_tokens": 100, "cache_creation_input_tokens": 20,
                "cache_read_input_tokens": 3, "output_tokens": 1 } } }),
            json!({ "type": "content_block_start", "index": 0,
                "content_block": { "type": "thinking", "thinking": "", "signature": "" } }),
            json!({ "type": "ping" }),
            json!({ "type": "content_block_delta", "index": 0,
                "delta": { "type": "thinking_delta", "thinking": "先查" } }),
            json!({ "type": "content_block_delta", "index": 0,
                "delta": { "type": "thinking_delta", "thinking": "成本" } }),
            json!({ "type": "content_block_delta", "index": 0,
                "delta": { "type": "signature_delta", "signature": "c2ln" } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "content_block_start", "index": 1,
                "content_block": { "type": "redacted_thinking", "data": "b3BhcXVl" } }),
            json!({ "type": "content_block_stop", "index": 1 }),
            json!({ "type": "content_block_start", "index": 2,
                "content_block": { "type": "text", "text": "" } }),
            json!({ "type": "content_block_delta", "index": 2,
                "delta": { "type": "text_delta", "text": "我来" } }),
            json!({ "type": "content_block_delta", "index": 2,
                "delta": { "type": "text_delta", "text": "试算。" } }),
            json!({ "type": "content_block_stop", "index": 2 }),
            json!({ "type": "content_block_start", "index": 3, "content_block": {
                "type": "tool_use", "id": "call_1", "name": "cost_estimate", "input": {} } }),
            json!({ "type": "content_block_delta", "index": 3,
                "delta": { "type": "input_json_delta", "partial_json": "" } }),
            json!({ "type": "content_block_delta", "index": 3,
                "delta": { "type": "input_json_delta", "partial_json": head } }),
            json!({ "type": "content_block_delta", "index": 3,
                "delta": { "type": "input_json_delta", "partial_json": tail } }),
            json!({ "type": "content_block_stop", "index": 3 }),
            json!({ "type": "content_block_start", "index": 4, "content_block": {
                "type": "tool_use", "id": "call_2", "name": "rules_get", "input": {} } }),
            json!({ "type": "content_block_stop", "index": 4 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" },
                "usage": { "output_tokens": 42 } }),
            json!({ "type": "message_stop" }),
        ]),
        Provider::Openai => sse(&[
            json!({ "type": "response.created", "response": {
                "status": "in_progress", "model": "reported-model", "output": [], "usage": null } }),
            json!({ "type": "response.output_item.added", "output_index": 0,
                "item": { "id": "rs_1", "type": "reasoning", "summary": [] } }),
            json!({ "type": "response.output_item.done", "output_index": 0, "item": {
                "id": "rs_1", "type": "reasoning", "summary": [], "encrypted_content": "b3BhcXVl" } }),
            json!({ "type": "response.output_text.delta", "output_index": 1, "delta": "我来" }),
            json!({ "type": "response.output_text.delta", "output_index": 1, "delta": "试算。" }),
            json!({ "type": "response.output_item.done", "output_index": 1, "item": {
                "id": "msg_1", "type": "message", "role": "assistant", "phase": "commentary",
                "content": [{ "type": "output_text", "text": "我来试算。", "annotations": [] }] } }),
            json!({ "type": "response.function_call_arguments.delta", "output_index": 2, "delta": head }),
            json!({ "type": "response.function_call_arguments.delta", "output_index": 2, "delta": tail }),
            json!({ "type": "response.output_item.done", "output_index": 2, "item": {
                "id": "fc_1", "type": "function_call", "call_id": "call_1",
                "name": "cost_estimate", "arguments": ARGUMENTS } }),
            json!({ "type": "response.output_item.done", "output_index": 3, "item": {
                "id": "fc_2", "type": "function_call", "call_id": "call_2",
                "name": "rules_get", "arguments": "" } }),
            json!({ "type": "response.completed", "response": {
                "status": "completed", "model": "reported-model", "error": null,
                "incomplete_details": null, "usage": { "input_tokens": 123, "output_tokens": 42,
                    "input_tokens_details": { "cached_tokens": 100 } } } }),
        ]),
        Provider::Deepseek => {
            // 两个调用的参数交错到达，按 index 归位。
            let mut stream = sse(&[
                chunk(json!({ "role": "assistant", "content": null, "reasoning_content": "先查" })),
                chunk(json!({ "content": null, "reasoning_content": "成本" })),
                chunk(json!({ "content": "我来", "reasoning_content": null })),
                chunk(json!({ "content": "试算。" })),
                call_chunk(0, "call_1", "cost_estimate", ""),
                chunk(json!({ "tool_calls": [{ "index": 0, "function": { "arguments": head } }] })),
                call_chunk(1, "call_2", "rules_get", ""),
                chunk(json!({ "tool_calls": [{ "index": 0, "function": { "arguments": tail } }] })),
            ]);
            stream.push_str(": keep-alive\n\n");
            stream.push_str(&ending(provider, "tool_calls"));
            stream
        }
    }
}

/// 输出「我来试算。」和一个 `cost_estimate` 调用，不含收尾。
pub(in crate::ai::agent) fn one_call(provider: Provider, arguments: &str) -> String {
    match provider {
        Provider::Anthropic => sse(&[
            json!({ "type": "message_start", "message": { "model": "reported-model",
                "usage": { "input_tokens": 123, "output_tokens": 1 } } }),
            json!({ "type": "content_block_start", "index": 0,
                "content_block": { "type": "text", "text": "" } }),
            json!({ "type": "content_block_delta", "index": 0,
                "delta": { "type": "text_delta", "text": "我来试算。" } }),
            json!({ "type": "content_block_start", "index": 1, "content_block": {
                "type": "tool_use", "id": "call_1", "name": "cost_estimate", "input": {} } }),
            json!({ "type": "content_block_delta", "index": 1,
                "delta": { "type": "input_json_delta", "partial_json": arguments } }),
        ]),
        Provider::Openai => sse(&[
            json!({ "type": "response.output_text.delta", "output_index": 0, "delta": "我来试算。" }),
            json!({ "type": "response.output_item.done", "output_index": 1, "item": {
                "id": "fc_1", "type": "function_call", "call_id": "call_1",
                "name": "cost_estimate", "arguments": arguments } }),
        ]),
        Provider::Deepseek => sse(&[
            chunk(json!({ "content": "我来试算。" })),
            call_chunk(0, "call_1", "cost_estimate", arguments),
        ]),
    }
}

/// 各家正常结束一轮的事件。OpenAI 只有提前结束才带原因，空字符串表示正常完成。
pub(in crate::ai::agent) fn ending(provider: Provider, reason: &str) -> String {
    match provider {
        Provider::Anthropic => sse(&[
            json!({ "type": "message_delta", "delta": { "stop_reason": reason },
                "usage": { "output_tokens": 42 } }),
            json!({ "type": "message_stop" }),
        ]),
        Provider::Openai if reason.is_empty() => sse(&[
            json!({ "type": "response.completed", "response": { "model": "reported-model",
                "incomplete_details": null,
                "usage": { "input_tokens": 123, "output_tokens": 42 } } }),
        ]),
        Provider::Openai => sse(&[json!({ "type": "response.incomplete", "response": {
            "model": "reported-model", "incomplete_details": { "reason": reason },
            "usage": { "input_tokens": 123, "output_tokens": 42 } } })]),
        Provider::Deepseek => {
            sse(&[json!({ "model": "reported-model",
                "choices": [{ "index": 0, "delta": { "content": "" }, "finish_reason": reason }],
                "usage": { "prompt_tokens": 123, "completion_tokens": 42 } })])
                + "data: [DONE]\n\n"
        }
    }
}

pub(in crate::ai::agent) fn calls_tools(provider: Provider) -> &'static str {
    match provider {
        Provider::Anthropic => "tool_use",
        Provider::Openai => "",
        Provider::Deepseek => "tool_calls",
    }
}

/// 一轮正常答完、没有调用工具的回复。
pub(in crate::ai::agent) fn finished(provider: Provider, text: &str) -> String {
    match provider {
        Provider::Anthropic => {
            sse(&[
                json!({ "type": "message_start", "message": { "model": "reported-model",
                    "usage": { "input_tokens": 123, "output_tokens": 1 } } }),
                json!({ "type": "content_block_start", "index": 0,
                    "content_block": { "type": "text", "text": "" } }),
                json!({ "type": "content_block_delta", "index": 0,
                    "delta": { "type": "text_delta", "text": text } }),
            ]) + &ending(provider, "end_turn")
        }
        Provider::Openai => {
            sse(&[
                json!({ "type": "response.output_text.delta", "output_index": 0, "delta": text }),
                json!({ "type": "response.output_item.done", "output_index": 0, "item": {
                    "id": "msg_1", "type": "message", "role": "assistant", "phase": "final_answer",
                    "content": [{ "type": "output_text", "text": text, "annotations": [] }] } }),
            ]) + &ending(provider, "")
        }
        Provider::Deepseek => sse(&[chunk(json!({ "content": text }))]) + &ending(provider, "stop"),
    }
}

/// 出错、截断或拒绝时，已收到的调用不能执行，内容也不能回传。
fn assert_nothing_to_run(round: &Round) {
    assert!(round.calls.is_empty(), "{round:?}");
    assert_eq!(round.raw, Value::Null, "{round:?}");
}

fn tools() -> Vec<ToolSpec> {
    let schema = json!({ "type": "object", "properties": { "candidateId": { "type": "string" } } });
    vec![ToolSpec {
        name: "cost_estimate",
        description: "试算成本",
        schema: schema.as_object().unwrap().clone(),
    }]
}

/// 一段历史问答，加上本轮的提问、模型的调用、工具结果和收尾说明。
fn conversation(provider: Provider) -> Vec<Item> {
    let (round, _) = read(provider, &tool_stream(provider));
    vec![
        Item::User("上次的成本？".into()),
        Item::Assistant {
            text: "请先附加任务。".into(),
            raw: Value::Null,
        },
        Item::User("试算 SAMPLE-1".into()),
        Item::Assistant {
            text: round.text,
            raw: round.raw,
        },
        Item::Results(vec![
            ToolResult {
                call_id: "call_1".into(),
                content: "{\"ok\":true}".into(),
                is_error: false,
            },
            ToolResult {
                call_id: "call_2".into(),
                content: "{\"ok\":false}".into(),
                is_error: true,
            },
        ]),
        Item::User("请根据已有结果作答".into()),
    ]
}

#[test]
fn every_vendor_reads_into_the_same_round() {
    for provider in Provider::ALL {
        let (round, shown) = read(provider, &tool_stream(provider));
        assert_eq!(round.stop, Ok(Stop::Tools), "{provider:?}");
        assert_eq!(round.text, "我来试算。", "{provider:?}");
        assert_eq!(shown, round.text, "{provider:?}");
        assert_eq!(round.model.as_deref(), Some("reported-model"));
        // Anthropic 的输入数要加上缓存部分：100 + 20 + 3。
        assert_eq!(round.input_tokens, Some(123), "{provider:?}");
        assert_eq!(round.output_tokens, Some(42), "{provider:?}");
        let arguments = json!({ "candidateId": "SAMPLE-1", "note": "中文" });
        let expected = vec![
            ToolCall {
                id: "call_1".into(),
                name: "cost_estimate".into(),
                arguments: Ok(arguments.as_object().unwrap().clone()),
            },
            ToolCall {
                id: "call_2".into(),
                name: "rules_get".into(),
                arguments: Ok(Map::new()),
            },
        ];
        assert_eq!(round.calls, expected, "{provider:?}");
    }
}

#[test]
fn any_split_or_line_ending_reads_the_same() {
    for provider in Provider::ALL {
        let stream = tool_stream(provider);
        let expected = read(provider, &stream);
        assert_eq!(expected.0.stop, Ok(Stop::Tools));
        assert_eq!(read(provider, &stream.replace('\n', "\r\n")), expected);
        for at in 0..=stream.len() {
            let (first, second) = stream.as_bytes().split_at(at);
            let mut parser = Parser::new(&plan(provider));
            let mut shown = String::new();
            let mut buffer = first.to_vec();
            parser.feed(&mut buffer, &mut |text: &str| shown.push_str(text));
            buffer.extend_from_slice(second);
            parser.feed(&mut buffer, &mut |text: &str| shown.push_str(text));
            assert_eq!(
                (parser.end(None), shown),
                expected,
                "{provider:?} 切在 {at}"
            );
        }
    }
}

#[test]
fn anthropic_request_echoes_every_block_and_groups_results() {
    let provider = Provider::Anthropic;
    assert_eq!(path(provider), "/v1/messages");
    let schema = json!({ "type": "object", "properties": { "candidateId": { "type": "string" } } });
    assert_eq!(
        body(
            &plan(provider),
            SYSTEM,
            &tools(),
            &conversation(provider),
            false
        ),
        json!({
            "model": "test-model",
            "max_tokens": 16_000,
            "stream": true,
            "system": SYSTEM,
            "tools": [{ "name": "cost_estimate", "description": "试算成本", "input_schema": schema }],
            "tool_choice": { "type": "none" },
            "messages": [
                { "role": "user", "content": "上次的成本？" },
                { "role": "assistant", "content": "请先附加任务。" },
                { "role": "user", "content": "试算 SAMPLE-1" },
                { "role": "assistant", "content": [
                    { "type": "thinking", "thinking": "先查成本", "signature": "c2ln" },
                    { "type": "redacted_thinking", "data": "b3BhcXVl" },
                    { "type": "text", "text": "我来试算。" },
                    { "type": "tool_use", "id": "call_1", "name": "cost_estimate",
                        "input": { "candidateId": "SAMPLE-1", "note": "中文" } },
                    { "type": "tool_use", "id": "call_2", "name": "rules_get", "input": {} },
                ] },
                { "role": "user", "content": [
                    { "type": "tool_result", "tool_use_id": "call_1",
                        "content": "{\"ok\":true}", "is_error": false },
                    { "type": "tool_result", "tool_use_id": "call_2",
                        "content": "{\"ok\":false}", "is_error": true },
                    { "type": "text", "text": "请根据已有结果作答" },
                ] },
            ],
        })
    );
}

#[test]
fn openai_request_uses_responses_without_storing_and_echoes_output_items() {
    let provider = Provider::Openai;
    assert_eq!(path(provider), "/responses");
    let schema = json!({ "type": "object", "properties": { "candidateId": { "type": "string" } } });
    assert_eq!(
        body(
            &plan(provider),
            SYSTEM,
            &tools(),
            &conversation(provider),
            false
        ),
        json!({
            "model": "test-model",
            "max_output_tokens": 25_000,
            "stream": true,
            "store": false,
            "tools": [{ "type": "function", "name": "cost_estimate",
                "description": "试算成本", "parameters": schema, "strict": false }],
            "tool_choice": "none",
            "input": [
                { "role": "developer", "content": SYSTEM },
                { "role": "user", "content": "上次的成本？" },
                { "role": "assistant", "content": "请先附加任务。" },
                { "role": "user", "content": "试算 SAMPLE-1" },
                { "id": "rs_1", "type": "reasoning", "summary": [], "encrypted_content": "b3BhcXVl" },
                { "id": "msg_1", "type": "message", "role": "assistant", "phase": "commentary",
                    "content": [{ "type": "output_text", "text": "我来试算。", "annotations": [] }] },
                { "id": "fc_1", "type": "function_call", "call_id": "call_1",
                    "name": "cost_estimate", "arguments": ARGUMENTS },
                { "id": "fc_2", "type": "function_call", "call_id": "call_2",
                    "name": "rules_get", "arguments": "" },
                { "type": "function_call_output", "call_id": "call_1", "output": "{\"ok\":true}" },
                { "type": "function_call_output", "call_id": "call_2", "output": "{\"ok\":false}" },
                { "role": "user", "content": "请根据已有结果作答" },
            ],
        })
    );
}

#[test]
fn deepseek_request_returns_reasoning_exactly_as_received() {
    let provider = Provider::Deepseek;
    assert_eq!(path(provider), "/chat/completions");
    let schema = json!({ "type": "object", "properties": { "candidateId": { "type": "string" } } });
    // 第一次提问没有历史回答，本轮的思考内容都在，保持默认的思考模式。
    let items = &conversation(provider)[2..];
    assert_eq!(
        body(&plan(provider), SYSTEM, &tools(), items, false),
        json!({
            "model": "test-model",
            "max_tokens": 16_000,
            "stream": true,
            "stream_options": { "include_usage": true },
            "tools": [{ "type": "function", "function": {
                "name": "cost_estimate", "description": "试算成本", "parameters": schema } }],
            "tool_choice": "none",
            "messages": [
                { "role": "system", "content": SYSTEM },
                { "role": "user", "content": "试算 SAMPLE-1" },
                { "role": "assistant", "content": "我来试算。", "reasoning_content": "先查成本",
                    "tool_calls": [
                        { "id": "call_1", "type": "function",
                            "function": { "name": "cost_estimate", "arguments": ARGUMENTS } },
                        { "id": "call_2", "type": "function",
                            "function": { "name": "rules_get", "arguments": "" } },
                    ] },
                { "role": "tool", "tool_call_id": "call_1", "content": "{\"ok\":true}" },
                { "role": "tool", "tool_call_id": "call_2", "content": "{\"ok\":false}" },
                { "role": "user", "content": "请根据已有结果作答" },
            ],
        })
    );
}

#[test]
fn deepseek_stops_thinking_for_the_whole_turn_when_an_earlier_answer_kept_none() {
    let provider = Provider::Deepseek;
    // 关闭思考后，本轮的回答也没有思考内容。
    let answered = one_call(provider, ARGUMENTS) + &ending(provider, "tool_calls");
    let (round, _) = read(provider, &answered);
    let mut items = conversation(provider);
    items[3] = Item::Assistant {
        text: round.text,
        raw: round.raw,
    };
    let request = |count: usize| body(&plan(provider), SYSTEM, &tools(), &items[..count], true);
    // 从提问到收尾，每一轮的开关都一样。
    for count in 3..=items.len() {
        assert_eq!(request(count)["thinking"], json!({ "type": "disabled" }));
    }
    assert_eq!(
        request(4)["messages"],
        json!([
            { "role": "system", "content": SYSTEM },
            { "role": "user", "content": "上次的成本？" },
            { "role": "assistant", "content": "请先附加任务。" },
            { "role": "user", "content": "试算 SAMPLE-1" },
            { "role": "assistant", "content": "我来试算。", "tool_calls": [
                { "id": "call_1", "type": "function",
                    "function": { "name": "cost_estimate", "arguments": ARGUMENTS } },
            ] },
        ])
    );
    // 别家没有这个限制，也不认这个字段。
    for provider in [Provider::Anthropic, Provider::Openai] {
        let items = conversation(provider);
        let request = body(&plan(provider), SYSTEM, &tools(), &items, true);
        assert!(request.get("thinking").is_none(), "{provider:?}");
    }
}

#[test]
fn later_rounds_only_append_to_what_was_sent() {
    for provider in Provider::ALL {
        let items = conversation(provider);
        let all = messages(provider, SYSTEM, &items);
        // 最后一项是收尾说明，和工具结果一起发送。
        for count in 0..items.len() - 1 {
            let earlier = messages(provider, SYSTEM, &items[..count]);
            assert!(all.starts_with(&earlier), "{provider:?} {count}");
        }
    }
}

#[test]
fn closing_round_changes_nothing_but_tool_choice() {
    for provider in Provider::ALL {
        let items = conversation(provider);
        let request = |allowed| body(&plan(provider), SYSTEM, &tools(), &items, allowed);
        let open = request(true);
        let mut closing = request(false);
        assert!(open.get("tool_choice").is_none(), "{provider:?}");
        assert!(closing
            .as_object_mut()
            .unwrap()
            .remove("tool_choice")
            .is_some());
        assert_eq!(open, closing, "{provider:?}");
    }
}

#[test]
fn platform_tools_can_be_declared_to_every_vendor() {
    for tool in amazon_ops::tools::TOOLS {
        let schema = (tool.input_schema)();
        assert!(
            (1..=64).contains(&tool.name.len())
                && tool
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
            "{}",
            tool.name
        );
        assert_eq!(schema["type"], "object", "{}", tool.name);
        for keyword in ["anyOf", "oneOf", "allOf", "not", "enum"] {
            assert!(!schema.contains_key(keyword), "{} {keyword}", tool.name);
        }
    }
}

#[test]
fn blank_text_is_not_echoed_but_empty_thinking_is() {
    let stream = sse(&[
        json!({ "type": "content_block_start", "index": 0,
            "content_block": { "type": "thinking", "thinking": "" } }),
        json!({ "type": "content_block_delta", "index": 0,
            "delta": { "type": "signature_delta", "signature": "c2ln" } }),
        json!({ "type": "content_block_start", "index": 1,
            "content_block": { "type": "text", "text": "" } }),
        json!({ "type": "content_block_delta", "index": 1,
            "delta": { "type": "text_delta", "text": "\n\n" } }),
        json!({ "type": "content_block_start", "index": 2, "content_block": {
            "type": "tool_use", "id": "call_1", "name": "rules_get", "input": {} } }),
    ]) + &ending(Provider::Anthropic, "tool_use");
    let (round, _) = read(Provider::Anthropic, &stream);
    assert_eq!(
        round.raw["content"],
        json!([
            { "type": "thinking", "thinking": "", "signature": "c2ln" },
            { "type": "tool_use", "id": "call_1", "name": "rules_get", "input": {} },
        ])
    );
}

#[test]
fn bad_arguments_are_reported_and_the_call_still_goes_back() {
    for provider in Provider::ALL {
        for arguments in ["{\"candidateId\":", "[1]", "null", "\"SAMPLE-1\""] {
            let stream = one_call(provider, arguments) + &ending(provider, calls_tools(provider));
            let (round, _) = read(provider, &stream);
            assert_eq!(round.stop, Ok(Stop::Tools), "{provider:?} {arguments}");
            assert_eq!(round.calls.len(), 1);
            assert_eq!(round.calls[0].id, "call_1");
            assert!(
                round.calls[0].arguments.is_err(),
                "{provider:?} {arguments}"
            );
            match provider {
                // Anthropic 的 input 只能是对象。
                Provider::Anthropic => assert_eq!(round.raw["content"][1]["input"], json!({})),
                Provider::Openai => assert_eq!(round.raw[0]["arguments"], arguments),
                Provider::Deepseek => assert_eq!(
                    round.raw["tool_calls"][0]["function"]["arguments"],
                    arguments
                ),
            }
        }
    }
}

#[test]
fn finished_answers_have_text_and_no_calls() {
    for provider in Provider::ALL {
        let (round, _) = read(provider, &finished(provider, "结论"));
        assert_eq!(round.stop, Ok(Stop::Done), "{provider:?}");
        assert_eq!(round.text, "结论");
        assert!(round.calls.is_empty());
        let raw = match provider {
            Provider::Anthropic => json!({ "role": "assistant",
                "content": [{ "type": "text", "text": "结论" }] }),
            Provider::Openai => json!([{ "id": "msg_1", "type": "message", "role": "assistant",
                "phase": "final_answer",
                "content": [{ "type": "output_text", "text": "结论", "annotations": [] }] }]),
            Provider::Deepseek => json!({ "role": "assistant", "content": "结论" }),
        };
        assert_eq!(round.raw, raw, "{provider:?}");
    }
}

#[test]
fn refusals_drop_everything_received() {
    let refused = json!({ "type": "response.refusal.delta", "output_index": 2, "delta": "不能" });
    for (provider, tail) in [
        (Provider::Anthropic, ending(Provider::Anthropic, "refusal")),
        (
            Provider::Deepseek,
            ending(Provider::Deepseek, "content_filter"),
        ),
        (Provider::Openai, ending(Provider::Openai, "content_filter")),
        (
            Provider::Openai,
            sse(std::slice::from_ref(&refused)) + &ending(Provider::Openai, ""),
        ),
        // 拒绝说明写到一半被截断，仍然是拒绝。
        (
            Provider::Openai,
            sse(&[refused]) + &ending(Provider::Openai, "max_output_tokens"),
        ),
    ] {
        let (round, _) = read(provider, &(one_call(provider, ARGUMENTS) + &tail));
        assert_eq!(round.stop, Ok(Stop::Refused), "{provider:?}");
        assert_eq!(round.text, "", "{provider:?}");
        assert_eq!(round.output_tokens, Some(42), "拒绝时也要保留用量");
        assert_nothing_to_run(&round);
    }
}

#[test]
fn truncated_rounds_keep_text_but_never_run_tools() {
    for (provider, reason) in [
        (Provider::Anthropic, "max_tokens"),
        (Provider::Anthropic, "model_context_window_exceeded"),
        (Provider::Openai, "max_output_tokens"),
        (Provider::Deepseek, "length"),
    ] {
        let stream = one_call(provider, ARGUMENTS) + &ending(provider, reason);
        let (round, _) = read(provider, &stream);
        assert_eq!(round.stop, Ok(Stop::Truncated), "{provider:?} {reason}");
        assert_eq!(round.text, "我来试算。");
        assert_nothing_to_run(&round);
    }
}

#[test]
fn missing_usage_stays_unknown_and_later_counts_win() {
    let bare = [
        (
            Provider::Anthropic,
            sse(&[
                json!({ "type": "message_start", "message": {} }),
                json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" } }),
                json!({ "type": "message_stop" }),
            ]),
        ),
        (
            Provider::Openai,
            sse(&[json!({ "type": "response.completed", "response": { "usage": null } })]),
        ),
        (
            Provider::Deepseek,
            sse(&[json!({ "choices": [{ "delta": {}, "finish_reason": "stop" }], "usage": null })])
                + "data: [DONE]\n\n",
        ),
    ];
    for (provider, stream) in bare {
        let (round, _) = read(provider, &stream);
        assert_eq!(round.stop, Ok(Stop::Done), "{provider:?}");
        assert_eq!((round.input_tokens, round.output_tokens), (None, None));
    }

    // 中途断开时，message_start 里的输出数只是占位，不能当作实际用量。
    let (round, _) = read(
        Provider::Anthropic,
        &one_call(Provider::Anthropic, ARGUMENTS),
    );
    assert_eq!((round.input_tokens, round.output_tokens), (Some(123), None));

    // message_delta 可以出现多次，用量是累计值。
    let stream = one_call(Provider::Anthropic, ARGUMENTS)
        + &sse(&[
            json!({ "type": "message_delta", "delta": {}, "usage": { "output_tokens": 5 } }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": {
                "input_tokens": 200, "cache_read_input_tokens": 7, "output_tokens": 42 } }),
            json!({ "type": "message_stop" }),
        ]);
    let (round, _) = read(Provider::Anthropic, &stream);
    assert_eq!(
        (round.input_tokens, round.output_tokens),
        (Some(207), Some(42))
    );
}

#[test]
fn service_errors_end_the_round_without_leaking_the_key() {
    let message = format!("Overloaded {KEY}");
    for (provider, event) in [
        (
            Provider::Anthropic,
            json!({ "type": "error", "error": { "type": "overloaded_error", "message": message } }),
        ),
        (
            Provider::Openai,
            json!({ "type": "error", "code": "server_error", "message": message, "param": null }),
        ),
        (
            Provider::Openai,
            json!({ "type": "response.failed", "response": {
                "error": { "code": "server_error", "message": message },
                "usage": { "input_tokens": 9, "output_tokens": 4 } } }),
        ),
        (
            Provider::Deepseek,
            json!({ "error": { "message": message } }),
        ),
    ] {
        // 出错之后的内容不再处理。
        let stream = one_call(provider, ARGUMENTS)
            + &sse(std::slice::from_ref(&event))
            + &ending(provider, calls_tools(provider));
        let (round, shown) = read(provider, &stream);
        assert_eq!(
            round.stop,
            Err("服务在生成中途返回错误：Overloaded [已隐藏]".into()),
            "{provider:?}"
        );
        assert_eq!(round.text, "我来试算。");
        assert_eq!(shown, round.text);
        assert_nothing_to_run(&round);
        if event["type"] == "response.failed" {
            assert_eq!(
                (round.input_tokens, round.output_tokens),
                (Some(9), Some(4))
            );
        }
    }
}

#[test]
fn broken_streams_never_run_tools() {
    const CUT: &str = "连接中断，回复不完整。";
    for provider in Provider::ALL {
        let call = one_call(provider, ARGUMENTS);
        let (round, _) = read(provider, &call);
        assert_eq!(round.stop, Err(CUT.into()), "{provider:?}");
        assert_eq!(round.text, "我来试算。");
        assert_nothing_to_run(&round);

        let (round, _) = read(
            provider,
            &format!("{call}data: {{\"type\":\n\n{}", ending(provider, "")),
        );
        assert_eq!(
            round.stop,
            Err("服务返回了无法识别的内容，回复不完整。".into())
        );
        assert_nothing_to_run(&round);

        // 网络层的错误优先，例如手动停止。
        let mut parser = Parser::new(&plan(provider));
        parser.feed(&mut call.into_bytes(), &mut |_: &str| {});
        let round = parser.end(Some("已停止生成".into()));
        assert_eq!(round.stop, Err("已停止生成".into()));
        assert_nothing_to_run(&round);
    }

    // 有结束标记但没有停止原因，同样不完整。
    for (provider, tail) in [
        (
            Provider::Anthropic,
            sse(&[json!({ "type": "message_stop" })]),
        ),
        (Provider::Deepseek, "data: [DONE]\n\n".into()),
        (
            Provider::Openai,
            sse(&[json!({ "type": "response.incomplete", "response": {} })]),
        ),
    ] {
        let (round, _) = read(provider, &(one_call(provider, ARGUMENTS) + &tail));
        assert_eq!(round.stop, Err(CUT.into()), "{provider:?}");
        assert_nothing_to_run(&round);
    }
}

#[test]
fn unexpected_stop_reasons_never_run_tools() {
    for (provider, reason) in [
        (Provider::Anthropic, "schema_enforcement_failed"),
        (Provider::Openai, "max_messages"),
        (Provider::Deepseek, "insufficient_system_resource"),
    ] {
        let stream = one_call(provider, ARGUMENTS) + &ending(provider, reason);
        let (round, _) = read(provider, &stream);
        assert_eq!(
            round.stop,
            Err(format!("模型提前结束了回复（{reason}）。")),
            "{provider:?}"
        );
        assert_eq!(round.output_tokens, Some(42));
        assert_nothing_to_run(&round);
    }
}

#[test]
fn tool_stops_without_a_usable_call_are_errors() {
    let nameless = |provider| match provider {
        Provider::Anthropic => sse(&[json!({ "type": "content_block_start", "index": 0,
            "content_block": { "type": "tool_use", "id": "call_1", "input": {} } })]),
        _ => sse(&[call_chunk(0, "call_1", "", "{}")]),
    };
    for provider in [Provider::Anthropic, Provider::Deepseek] {
        for head in [String::new(), nameless(provider)] {
            let stream = head + &ending(provider, calls_tools(provider));
            let (round, _) = read(provider, &stream);
            assert_eq!(
                round.stop,
                Err("服务返回的工具调用不完整。".into()),
                "{provider:?}"
            );
            assert_nothing_to_run(&round);
        }
    }
}

#[test]
fn oversized_streams_stop_with_or_without_line_breaks() {
    for line_break in ["\n", ""] {
        let mut parser = Parser::new(&plan(Provider::Deepseek));
        let part = format!(": {}{line_break}", "x".repeat(1024 * 1024));
        let mut buffer = Vec::new();
        let mut parts = 0;
        while !parser.finished {
            parts += 1;
            assert!(parts <= 17, "超过上限后仍在接收");
            buffer.extend_from_slice(part.as_bytes());
            parser.feed(&mut buffer, &mut |_: &str| {});
        }
        assert_eq!(
            parser.end(None).stop,
            Err("回复超过应用的长度上限，已停止接收。".into())
        );
    }
}
