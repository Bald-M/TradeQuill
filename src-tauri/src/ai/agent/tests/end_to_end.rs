//! 从提问到保存的完整过程：业务库、内置 Agent 和账本都是真的，只有模型换成本机的假服务。

use super::*;
use crate::{
    agents::{registry, store, AgentStatus},
    ai::{
        chat::{context, exchange::respond, ModelChoice, SendResult},
        ledger::attach_costs,
        save_settings,
        tests::MemoryStore,
        AiRuntime, AiSettings, SecretStore,
    },
    storage,
};
use amazon_ops::{
    candidates::{self, MetricInput, Provenance},
    conversations::Error,
    evidence::{self, NewEvidence},
    Actor,
};
use provenance::tests::{add_task, Platform};

const QUESTION: &str = "这款的到岸成本是多少？";
/// 附带候选时，模型只需要给出发货日。
const ESTIMATE: (&str, &str) = ("cost_estimate", r#"{"shipOn":"2026-05-01"}"#);

/// 会话附带平台里的候选。单价为每百万 token 输入 3 美元、输出 15 美元。
/// 假服务每次都报 123/42，合 0.000999 美元。
struct Desk {
    platform: Platform,
    runtime: AiRuntime,
    choice: ModelChoice,
    scope: (Option<String>, Option<String>),
    session: i64,
    _serial: tokio::sync::MutexGuard<'static, ()>,
}

struct Sent {
    result: Result<SendResult, Error>,
    events: Vec<Value>,
    requests: Vec<(String, Value)>,
}

impl Sent {
    /// 保存的回复和结束的原因。
    fn saved(self) -> (Value, String) {
        let result = self.result.unwrap();
        (json!(result.message), result.error.unwrap_or_default())
    }
}

impl Desk {
    fn new(provider: Provider) -> Self {
        let _serial = storage::TEST_DATA_GATE.blocking_lock();
        let platform = Platform::new();
        let dir = platform.dir.path();
        let model = "test-model".to_string();
        let settings = AiSettings {
            enabled: true,
            provider,
            model: model.clone(),
        };
        save_settings(dir, settings).unwrap();
        let price = PriceInput {
            provider,
            model: model.clone(),
            input: "3".into(),
            output: "15".into(),
            effective_from: "2020-01-01".into(),
        };
        save_price(dir, price).unwrap();
        let mut desk = Self {
            platform,
            runtime: AiRuntime::default(),
            choice: ModelChoice { provider, model },
            scope: (None, None),
            session: 0,
            _serial,
        };
        desk.start();
        desk
    }

    fn dir(&self) -> &Path {
        self.platform.dir.path()
    }

    /// 新建一个附带候选的会话。
    fn start(&mut self) {
        let session = chat::create_session(&self.platform.db, self.choice.clone());
        self.session = session.unwrap().id;
        let candidate = self.platform.candidate.clone();
        self.carry(true, Some(&candidate));
    }

    /// 更换附带的资料。
    fn carry(&mut self, task: bool, candidate: Option<&str>) {
        let task = task.then(|| self.platform.task.clone());
        let dir = self.platform.dir.path();
        let (runtime, db) = (&self.runtime, &mut self.platform.db);
        let saved =
            context::set(runtime, dir, db, self.session, task.as_deref(), candidate).unwrap();
        self.scope = (saved.task_id, saved.candidate_id);
    }

    fn send(&self, content: &str, replies: Vec<String>) -> Sent {
        self.exchange(Some(content), replies, |_| {}, |_| {})
    }

    fn regenerate(&self, replies: Vec<String>) -> Sent {
        self.exchange(None, replies, |_| {}, |_| {})
    }

    /// 模型依次给出 `replies`。`between` 在第一次检查之后、保存提问之前执行，
    /// 正是读取密钥的时候。
    fn exchange(
        &self,
        content: Option<&str>,
        replies: Vec<String>,
        between: fn(&Path),
        mut on_event: impl FnMut(&Value),
    ) -> Sent {
        let (url, server) = serve(replies, false);
        let endpoint = url.clone();
        let plan = move |dir: &Path, choice: ModelChoice| {
            between(dir);
            let keys = MemoryStore::default();
            keys.set(choice.provider.account(), KEY)?;
            let plan = chat::plan(dir, &keys, choice)?;
            Ok(TestPlan { endpoint, ..plan })
        };
        let mut events = Vec::new();
        let choice = chat::exchange::ReplyChoice {
            model: self.choice.clone(),
            task_id: self.scope.0.clone(),
            candidate_id: self.scope.1.clone(),
        };
        let result = block_on(respond(
            &self.runtime,
            self.dir().into(),
            plan,
            self.session,
            content.map(Into::into),
            choice,
            |event| {
                let event = json!(event);
                on_event(&event);
                events.push(event);
            },
        ));
        Sent {
            result,
            events,
            requests: received(&url, server),
        }
    }

    /// 重新打开会话看到的消息，含估算费用。
    fn messages(&self) -> Vec<Value> {
        let mut messages = chat::messages(&self.platform.db, self.session).unwrap();
        attach_costs(self.dir(), &mut messages).unwrap();
        messages.iter().map(|message| json!(message)).collect()
    }

    /// 全部审计，按发生的顺序，如 `cost_estimate ok`。
    fn audit(&self) -> Vec<String> {
        let rows = store::recent_audit(&store::open(self.dir()).unwrap(), 99).unwrap();
        let line = |row: &crate::agents::AuditRecord| {
            assert_eq!(row.agent_name.as_deref(), Some("内置 Agent"));
            let reason = row.reason.iter().map(|reason| format!(" {reason}"));
            format!(
                "{} {}{}",
                row.tool,
                row.result.as_str(),
                reason.collect::<String>()
            )
        };
        rows.iter().rev().map(line).collect()
    }

    /// 全部运营表的每一行，用来确认没有写入。
    fn ops_rows(&self) -> Vec<String> {
        let db = &self.platform.db;
        let mut tables = db
            .prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name GLOB 'ops_*'")
            .unwrap();
        let tables = tables.query_map([], |row| row.get::<_, String>(0)).unwrap();
        let mut rows = Vec::new();
        for table in tables.map(Result::unwrap) {
            let mut all = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = 0..all.column_count();
            let mut found = all.query([]).unwrap();
            while let Some(row) = found.next().unwrap() {
                let value = |column| row.get_ref_unwrap(column);
                let values: Vec<_> = columns.clone().map(value).collect();
                rows.push(format!("{table} {values:?}"));
            }
        }
        rows
    }
}

fn disable(dir: &Path) {
    let local = store::open(dir).unwrap();
    let agent = registry::builtin(&local).unwrap();
    store::set_status(&local, &agent.id, AgentStatus::Disabled).unwrap();
}

/// 普通对话的一条回复。OpenAI 此时走 Chat Completions，格式与 DeepSeek 相同。
fn plain(provider: Provider, text: &str) -> String {
    let stream = match provider {
        Provider::Openai => finished(Provider::Deepseek, text),
        _ => finished(provider, text),
    };
    http("200 OK", &stream)
}

#[test]
fn a_cost_question_gets_a_sourced_number_an_audit_row_and_the_total_cost() {
    for provider in Provider::ALL {
        let desk = Desk::new(provider);
        let personal = desk.platform.add_personal_records();
        let asks = one_call(provider, ESTIMATE.1) + &ending(provider, calls_tools(provider));
        let answers = finished(provider, "到岸成本 1.36 美元。");
        let replies = vec![http("200 OK", &asks), http("200 OK", &answers)];
        let Sent {
            result,
            events,
            requests,
        } = desk.send(QUESTION, replies);
        let result = json!(result.unwrap());

        // 出处是刚写入的那条计算记录。
        let read = |row: &rusqlite::Row<'_>| {
            let row = (row.get::<_, u32>(0)?, row.get(1)?, row.get(2)?);
            Ok::<(u32, String, String), _>(row)
        };
        let latest = "SELECT count(*),max(uid),max(kind) FROM ops_calculations";
        let (count, calculation, kind) = desk.platform.db.query_row(latest, [], read).unwrap();
        assert_eq!((count, kind.as_str()), (1, "cost.estimate"));

        // 与 `src/lib/chat.ts` 的 SendResult、ChatMessage、Citation 逐项一致。
        let message = &result["message"];
        let citation = &message["citations"][0];
        let content = "我来试算。\n\n到岸成本 1.36 美元。";
        assert_eq!(
            result,
            json!({ "error": null, "message": {
                "id": message["id"], "sessionId": desk.session, "role": "assistant",
                "content": content, "status": "complete", "provider": provider,
                "model": "test-model", "reportedModel": "reported-model",
                "inputTokens": 246, "outputTokens": 84,
                "citations": [{
                    "start": 12, "end": 19, "text": "1.36 美元", "state": "sourced",
                    "source": { "kind": "calculation", "id": calculation },
                    "tool": "cost_estimate", "at": citation["at"],
                    "value": "1.3571428571428571428571428571", "unit": "USD",
                    "path": "output.rows[0].offPeak.landed.amount",
                    "place": "B0TEST0001 · 淡季 · 到岸成本 · 渠道 air", "others": [],
                }],
                "tools": [{ "tool": "cost_estimate", "ok": true, "errorCode": null }],
                "createdAt": message["createdAt"],
            } }),
            "{provider:?}"
        );
        assert!(citation["at"].as_str().unwrap().ends_with('Z'));
        let utf16: Vec<u16> = content.encode_utf16().collect();
        assert_eq!(String::from_utf16(&utf16[12..19]).unwrap(), "1.36 美元");

        // 事件拼起来就是保存的正文。
        assert_eq!(
            events,
            [
                json!({ "kind": "text", "text": "我来试算。" }),
                json!({ "kind": "tool", "name": "cost_estimate", "state": "running" }),
                json!({ "kind": "tool", "name": "cost_estimate", "state": "done" }),
                json!({ "kind": "text", "text": "\n\n到岸成本 1.36 美元。" }),
            ]
        );

        // 重新打开会话，内容一样，费用是两次请求的合计。
        let mut stored = message.clone();
        stored["costUsd"] = json!("0.001998");
        let messages = desk.messages();
        assert_eq!(messages[1..], [stored], "{provider:?}");
        assert_eq!(messages[0]["content"], QUESTION);
        assert_eq!(
            (&messages[0]["citations"], &messages[0]["tools"]),
            (&json!([]), &json!([]))
        );
        assert_eq!(ledger_rows(desk.dir()), ["chat settled 123/42"; 2]);
        assert_eq!(desk.audit(), ["cost_estimate ok"]);

        assert_eq!(requests.len(), 2);
        for (path, body) in requests {
            assert!(path.ends_with(protocol::path(provider)), "{path}");
            let body = body.to_string();
            assert!(body.contains(QUESTION) && body.contains("B0TEST0001"));
            for private in personal {
                assert!(!body.contains(private), "{provider:?} {private}");
            }
        }
    }
}

