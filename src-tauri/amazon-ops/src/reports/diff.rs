//! 同一产品两版报告的差异：有变化的数字、门禁和文字，以及数字引用的参数版本变化。

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::render::{check_label, COST_FIELDS, SECTIONS};
use super::{
    all_gates, content, find, scored, version_view, GateView, ReportVersion, Result, Stored,
};
use crate::shortlist::{self, ParamRefView};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffValue {
    pub value: Option<String>,
    pub unit: String,
    pub state: String,
    pub reason: Option<String>,
    /// 该数字引用、且另一版没有用同一版本的参数。
    pub params: Vec<ParamRefView>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FigureDiff {
    pub key: String,
    pub label: String,
    pub group: String,
    /// 为空表示该版没有这一项。
    pub before: Option<DiffValue>,
    pub after: Option<DiffValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GateDiff {
    pub gate: String,
    pub label: String,
    pub before: String,
    pub after: String,
}

/// 一段里有变化的文字：分析、产品资料、打勾理由、风险判定和成本提示。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextDiff {
    pub section: &'static str,
    pub title: &'static str,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDiff {
    pub base: ReportVersion,
    pub target: ReportVersion,
    pub figures: Vec<FigureDiff>,
    pub gates: Vec<GateDiff>,
    pub texts: Vec<TextDiff>,
    pub unchanged: usize,
}

pub fn compare(conn: &mut Connection, base_id: &str, target_id: &str) -> Result<ReportDiff> {
    let tx = conn.transaction()?;
    let base = find(&tx, base_id)?;
    let target = find(&tx, target_id)?;
    if base.candidate_id != target.candidate_id {
        return Err("只能对比同一产品的两版报告。".to_string().into());
    }
    let task_id = shortlist::candidate_task(&tx, &base.candidate_id)?;
    let gates = |report: &Stored| -> Result<Vec<GateView>> {
        let score = scored(&tx, &task_id, &report.id)?;
        Ok(all_gates(report, score.as_ref(), false))
    };
    let gates = gates(&base)?
        .into_iter()
        .zip(gates(&target)?)
        .filter(|(before, after)| before.status != after.status)
        .map(|(before, after)| GateDiff {
            gate: after.gate,
            label: after.label,
            before: before.status,
            after: after.status,
        })
        .collect();
    let (before, after) = (content(&tx, base_id)?, content(&tx, target_id)?);
    let (figures, unchanged) = figures(&before, &after);
    Ok(ReportDiff {
        figures,
        gates,
        texts: texts(&before, &after),
        unchanged,
        base: version_view(&tx, &task_id, &base)?,
        target: version_view(&tx, &task_id, &target)?,
    })
}

struct Entry {
    label: String,
    group: String,
    value: DiffValue,
    /// 生成条件、竞品名单和不可用原因只列变化，不计入没有变化的数字。
    counted: bool,
}

fn figures(base: &Value, target: &Value) -> (Vec<FigureDiff>, usize) {
    let mut before: BTreeMap<String, Entry> = entries(base).into_iter().collect();
    let mut changes = Vec::new();
    let mut unchanged = 0;
    for (key, after) in entries(target) {
        match before.remove(&key) {
            Some(before) if same(&before.value, &after.value) => {
                unchanged += usize::from(after.counted);
            }
            before => changes.push(change(key, before, Some(after))),
        }
    }
    changes.extend(
        before
            .into_iter()
            .map(|(key, old)| change(key, Some(old), None)),
    );
    (changes, unchanged)
}

fn same(before: &DiffValue, after: &DiffValue) -> bool {
    (&before.value, &before.unit, &before.state, &before.reason)
        == (&after.value, &after.unit, &after.state, &after.reason)
}

fn change(key: String, before: Option<Entry>, after: Option<Entry>) -> FigureDiff {
    let used = |entry: &Option<Entry>| -> Vec<(String, u32)> {
        let params = entry.iter().flat_map(|entry| &entry.value.params);
        params
            .map(|param| (param.id.clone(), param.version))
            .collect()
    };
    let (old, new) = (used(&before), used(&after));
    let (label, group) = after
        .as_ref()
        .or(before.as_ref())
        .map(|entry| (entry.label.clone(), entry.group.clone()))
        .unwrap_or_default();
    let side = |entry: Option<Entry>, other: &[(String, u32)]| {
        entry.map(|entry| {
            let mut value = entry.value;
            value
                .params
                .retain(|param| !other.contains(&(param.id.clone(), param.version)));
            value
        })
    };
    FigureDiff {
        key,
        label,
        group,
        before: side(before, &new),
        after: side(after, &old),
    }
}

fn array(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

fn params(lines: &Value, used: impl Fn(&str) -> bool) -> Vec<ParamRefView> {
    let mut params = Vec::new();
    for line in array(lines).filter(|line| used(line["item"].as_str().unwrap_or_default())) {
        for param in array(&line["params"]).flat_map(ParamRefView::deserialize) {
            if !params.contains(&param) {
                params.push(param);
            }
        }
    }
    params
}

fn source_params(content: &Value, figure: &Value) -> Vec<ParamRefView> {
    let source = &figure["source"];
    match source["kind"].as_str() {
        Some("rule") => params(&content["rules"][text(&source["rule"])]["lines"], |_| true),
        Some("calculation") => params(&source["lines"], |_| true),
        _ => Vec::new(),
    }
}

fn entry(figure: &Value, group: &str, params: Vec<ParamRefView>) -> (String, Entry) {
    let value = DiffValue {
        value: figure["value"].as_str().map(String::from),
        unit: text(&figure["unit"]),
        state: text(&figure["state"]),
        reason: figure["reason"].as_str().map(String::from),
        params,
    };
    let entry = Entry {
        label: text(&figure["label"]),
        group: group.into(),
        value,
        counted: true,
    };
    (text(&figure["key"]), entry)
}

fn fact(key: String, label: &str, group: &str, value: &Value) -> Option<(String, Entry)> {
    let value = DiffValue {
        value: Some(value.as_str()?.into()),
        unit: String::new(),
        state: "ready".into(),
        reason: None,
        params: Vec::new(),
    };
    let entry = Entry {
        label: label.into(),
        group: group.into(),
        value,
        counted: false,
    };
    Some((key, entry))
}

/// 一版里全部可对比的内容，按报告里的顺序。
fn entries(content: &Value) -> Vec<(String, Entry)> {
    let mut all = Vec::new();
    for (key, label) in [
        ("shipOn", "计划发货日"),
        ("channel", "渠道"),
        ("dailySales", "目标日销"),
        ("peakStartOn", "旺季开始日期"),
    ] {
        all.extend(fact(
            format!("options.{key}"),
            label,
            "生成条件",
            &content[key],
        ));
    }
    for section in array(&content["sections"]) {
        for figure in array(&section["figures"]) {
            let params = source_params(content, figure);
            all.push(entry(figure, &text(&section["title"]), params));
        }
    }
    let cost = &content["cost"];
    all.extend(fact(
        "cost.reason".into(),
        "不可用原因",
        "成本结构",
        &cost["reason"],
    ));
    for row in array(&cost["rows"]) {
        let channel = text(&row["channel"]);
        for (season, label, prefix) in [("offPeak", "淡季", "off_peak"), ("peak", "旺季", "peak")]
        {
            let cell = &row[season];
            let group = format!("成本结构 · {channel} · {label}");
            let key = format!("cost.{channel}.{season}.error");
            all.extend(fact(key, "不可用原因", &group, &cell["error"]));
            for (figure, (_, _, formula)) in array(&cell["figures"]).zip(COST_FIELDS) {
                let own = format!("{channel}/{prefix}/{formula}");
                let params = params(&cell["lines"], |item| {
                    item.starts_with(&own) || item.starts_with(formula)
                });
                all.push(entry(figure, &group, params));
            }
        }
    }
    let scenarios = &content["scenarios"];
    let reason = &scenarios["reason"];
    all.extend(fact(
        "scenario.reason".into(),
        "不可用原因",
        "三档情景",
        reason,
    ));
    let mut add = |figure: &Value, group: &str| {
        all.push(entry(figure, group, source_params(content, figure)));
    };
    for shock in array(&scenarios["shocks"]) {
        add(shock, "敏感性冲击");
    }
    for row in array(&scenarios["rows"]) {
        let group = format!("三档情景 · {}", text(&row["label"]));
        add(&row["units"], &group);
        for (side, label) in [("base", "基准"), ("stressed", "压力")] {
            for figure in array(&row[side]) {
                add(figure, &format!("{group} · {label}"));
            }
        }
    }
    for price in array(&content["sample"]["prices"]) {
        add(price, "Top100 价格");
    }
    for row in array(&content["sample"]["competitors"]) {
        let group = format!("竞品样本 · 第 {} 名", row["rank"]);
        let key = format!("sample.{}.asin", row["rank"]);
        all.extend(fact(key, "ASIN", &group, &row["asin"]));
        for figure in [&row["price"], &row["monthlySales"]] {
            all.push(entry(figure, &group, Vec::new()));
        }
    }
    all
}

fn texts(base: &Value, target: &Value) -> Vec<TextDiff> {
    let only = |from: &[String], other: &[String]| {
        let parts: Vec<&str> = from
            .iter()
            .filter(|part| !other.contains(part))
            .map(String::as_str)
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n"))
    };
    SECTIONS
        .into_iter()
        .filter_map(|(section, title)| {
            let (old, new) = (parts(base, section), parts(target, section));
            let (before, after) = (only(&old, &new), only(&new, &old));
            (before.is_some() || after.is_some()).then_some(TextDiff {
                section,
                title,
                before,
                after,
            })
        })
        .collect()
}

fn parts(content: &Value, section: &str) -> Vec<String> {
    let mut parts: Vec<String> = array(&content["sections"])
        .filter(|item| item["code"] == section)
        .filter_map(|item| item["analysis"]["text"].as_str().map(String::from))
        .collect();
    match section {
        "product" => {
            let product = &content["product"];
            for (field, label) in [
                ("titleZh", "中文品名"),
                ("titleEn", "英文品名"),
                ("category", "类目"),
                ("notes", "备注"),
                ("offerUrl", "货源链接"),
            ] {
                if let Some(value) = product[field].as_str() {
                    parts.push(format!("{label}：{value}"));
                }
            }
            for check in array(&content["checks"]) {
                let label = check_label(check["code"].as_str().unwrap_or_default());
                let result = if check["passed"] == true {
                    "通过"
                } else {
                    "未通过"
                };
                parts.push(format!("{label}：{result}，{}", text(&check["reason"])));
            }
        }
        "cost" => parts.extend(array(&content["cost"]["warnings"]).map(text)),
        "ip" => {
            for risk in array(&content["risks"]) {
                let level = risk["level"].as_str().unwrap_or("未分级");
                let status = match risk["status"].as_str() {
                    Some("pass") => "通过",
                    Some("review") => "须复核",
                    Some("exclude") => "排除",
                    _ => "待判定",
                };
                let mut line = format!("风险 {level} {}：{status}", text(&risk["label"]));
                for detail in [&risk["note"], &risk["decidedReason"]] {
                    if let Some(detail) = detail.as_str().filter(|text| !text.is_empty()) {
                        line = format!("{line}，{detail}");
                    }
                }
                parts.push(line);
            }
        }
        _ => {}
    }
    parts
}
