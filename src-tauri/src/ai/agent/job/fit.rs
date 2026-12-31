//! 工具已经执行、结果却放不下时，删掉一部分再交给模型：证据从后面整行删，试算只留合计。
//! 编号和扣次都在，模型不必为了看全再查一次。保存的内容和审计仍是完整结果。

use std::collections::BTreeMap;

use serde_json::{
    json,
    value::{to_raw_value, RawValue},
    Value,
};

use crate::ai::agent::MAX_RESULT_BYTES;

/// 试算里每个渠道、每个时段的合计，算不出来时只有 `error`。
const TOTALS: [&str; 9] = [
    "landed",
    "breakEven",
    "complete",
    "purchaseCeiling",
    "cashTied",
    "grossProfit",
    "grossMargin",
    "roi",
    "error",
];
const FEWER_ROWS: &str = "标有 truncated 的原文太长，只给出前 rowsShown 行，共 rowsTotal 行。平台按 evidenceId 用已保存的完整原文计算指标，照常引用即可，不要为了看全再查一次。";
const SMALLER_PAGE: &str = "一页有多条时，把 pageSize 改小可以多看几行。";
const ONLY_TOTALS: &str = "标有 truncated 的试算太长，只给出每个渠道的合计，没有给出头程、配送费、佣金、仓储等明细和参数出处。试算已完整保存，照常引用 calculationId，不要重新试算。要看明细，用 data_query 的 costLines 按 calculationId 分页读取。";

/// 与循环里的检查一致。
pub(super) fn fits(data: &Value) -> bool {
    json!({ "ok": true, "data": data }).to_string().len() <= MAX_RESULT_BYTES
}

/// 放得下就原样返回。不是证据和试算，或删减后仍放不下的，也原样返回。
pub(super) fn fit(data: Value) -> Value {
    if fits(&data) {
        return data;
    }
    fewer_rows(&data)
        .or_else(|| only_totals(&data))
        .unwrap_or(data)
}

/// 每份原文的行最多留同样多的字节，取放得下的最大值。短的原文因此保持完整。
fn fewer_rows(data: &Value) -> Option<Value> {
    // 联网查询不分页，只有列表才提 pageSize。
    let note = match data.get("items") {
        Some(_) => format!("{FEWER_ROWS}{SMALLER_PAGE}"),
        None => FEWER_ROWS.into(),
    };
    let keep = |bytes: usize| {
        let mut data = data.clone();
        for evidence in records(&mut data, "/response/data") {
            cut(evidence, bytes);
        }
        data["note"] = json!(note);
        data
    };
    let sizes: Vec<_> = (0..=MAX_RESULT_BYTES).collect();
    let fitting = sizes.partition_point(|bytes| fits(&keep(*bytes)));
    fitting.checked_sub(1).map(keep)
}

/// 结果本身，或它列出的每一条，只取有这一部分的。
fn records<'a>(data: &'a mut Value, part: &str) -> Vec<&'a mut Value> {
    if data.pointer(part).is_some() {
        return vec![data];
    }
    let items = data.get_mut("items").and_then(Value::as_array_mut);
    let items = items.into_iter().flatten();
    items.filter(|item| item.pointer(part).is_some()).collect()
}

/// 原文只留开头几行，合计不超过 `bytes`。一行都不留时整份去掉。不按行分的原文算一行。
fn cut(evidence: &mut Value, bytes: usize) {
    let original = evidence["response"]["data"].as_str().unwrap_or_default();
    let whole = || (String::new(), usize::from(original.len() <= bytes), 1);
    let (kept, shown, total) = head(original, bytes).unwrap_or_else(whole);
    if shown == total {
        return;
    }
    if shown == 0 {
        evidence["response"] = Value::Null;
    } else {
        evidence["response"]["data"] = json!(kept);
    }
    evidence["truncated"] = json!(true);
    evidence["rowsShown"] = json!(shown);
    evidence["rowsTotal"] = json!(total);
}

/// 留下的原文、留下的行数和总行数。每一行逐字不变，数字不经过浮点。
fn head(original: &str, bytes: usize) -> Option<(String, usize, usize)> {
    let mut fields: BTreeMap<String, &RawValue> = serde_json::from_str(original).ok()?;
    let mut names = ["items", "reviews"].into_iter();
    let name = names.find(|name| fields.contains_key(*name))?;
    let rows: Vec<&RawValue> = serde_json::from_str(fields[name].get()).ok()?;
    let mut used = 0;
    let within = rows.iter().take_while(|row| {
        used += row.get().len();
        used <= bytes
    });
    let shown = within.count();
    let kept = to_raw_value(&rows[..shown]).ok()?;
    fields.insert(name.into(), &kept);
    Some((serde_json::to_string(&fields).ok()?, shown, rows.len()))
}

/// 试算只留每个渠道、每个时段的合计。
fn only_totals(data: &Value) -> Option<Value> {
    let mut data = data.clone();
    for trial in records(&mut data, "/output/rows") {
        for row in trial["output"]["rows"].as_array_mut()? {
            for season in ["offPeak", "peak"] {
                let cell = row[season].as_object_mut()?;
                cell.retain(|name, _| TOTALS.contains(&name.as_str()));
            }
        }
        trial.as_object_mut()?.remove("paramRefs");
        trial["truncated"] = json!(true);
    }
    data["note"] = json!(ONLY_TOTALS);
    fits(&data).then_some(data)
}
