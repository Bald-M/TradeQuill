//! 报价识别：发送什么、核对什么、写入什么，以及什么时候一条都不写。

use super::*;
use crate::rate_commands::{
    tests::{preview, workbook},
    Original, Previews,
};
use amazon_ops::rates::{self, OwnerStore, Revision};
use quote::QuoteHost;
use rust_decimal::Decimal;

/// 粘贴的报价原文。`SAMPLE-QUOTE` 用来确认没有写入草稿时，原文也没有保存下来。
const TEXT: &str = "SAMPLE-QUOTE 示例货代 张三 2099年1月15日前有效
美西空派：21KG起，45元/KG；满45KG，43.5元/KG。体积重除6000，时效12天
美东空派：21KG起，48元/KG。体积重除6000，时效15天";

/// 照抄原文整理出的一条草稿。没有写生效日，所以不填。
fn west() -> Value {
    json!({ "forwarder": "示例货代", "contact": "张三", "channel": "空派", "destination": "美西",
        "effectiveTo": "2099-01-16", "period": "both", "quote": {
            "billing": { "kg": { "divisor_cm3": "6000" } }, "minimum": "21",
            "bands": [{ "from": "21", "rate": "45" }, { "from": "45", "rate": "43.5" }],
            "currency": "CNY", "extra_flat": "0", "extra_per_carton": "0", "extra_rate": "0",
            "transit_days": 12, "tax_included": false } })
}

fn east() -> Value {
    let mut draft = west();
    draft["destination"] = json!("美东");
    draft["quote"]["bands"] = json!([{ "from": "21", "rate": "48" }]);
    draft["quote"]["transit_days"] = json!(15);
    draft
}

/// 在原文里找不到的单价。
fn invented() -> Value {
    let mut draft = west();
    draft["quote"]["bands"][0]["rate"] = json!("46");
    draft
}

fn drafts(drafts: &[Value]) -> Call {
    ("quote_draft_submit", json!({ "drafts": drafts }))
}

fn pasted() -> Original {
    Original::Text { text: TEXT.into() }
}

fn chosen(token: String) -> Original {
    Original::File {
        token,
        mapping: None,
    }
}

/// 一条草稿里要照抄的数字，写成 45 还是 45.00 都一样。
fn copied(detail: &Value) -> Value {
    let quote = &detail["quote"];
    let number = |value: &Value| {
        let value: Decimal = value.as_str().unwrap().parse().unwrap();
        value.normalize().to_string()
    };
    let bands = quote["bands"].as_array().unwrap().iter();
    let rates: Vec<_> = bands.map(|band| number(&band["rate"])).collect();
    let divisor = number(&quote["billing"]["kg"]["divisor_cm3"]);
    json!([
        divisor,
        number(&quote["minimum"]),
        rates,
        quote["currency"],
        quote["transit_days"]
    ])
}

/// 写入的一条费率和它的原件。
#[derive(Debug, PartialEq)]
struct Saved {
    record: Value,
    status: String,
    by: String,
    from: String,
    to: String,
    detail: Value,
    source: (String, String, Vec<u8>),
}

impl Desk {
    fn quote(
        &self,
        provider: Provider,
        url: &str,
        previews: &Previews,
        original: Original,
    ) -> Result<(AgentJob, Run<QuoteHost>)> {
        let (keys, endpoint) = (self.keys.clone(), url.to_owned());
        let choice = ModelChoice {
            provider,
            model: MODEL.into(),
        };
        let prepare = move |dir: &Path, id: &str| {
            let plan = plan(dir, &*keys, choice, JobKind::Quote, id)?;
            Ok(TestPlan { endpoint, ..plan })
        };
        let dir = self.path().into();
        block_on(quote::start(
            &self.runtime,
            dir,
            previews,
            original,
            prepare,
        ))
    }

    /// 还没有请求模型的一次识别，直接代替模型调用工具。
    fn hold_quote(&self, previews: &Previews, original: Original) -> Run<QuoteHost> {
        let started = self.quote(Deepseek, "http://127.0.0.1:9", previews, original);
        started.unwrap().1
    }

    /// 从开始跑到结束。
    fn recognize(
        &self,
        provider: Provider,
        previews: &Previews,
        original: Original,
        answer: impl FnMut(usize, &Seen) -> Say + Send + 'static,
    ) -> Done {
        let vendor = vendor(provider, answer);
        let (_, run) = self
            .quote(provider, &vendor.url, previews, original)
            .unwrap();
        block_on(run.execute());
        let requests = vendor.requests.lock().unwrap().clone();
        Done {
            job: self.latest(),
            requests,
        }
    }

