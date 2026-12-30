use super::*;
use crate::{
    ai::{
        chat::{self, ModelChoice, Turn},
        generation, load_settings, plan_test, run_test, save_settings, set_credential,
        tests::{http, serve_once, MemoryStore},
        AiRuntime, TestPlan,
    },
    catalog::answers::GenerationContext,
    storage::{backup, restore},
};
use chrono::{NaiveDateTime, TimeDelta, TimeZone};
use serde_json::json;
use std::{
    io::{ErrorKind, Read, Write},
    net::TcpListener,
    sync::{mpsc, Barrier},
    thread,
    time::{Duration, Instant},
};
use tauri::async_runtime::block_on;

const MODEL: &str = "sample-chat";

/// 临时数据目录。业务库的读写门全进程共用，这些测试要逐个运行。
struct Device {
    dir: tempfile::TempDir,
    _serial: tokio::sync::MutexGuard<'static, ()>,
}

impl Device {
    fn new() -> Self {
        let _serial = storage::TEST_DATA_GATE.blocking_lock();
        Self {
            dir: tempfile::tempdir().unwrap(),
            _serial,
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn price(&self, input: &str, output: &str, from: &str) -> Vec<PriceView> {
        let input = PriceInput {
            provider: Provider::Deepseek,
            model: MODEL.into(),
            input: input.into(),
            output: output.into(),
            effective_from: from.into(),
        };
        save_price(self.path(), input).unwrap().prices
    }

    fn cap<'a>(&self, cap: impl Into<Option<&'a str>>) {
        let policy = Policy {
            monthly_cap: cap.into().map(Into::into),
            revision: usage(self.path()).unwrap().policy.revision,
        };
        save_policy(self.path(), policy).unwrap();
    }

    /// 每行一次请求：用途 状态 预留 结算 输入/输出，没有的值写 `-`。
    fn rows(&self) -> Vec<String> {
        open(self.path())
            .unwrap()
            .prepare(
                "SELECT printf('%s %s %s %s %s/%s',purpose,status,ifnull(estimated_micros,'-'),
                    ifnull(charged_micros,'-'),ifnull(input_tokens,'-'),ifnull(output_tokens,'-'))
                 FROM model_requests ORDER BY id",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    /// 取消后的记账在后台完成。
    fn wait_for(&self, rows: &[&str]) {
        let started = Instant::now();
        while self.rows() != rows && started.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(self.rows(), rows);
    }

    /// 启用 AI 并保存合成密钥。
    fn enable(&self) -> MemoryStore {
        let settings = AiSettings {
            enabled: true,
            provider: Provider::Deepseek,
            model: MODEL.into(),
        };
        save_settings(self.path(), settings).unwrap();
        let store = MemoryStore::default();
        set_credential(&store, Provider::Deepseek, "sk-synthetic").unwrap();
        store
    }
}

fn choice() -> ModelChoice {
    ModelChoice {
        provider: Provider::Deepseek,
        model: MODEL.into(),
    }
}

/// 改为访问本机的假服务器，其余保持正式计划的内容。
fn to(url: &str, plan: std::result::Result<TestPlan, String>) -> TestPlan {
    TestPlan {
        endpoint: url.into(),
        ..plan.unwrap()
    }
}

fn turns() -> Vec<Turn> {
    vec![Turn {
        role: "user",
        content: "hello".into(),
    }]
}

fn context() -> GenerationContext {
    GenerationContext {
        question: "SAMPLE-1".into(),
        citations: vec![],
    }
}

/// 连接测试、内容生成和对话依次各发一次，都应失败，返回各自的错误。
fn fail_each(device: &Device, store: &MemoryStore, url: impl Fn() -> String) -> [String; 3] {
    let runtime = AiRuntime::default();
    let plan = to(&url(), plan_test(device.path(), store));
    let test = block_on(run_test(&runtime, async { Ok(plan) })).unwrap_err();
    let settings = load_settings(device.path()).unwrap();
    let plan = to(&url(), generation::plan(device.path(), store, &settings));
    let generated =
        block_on(generation::run(&runtime, async { Ok((plan, context())) })).unwrap_err();
    let plan = to(&url(), chat::plan(device.path(), store, choice()));
    let (outcome, ()) = block_on(chat::run(
        &runtime,
        async { Ok((plan, turns(), ())) },
        |_| {},
    ))
    .unwrap();
    assert!(outcome.reply.is_none());
    [test, generated, outcome.error.unwrap()]
}

/// 只监听、不应答，用来确认有没有连接进来。
fn silent() -> (String, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    (format!("http://127.0.0.1:{port}/v1"), listener)
}

fn untouched(listener: &TcpListener) -> bool {
    listener
        .accept()
        .is_err_and(|error| error.kind() == ErrorKind::WouldBlock)
}

fn reply(input: u64, output: u64) -> String {
    http(
        "200 OK",
        &json!({"model":"served","choices":[],
            "usage":{"prompt_tokens":input,"completion_tokens":output}})
        .to_string(),
    )
}

fn stream(input: u64, output: u64) -> String {
    let body = format!(
        "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        json!({"choices":[{"delta":{"content":"Hi"},"finish_reason":"stop"}]}),
        json!({"choices":[],"usage":{"prompt_tokens":input,"completion_tokens":output}}),
    );
    http("200 OK", &body)
}

/// 本机时区的时刻。
fn at(text: &str) -> DateTime<Utc> {
    let local: NaiveDateTime = text.parse().unwrap();
    Local.from_local_datetime(&local).unwrap().to_utc()
}

fn request(body_bytes: u64, max_output: u64) -> Request {
    Request {
        purpose: Purpose::Chat,
        provider: Provider::Deepseek,
        model: MODEL.into(),
        body_bytes,
        max_output,
    }
}

fn reported(input: impl Into<Option<u64>>, output: impl Into<Option<u64>>) -> Reported {
    Reported {
        model: None,
        input: input.into(),
        output: output.into(),
    }
}

#[test]
fn each_request_keeps_the_price_it_was_reserved_with() {
    let device = Device::new();
    let first = device.price("3", "15.5", "2026-12-01").remove(0);
    device.price("4", "16", "2026-12-20");
    let before = reserve(device.path(), &request(100, 10), at("2026-12-19T12:00:00")).unwrap();
    let after = reserve(device.path(), &request(100, 10), at("2026-12-20T12:00:00")).unwrap();
    assert_eq!(
        device.rows(),
        ["chat pending 455 - -/-", "chat pending 560 - -/-"]
    );

    // 等待回复时改了单价，这两次仍按各自预留时的单价结算；137.5 微美元进位。
    device.price("30", "150", "2026-12-01");
    before.settle(&reported(20, 5)).unwrap();
    after.settle(&reported(20, 5)).unwrap();
    assert_eq!(
        device.rows(),
        ["chat settled 455 138 20/5", "chat settled 560 160 20/5"]
    );
    let db = open(device.path()).unwrap();
    let copied: (String, String, String, u32) = db
        .query_row(
            "SELECT input_price,output_price,price_uid,price_version FROM model_requests WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(copied, ("3".into(), "15.5".into(), first.id, 2));
    let december = summary(&db, "2026-12-31".parse().unwrap(), vec![]).unwrap();
    assert_eq!(december.used, "0.000298");

    // 改价后的新请求才用新单价。
    reserve(device.path(), &request(100, 10), at("2026-12-19T12:00:00")).unwrap();
    assert_eq!(device.rows()[2], "chat pending 4500 - -/-");
}

#[test]
fn missing_usage_stays_counted_and_unpriced_requests_are_still_recorded() {
    let device = Device::new();
    let now = at("2026-12-10T12:00:00");
    let send = || reserve(device.path(), &request(100, 10), now).unwrap();
    // 没有单价也没有上限时照常发送，只登记用量。
    send().settle(&reported(20, 5)).unwrap();
    device.price("1", "2", "2026-12-10");
    send().settle(&reported(20, None)).unwrap();
    send().settle(&reported(None, 5)).unwrap();
    send().settle(&reported(None, None)).unwrap();
    send()
        .close("released", None, &Reported::default())
        .unwrap();
    send();
    assert_eq!(
        device.rows(),
        [
            "chat settled - - 20/5",
            "chat unknown 120 - 20/-",
            "chat unknown 120 - -/5",
            "chat unknown 120 - -/-",
            "chat released 120 - -/-",
            "chat pending 120 - -/-",
        ]
    );
    let usage = summary(&open(device.path()).unwrap(), local_date(now), vec![]).unwrap();
    assert_eq!(
        serde_json::to_value(&usage).unwrap(),
        json!({
            "policy":{"monthlyCap":null,"revision":1},
            "month":"2026-12","used":"0","pending":"0.00048","remaining":null,
            "unknownCount":3,"unpricedCount":1,
            "byModel":[{"provider":"deepseek","model":MODEL,"requests":5,"inputTokens":40,
                "outputTokens":10,"used":"0","unknownCount":3,"unpricedCount":1}],
            "prices":[]
        })
    );
}

#[test]
fn the_cap_covers_one_local_month_and_concurrent_requests_cannot_share_the_last_of_it() {
    let device = Device::new();
    device.price("1", "1", "2026-12-01");
    device.cap("0.0003");
    let (late, next) = (at("2026-12-31T23:59:00"), at("2027-01-01T00:01:00"));
    reserve(device.path(), &request(100, 100), late)
        .unwrap()
        .settle(&reported(30, 20))
        .unwrap();

    // 还剩 250，每次最多花费 200，同时来的 8 次只能通过一次。
    let barrier = Barrier::new(8);
    let passed = thread::scope(|scope| {
        let runs: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    reserve(device.path(), &request(100, 100), late)
                })
            })
            .collect();
        runs.into_iter()
            .map(|run| run.join().unwrap())
            .filter(|result| match result {
                Ok(_) => true,
                Err(error) => {
                    assert_eq!(error.code, "MODEL_BUDGET_EXCEEDED");
                    false
                }
            })
            .count()
    });
    assert_eq!(passed, 1);
    let error = reserve(device.path(), &request(50, 1), late).err().unwrap();
    assert!(error.message.contains("最多可能花费 $0.000051"));
    assert!(error.message.contains("只剩 $0.00005。"));
    // 恰好用完是允许的。
    assert!(reserve(device.path(), &request(49, 1), late).is_ok());

    // 按本机日期进入新的一个月后重新计算，上个月的记录不变。
    assert!(reserve(device.path(), &request(100, 100), next).is_ok());
    let db = open(device.path()).unwrap();
    let month = |day: &str| {
        let usage = summary(&db, day.parse().unwrap(), vec![]).unwrap();
        [
            usage.month,
            usage.used,
            usage.pending,
            usage.remaining.unwrap(),
        ]
    };
    assert_eq!(month("2026-12-31"), ["2026-12", "0.00005", "0.00025", "0"]);
    assert_eq!(month("2027-01-01"), ["2027-01", "0", "0.0002", "0.0001"]);
}