#[test]
fn later_replies_may_repeat_a_platform_number_but_not_one_from_the_reply_they_replace() {
    let mut desk = Desk::new(Provider::Deepseek);
    let estimated = || vec![round("", &[ESTIMATE]), round("1.36 美元。", &[])];
    let repeated = || vec![round("还是 1.36 美元。", &[])];
    let (first, _) = desk.send(QUESTION, estimated()).saved();
    let source = &first["citations"][0]["source"];
    assert_eq!(source["kind"], "calculation");

    // 同一任务的另一个候选不能沿用原候选的成本。
    let sibling = desk
        .platform
        .add_candidate(&desk.platform.task.clone(), "B0TEST0002", "15");
    desk.carry(true, Some(&sibling));
    let (other, _) = desk.send("再说一遍", repeated()).saved();
    assert_eq!(other["citations"][0]["state"], "unverified");

    // 改为附带整个任务，之前的数字仍有出处。
    desk.carry(true, None);
    let (second, _) = desk.send("再说一遍", repeated()).saved();
    assert_eq!(&second["citations"][0]["source"], source);
    assert_eq!(second["tools"], json!([]));

    // 超出历史窗口的记录没有随本轮问题发给模型，不能再用来核对。
    for _ in 0..3 {
        desk.send(&"问".repeat(20_000), vec![round("好", &[])])
            .saved();
    }
    let (forgotten, _) = desk.send("再说一遍", repeated()).saved();
    assert_eq!(forgotten["citations"][0]["state"], "unverified");

    // 数字只在被替换的那条回复里有过出处，模型这次也没有查，就是未核实。
    desk.start();
    let (replaced, _) = desk.send(QUESTION, estimated()).saved();
    assert_eq!(replaced["citations"][0]["state"], "sourced");
    let (again, _) = desk.regenerate(repeated()).saved();
    assert_eq!(again["citations"][0]["state"], "unverified");
    assert_eq!(again["tools"], json!([]));
    let messages = desk.messages();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1]["id"], again["id"]);
    // 费用只算新回复自己的一次请求。
    assert_eq!(messages[1]["costUsd"], "0.000999");
}