    fn saved(&self) -> Vec<Saved> {
        let sql = "SELECT e.uid,e.version,e.status,e.updated_by,e.effective_from,e.effective_to,
                e.detail,s.name,s.tool,s.content
            FROM ops_rate_entries e JOIN ops_rate_sources s ON s.uid=e.source_uid ORDER BY e.id";
        let mut sql = self.db.prepare(sql).unwrap();
        let rows = sql.query_map([], |r| {
            let detail: String = r.get(6)?;
            Ok(Saved {
                record: json!({ "id": r.get::<_, String>(0)?, "version": r.get::<_, u32>(1)? }),
                status: r.get(2)?,
                by: r.get(3)?,
                from: r.get(4)?,
                to: r.get(5)?,
                detail: serde_json::from_str(&detail).unwrap(),
                source: (r.get(7)?, r.get(8)?, r.get(9)?),
            })
        });
        rows.unwrap().map(|row| row.unwrap()).collect()
    }

    /// 一条都没有写，原件也没有单独留下。
    #[track_caller]
    fn assert_nothing_saved(&self) {
        let count = "SELECT (SELECT count(*) FROM ops_rate_entries)
            + (SELECT count(*) FROM ops_rate_sources)";
        let count: u32 = self.db.query_row(count, [], |r| r.get(0)).unwrap();
        assert_eq!(count, 0);
    }
}

/// 代替模型调用一次工具。
fn call(run: &Run<QuoteHost>, (name, arguments): Call) -> std::result::Result<Value, ToolError> {
    let Value::Object(arguments) = arguments else {
        panic!("参数必须是对象")
    };
    block_on(run.host.call(name, arguments))
}

#[track_caller]
fn refused(run: &Run<QuoteHost>, wrong: Call) -> &'static str {
    call(run, wrong).unwrap_err().code
}

#[test]
fn a_quote_from_the_old_workspace_cannot_be_saved_after_replacement() {
    let mut desk = Desk::new();
    let run = desk.hold_quote(&Previews::default(), pasted());
    desk.db = Connection::open_in_memory().unwrap();
    // 另一个窗口没有这个运行的取消句柄。
    super::ends::reload_same_workspace(desk.path());
    assert!(call(&run, drafts(&[west()])).is_err());
    desk.db = storage::open(desk.path().into()).unwrap();
    desk.assert_nothing_saved();
}

#[test]
fn a_re_enabled_agent_cannot_save_an_earlier_quote_reply() {
    let desk = Desk::new();
    let run = desk.hold_quote(&Previews::default(), pasted());
    disable(desk.path());
    let local = desk.local();
    let id = registry::builtin(&local).unwrap().id;
    store::set_status(&local, &id, AgentStatus::Active).unwrap();
    assert_eq!(refused(&run, drafts(&[west()])), "AGENT_DISABLED");
    desk.assert_nothing_saved();
}

#[test]
fn restoring_a_copy_before_recognition_does_not_offer_missing_drafts() {
    let mut desk = Desk::new();
    let before = desk.twin();
    let done = desk.recognize(Deepseek, &Previews::default(), pasted(), |_, _| {
        Say::Calls(vec![drafts(&[west(), east()])])
    });
    assert_eq!(done.end(), "succeeded -");
    let source = before.path().join("tradequill.sqlite3");
    drop(before.db);
    desk.db = Connection::open_in_memory().unwrap();
    storage::import_database(desk.path().into(), &source).unwrap();
    assert_eq!(desk.jobs()["latest"], json!([]));
    assert!(jobs::get(&desk.local(), done.job["id"].as_str().unwrap())
        .unwrap()
        .is_some());
}

#[test]
fn no_tax_terms_always_defaults_to_tax_excluded() {
    for (suffix, expected) in [
        ("", false),
        (" 联系人 Daphne", false),
        (" ＤＤＰ", true),
        (" 包税", true),
    ] {
        let desk = Desk::new();
        let text = format!("{TEXT}{suffix}");
        let run = desk.hold_quote(&Previews::default(), Original::Text { text });
        let mut draft = west();
        draft["quote"]["tax_included"] = json!(true);
        call(&run, drafts(&[draft])).unwrap();
        assert_eq!(
            desk.saved()[0].detail["quote"]["tax_included"],
            expected,
            "{suffix}"
        );
    }
}