#[test]
fn the_cap_is_validated_saved_by_revision_and_can_be_cleared() {
    let device = Device::new();
    let policy = |cap: Option<&str>, revision| Policy {
        monthly_cap: cap.map(Into::into),
        revision,
    };
    let initial = usage(device.path()).unwrap();
    assert_eq!((initial.policy, initial.remaining), (policy(None, 1), None));
    for bad in [
        "",
        "0",
        "0.000000",
        "-1",
        "1e3",
        "abc",
        "0.0000001",
        "9".repeat(20).as_str(),
    ] {
        let error = save_policy(device.path(), policy(Some(bad), 1)).unwrap_err();
        assert_eq!(error.code, "MODEL_POLICY_INVALID", "{bad}");
    }
    let saved = save_policy(device.path(), policy(Some(" 5.50 "), 1)).unwrap();
    assert_eq!(saved.policy, policy(Some("5.5"), 2));
    assert_eq!(saved.remaining.as_deref(), Some("5.5"));
    // 另一个窗口还停在旧的修订号，不能覆盖。
    let stale = save_policy(device.path(), policy(None, 1)).unwrap_err();
    assert_eq!(stale.code, "MODEL_POLICY_CHANGED");
    assert_eq!(usage(device.path()).unwrap().policy, saved.policy);
    let cleared = save_policy(device.path(), policy(None, 2)).unwrap();
    assert_eq!(cleared.policy, policy(None, 3));
}