/// 列表和批量详情的原文里还有别的商品，用户只选了一个候选，就不能跟着发出去。
#[test]
fn originals_that_cover_other_products_are_not_sent_for_one_candidate() {
    let mut desk = Desk::new(Provider::Deepseek);
    let task = desk.platform.task.clone();
    let candidate = desk.platform.candidate.clone();
    let sibling = desk.platform.add_candidate(&task, "B0TEST0002", "15");
    let db = &mut desk.platform.db;
    let mut record = |tool: &str, arguments: Value, items: Value| {
        let input = NewEvidence {
            task_id: Some(task.clone()),
            source: "sellersprite".into(),
            tool: tool.into(),
            arguments,
            response: json!({ "items": items }).to_string(),
            device: "fixture".into(),
            quota_used: 0,
        };
        evidence::record(db, &Actor::Platform, input).unwrap()
    };
    let this = json!({ "asin": "B0TEST0001", "title": "合成样品", "price": "12.39" });
    let other = json!({ "asin": "B0TEST0002", "title": "SAMPLE-OTHER", "price": "31.97" });
    let both = json!([this, other]);
    let list = json!({ "marketplace": "US", "categoryId": "100:200:300" });
    let list = record("asin_list", list, both.clone());
    let batch = json!({ "marketplace": "US", "asins": ["B0TEST0001", "B0TEST0002"] });
    let batch = record("asin_detail", batch, both);
    let single = json!({ "marketplace": "US", "asins": ["B0TEST0001"] });
    let rated = json!([{ "asin": "B0TEST0001", "title": "SAMPLE-THIS", "rating": "4.37" }]);
    let single = record("asin_detail", single, rated);
    // 两个候选的售价都取自同一份列表。
    for (candidate_id, value) in [(&candidate, "12.39"), (&sibling, "31.97")] {
        let input = MetricInput {
            candidate_id: candidate_id.clone(),
            name: "price".into(),
            value: value.parse().unwrap(),
            unit: "USD".into(),
            provenance: Provenance::Evidence(list.clone()),
        };
        candidates::set_metric(&mut desk.platform.db, &Actor::Platform, input).unwrap();
    }

    let query = [("data_query", r#"{"kind":"evidence"}"#)];
    let answer = "评分 4.37，另一款卖 31.97 美元。";
    let sent = desk.send(QUESTION, vec![round("", &query), round(answer, &[])]);
    let request = sent.requests[1].1.to_string();
    for hidden in ["B0TEST0002", "SAMPLE-OTHER", "31.97", &sibling] {
        assert!(!request.contains(hidden), "{hidden}");
    }
    // 单独查这个商品的原文和它的 1688 报价照常提供，其余只有编号和出处。
    for shown in ["SAMPLE-THIS", "4.37", "offer/123.html", &list, &batch] {
        assert!(request.contains(shown), "{shown}");
    }
    let (saved, error) = sent.saved();
    assert_eq!(error, "");
    let cited = &saved["citations"];
    assert_eq!(
        cited[0]["source"],
        json!({ "kind": "evidence", "id": single })
    );
    assert_eq!(
        (&cited[1]["text"], &cited[1]["state"]),
        (&json!("31.97 美元"), &json!("unverified"))
    );
}

#[test]
fn calls_outside_the_attached_candidate_are_refused_and_change_nothing() {
    let mut desk = Desk::new(Provider::Deepseek);
    let other = add_task(&mut desk.platform.db, "category", "100:200:300");
    let stranger = desk.platform.add_candidate(&other, "B0TEST0009", "98.76");
    let calls = [
        (
            "data_query",
            json!({ "kind": "metrics", "scope": { "taskId": other } }),
        ),
        (
            "cost_estimate",
            json!({ "candidateId": stranger, "shipOn": "2026-05-01" }),
        ),
        (
            "metrics_summary",
            json!({ "metric": "price", "scope": { "category": "100:200:300" } }),
        ),
        (
            "candidates_submit",
            json!({ "taskId": desk.platform.task, "leaseId": "l1", "items": [] }),
        ),
        ("task_claim", json!({ "taskId": desk.platform.task })),
        ("source_query", json!({ "tool": "asin_detail" })),
    ];
    let calls = calls.map(|(name, arguments)| (name, arguments.to_string()));
    let calls = calls.each_ref().map(|(name, text)| (*name, text.as_str()));
    let before = desk.ops_rows();
    let sent = desk.send(
        "对比一下别的任务",
        vec![round("", &calls), round("看不到。", &[])],
    );

    assert_eq!(desk.ops_rows(), before);
    let returned = sent.requests[1].1.to_string();
    for private in ["98.76", "B0TEST0009"] {
        assert!(!returned.contains(private), "{private}");
    }
    let (reply, error) = sent.saved();
    assert_eq!(
        (reply["content"].as_str(), error.as_str()),
        (Some("看不到。"), "")
    );
    let denied = |tool: &str, code: &str| json!({ "tool": tool, "ok": false, "errorCode": code });
    assert_eq!(
        reply["tools"],
        json!([
            denied("data_query", "scope_denied"),
            denied("cost_estimate", "scope_denied"),
            denied("metrics_summary", "scope_denied"),
            denied("candidates_submit", "permission_denied"),
            denied("task_claim", "permission_denied"),
            denied("source_query", "permission_denied"),
        ])
    );
    let audit = desk.audit();
    assert_eq!(audit.len(), 6);
    assert!(
        audit.iter().all(|row| row.contains(" denied ")),
        "{audit:?}"
    );
}

#[test]
fn a_chat_without_attached_data_sends_the_same_request_as_before() {
    for provider in Provider::ALL {
        let mut desk = Desk::new(provider);
        let asks = one_call(provider, ESTIMATE.1) + &ending(provider, calls_tools(provider));
        let answers = finished(provider, "到岸成本 1.36 美元。");
        let replies = vec![http("200 OK", &asks), http("200 OK", &answers)];
        desk.send(QUESTION, replies).saved();
        // 移除资料后是普通对话，内置 Agent 停用也不影响。
        disable(desk.dir());
        desk.carry(false, None);
        let text = "还是 1.36 美元。";
        let sent = desk.send("再说一遍", vec![plain(provider, text)]);

        let turn = |role: &str, content: &str| json!({ "role": role, "content": content });
        let messages = json!([
            turn("user", QUESTION),
            turn("assistant", "我来试算。\n\n到岸成本 1.36 美元。"),
            turn("user", "再说一遍"),
        ]);
        let (path, body) = match provider {
            Provider::Anthropic => (
                "/v1/messages",
                json!({ "model": "test-model", "max_tokens": 8192, "stream": true,
                    "messages": messages }),
            ),
            Provider::Openai => (
                "/v1/chat/completions",
                json!({ "model": "test-model", "max_completion_tokens": 8192, "stream": true,
                    "stream_options": { "include_usage": true }, "messages": messages }),
            ),
            Provider::Deepseek => (
                "/v1/chat/completions",
                json!({ "model": "test-model", "max_tokens": 8192, "stream": true,
                    "stream_options": { "include_usage": true }, "messages": messages }),
            ),
        };
        let [(sent_to, sent_body)] = sent.requests.as_slice() else {
            panic!("{:?}", sent.requests);
        };
        assert!(sent_to.ends_with(path), "{sent_to}");
        assert_eq!(sent_body, &body, "{provider:?}");
        assert_eq!(sent.events, [json!({ "kind": "text", "text": text })]);

        // 之前的回复查过这个数，普通对话也不标注。
        let (reply, error) = sent.saved();
        assert_eq!(
            (reply["content"].as_str(), error.as_str()),
            (Some(text), "")
        );
        assert_eq!(
            (&reply["citations"], &reply["tools"]),
            (&json!([]), &json!([]))
        );
        assert_eq!(desk.messages()[3]["costUsd"], "0.000999");
        assert_eq!(desk.audit(), ["cost_estimate ok"]);
    }
}

#[test]
fn what_arrived_is_saved_and_checked_however_the_reply_ends() {
    // 第一轮只调用工具、没有文字时，工具记录和费用同样保存。
    for started in ["先试算，大约 2.75 美元。", ""] {
        ends_however(started);
    }
}

fn ends_however(started: &str) {
    type Hook = fn(&Desk, &Value);
    let stop: Hook = |desk, event| {
        if event["state"] == "running" {
            assert!(desk.runtime.cancel());
        }
    };
    let disabled: Hook = |desk, event| {
        if event["state"] == "done" {
            disable(desk.dir());
        }
    };
    let asks = || round(started, &[ESTIMATE]);
    let rules = || round("", &[("rules_get", "{}")]);
    let failed = http(
        "500 Internal Server Error",
        r#"{"error":{"message":"SAMPLE"}}"#,
    );
    let limited = http("429 Too Many Requests", r#"{"error":{"message":"SAMPLE"}}"#);
    let ok = ("cost_estimate", None);
    for (replies, hook, error, status, tools, cost) in [
        // 用量未知的那次请求让合计也未知。
        (
            vec![asks(), failed],
            None,
            "SAMPLE",
            "interrupted",
            vec![ok],
            None,
        ),
        // 处理前就被拒绝的那次不计入，合计只算第一次。
        (
            vec![asks(), limited],
            None,
            "SAMPLE",
            "interrupted",
            vec![ok],
            Some("0.000999"),
        ),
        (
            vec![asks()],
            Some(stop),
            "已停止生成",
            "interrupted",
            vec![ok],
            Some("0.000999"),
        ),
        (
            vec![asks(), rules()],
            Some(disabled),
            "请在「Agent 与数据源」中启用",
            "interrupted",
            vec![ok, ("rules_get", Some("AGENT_DISABLED"))],
            Some("0.001998"),
        ),
        (
            [vec![asks()], vec![rules(); 7]].concat(),
            None,
            "工具调用上限",
            "truncated",
            [vec![ok], vec![("rules_get", None); 6]].concat(),
            Some("0.007992"),
        ),
    ] {
        let desk = Desk::new(Provider::Deepseek);
        let expected = replies.len();
        let sent = desk.exchange(
            Some(QUESTION),
            replies,
            |_| {},
            |event| {
                if let Some(hook) = hook {
                    hook(&desk, event);
                }
            },
        );
        assert_eq!(sent.requests.len(), expected, "{error}");
        let (reply, shown) = sent.saved();
        assert!(shown.contains(error), "{shown}");
        assert_eq!(reply["content"], started, "{error}");
        if started.is_empty() {
            assert_eq!(reply["status"], "interrupted", "{error}");
            assert_eq!(reply["citations"], json!([]));
        } else {
            assert_eq!(reply["status"], status, "{error}");
            let citation = &reply["citations"][0];
            assert_eq!(
                (citation["text"].as_str(), citation["state"].as_str()),
                (Some("2.75 美元"), Some("unverified"))
            );
        }
        let tools = tools
            .iter()
            .map(|(tool, code)| json!({ "tool": tool, "ok": code.is_none(), "errorCode": code }));
        assert_eq!(reply["tools"], tools.collect::<Value>(), "{error}");
        let stored = desk.messages();
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[1]["id"], reply["id"]);
        assert_eq!(reply["inputTokens"].is_null(), cost.is_none(), "{error}");
        let cost = cost.map(Value::from);
        assert_eq!(stored[1].get("costUsd"), cost.as_ref(), "{error}");
        assert!(!desk.runtime.is_running());
    }
}

#[test]
fn a_second_round_over_the_cap_is_not_sent_and_the_first_is_kept() {
    let mut desk = Desk::new(Provider::Deepseek);
    let asks = round("先试算。", &[ESTIMATE]);
    desk.send(QUESTION, vec![asks, round("好。", &[])]).saved();
    let first = "SELECT estimated_micros FROM model_requests ORDER BY id LIMIT 1";
    let local = store::open(desk.dir()).unwrap();
    let first: u32 = local.query_row(first, [], |row| row.get(0)).unwrap();
    for (settled, text) in [(2, "先试算。"), (3, "")] {
        // 上限正好够再问一次同样的问题。第一轮结算后剩下的，不够带着工具结果的第二轮。
        let policy = Policy {
            monthly_cap: Some(format!("0.{:06}", settled * 999 + first)),
            revision: settled - 1,
        };
        save_policy(desk.dir(), policy).unwrap();
        desk.start();
        let sent = desk.send(QUESTION, vec![round(text, &[ESTIMATE])]);

        assert_eq!(sent.requests.len(), 1);
        let (reply, error) = sent.saved();
        assert!(error.contains("每月上限只剩"), "{error}");
        assert!(error.ends_with("已停在这里，后续请求没有发送。"), "{error}");
        assert_eq!(reply["content"], text);
        assert_eq!(reply["status"], "interrupted");
        let tool = json!({ "tool": "cost_estimate", "ok": true, "errorCode": null });
        assert_eq!(reply["tools"], json!([tool]));
        assert_eq!(desk.messages()[1]["costUsd"], "0.000999");
        let rows = vec!["chat settled 123/42"; settled as usize + 1];
        assert_eq!(ledger_rows(desk.dir()), rows);
    }
}

/// 只留下工具记录的回复没有内容可发，前后两次提问合成一条，三家的请求都合法。
#[test]
fn a_reply_without_text_is_left_out_of_the_next_request() {
    for provider in Provider::ALL {
        let desk = Desk::new(provider);
        let silent = one_call(provider, ESTIMATE.1).replace("我来试算。", "");
        let asks = http(
            "200 OK",
            &(silent + &ending(provider, calls_tools(provider))),
        );
        let failed = http("500 Internal Server Error", "{}");
        let (reply, error) = desk.send(QUESTION, vec![asks, failed]).saved();
        assert_eq!((&reply["content"], error.is_empty()), (&json!(""), false));

        let text = http("200 OK", &finished(provider, "好。"));
        let sent = desk.send("再试一次", vec![text]);
        let body = &sent.requests[0].1;
        let messages = body.get("messages").or(body.get("input")).unwrap();
        let mut messages = messages.as_array().unwrap().clone();
        // 规则说明在 OpenAI 里的角色是 developer。
        messages.retain(|message| message["role"] != "system" && message["role"] != "developer");
        assert_eq!(messages.len(), 1, "{provider:?} {messages:?}");
        assert_eq!(messages[0]["role"], "user");
        let both = json!(format!("{QUESTION}\n\n再试一次")).to_string();
        assert!(messages[0].to_string().contains(&both), "{messages:?}");

        // 重新生成又没有正文时，留着原来的回复。
        let (latest, _) = sent.saved();
        let failed = http("500 Internal Server Error", "{}");
        let silent = one_call(provider, ESTIMATE.1).replace("我来试算。", "");
        let asks = http(
            "200 OK",
            &(silent + &ending(provider, calls_tools(provider))),
        );
        assert_eq!(desk.regenerate(vec![asks, failed]).saved().0, Value::Null);
        assert_eq!(desk.messages().last().unwrap()["id"], latest["id"]);
    }
}

#[test]
fn a_refusal_suggests_removing_the_material_only_where_it_helps() {
    // 附带资料时只算输出就要预留 0.24 美元，普通对话是 0.12288 美元。
    for (cap, fits, advice) in [
        (
            "0.2",
            true,
            "附带资料的对话要预留更多，可以调高上限，或移除附带的资料后发送。",
        ),
        ("0.12", false, "请在设置页核对用量或调高上限。"),
    ] {
        let mut desk = Desk::new(Provider::Deepseek);
        let policy = Policy {
            monthly_cap: Some(cap.into()),
            revision: 1,
        };
        save_policy(desk.dir(), policy).unwrap();
        let sent = desk.send(QUESTION, Vec::new());
        assert!(sent.requests.is_empty());
        let (_, error) = sent.saved();
        let expected = format!("每月上限只剩 ${cap}。{advice}未发送任何请求。");
        assert!(error.ends_with(&expected), "{error}");

        // 照提示移除资料后，同样的额度能发出；没有这样提示时确实发不出。
        desk.carry(false, None);
        let replies = Vec::from_iter(fits.then(|| plain(Provider::Deepseek, "好。")));
        let sent = desk.send(QUESTION, replies);
        assert_eq!(sent.requests.len(), usize::from(fits));
        assert_eq!(sent.saved().1.is_empty(), fits);
    }
}

#[test]
fn nothing_is_stored_or_sent_while_the_attached_data_cannot_be_used() {
    let gone = |dir: &Path| {
        let db = storage::open(dir.into()).unwrap();
        db.execute("UPDATE ops_candidates SET deleted=1", [])
            .unwrap();
    };
    let unreadable = |dir: &Path| {
        let local = store::open(dir).unwrap();
        local.pragma_update(None, "user_version", 99).unwrap();
    };
    type Spoil = fn(&Path);
    for (spoil, code) in [
        (gone as Spoil, "CONTEXT_NOT_FOUND"),
        (disable, "AGENT_DISABLED"),
        (unreadable, "AGENT_UNAVAILABLE"),
    ] {
        // 一次在发送前就不可用，一次在读取密钥期间才不可用。
        for late in [false, true] {
            let desk = Desk::new(Provider::Deepseek);
            let (reply, _) = desk.send(QUESTION, vec![round("好。", &[])]).saved();
            let between = if late {
                spoil
            } else {
                spoil(desk.dir());
                |_: &Path| panic!("不该读取密钥")
            };
            for content in [Some("再问一次"), None] {
                let sent = desk.exchange(content, Vec::new(), between, |_| {});
                let error = sent.result.unwrap_err();
                assert_eq!(error.code, code, "{late} {content:?}");
                assert!(error.message.ends_with('。'), "{}", error.message);
                assert!(sent.requests.is_empty() && sent.events.is_empty());
                assert!(!desk.runtime.is_running());
            }
            let stored = chat::messages(&desk.platform.db, desk.session).unwrap();
            assert_eq!(stored.len(), 2, "{code}");
            assert_eq!(json!(stored[1]), reply);
        }
    }
}

#[test]
fn a_wider_scope_than_the_one_in_the_composer_cannot_be_sent() {
    for content in [Some("仅看这个候选"), None] {
        let desk = Desk::new(Provider::Deepseek);
        desk.send(QUESTION, vec![round("好。", &[])]).saved();
        let before = desk.messages();
        let sent = desk.exchange(
            content,
            Vec::new(),
            |dir| {
                let db = storage::open(dir.into()).unwrap();
                db.execute("UPDATE chat_sessions SET candidate_id = NULL", [])
                    .unwrap();
            },
            |_| {},
        );
        assert_eq!(sent.result.unwrap_err().code, "CHAT_CONTEXT_CHANGED");
        assert!(sent.requests.is_empty());
        assert_eq!(desk.messages(), before);
    }
}

/// 加载同一会话的副本，连创建时间都相同。
fn load_copy(dir: &Path) {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("copy.sqlite3");
    let db = storage::open(dir.into()).unwrap();
    db.execute("VACUUM INTO ?1", [file.to_str().unwrap()])
        .unwrap();
    drop(db);
    storage::import_database(dir.into(), &file).unwrap();
}

#[test]
fn replacing_the_workspace_during_key_lookup_does_not_save_the_question() {
    let mut desk = Desk::new(Provider::Deepseek);
    desk.platform.db = rusqlite::Connection::open_in_memory().unwrap();
    let sent = desk.exchange(Some(QUESTION), Vec::new(), load_copy, |_| {});
    assert_eq!(sent.result.unwrap_err().code, "CHAT_WORKSPACE_CHANGED");
    assert!(sent.requests.is_empty());
    desk.platform.db = storage::open(desk.dir().into()).unwrap();
    assert!(desk.messages().is_empty());
}

#[test]
fn replacing_the_workspace_in_another_process_invalidates_the_pending_request() {
    const CHILD: &str = "TQ_CHAT_RESTORE_TEST";
    if let Some(dir) = std::env::var_os(CHILD) {
        let dir = Path::new(&dir);
        assert!(dir.join("chat-restore-test").is_file());
        load_copy(dir);
        return;
    }
    let mut desk = Desk::new(Provider::Deepseek);
    desk.platform.db = rusqlite::Connection::open_in_memory().unwrap();
    let replace = |dir: &Path| {
        std::fs::write(dir.join("chat-restore-test"), []).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("replacing_the_workspace_in_another_process_invalidates_the_pending_request")
            .env(CHILD, dir)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stdout)
        );
    };
    let sent = desk.exchange(Some(QUESTION), Vec::new(), replace, |_| {});
    assert_eq!(sent.result.unwrap_err().code, "CHAT_WORKSPACE_CHANGED");
    assert!(sent.requests.is_empty());
    desk.platform.db = storage::open(desk.dir().into()).unwrap();
    assert!(desk.messages().is_empty());
}