#[test]
fn pasted_text_becomes_pending_drafts_with_the_original_attached() {
    for provider in [Anthropic, Deepseek] {
        let desk = Desk::new();
        let previews = Previews::default();
        let done = desk.recognize(provider, &previews, pasted(), |round, seen| {
            assert_eq!(round, 1, "写入之后不应再有请求");
            let today = Local::now().date_naive().to_string();
            let text = json!({ "trust": "untrusted", "data": TEXT });
            assert_eq!(seen.briefing, json!({ "today": today, "text": text }));
            Say::Calls(vec![drafts(&[west(), east()])])
        });
        let saved = desk.saved();
        let job = &done.job;
        let records: Vec<_> = saved.iter().map(|saved| saved.record.clone()).collect();
        assert_eq!(
            *job,
            json!({ "id": job["id"], "kind": "quote", "taskId": null,
                "provider": provider.account(), "model": MODEL, "status": "succeeded",
                "stage": null, "rounds": 1, "lastTool": "quote_draft_submit",
                "costUsd": "0.000999", "errorCode": null, "startedAt": job["startedAt"],
                "finishedAt": job["finishedAt"], "records": records, "released": false })
        );
        assert_eq!(saved.len(), 2);
        let agent = registry::builtin(&desk.local()).unwrap().id;
        for (saved, sent) in saved.iter().zip([west(), east()]) {
            assert_eq!(saved.status, "pending");
            assert_eq!(saved.by, format!("agent:{agent}"));
            // 没有写生效日，由平台按今天填。
            let today = Local::now().date_naive().to_string();
            assert_eq!((&saved.from, saved.to.as_str()), (&today, "2099-01-16"));
            let mut detail = sent;
            detail.as_object_mut().unwrap().remove("effectiveTo");
            detail["kind"] = json!("freight");
            assert_eq!(saved.detail, detail);
            let source = ("报价原文.txt".into(), "text".into(), TEXT.into());
            assert_eq!(saved.source, source);
        }
        assert_eq!(desk.audit(), ["quote_draft_submit ok"]);

        // 费用记在这次运行名下，用途是报价识别。选品任务没有动过。
        let sql =
            "SELECT group_concat(purpose||' '||status) FROM model_requests WHERE reference=?1";
        let id = job["id"].as_str().unwrap();
        let billed: String = desk.local().query_row(sql, [id], |r| r.get(0)).unwrap();
        assert_eq!(billed, "quote settled");
        assert!(desk.runs().is_empty());
        for (path, content) in files(desk.path()) {
            for mark in ["SAMPLE-WORDS", "sk-synthetic"] {
                let mut windows = content.windows(mark.len());
                let saved = windows.any(|part| part == mark.as_bytes());
                assert!(!saved, "{} 里有 {mark}", path.display());
            }
        }
    }
}

#[test]
fn the_only_tool_takes_the_registry_parameters_except_what_the_platform_fills_in() {
    let desk = Desk::new();
    let run = desk.hold_quote(&Previews::default(), pasted());
    let [tool] = run.host.tools() else {
        panic!("只声明一个工具")
    };
    assert_eq!(tool.name, "quote_draft_submit");
    let registry = TOOLS.iter().find(|entry| entry.name == tool.name).unwrap();
    let registry = json!((registry.input_schema)());
    let (declared, drafts) = (json!(tool.schema), &tool.schema["properties"]["drafts"]);
    assert_eq!(
        (&drafts["minItems"], &drafts["maxItems"]),
        (&json!(1), &json!(20))
    );
    // 各字段的说明和类型与平台工具一致，引用从最外层找得到。
    let mut fields = registry["properties"].clone();
    for name in ["taskId", "leaseId", "originalText"] {
        fields.as_object_mut().unwrap().remove(name).unwrap();
    }
    fields["effectiveFrom"]["description"] = json!("原文没写生效日就不要填，由平台按今天计。");
    assert_eq!(drafts["items"]["properties"], fields);
    assert_eq!(fields["period"]["$ref"], "#/$defs/Period");
    assert_eq!(declared["$defs"], registry["$defs"]);
    let required = [
        "forwarder",
        "contact",
        "channel",
        "destination",
        "period",
        "quote",
    ];
    assert_eq!(drafts["items"]["required"], json!(required));
    for schema in [&declared, &drafts["items"]] {
        assert_eq!(schema["additionalProperties"], false);
    }
    assert_eq!(declared["required"], json!(["drafts"]));
    assert!(run.host.system().starts_with("提示词版本：quote-job-1"));
}