#[test]
fn price_input_is_validated_before_anything_is_saved() {
    let device = Device::new();
    let input = |model: &str, input: &str, from: &str| -> PriceInput {
        serde_json::from_value(json!({"provider":"openai","model":model,"input":input,
            "output":"1","effectiveFrom":from}))
        .unwrap()
    };
    let long = "m".repeat(201);
    for bad in [
        input(" ", "1", "2026-12-01"),
        input("a\nb", "1", "2026-12-01"),
        input(&long, "1", "2026-12-01"),
        input("m", "0", "2026-12-01"),
        input("m", "1", "2026-13-01"),
    ] {
        let error = save_price(device.path(), bad).unwrap_err();
        assert_eq!(error.code, "MODEL_PRICE_INVALID");
    }
    assert!(usage(device.path()).unwrap().prices.is_empty());
    let saved = save_price(device.path(), input(" m ", "1.50", "2026-12-01")).unwrap();
    let price = serde_json::to_value(&saved.prices[0]).unwrap();
    assert_eq!(
        price,
        json!({"provider":"openai","model":"m","id":price["id"],"version":1,"input":"1.5",
            "output":"1","effectiveFrom":"2026-12-01","effectiveTo":null,"status":price["status"]})
    );
    assert!(
        serde_json::from_value::<PriceInput>(json!({"provider":"other","model":"m",
        "input":"1","output":"1","effectiveFrom":"2026-12-01"}))
        .is_err()
    );
}