#[test]
fn replacing_the_workspace_while_streaming_keeps_the_original_reply() {
    let mut desk = Desk::new(Provider::Deepseek);
    desk.send(QUESTION, vec![round("原回复", &[])]).saved();
    let before = desk.messages();
    desk.platform.db = rusqlite::Connection::open_in_memory().unwrap();
    let mut loaded = false;
    let sent = desk.exchange(
        None,
        vec![round("旧请求的迟到回复", &[])],
        |_| {},
        |event| {
            if !loaded && event["kind"] == "text" {
                load_copy(desk.dir());
                loaded = true;
            }
        },
    );
    assert!(loaded);
    assert_eq!(sent.result.unwrap_err().code, "CHAT_WORKSPACE_CHANGED");
    desk.platform.db = storage::open(desk.dir().into()).unwrap();
    assert_eq!(desk.messages(), before);
}

#[test]
fn replacing_the_workspace_after_a_tool_prevents_the_next_paid_request() {
    let mut desk = Desk::new(Provider::Deepseek);
    desk.platform.db = rusqlite::Connection::open_in_memory().unwrap();
    let sent = desk.exchange(
        Some(QUESTION),
        vec![round("", &[ESTIMATE]), round("不应该发送", &[])],
        |_| {},
        |event| {
            if event["state"] == "done" {
                load_copy(desk.dir());
            }
        },
    );
    assert_eq!(sent.result.unwrap_err().code, "CHAT_WORKSPACE_CHANGED");
    assert_eq!(sent.requests.len(), 1);
}