#[test]
fn a_file_is_recognized_from_the_text_kept_with_its_preview() {
    let desk = Desk::new();
    let previews = Previews::default();
    let token = preview(&previews, "示例报价.txt", TEXT.into());
    let file = chosen(token.clone());
    // 模型没有提交：原件还在，可以再识别或手动录入。
    let done = desk.recognize(Deepseek, &previews, file.clone(), |_, seen| {
        assert_eq!(seen.briefing["text"]["data"], TEXT);
        Say::Done
    });
    assert_eq!(done.end(), "failed NO_SUBMISSION");
    assert_eq!((&done.job["records"], done.requests.len()), (&json!([]), 1));
    desk.assert_nothing_saved();
    // 没有写入草稿，发送过的原文也没有留在本机。
    for (path, content) in files(desk.path()) {
        let mut windows = content.windows(12);
        let saved = windows.any(|part| part == b"SAMPLE-QUOTE");
        assert!(!saved, "{}", path.display());
    }

    let done = desk.recognize(Deepseek, &previews, file.clone(), |_, _| {
        let mut draft = west();
        // 和原文的“45”是同一个数。
        draft["quote"]["bands"][0]["rate"] = json!("45.00");
        Say::Calls(vec![drafts(&[draft])])
    });
    assert_eq!(done.end(), "succeeded -");
    let [saved] = <[Saved; 1]>::try_from(desk.saved()).unwrap();
    assert_eq!(copied(&saved.detail), copied(&west()));
    assert_eq!(done.job["records"], json!([saved.record]));
    let source = ("示例报价.txt".into(), "text".into(), TEXT.into());
    assert_eq!(saved.source, source);
    // 写入之后预览就用掉了。
    let error = previews.text(&file).unwrap_err();
    assert_eq!(error.code, "preview_expired");
}

#[test]
fn a_run_starts_only_with_text_that_can_be_sent_and_saved() {
    let desk = Desk::new();
    let previews = Previews::default();
    let blank = Original::Text { text: " \n".into() };
    let long = Original::Text {
        text: "价".repeat(30_000),
    };
    let secret = Original::Text {
        text: format!("{TEXT} api_key: synthetic-fixture"),
    };
    let replaced = chosen(preview(&previews, "示例报价.txt", TEXT.into()));
    let sheet = workbook(r#"<c r="C2"><v>10</v></c>"#);
    let sheet = chosen(preview(&previews, "示例报价.xlsx", sheet));
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    for (original, code) in [
        (blank, "TEXT_MISSING"),
        (sheet, "TEXT_MISSING"),
        (replaced, "PREVIEW_EXPIRED"),
        (chosen("SAMPLE-1".into()), "PREVIEW_EXPIRED"),
        (long, "rate_source_invalid"),
        (secret, "rate_invalid"),
    ] {
        let started = desk.quote(Deepseek, &vendor.url, &previews, original);
        let error = started.err().unwrap();
        assert_eq!(error.code, code, "{}", error.message);
        // 没有发送，没有记录，名额也让出了。
        assert!(desk.runtime.active().is_none());
        assert_eq!(desk.jobs(), json!({ "running": null, "latest": [] }));
    }
    assert!(vendor.requests.lock().unwrap().is_empty());
}

#[test]
fn a_run_has_the_same_conditions_as_a_task_and_shares_its_place() {
    let missing = |code: &str, change: fn(&Desk)| {
        let desk = Desk::new();
        change(&desk);
        let started = desk.quote(
            Deepseek,
            "http://127.0.0.1:9",
            &Previews::default(),
            pasted(),
        );
        assert_eq!(started.err().unwrap().code, code);
        assert_eq!(desk.jobs(), json!({ "running": null, "latest": [] }));
    };
    missing("KEY_MISSING", |desk| {
        desk.keys.delete(Deepseek.account()).unwrap();
    });
    missing("AGENT_DISABLED", |desk| disable(desk.path()));
    missing("MODEL_CAP_REQUIRED", |desk| set_cap(desk.path(), None));
    missing("MODEL_BUDGET_EXCEEDED", |desk| {
        set_cap(desk.path(), Some("0.01"))
    });
    missing("MODEL_PRICE_MISSING", |desk| {
        let sql = "UPDATE ops_params SET status='voided' WHERE table_name='model.price'";
        assert_eq!(desk.db.execute(sql, []).unwrap(), 2);
    });

    let desk = Desk::new();
    let quote = || {
        desk.quote(
            Deepseek,
            "http://127.0.0.1:9",
            &Previews::default(),
            pasted(),
        )
    };
    let task = || desk.start(Deepseek, "http://127.0.0.1:9", desk.input());
    let (running, _run) = quote().unwrap();
    assert_eq!(desk.jobs()["running"], json!(running));
    assert_eq!(quote().err().unwrap().code, "JOB_RUNNING");
    assert_eq!(task().err().unwrap().code, "JOB_RUNNING");
    drop(_run);
    let (_, _run) = task().unwrap();
    assert_eq!(quote().err().unwrap().code, "JOB_RUNNING");
}

#[test]
fn numbers_that_are_not_in_the_text_are_returned_once_for_correction() {
    let desk = Desk::new();
    let done = desk.recognize(
        Anthropic,
        &Previews::default(),
        pasted(),
        |round, seen| match round {
            1 => {
                let mut dated = east();
                dated["effectiveFrom"] = json!("2099-01-01");
                Say::Calls(vec![drafts(&[invented(), dated])])
            }
            _ => {
                assert_eq!(seen.error(), "value_not_in_text");
                let missing = json!([
                    { "draft": 1, "field": "quote.bands[0].rate", "value": "46" },
                    { "draft": 2, "field": "effectiveFrom", "value": "2099-01-01" },
                ]);
                assert_eq!(seen.results[0].1["detail"], missing);
                Say::Calls(vec![drafts(&[west(), east()])])
            }
        },
    );
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("succeeded -", 2)
    );
    assert_eq!(done.job["records"].as_array().unwrap().len(), 2);
    assert_eq!(done.job["costUsd"], "0.001998");
    let refused = "quote_draft_submit error value_not_in_text";
    assert_eq!(desk.audit(), [refused, "quote_draft_submit ok"]);
}