#[test]
fn every_kind_of_request_is_recorded_under_its_own_purpose() {
    let device = Device::new();
    let store = device.enable();
    let runtime = AiRuntime::default();

    let (url, server) = serve_once(reply(12, 1));
    let plan = to(&url, plan_test(device.path(), &store));
    block_on(run_test(&runtime, async { Ok(plan) })).unwrap();
    server.join().unwrap();

    let (url, server) = serve_once(reply(80, 20));
    let settings = load_settings(device.path()).unwrap();
    let plan = to(&url, generation::plan(device.path(), &store, &settings));
    // 结果没有通过格式检查，但请求已经计费。
    block_on(generation::run(&runtime, async { Ok((plan, context())) })).unwrap_err();
    server.join().unwrap();

    let (url, server) = serve_once(stream(9, 4));
    let plan = to(&url, chat::plan(device.path(), &store, choice()));
    let (outcome, ()) = block_on(chat::run(
        &runtime,
        async { Ok((plan, turns(), ())) },
        |_| {},
    ))
    .unwrap();
    server.join().unwrap();
    assert!(outcome.request.is_some());

    assert_eq!(
        device.rows(),
        [
            "test settled - - 12/1",
            "generation settled - - 80/20",
            "chat settled - - 9/4",
        ]
    );
    let model: String = open(device.path())
        .unwrap()
        .query_row(
            "SELECT reported_model FROM model_requests WHERE id=1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(model, "served");
}

#[test]
fn requests_that_cannot_be_budgeted_never_reach_the_network() {
    let device = Device::new();
    let store = device.enable();
    let runtime = AiRuntime::default();
    let (url, listener) = silent();
    let refused = |reason: &str| {
        let plan = to(&url, plan_test(device.path(), &store));
        let test = block_on(run_test(&runtime, async { Ok(plan) })).unwrap_err();
        let settings = load_settings(device.path()).unwrap();
        let plan = to(&url, generation::plan(device.path(), &store, &settings));
        let generated =
            block_on(generation::run(&runtime, async { Ok((plan, context())) })).unwrap_err();
        let plan = to(&url, chat::plan(device.path(), &store, choice()));
        let (outcome, ()) = block_on(chat::run(
            &runtime,
            async { Ok((plan, turns(), ())) },
            |_| {},
        ))
        .unwrap();
        assert!(outcome.reply.is_none() && outcome.request.is_none());
        for error in [test, generated, outcome.error.unwrap()] {
            assert!(error.contains(reason), "{error}");
            assert!(error.ends_with("未发送任何请求。"), "{error}");
            assert!(!error.contains(device.path().to_str().unwrap()), "{error}");
        }
        assert!(untouched(&listener));
    };
    device.cap("1");
    refused("没有今天生效的单价");
    device.price("10000", "10000", "2026-12-01");
    refused("只剩 $1。");
    assert!(device.rows().is_empty());

    // 账本或单价读不出来时，没设上限也不发送。
    device.cap(None);
    for (file, reason) in [
        ("agent-access.sqlite3", "无法降级打开"),
        ("tradequill.sqlite3", "模型用量记录暂不可用"),
    ] {
        Connection::open(device.path().join(file))
            .unwrap()
            .pragma_update(None, "user_version", 99)
            .unwrap();
        refused(reason);
    }
}

#[test]
fn a_second_message_is_refused_once_the_first_used_the_cap() {
    let device = Device::new();
    let store = device.enable();
    // 每次最多约 8192 + 请求体字节数，结算后剩下的不够第二次预留。
    device.price("1", "1", "2026-12-01");
    device.cap("0.009");
    let runtime = AiRuntime::default();
    let mut db = storage::open(device.path().into()).unwrap();
    let session = chat::create_session(&db, choice()).unwrap();
    let mut send = |url: &str| {
        chat::add_user_message(&mut db, session.id, "hello", &choice()).unwrap();
        let (turns, target) = chat::history(&db, session.id, false).unwrap();
        let plan = to(url, chat::plan(device.path(), &store, choice()));
        let (outcome, target) = block_on(chat::run(
            &runtime,
            async { Ok((plan, turns, target)) },
            |_| {},
        ))
        .unwrap();
        chat::save_reply(device.path(), &mut db, target, outcome).unwrap()
    };
    let (url, server) = serve_once(stream(500, 400));
    assert!(send(&url).error.is_none());
    server.join().unwrap();

    let (url, listener) = silent();
    let second = send(&url);
    assert!(second.message.is_none());
    assert!(second.error.unwrap().contains("只剩 $0.0081。"));
    assert!(untouched(&listener));
    assert_eq!(device.rows().len(), 1);

    let mut messages = chat::messages(&db, session.id).unwrap();
    attach_costs(device.path(), &mut messages).unwrap();
    let costs: Vec<_> = messages
        .iter()
        .map(|m| (m.content.as_str(), m.cost_usd.clone()))
        .collect();
    assert_eq!(
        costs,
        [
            ("hello", None),
            ("Hi", Some(Some("0.0009".into()))),
            ("hello", None),
        ]
    );
}

#[test]
fn only_requests_that_were_not_sent_or_were_rejected_are_released() {
    let device = Device::new();
    let store = device.enable();
    device.price("1", "1", "2026-12-01");
    let check = |response: Option<String>, reason: &str, status: &str| {
        let before = device.rows().len();
        let errors = fail_each(&device, &store, || match &response {
            Some(response) => serve_once(response.clone()).0,
            None => "http://127.0.0.1:1".into(),
        });
        for error in errors {
            assert!(error.contains(reason), "{error}");
        }
        let rows: Vec<_> = device.rows()[before..]
            .iter()
            .map(|row| row.split(' ').take(2).collect::<Vec<_>>().join(" "))
            .collect();
        let expected = ["test", "generation", "chat"].map(|purpose| format!("{purpose} {status}"));
        assert_eq!(rows, expected, "{reason}");
    };
    let answer = |status: u16| {
        let body = r#"{"error":{"message":"synthetic"}}"#;
        Some(http(&format!("{status} Synthetic"), body))
    };

    check(None, "无法连接", "released");
    // 4xx 表示厂商拒绝了请求，没有生成内容。
    for status in [400, 401, 402, 403, 404, 408, 413, 422, 429] {
        check(answer(status), &format!("HTTP {status}"), "released");
    }
    // 收到状态码就能确定，错误说明没有收全也一样。
    let cut = "HTTP/1.1 401 Unauthorized\r\ncontent-length: 99\r\n\r\n{";
    check(Some(cut.into()), "", "released");
    let released = usage(device.path()).unwrap();
    assert_eq!(
        (released.used.as_str(), released.pending.as_str()),
        ("0", "0")
    );
    assert_eq!((released.unknown_count, released.by_model.len()), (0, 0));

    // 其余情况厂商可能已经处理。没有收到用量的都保留预留金额，不自动退回。
    for status in [500, 502, 503, 529] {
        check(answer(status), &format!("HTTP {status}"), "unknown");
    }
    check(answer(302), "重定向", "unknown");
    check(Some(http("200 OK", "{}")), "", "unknown");
    // 对方收下请求后断开，没有给出任何响应。
    check(Some(String::new()), "网络请求失败", "unknown");
    let kept = usage(device.path()).unwrap();
    assert_eq!((kept.used.as_str(), kept.unknown_count), ("0", 21));
}

#[test]
fn rejected_requests_do_not_use_up_the_cap() {
    let device = Device::new();
    let store = device.enable();
    // 上限不够同时预留两次对话或内容生成，被拒后退回才能接着发。
    device.price("1", "1", "2026-12-01");
    device.cap("0.012");
    let denied = http("401 Unauthorized", r#"{"error":{"message":"bad key"}}"#);
    for _ in 0..3 {
        for error in fail_each(&device, &store, || serve_once(denied.clone()).0) {
            assert!(error.contains("凭据无效"), "{error}");
        }
    }
    assert_eq!(
        usage(device.path()).unwrap().remaining.as_deref(),
        Some("0.012")
    );
    // 每一次仍列出来，没有用量和费用，状态说明未计费。
    let listed = requests(device.path(), 1).unwrap().entries;
    assert_eq!(listed.len(), 9);
    for row in listed {
        assert_eq!(row.status, "released");
        assert_eq!((row.input_tokens, row.output_tokens), (None, None));
        assert_eq!(row.cost_usd, None);
    }

    // 换成正确的 Key 后照常发送和计费。
    let (url, server) = serve_once(stream(500, 400));
    let plan = to(&url, chat::plan(device.path(), &store, choice()));
    let (outcome, ()) = block_on(chat::run(
        &AiRuntime::default(),
        async { Ok((plan, turns(), ())) },
        |_| {},
    ))
    .unwrap();
    server.join().unwrap();
    assert_eq!(
        (outcome.error, outcome.reply.unwrap().text),
        (None, "Hi".into())
    );
    let sent = usage(device.path()).unwrap();
    assert_eq!(
        (sent.used.as_str(), sent.remaining.as_deref()),
        ("0.0009", Some("0.0111"))
    );
}

#[test]
fn a_cancelled_request_stays_counted_unless_it_was_never_sent() {
    let device = Device::new();
    let store = device.enable();
    let runtime = std::sync::Arc::new(AiRuntime::default());

    // 发送前就停止：没有连接，预留退回。
    let (url, listener) = silent();
    let plan = to(&url, chat::plan(device.path(), &store, choice()));
    let (outcome, ()) = block_on(chat::run(
        &runtime,
        async {
            assert!(runtime.cancel());
            Ok((plan, turns(), ()))
        },
        |_| {},
    ))
    .unwrap();
    assert!(outcome.error.unwrap().contains("已停止生成"));
    assert!(untouched(&listener));
    device.wait_for(&["chat released - - -/-"]);

    // 等待回复时取消，请求会被直接丢弃。
    let plan = to(&url, plan_test(device.path(), &store));
    let task = {
        let runtime = runtime.clone();
        tauri::async_runtime::spawn(async move { run_test(&runtime, async { Ok(plan) }).await })
    };
    device.wait_for(&["chat released - - -/-", "test pending - - -/-"]);
    assert!(runtime.cancel());
    assert!(block_on(task).unwrap().unwrap_err().contains("已取消"));
    device.wait_for(&["chat released - - -/-", "test unknown - - -/-"]);

    // 收到一部分文字后停止：文字保留，用量未知。
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (stopped, wait) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 4096]).unwrap();
        let part = json!({"choices":[{"delta":{"content":"part"}}]});
        write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: {part}\n\n"
        )
        .unwrap();
        let _ = wait.recv_timeout(Duration::from_secs(10));
    });
    let plan = to(&url, chat::plan(device.path(), &store, choice()));
    let (outcome, ()) = block_on(chat::run(
        &runtime,
        async { Ok((plan, turns(), ())) },
        |_| assert!(runtime.cancel()),
    ))
    .unwrap();
    drop(stopped);
    server.join().unwrap();
    assert_eq!(outcome.reply.unwrap().text, "part");
    assert_eq!(device.rows()[2], "chat unknown - - -/-");
}

