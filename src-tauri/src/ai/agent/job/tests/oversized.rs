//! 工具已经执行、结果却超过单个上限时，模型仍拿到编号、扣次和合计，能接着做下去。

use super::*;
use amazon_ops::{evidence, tools::SourceReply};
use replaceable::{in_batches, online};
use scope::{hold, screen};
use serde_json::value::RawValue;

const LIMIT: usize = 32 * 1024;
/// 试算删减后，每个渠道、每个时段留下的合计。
const TOTALS: [&str; 8] = [
    "breakEven",
    "cashTied",
    "complete",
    "grossMargin",
    "grossProfit",
    "landed",
    "purchaseCeiling",
    "roi",
];

/// 按交给模型的样子算大小。
fn size(data: &Value) -> usize {
    json!({ "ok": true, "data": data }).to_string().len()
}

/// 类目前 100 名的原文，字段与联网查询固定请求的一样，标题 80 字。第一名另带规则要用的指标。
fn top_100() -> String {
    let row = |n: u32| {
        json!({ "asin": format!("B0TEST{n:04}"), "title": "S".repeat(80), "currency": "USD",
            "price": 21.99, "bsr": n, "rating": 4.5, "monthlySales": 5000 - n,
            "monthlySalesScope": "representative_variant", "nodeIdPath": "100:200:300",
            "pkgDimensions": "11.0 x 7.9 x 2.4 inches", "pkgWeight": "1.2 pounds" })
    };
    let mut rows: Vec<Value> = (1..=100).map(row).collect();
    let Value::Object(extra) = json!({ "listingTop3Units": 300, "listingTop100Units": 1000,
        "brandTop3Units": 310, "brandTop100Units": 1000, "sellerTop3Units": 320,
        "sellerTop100Units": 1000, "coreKeywordCpcUsd": "0.61", "amazonRetailTop5": 0,
        "amazonBasicsInHead": 0, "vcInHead": 0 })
    else {
        unreachable!()
    };
    rows[0].as_object_mut().unwrap().extend(extra);
    let page = json!({ "cursor": 0, "size": 100, "truncated": false });
    let original = json!({ "dataMode": "NEAR_30_DAYS", "items": rows, "page": page });
    // 末尾的零经过浮点就没了，用来确认留下的行逐字不变。
    original.to_string().replace("21.99", "21.990")
}

/// `B0TEST0001` 的评论原文。
fn reviews(count: usize, words: usize) -> String {
    let row = json!({ "asin": "B0TEST0001", "content": "好".repeat(words), "star": 4 });
    json!({ "reviews": vec![row; count], "totalReviewCount": 190 }).to_string()
}

fn save(desk: &mut Desk, tool: &str, arguments: Value, response: String) {
    let input = evidence::NewEvidence {
        task_id: Some(desk.task.clone()),
        source: "sellersprite".into(),
        tool: tool.into(),
        arguments,
        response,
        device: "fixture".into(),
        quota_used: 1,
    };
    evidence::record(&mut desk.db, &Actor::Platform, input).unwrap();
}

/// 交给模型的原文有几行。只能从后面删，留下的与完整原文逐字相同。
#[track_caller]
fn rows(given: &Value, original: &str, field: &str) -> usize {
    assert_eq!(given["response"]["trust"], "untrusted");
    let text = given["response"]["data"].as_str().unwrap();
    let fields: HashMap<String, &RawValue> = serde_json::from_str(text).unwrap();
    let rows: Vec<&RawValue> = serde_json::from_str(fields[field].get()).unwrap();
    let rows: Vec<_> = rows.into_iter().map(RawValue::get).collect();
    assert!(original.contains(&format!("[{}", rows.join(","))));
    rows.len()
}

