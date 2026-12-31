//! 后台任务对循环的要求：轮数由宿主给，不需要收尾的正文，每轮开始前问宿主，有了结果就停；
//! 宿主可以整轮不执行，也可以给失败补充说明。

use super::*;

/// 在普通宿主外面加上后台任务的边界。
struct Background<F> {
    inner: Host<F>,
    rounds: u32,
    /// 每轮开始前收到的已完成轮数。
    asked: RefCell<Vec<u32>>,
    /// 完成这么多轮后不许再开始。
    refuse_after: Option<u32>,
    /// 这个工具成功后就有了结果。
    last: &'static str,
    /// 一轮只许一个调用。
    single: bool,
    /// 给每次失败补充的说明。
    detail: Option<Value>,
}

impl<F: Fn(&str) -> Result<Value, ToolError>> ToolHost for Background<F> {
    fn system(&self) -> &str {
        self.inner.system()
    }

    fn tools(&self) -> &[ToolSpec] {
        self.inner.tools()
    }

    async fn call(&self, name: &str, arguments: Map<String, Value>) -> Result<Value, ToolError> {
        self.inner.call(name, arguments).await
    }

    fn limits(&self) -> Limits {
        Limits {
            rounds: self.rounds,
            total_bytes: usize::MAX,
            answers: false,
        }
    }

    async fn before_round(&self, completed: u32) -> Result<(), ToolError> {
        self.asked.borrow_mut().push(completed);
        match self.refuse_after {
            Some(limit) if completed >= limit => Err(ToolError::new("lease_invalid", "租约失效。")),
            _ => Ok(()),
        }
    }

    fn accepts(&self, calls: usize) -> Result<(), ToolError> {
        if self.single && calls > 1 {
            return Err(ToolError::new("too_many_calls", "一轮只能调用一次。"));
        }
        Ok(())
    }

    fn detail(&self) -> Option<Value> {
        self.detail.clone()
    }

    fn finished(&self) -> bool {
        let calls = self.inner.calls.borrow();
        calls.last().is_some_and(|(name, _)| name == self.last)
    }
}

fn background<F>(rounds: u32, answer: F) -> Background<F>
where
    F: Fn(&str) -> Result<Value, ToolError>,
{
    Background {
        inner: Host {
            tools: Vec::new(),
            answer,
            calls: RefCell::default(),
        },
        rounds,
        asked: RefCell::default(),
        refuse_after: None,
        last: "",
        single: false,
        detail: None,
    }
}

/// 跑到循环自己停下，返回结果和每次请求的请求体。
fn drive<F: Fn(&str) -> Result<Value, ToolError>>(
    host: &Background<F>,
    replies: Vec<String>,
) -> (Answer, Vec<Value>) {
    let (url, server) = serve(replies, false);
    let plan = TestPlan {
        endpoint: url,
        ..plan(Provider::Deepseek)
    };
    let (_stop, mut cancelled) = oneshot::channel();
    let interrupt = Interrupt {
        cancelled: &mut cancelled,
        deadline: None,
    };
    let turns = [question("开始")];
    let answer = block_on(converse(&plan, &turns, host, interrupt, &mut |_| {}));
    let requests = server.join().unwrap();
    let body = |raw: &String| serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
    (answer, requests.iter().map(body).collect())
}

#[test]
fn the_last_round_still_runs_its_calls_and_no_answer_is_asked_for() {
    let ask = || round("", &[("rules_get", "{}")]);
    let host = background(12, |_| Ok(json!({})));
    let (answer, requests) = drive(&host, (0..12).map(|_| ask()).collect());
    assert_eq!((answer.end, answer.rounds), (End::Limit, 12));
    assert_eq!(host.inner.calls.borrow().len(), 12);
    assert_eq!(*host.asked.borrow(), (0..12).collect::<Vec<_>>());
    for body in requests {
        assert_eq!(body.get("tool_choice"), None);
        assert!(!body.to_string().contains(CLOSING));
    }
}

#[test]
fn results_are_not_limited_in_total() {
    let full = [("rules_get", "{}"); 8];
    let host = background(3, |_| Ok(sized(32 * 1024)));
    let (answer, requests) = drive(
        &host,
        vec![round("", &full), round("", &full), round("停下", &[])],
    );
    assert_eq!((answer.end, answer.rounds), (End::Answered, 3));
    assert!(!requests[2].to_string().contains("result_too_large"));
}