#[test]
fn requests_are_listed_newest_first_across_months_in_pages_of_twenty() {
    let device = Device::new();
    assert_eq!(
        serde_json::to_value(requests(device.path(), 1).unwrap()).unwrap(),
        json!({"entries":[],"total":0,"page":1,"pageSize":20})
    );
    // 登记顺序与时间先后不同，跨三个月。
    let first = at("2026-11-15T12:00:00");
    for n in 0..41 {
        let day = n * 7 % 41;
        let request = Request {
            model: format!("day-{day}"),
            ..request(1, 1)
        };
        reserve(device.path(), &request, first + TimeDelta::days(day)).unwrap();
    }
    let models = |page| -> Vec<String> {
        let listed = requests(device.path(), page).unwrap();
        assert_eq!(
            (listed.total, listed.page, listed.page_size),
            (41, page, 20)
        );
        listed.entries.into_iter().map(|row| row.model).collect()
    };
    let expected: Vec<_> = (0..41).rev().map(|day| format!("day-{day}")).collect();
    assert_eq!(models(1), expected[..20]);
    assert_eq!(models(2), expected[20..40]);
    assert_eq!(models(3), expected[40..]);
    assert!(models(4).is_empty());
    assert!(models(1_000_000).is_empty());

    for page in [0, -1, 1_000_001, i64::MIN, i64::MAX] {
        let error = requests(device.path(), page).unwrap_err();
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            json!({"code":"MODEL_PAGE_INVALID","message":"页码须为 1 至 1000000 的整数。"}),
            "{page}"
        );
    }
}