/// 把试算方案换成这些渠道，报价照抄样本里的空运。最后一个渠道没有报价。
fn ship_by(desk: &mut Desk, channels: &[String]) {
    for season in ["off_peak", "peak"] {
        let sql = "SELECT value FROM ops_params WHERE table_name='freight_quote' AND param_key=?1";
        let sample = [format!("air/{season}")];
        let quote: String = desk.db.query_row(sql, sample, |row| row.get(0)).unwrap();
        for channel in &channels[..channels.len() - 1] {
            let input = params::ParamInput {
                id: None,
                version: 1,
                table: "freight_quote".into(),
                key: format!("{channel}/{season}"),
                content: params::Content::Json(serde_json::from_str(&quote).unwrap()),
                effective_from: "2026-01-01".into(),
                effective_to: None,
                status: params::Status::Active,
                document: Some("合成样本".into()),
            };
            params::save(&mut desk.db, &Actor::local_human(), input).unwrap();
        }
    }
    let sql = "UPDATE ops_params SET value=json_set(value,'$.channels',json(?1))
        WHERE table_name='selection.costPlan'";
    let changed = desk.db.execute(sql, [json!(channels).to_string()]);
    assert_eq!(changed.unwrap(), 1);
}

#[test]
fn a_full_category_list_and_many_channels_still_end_in_review() {
    let few: Vec<_> = (1..=12).map(|n| format!("sample-{n}")).collect();
    // 平台允许的最多渠道和最长名称。
    let most: Vec<_> = (10..26)
        .map(|n| format!("{n}{}", "渠".repeat(126)))
        .collect();
    for channels in [few, most] {
        let mut desk = Desk::new();
        let query = json!({ "marketplace": "US", "categoryId": "100:200:300", "categoryIdExact": true,
            "bestSellingVariant": true, "orderField": "total_units", "desc": true,
            "page": { "size": 100 } });
        save(&mut desk, "asin_list", query, top_100());
        ship_by(&mut desk, &channels);
        let done = desk.run(Deepseek, online(&desk), |round, seen| {
            let Say::Calls(mut calls) = in_batches(round, seen) else {
                panic!("每一轮都应有调用")
            };
            if round == 4 {
                calls.push(("data_query", json!({ "kind": "costs" })));
            }
            Say::Calls(calls)
        });
        assert_eq!(done.end(), "succeeded -");
        selection::assert_draft(&desk.db, &desk.task, desk.path());

        // 类目下有两份证据，长的只给前面几行，短的完整。
        let seen = Seen::read(Deepseek, done.requests.last().unwrap());
        let cached = &seen.data("cache_lookup")["items"];
        let shown = rows(&cached[0], &top_100(), "items");
        assert!((1..100).contains(&shown));
        assert_eq!(cached[0]["rowsShown"], shown);
        assert_eq!(cached[0]["rowsTotal"], 100);
        assert_eq!(cached[1].get("truncated"), None);

        // 只存了一条试算，第一次就拿到编号和每个渠道的合计。
        let sql = "SELECT uid FROM ops_calculations";
        let mut saved = desk.db.prepare(sql).unwrap();
        let saved = saved.query_map([], |row| row.get::<_, String>(0)).unwrap();
        let saved: Vec<_> = saved.map(|id| id.unwrap()).collect();
        assert_eq!(saved.len(), 1);
        let full = params::get_calculation(&desk.db, &saved[0]).unwrap();
        for given in [
            seen.data("cost_estimate"),
            &seen.data("data_query")["items"][0],
        ] {
            assert_eq!(given["calculationId"], *saved[0]);
            assert_eq!(given["asOf"], "2026-05-01");
            assert_eq!(given["truncated"], true);
            assert_eq!(
                given["output"]["plannedSeason"],
                full.output["plannedSeason"]
            );
            let given = given["output"]["rows"].as_array().unwrap();
            let full = full.output["rows"].as_array().unwrap();
            assert_eq!(given.len(), channels.len());
            for (given, full) in given.iter().zip(full) {
                assert_eq!(given["channel"], full["channel"]);
                let names = match given["channel"] == channels[channels.len() - 1] {
                    true => &["error"][..],
                    false => &TOTALS,
                };
                for season in ["offPeak", "peak"] {
                    let cell = given[season].as_object().unwrap();
                    assert!(cell.keys().eq(names));
                    assert!(cell
                        .iter()
                        .all(|(name, value)| full[season][name] == *value));
                }
            }
        }
        for tool in ["cost_estimate", "data_query"] {
            let note = seen.data(tool)["note"].as_str().unwrap();
            assert!(note.contains("costLines"));
        }
    }
}