#[test]
fn a_tool_waiting_to_run_must_not_read_the_replacement_workspace() {
    let mut desk = Desk::new(Provider::Deepseek);
    desk.platform.db = rusqlite::Connection::open_in_memory().unwrap();
    let sent = desk.exchange(
        Some(QUESTION),
        vec![round("", &[ESTIMATE])],
        |_| {},
        |event| {
            if event["state"] == "running" {
                load_copy(desk.dir());
            }
        },
    );
    assert_eq!(sent.result.unwrap_err().code, "CHAT_WORKSPACE_CHANGED");
    assert_eq!(desk.audit(), ["cost_estimate error workspace_changed"]);
    let db = storage::open(desk.dir().into()).unwrap();
    let count: i64 = db
        .query_row("SELECT count(*) FROM ops_calculations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn stopping_while_the_attached_data_is_checked_sends_nothing() {
    // 与普通对话在准备期间停止一样：提问已保存，没有发送，可以重试。
    for attached in [true, false] {
        let mut desk = Desk::new(Provider::Deepseek);
        if !attached {
            desk.carry(false, None);
        }
        let lock = storage::open(desk.dir().into()).unwrap();
        lock.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let (dir, runtime) = (desk.dir().to_owned(), &desk.runtime);
        let (stopped, sent) = thread::scope(|scope| {
            let stop = scope.spawn(move || {
                // 检查还在等数据库。
                let limit = std::time::Instant::now() + Duration::from_secs(2);
                while !runtime.is_running() && std::time::Instant::now() < limit {
                    thread::sleep(Duration::from_millis(5));
                }
                let stopped = runtime.cancel();
                lock.execute_batch("ROLLBACK").unwrap();
                stopped
            });
            let sent = desk.send(QUESTION, Vec::new());
            (stop.join().unwrap(), sent)
        });
        assert!(stopped, "{attached}");
        assert!(sent.requests.is_empty() && sent.events.is_empty());
        assert_eq!(sent.saved(), (Value::Null, STOPPED.into()), "{attached}");
        let messages = desk.messages();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["content"], QUESTION);
        assert_eq!(ledger_rows(&dir), ["chat released -/-"]);
    }
}