#[test]
fn a_listed_request_leaves_unknown_tokens_and_amounts_empty() {
    let device = Device::new();
    let now = Utc::now();
    let send = |purpose| {
        let request = Request {
            purpose,
            ..request(100, 10)
        };
        reserve(device.path(), &request, now).unwrap()
    };
    let unpriced = send(Purpose::Test);
    unpriced.settle(&reported(20, 5)).unwrap();
    device.price("1", "2", "2026-12-01");
    let settled = send(Purpose::Generation);
    let served = Reported {
        model: Some("served".into()),
        ..reported(20, 5)
    };
    settled.settle(&served).unwrap();
    let partial = send(Purpose::Chat);
    partial.settle(&reported(20, None)).unwrap();
    let running = send(Purpose::Chat);
    let released = send(Purpose::Chat);
    released
        .close("released", None, &Reported::default())
        .unwrap();

    let row = |entry: &Entry, purpose: &str, status: &str, rest: Value| {
        let mut row = json!({"id":entry.uid,"startedAt":stamp(now),"purpose":purpose,
            "provider":"deepseek","model":MODEL,"reportedModel":null,"inputTokens":null,
            "outputTokens":null,"estimatedUsd":"0.00012","costUsd":null,"status":status});
        let fields = rest.as_object().unwrap().clone();
        row.as_object_mut().unwrap().extend(fields);
        row
    };
    // 同一时刻的请求按登记先后，后登记的在前。
    assert_eq!(
        serde_json::to_value(requests(device.path(), 1).unwrap().entries).unwrap(),
        json!([
            row(&released, "chat", "released", json!({})),
            row(&running, "chat", "pending", json!({})),
            row(&partial, "chat", "unknown", json!({"inputTokens":20})),
            row(
                &settled,
                "generation",
                "settled",
                json!({"reportedModel":"served","inputTokens":20,"outputTokens":5,
                    "costUsd":"0.00003"})
            ),
            row(
                &unpriced,
                "test",
                "settled",
                json!({"inputTokens":20,"outputTokens":5,"estimatedUsd":null})
            ),
        ])
    );
}