#[test]
fn the_host_can_stop_before_a_request_or_after_a_call() {
    // 第一轮之后不许再开始：不发第二次请求。
    let host = Background {
        refuse_after: Some(1),
        ..background(60, |_| Ok(json!({})))
    };
    let (answer, requests) = drive(&host, vec![round("", &[("rules_get", "{}")])]);
    assert_eq!((answer.end, answer.rounds), (End::Interrupted, 1));
    assert_eq!(answer.error.as_deref(), Some("租约失效。"));
    assert_eq!(requests.len(), 1);

    // 一开始就不许：什么都不发。
    let host = Background {
        refuse_after: Some(0),
        ..background(60, |_| Ok(json!({})))
    };
    let (answer, requests) = drive(&host, Vec::new());
    assert_eq!((answer.rounds, requests.len()), (0, 0));

    // 有了结果就停：同一轮后面的调用不执行，也不再请求。
    let calls = [
        ("rules_get", "{}"),
        ("task_progress", "{}"),
        ("rules_get", "{}"),
    ];
    let host = Background {
        last: "task_progress",
        ..background(60, |_| Ok(json!({})))
    };
    let (answer, requests) = drive(&host, vec![round("", &calls)]);
    assert_eq!((answer.end, answer.rounds), (End::Interrupted, 1));
    assert_eq!(host.inner.calls.borrow().len(), 2);
    assert_eq!(requests.len(), 1);
}

#[test]
fn the_host_can_refuse_a_whole_round_and_say_more_about_a_failure() {
    let host = Background {
        single: true,
        detail: Some(json!(["合成的补充说明"])),
        ..background(4, |_| failure("rate_invalid"))
    };
    let ask = |calls: usize| round("", &vec![("rules_get", "{}"); calls]);
    let (answer, requests) = drive(&host, vec![ask(2), ask(1), round("停下", &[])]);
    assert_eq!((answer.end, answer.rounds), (End::Answered, 3));
    // 第一轮的两个都没有执行，都收到了原因。
    assert_eq!(host.inner.calls.borrow().len(), 1);
    let codes: Vec<_> = answer.tools.iter().map(|run| run.error_code).collect();
    let refused = Some("too_many_calls");
    assert_eq!(codes, [refused, refused, Some("rate_invalid")]);
    let results = requests[2]["messages"].as_array().unwrap().iter();
    let results = results.filter(|message| message["role"] == "tool");
    let results: Vec<Value> = results
        .map(|message| serde_json::from_str(message["content"].as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["error"]["message"], "一轮只能调用一次。");
    let explained = json!({ "ok": false, "detail": ["合成的补充说明"],
        "error": { "code": "rate_invalid", "message": "合成的失败说明。" } });
    assert_eq!(results[2], explained);

    // 没有补充说明时，结果里没有这一项。
    let host = background(2, |_| failure("rate_invalid"));
    let (_, requests) = drive(&host, vec![ask(1), round("停下", &[])]);
    assert!(!requests[1].to_string().contains("detail"));
}

#[test]
fn each_way_of_ending_can_be_told_apart() {
    let ended = |replies: Vec<String>, code: &'static str| {
        let host = background(60, move |_| match code {
            "" => Ok(json!({})),
            _ => failure(code),
        });
        let (answer, _) = drive(&host, replies);
        (answer.end, answer.rounds)
    };
    let finish = |text: &str, reason: &str| {
        let text = sse(&[chunk(json!({ "content": text }))]);
        http("200 OK", &(text + &ending(Provider::Deepseek, reason)))
    };
    let ask = || round("", &[("rules_get", "{}")]);
    assert_eq!(ended(vec![round("做完了", &[])], ""), (End::Answered, 1));
    // 没有正文就停下，也是停下。
    assert_eq!(ended(vec![round("", &[])], ""), (End::Answered, 1));
    assert_eq!(
        ended(vec![finish("写到一半", "length")], ""),
        (End::Truncated, 1)
    );
    assert_eq!(
        ended(vec![finish("", "content_filter")], ""),
        (End::Refused, 1)
    );
    assert_eq!(
        ended(vec![ask(), ask(), ask()], "rate_unavailable"),
        (End::Repeated("rate_unavailable"), 3)
    );
    // 出错的那一轮不算完成。
    let denied = http("401 Unauthorized", "{}");
    assert_eq!(ended(vec![ask(), denied], ""), (End::Interrupted, 1));
}