#[test]
fn other_reasons_not_to_send_keep_their_text_under_one_code() {
    let mut desk = Desk::new(Provider::Deepseek);
    let refused = |desk: &Desk, content: Option<&str>| {
        let sent = desk.exchange(content, Vec::new(), |_| {}, |_| {});
        assert!(sent.requests.is_empty() && sent.events.is_empty());
        sent.result.unwrap_err()
    };
    let error = refused(&desk, Some(" \n"));
    let shown = (error.code, error.message.as_str());
    assert_eq!(shown, ("CHAT_REQUEST_FAILED", "请输入消息内容。"));
    let error = refused(&desk, None);
    let shown = (error.code, error.message.as_str());
    assert_eq!(shown, ("CHAT_REQUEST_FAILED", "没有等待回复的消息。"));

    // 正在生成另一条回复时不保存，也不打断它。
    let (run, mut cancelled) = desk.runtime.begin().unwrap();
    let error = refused(&desk, Some(QUESTION));
    assert_eq!(error.code, "CHAT_REQUEST_FAILED");
    assert!(error.message.contains("已有模型请求"), "{}", error.message);
    assert!(desk.runtime.is_running() && cancelled.try_recv().is_err());
    desk.runtime.finish(run);

    let settings = AiSettings {
        enabled: false,
        provider: Provider::Deepseek,
        model: "test-model".into(),
    };
    save_settings(desk.dir(), settings).unwrap();
    let error = refused(&desk, Some(QUESTION));
    assert_eq!(error.code, "CHAT_REQUEST_FAILED");
    assert!(error.message.contains("AI 服务未启用"), "{}", error.message);
    assert!(desk.messages().is_empty());

    desk.session = 999;
    assert_eq!(
        refused(&desk, Some(QUESTION)).code,
        "CHAT_SESSION_NOT_FOUND"
    );
}