#[test]
fn a_request_without_a_result_after_fifteen_minutes_is_listed_as_unverified() {
    let device = Device::new();
    device.price("1", "2", "2026-12-01");
    let [_, left] = [14, 16].map(|minutes| {
        let started = Utc::now() - TimeDelta::minutes(minutes);
        reserve(device.path(), &request(100, 10), started).unwrap()
    });
    let listed = || -> Vec<_> {
        let rows = requests(device.path(), 1).unwrap().entries;
        rows.into_iter()
            .map(|row| (row.status, row.estimated_usd))
            .collect()
    };
    let row = |status: &str| (status.to_string(), Some("0.00012".to_string()));
    assert_eq!(listed(), [row("pending"), row("unknown")]);
    // 只影响列出的状态。账本不变，晚到的用量照常结算。
    assert_eq!(device.rows()[1], "chat pending 120 - -/-");
    left.settle(&reported(20, 5)).unwrap();
    assert_eq!(listed(), [row("pending"), row("settled")]);
}

#[test]
fn a_reply_shows_its_own_cost_and_never_that_of_another_message() {
    let device = Device::new();
    let mut db = storage::open(device.path().into()).unwrap();
    let session = chat::create_session(&db, choice()).unwrap();
    let mut answer = |usage: Option<Reported>| {
        chat::add_user_message(&mut db, session.id, "hello", &choice()).unwrap();
        let (_, target) = chat::history(&db, session.id, false).unwrap();
        let request = usage.map(|usage| {
            let entry = reserve(device.path(), &request(100, 10), Utc::now()).unwrap();
            entry.settle(&usage).unwrap();
            entry.uid
        });
        let outcome = chat::Outcome {
            reply: Some(chat::Reply {
                provider: Provider::Deepseek,
                model: MODEL.into(),
                text: "Hi".into(),
                status: chat::Status::Complete,
                reported_model: None,
                input_tokens: None,
                output_tokens: None,
            }),
            error: None,
            request,
        };
        let saved = chat::save_reply(device.path(), &mut db, target, outcome).unwrap();
        saved.message.unwrap().id
    };
    answer(Some(reported(20, 5)));
    device.price("1", "2", "2020-01-01");
    let priced = answer(Some(reported(20, 5)));
    answer(Some(reported(20, None)));
    // 升级前的回复在账本里没有记录。
    answer(None);

    let costs = |db: &Connection| -> Vec<Value> {
        let mut messages = chat::messages(db, session.id).unwrap();
        attach_costs(device.path(), &mut messages).unwrap();
        messages
            .iter()
            .filter(|m| m.role == "assistant")
            .map(|m| {
                let message = serde_json::to_value(m).unwrap();
                message.get("costUsd").cloned().unwrap_or("absent".into())
            })
            .collect()
    };
    assert_eq!(
        costs(&db),
        [
            json!(null),
            json!("0.00003"),
            json!("absent"),
            json!("absent")
        ]
    );
    // 恢复旧备份后编号会重新使用，同编号的另一条回复不能显示这笔费用。
    db.execute(
        "UPDATE chat_messages SET created_at='2026-01-01T00:00:00+00:00' WHERE id=?1",
        [priced],
    )
    .unwrap();
    assert_eq!(costs(&db)[1], json!("absent"));
}

