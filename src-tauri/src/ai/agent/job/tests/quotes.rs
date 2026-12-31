//! 报价识别：发送什么、核对什么、写入什么，以及什么时候一条都不写。

use super::*;
use crate::rate_commands::{
    tests::{preview, workbook},
    Original, Previews,
};
use amazon_ops::rates::{self, OwnerStore, Revision};
use quote::QuoteHost;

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

/// 代替模型调用一次工具，返回错误码。
#[track_caller]
fn refused(run: &Run<QuoteHost>, (name, arguments): Call) -> &'static str {
    let Value::Object(arguments) = arguments else {
        panic!("参数必须是对象")
    };
    block_on(run.host.call(name, arguments)).unwrap_err().code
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
                "finishedAt": job["finishedAt"], "records": records })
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
        Say::Calls(vec![drafts(&[west()])])
    });
    assert_eq!(done.end(), "succeeded -");
    let [saved] = <[Saved; 1]>::try_from(desk.saved()).unwrap();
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