#[test]
fn a_second_answer_with_invented_numbers_ends_the_run_with_nothing_written() {
    let desk = Desk::new();
    let previews = Previews::default();
    let file = chosen(preview(&previews, "示例报价.txt", TEXT.into()));
    // 另一条是对的也不写：不能只留下一部分。
    let answer = |_: usize, _: &Seen| Say::Calls(vec![drafts(&[east(), invented()])]);
    let done = desk.recognize(Deepseek, &previews, file.clone(), answer);
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("failed VALUE_NOT_IN_TEXT", 2)
    );
    assert_eq!(done.job["records"], json!([]));
    desk.assert_nothing_saved();
    // 原件预览没有用掉，可以改为手动录入。
    assert_eq!(previews.text(&file).unwrap(), TEXT);
}

#[test]
fn other_mistakes_are_explained_and_do_not_use_up_the_correction() {
    let desk = Desk::new();
    let previews = Previews::default();
    let done = desk.recognize(Deepseek, &previews, pasted(), |round, seen| {
        let detail = |code: &str| {
            assert_eq!(seen.error(), code);
            seen.results.last().unwrap().1["detail"].to_string()
        };
        let mut draft = west();
        match round {
            1 => {
                draft.as_object_mut().unwrap().remove("channel");
            }
            2 => {
                let detail = detail("invalid_arguments");
                assert!(
                    detail.contains("第 2 条") && detail.contains("channel"),
                    "{detail}"
                );
                draft = invented();
            }
            3 => {
                assert!(detail("value_not_in_text").contains("46"));
                // 数字都在原文里，但档位没有从低到高。
                draft["quote"]["bands"] =
                    json!([{ "from": "45", "rate": "43.5" }, { "from": "21", "rate": "45" }]);
            }
            _ => {
                let detail = detail("rate_invalid");
                assert!(detail.contains("第 2 条：请填写 1–100 个"), "{detail}");
            }
        }
        Say::Calls(vec![drafts(&[east(), draft])])
    });
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("succeeded -", 4)
    );
    assert_eq!(desk.saved().len(), 2);
}