#[test]
fn restoring_an_old_business_backup_keeps_the_ledger_and_the_cap() {
    let device = Device::new();
    let old = device.price("1", "1", "2020-01-01");
    let output = tempfile::tempdir().unwrap();
    let archive = output.path().join("before.tqbackup");
    backup::create_backup(device.path(), &archive).unwrap();

    device.cap("0.0003");
    device.price("2", "2", "2020-01-01");
    reserve(device.path(), &request(50, 50), Utc::now())
        .unwrap()
        .settle(&reported(30, 20))
        .unwrap();
    let before = usage(device.path()).unwrap();
    assert_eq!(
        (before.used.as_str(), before.prices[0].version),
        ("0.0001", 2)
    );

    let runtime = restore::RestoreRuntime::default();
    let prepared = runtime.prepare_restore(device.path(), &archive).unwrap();
    runtime
        .confirm_restore(device.path(), &prepared.token)
        .unwrap();

    // 单价属于业务数据，回到备份时的版本；用量和上限只属于本机，不回退。
    let after = usage(device.path()).unwrap();
    assert_eq!(after.prices, old);
    assert_eq!(after.policy, before.policy);
    assert_eq!(
        (after.used, after.remaining),
        (before.used, before.remaining)
    );
    let kept: (String, u32) = open(device.path())
        .unwrap()
        .query_row(
            "SELECT input_price,price_version FROM model_requests",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kept, ("2".into(), 2));
    let error = reserve(device.path(), &request(101, 100), Utc::now())
        .err()
        .unwrap();
    assert_eq!(error.code, "MODEL_BUDGET_EXCEEDED");
}