#[test]
fn a_paid_list_that_is_too_long_still_leads_to_a_candidate() {
    let mut desk = Desk::new();
    let raise = "UPDATE ops_params SET value=json_set(value,'$.quotaBudget',10)
        WHERE table_name='selection.playbook'";
    desk.db.execute(raise, []).unwrap();
    let input = online(&desk);
    let (_, run) = desk.start(Deepseek, "http://127.0.0.1:9", input).unwrap();
    let query = json!({ "tool": "asin_list", "arguments": {
        "marketplace": "US", "categoryId": "100:200:300", "bestSellingVariant": true } });

    // 只把联网那一步换成合成的原文，扣次和保存都由平台照常完成。
    let (task, lease) = run.host.claim().unwrap();
    let mut paid = query.clone();
    paid["taskId"] = json!(task);
    paid["leaseId"] = json!(lease);
    let caller = Caller {
        id: run.host.agent().into(),
        unique_name: None,
        can_submit: true,
    };
    let source = TOOLS.iter().find(|tool| tool.name == "source_query");
    let reply = SourceReply {
        raw: top_100(),
        device: "fixture".into(),
        units: 3,
    };
    let source = source.unwrap();
    let full = source.call_with_source(&mut desk.db, &caller, paid, |_, _| Ok(reply));
    let full = full.unwrap();
    assert!(size(&full) > LIMIT);

    // 除了原文，其余内容一项不少，扣次与账本一致。再多一行就放不下。
    let given = run.host.deliver("source_query", full.clone()).unwrap();
    assert!((LIMIT - 500..=LIMIT).contains(&size(&given)));
    let mut expected = full.clone();
    expected["response"] = given["response"].clone();
    expected["truncated"] = json!(true);
    expected["rowsShown"] = json!(rows(&given, &top_100(), "items"));
    expected["rowsTotal"] = json!(100);
    expected["note"] = given["note"].clone();
    assert_eq!(given, expected);
    let sql = "SELECT quota_used FROM ops_usage WHERE uid=?1 AND evidence_id=?2 AND cached=0";
    let ids = ["usageId", "evidenceId"].map(|name| given[name].as_str().unwrap());
    let charged: u32 = desk.db.query_row(sql, ids, |row| row.get(0)).unwrap();
    assert_eq!((charged, &given["quotaUsed"]), (3, &json!(3)));

    // 之后重查命中缓存，读缓存和读证据也一样。
    for call in [
        ("source_query", query),
        cached(),
        ("data_query", json!({ "kind": "evidence" })),
    ] {
        let name = call.0;
        let given = ask(&run, call).unwrap();
        assert!(size(&given) <= LIMIT, "{name}");
        // 联网查询不分页，不提 pageSize。
        let note = given["note"].as_str().unwrap();
        assert!(note.contains("evidenceId"));
        assert_eq!(note.contains("page"), name != "source_query", "{name}");
        let given = given.get("items").map_or(&given, |items| &items[0]);
        assert_eq!(given["evidenceId"], full["evidenceId"], "{name}");
        assert_eq!(given["truncated"], true);
        assert_eq!(given["rowsShown"], rows(given, &top_100(), "items"));
        assert_eq!(given["rowsTotal"], 100);
    }

    let item = json!({ "asin": "B0TEST0001", "evidenceId": full["evidenceId"] });
    ask(&run, ("candidates_submit", json!({ "items": [item] }))).unwrap();
    ask(&run, advance("pricing")).unwrap();
    assert_eq!(desk.task().status, Stage::Pricing);
    // 指标来自保存的 100 行，不是模型看到的那几行。
    let candidates = candidates::list(&desk.db, &desk.task).unwrap();
    let metric = |name: &str| {
        let mut metrics = candidates[0].metrics.iter();
        metrics
            .find(|metric| metric.name == name)
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(metric("top100_monthly_units"), "494950");
    assert_eq!(metric("rank5_monthly_units"), "4995");
}

#[test]
fn several_originals_share_the_space_and_a_row_that_never_fits_is_left_out() {
    let mut desk = Desk::new();
    let (review, detail) = ("asin_review_list", "asin_detail");
    let query = json!({ "marketplace": "US", "asin": "B0TEST0001" });
    let long = [reviews(100, 200), reviews(100, 100)];
    let short = json!({ "items": [{ "asin": "B0TEST0001", "price": 12.39 }] }).to_string();
    save(&mut desk, review, query.clone(), long[0].clone());
    save(&mut desk, detail, query.clone(), short.clone());
    save(&mut desk, review, query.clone(), long[1].clone());
    let run = hold(&desk);
    let lookup = || {
        let arguments = json!({ "source": "asin", "value": "B0TEST0001" });
        let given = ask(&run, ("cache_lookup", arguments)).unwrap();
        assert!(size(&given) <= LIMIT);
        given["items"].as_array().unwrap().clone()
    };
    // 最近保存的在前。两份长的各留一半，每行长一倍的行数就少一半，短的完整。
    let items = lookup();
    let shown = [&items[0], &items[2]].map(|item| item["rowsShown"].as_u64().unwrap());
    assert_eq!(rows(&items[0], &long[1], "reviews") as u64, shown[0]);
    assert_eq!(rows(&items[2], &long[0], "reviews") as u64, shown[1]);
    assert!(shown[1] > 10 && (shown[1] + 5..shown[1] * 2).contains(&shown[0]));
    assert_eq!(items[1]["response"]["data"], short);
    assert_eq!(items[1].get("truncated"), None);
    // 行以外的内容也在。
    let data = items[0]["response"]["data"].as_str().unwrap();
    assert!(data.contains(r#""totalReviewCount":190"#));

    // 只有一行也放不下时不给原文，编号和扣次照样给，也不挤掉别的证据。
    save(&mut desk, review, query, reviews(1, LIMIT / 3));
    let items = lookup();
    assert!(items[0]["evidenceId"].is_string() && items[0]["usageId"].is_string());
    assert_eq!(items[0]["quotaUsed"], 0);
    assert_eq!(items[0]["response"], Value::Null);
    let counts = [&items[0]["rowsShown"], &items[0]["rowsTotal"]];
    assert_eq!(counts, [&json!(0), &json!(1)]);
    assert!(rows(&items[1], &long[1], "reviews") > 10);
    assert_eq!(items[2]["response"]["data"], short);
}

#[test]
fn a_tool_without_pages_does_not_suggest_paging() {
    let desk = Desk::new();
    let sql = "UPDATE ops_params SET value=json_set(value,'$.steps',json(?1))
        WHERE table_name='selection.playbook' AND param_key='pricing'";
    let steps = json!(vec!["核".repeat(1024); 32]).to_string();
    assert_eq!(desk.db.execute(sql, [steps]).unwrap(), 1);
    let run = hold(&desk);
    screen(&run, json!([]));
    let error = ask(&run, advance("pricing")).unwrap_err();
    assert_eq!(error.code, "result_too_large");
    assert!(!error.message.contains("page"));
    // 能分页的照旧由循环提示分页。
    let long = json!({ "items": ["x".repeat(LIMIT)] });
    assert!(run.host.deliver("data_query", long.clone()).is_ok());
    assert!(run.host.deliver("rules_get", long).is_err());
    // 平台已经执行：审计记为成功，停在这里的原因也按新的阶段判断。
    assert_eq!(desk.audit().last().unwrap(), "task_progress ok");
    assert_eq!(desk.task().status, Stage::Pricing);
    assert_eq!(run.host.unfinished(), "PRICE_MISSING");
}