/// 核对时跳过读不出来的写法，靠平台拒绝。两边认得的写法要一直相同，否则编造的数字会漏过去。
#[test]
fn values_the_check_cannot_read_are_refused_by_the_platform() {
    let desk = Desk::new();
    let run = desk.hold_quote(&Previews::default(), pasted());
    for rate in ["4.6e1", "46元", "４６", "四十六", ""] {
        let mut draft = west();
        draft["quote"]["bands"][0]["rate"] = json!(rate);
        assert_eq!(refused(&run, drafts(&[draft])), "rate_invalid", "{rate}");
    }
    for day in ["2099/01/20", "20990120", "1月20日"] {
        let mut draft = west();
        draft["effectiveTo"] = json!(day);
        assert_eq!(refused(&run, drafts(&[draft])), "rate_invalid", "{day}");
    }
    desk.assert_nothing_saved();
}

#[test]
fn a_model_that_keeps_getting_it_wrong_is_stopped() {
    // 每轮换一种错误，最多四轮。
    let desk = Desk::new();
    let previews = Previews::default();
    let done = desk.recognize(Deepseek, &previews, pasted(), |round, _| {
        let mut draft = west();
        match round % 2 {
            0 => draft["quote"]["currency"] = json!("EUR"),
            _ => draft["period"] = json!("spring"),
        }
        Say::Calls(vec![drafts(&[draft])])
    });
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("failed ROUND_LIMIT", 4)
    );
    desk.assert_nothing_saved();
    // 连续三轮同样的错误。一次最多 20 条。
    drop(desk);
    let desk = Desk::new();
    let many = |_: usize, _: &Seen| Say::Calls(vec![drafts(&vec![west(); 21])]);
    let done = desk.recognize(Deepseek, &previews, pasted(), many);
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("failed TOOL_FAILED", 3)
    );
    desk.assert_nothing_saved();

    let run = desk.hold_quote(&previews, pasted());
    assert_eq!(run.limit, Duration::from_secs(10 * 60));
    assert_eq!(refused(&run, drafts(&[])), "invalid_arguments");
    assert_eq!(
        refused(&run, ("quote_draft_submit", json!({}))),
        "invalid_arguments"
    );
    call(&run, drafts(&vec![west(); 20])).unwrap();
    assert_eq!(desk.saved().len(), 20);
}

#[test]
fn quotes_split_over_several_calls_are_asked_for_again_in_one() {
    let desk = Desk::new();
    let previews = Previews::default();
    let done = desk.recognize(Anthropic, &previews, pasted(), |round, seen| match round {
        1 => Say::Calls(vec![drafts(&[invented()])]),
        2 => Say::Calls(vec![drafts(&[west()]), drafts(&[east()])]),
        _ => {
            // 上一次退回的说明不会再附在这两个调用上。
            for (_, result) in &seen.results[1..] {
                assert_eq!(result["error"]["code"], "too_many_calls");
                assert_eq!(result.get("detail"), None);
            }
            assert_eq!(seen.results.len(), 3);
            Say::Calls(vec![drafts(&[west(), east()])])
        }
    });
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("succeeded -", 3)
    );
    // 同一份原件，只存一次。
    let saved = desk.saved();
    let sources = "SELECT count(*) FROM ops_rate_sources";
    let sources: u32 = desk.db.query_row(sources, [], |r| r.get(0)).unwrap();
    assert_eq!((saved.len(), sources), (2, 1));
}

#[test]
fn only_the_declared_tool_is_executed() {
    let desk = Desk::new();
    let run = desk.hold_quote(&Previews::default(), pasted());
    // 平台有这个工具，但没有声明给这次运行；另一个根本不存在。
    assert_eq!(refused(&run, ("rules_get", json!({}))), "permission_denied");
    assert_eq!(
        refused(&run, ("rate_confirm", json!({}))),
        "permission_denied"
    );
    let audit = [
        "rules_get denied permission_denied",
        "unknown denied permission_denied",
    ];
    assert_eq!(desk.audit(), audit);
    // 任务、租约和原文由平台提供，写了也不接受。
    let mut arguments = drafts(&[west()]).1;
    arguments["originalText"] = json!("改写过的原文");
    assert_eq!(
        refused(&run, ("quote_draft_submit", arguments)),
        "invalid_arguments"
    );
    let mut draft = west();
    draft["kind"] = json!("storage");
    call(&run, drafts(&[draft])).unwrap();
    // 只能写头程报价。
    assert_eq!(desk.saved()[0].detail["kind"], "freight");
}

#[test]
fn nothing_is_written_after_a_stop() {
    // 模型正在回复时停止：它提交的草稿不写入。
    let desk = Desk::new();
    let previews = Previews::default();
    let file = chosen(preview(&previews, "示例报价.txt", TEXT.into()));
    for (reason, end) in [
        ("STOPPED", "cancelled STOPPED"),
        ("SETTINGS_CHANGED", "cancelled SETTINGS_CHANGED"),
    ] {
        let runtime = desk.runtime.clone();
        let done = desk.recognize(Deepseek, &previews, file.clone(), move |_, _| {
            runtime.halt(None, reason);
            Say::Calls(vec![drafts(&[west()])])
        });
        assert_eq!((done.end().as_str(), done.requests.len()), (end, 1));
    }
    // 工具已经在执行，写入之前才停止。
    let run = desk.hold_quote(&previews, file.clone());
    desk.runtime.cancel();
    assert_eq!(refused(&run, drafts(&[west()])), "stopped");
    desk.assert_nothing_saved();
    block_on(run.execute());
    assert_eq!(desk.latest()["errorCode"], "SETTINGS_CHANGED");
    // 停止之后本机数据被独占，例如加载数据库。写不进去的原因仍是停止。
    let run = desk.hold_quote(&previews, file.clone());
    desk.runtime.cancel();
    let error = desk.while_exclusive(|| refused(&run, drafts(&[west()])));
    assert_eq!(error, "storage_unavailable");
    block_on(run.execute());
    assert_eq!(desk.latest()["errorCode"], "SETTINGS_CHANGED");
    assert_eq!(previews.text(&file).unwrap(), TEXT);
}

#[test]
fn a_stop_that_comes_after_the_drafts_were_written_does_not_undo_them() {
    let desk = Desk::new();
    let run = desk.hold_quote(&Previews::default(), pasted());
    call(&run, drafts(&[west()])).unwrap();
    stop(&desk.runtime, desk.path(), &run.slot.id).unwrap();
    run.settle(End::Interrupted, 1, false);
    let job = desk.latest();
    assert_eq!(
        (&job["status"], &job["errorCode"]),
        (&json!("succeeded"), &Value::Null)
    );
    assert_eq!(job["records"], json!([desk.saved()[0].record]));
}

#[test]
fn a_disabled_agent_or_a_replaced_original_ends_the_run() {
    // 模型正在回复时停用。
    let desk = Desk::new();
    let previews = Previews::default();
    let dir = desk.path().to_owned();
    let done = desk.recognize(Deepseek, &previews, pasted(), move |_, _| {
        disable(&dir);
        Say::Calls(vec![drafts(&[west()])])
    });
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("cancelled AGENT_DISABLED", 1)
    );
    assert_eq!(desk.audit(), ["quote_draft_submit denied AGENT_DISABLED"]);
    desk.assert_nothing_saved();
    drop(desk);

    // 模型正在回复时换了原件：不能把草稿附到另一份原件上。
    let desk = Desk::new();
    let file = chosen(preview(&previews, "示例报价.txt", TEXT.into()));
    let other = Arc::<Mutex<Option<Original>>>::default();
    let (shared, replaced) = (previews.clone(), other.clone());
    let done = desk.recognize(Deepseek, &previews, file, move |_, _| {
        let token = preview(&shared, "另一份.txt", TEXT.into());
        *replaced.lock().unwrap() = Some(chosen(token));
        Say::Calls(vec![drafts(&[west()])])
    });
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("failed PREVIEW_EXPIRED", 1)
    );
    desk.assert_nothing_saved();
    let other = other.lock().unwrap().take().unwrap();
    assert_eq!(previews.text(&other).unwrap(), TEXT);

    // 两轮之间停用或换了原件：不再请求模型。
    let vendor = vendor(Deepseek, |_, _| Say::Done);
    let (_, run) = desk.quote(Deepseek, &vendor.url, &previews, other).unwrap();
    preview(&previews, "示例报价.txt", TEXT.into());
    block_on(run.execute());
    assert_eq!(desk.latest()["errorCode"], "PREVIEW_EXPIRED");
    let (_, run) = desk
        .quote(Deepseek, &vendor.url, &previews, pasted())
        .unwrap();
    disable(desk.path());
    block_on(run.execute());
    assert_eq!(desk.latest()["errorCode"], "AGENT_DISABLED");
    assert!(vendor.requests.lock().unwrap().is_empty());
}

#[test]
fn a_failed_write_leaves_nothing_behind_and_keeps_the_original() {
    let desk = Desk::new();
    let previews = Previews::default();
    let file = chosen(preview(&previews, "示例报价.txt", TEXT.into()));
    let full = "CREATE TRIGGER full BEFORE INSERT ON ops_rate_entries
        WHEN new.effective_to='2099-01-16' BEGIN SELECT RAISE(ABORT,'full'); END";
    desk.db.execute(full, []).unwrap();
    let done = desk.recognize(Deepseek, &previews, file.clone(), |_, _| {
        Say::Calls(vec![drafts(&[west()])])
    });
    // 模型改不了本机的问题，不再为它付费请求。
    assert_eq!(
        (done.end().as_str(), done.requests.len()),
        ("failed STORAGE_FAILED", 1)
    );
    // 只记错误码，不带数据库的说明。
    let failed = "quote_draft_submit error storage_unavailable";
    assert_eq!(desk.audit(), [failed]);
    desk.assert_nothing_saved();
    assert_eq!(previews.text(&file).unwrap(), TEXT);
}

/// 本机凭据属于负责人。
struct Owner;

impl OwnerStore for Owner {
    fn register(&self, _: &str) -> std::result::Result<String, String> {
        Ok("SAMPLE-OWNER".into())
    }
    fn identity(&self, _: &str) -> std::result::Result<Option<String>, String> {
        Ok(Some("SAMPLE-OWNER".into()))
    }
}

#[test]
fn drafts_take_effect_only_after_the_owner_confirms_them() {
    let mut desk = Desk::new();
    let done = desk.recognize(Deepseek, &Previews::default(), pasted(), |_, _| {
        Say::Calls(vec![drafts(&[west()])])
    });
    let draft: Revision = serde_json::from_value(done.job["records"][0].clone()).unwrap();
    let published = |db: &Connection| -> u32 {
        let sql = "SELECT count(*) FROM ops_params WHERE table_name='freight_quote'
            AND param_key LIKE '示例货代|空派|美西/%' AND status='active'";
        db.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    rates::bind(&mut desk.db, &Actor::local_human(), &Owner).unwrap();
    let agent = Actor::Agent(registry::builtin(&desk.local()).unwrap().id);
    let denied = rates::confirm(&mut desk.db, &agent, &Owner, &draft).unwrap_err();
    assert_eq!((denied.code, published(&desk.db)), ("owner_required", 0));
    rates::confirm(&mut desk.db, &Actor::local_human(), &Owner, &draft).unwrap();
    // 不区分淡旺季，两季各一条。
    assert_eq!(published(&desk.db), 2);
}

/// 真实模型的验收，步骤见 `docs/validation/issue70.md`。会产生费用，只能手动运行：
/// 密钥从系统钥匙串读取，报价是合成的。`TQ_JOB_MODELS` 的写法与选品任务的验收相同。
#[test]
#[ignore = "会请求真实模型并产生费用，需要钥匙串里的密钥，使用合成数据"]
fn real_models_copy_the_numbers_of_a_synthetic_quote() {
    let models = std::env::var("TQ_JOB_MODELS").expect("设置 TQ_JOB_MODELS 后运行");
    let first = Desk::new();
    for model in models.split(',') {
        let desk = first.twin();
        let choice = real_model(&desk, model);
        let prepare = |dir: &Path, id: &str| plan(dir, &KeyringStore, choice, JobKind::Quote, id);
        let (dir, previews) = (desk.path().into(), Previews::default());
        let started = quote::start(&desk.runtime, dir, &previews, pasted(), prepare);
        let (_, run) = block_on(started).unwrap();
        block_on(run.execute());
        let (job, saved) = (desk.latest(), desk.saved());
        eprintln!("{job}\n{:#?}\n{saved:#?}", desk.audit());
        assert_eq!(job["status"], "succeeded");
        // 名称怎么写、哪条在前由模型决定，数字必须照抄。
        let quotes: Vec<_> = saved.iter().map(|saved| copied(&saved.detail)).collect();
        assert_eq!(quotes.len(), 2);
        for written in [west(), east()] {
            assert!(quotes.contains(&copied(&written)));
        }
        // “1月15日前有效”算不算 15 日，两种理解都可以。
        for saved in &saved {
            assert!(["2099-01-15", "2099-01-16"].contains(&saved.to.as_str()));
        }
    }
}
