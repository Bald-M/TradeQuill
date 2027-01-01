//! 同一产品两版报告的差异：有变化的数字、门禁、文字和参数版本。

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::render::{check_label, COST_FIELDS, SECTIONS};
use super::{
    all_gates, conclusion, content, reviews, score_view, scored, version_summary, ReportVersion,
    Result, Review, Target,
};
use crate::shortlist::ParamRefView;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffValue {
    pub value: Option<String>,
    pub unit: String,
    pub state: String,
    pub reason: Option<String>,
    /// 该数字引用、且另一版没有用同一版本的参数。
    pub params: Vec<ParamRefView>,
    /// 早期版本的三档情景没有记录单件成本用到的参数，这时为 false，不能说参数没有变化。
    pub params_recorded: bool,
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
    /// 两版各自的原因，放行理由也在其中。状态相同时靠它看出变化。
    pub before_reasons: Vec<String>,
    pub after_reasons: Vec<String>,
}

/// 只有一版引用的参数版本。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamsDiff {
    pub before: Vec<ParamRefView>,
    pub after: Vec<ParamRefView>,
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

/// 评分和团队评审不在生成时的六部分里，比较时在同一事务读取。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Assessment {
    pub score: Option<Value>,
    pub reviews: Vec<Review>,
}

impl Assessment {
    /// 不把新计算编号、评审时间或录入顺序当作内容变化。
    fn same(&self, other: &Self) -> bool {
        let scores_match = match (&self.score, &other.score) {
            (None, None) => true,
            (Some(a), Some(b)) => ["total", "band", "dimensions", "lines", "g8Pass"]
                .iter()
                .all(|key| a[*key] == b[*key]),
            _ => false,
        };
        fn by_name(reviews: &[Review]) -> BTreeMap<&str, (i64, &str)> {
            reviews
                .iter()
                .map(|r| (r.reviewer.as_str(), (r.rating, r.comment.as_str())))
                .collect()
        }
        scores_match && by_name(&self.reviews) == by_name(&other.reviews)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDiff {
    pub base: ReportVersion,
    pub target: ReportVersion,
    pub assessments: Option<[Assessment; 2]>,
    pub figures: Vec<FigureDiff>,
    pub gates: Vec<GateDiff>,
    pub texts: Vec<TextDiff>,
    /// 换了版本，但没有随某个有变化的数字列出的参数。
    pub params: ParamsDiff,
    pub unchanged: usize,
    /// 报告摘要、门禁、评分和团队评审内容都相同。没有单列的依据变化也会返回 false。
    pub identical: bool,
}

pub fn compare(conn: &mut Connection, base_id: &str, target_id: &str) -> Result<ReportDiff> {
    let tx = conn.transaction()?;
    let base = Target::read(&tx, base_id)?;
    let target = Target::read(&tx, target_id)?;
    if base.report.candidate_id != target.report.candidate_id {
        return Err("只能对比同一产品的两版报告。".to_string().into());
    }
    // 与报告页同一套门禁，评分规则变化后也一致。
    let read = |version: &Target| -> Result<_> {
        let score = scored(&tx, &version.task.id, &version.report.id)?;
        let rescore = version.rescore(score.as_ref(), &version.snapshot(&tx)?);
        let reviews = reviews(&tx, &version.report.id)?;
        let gates = all_gates(&version.report, score.as_ref(), rescore);
        let verdict = score
            .as_ref()
            .filter(|_| !rescore)
            .and_then(|s| conclusion(&gates, s));
        let summary = version_summary(&version.report, score.as_ref(), &reviews, verdict.as_ref());
        let assessment = Assessment {
            score: score.as_ref().map(score_view),
            reviews,
        };
        Ok((summary, gates, assessment))
    };
    let (left, left_gates, left_scores) = read(&base)?;
    let (right, right_gates, right_scores) = read(&target)?;
    let assessments = (left.band != right.band || !left_scores.same(&right_scores))
        .then_some([left_scores, right_scores]);
    let gates: Vec<_> = left_gates
        .into_iter()
        .zip(right_gates)
        .filter(|(before, after)| {
            (&before.status, &before.reasons) != (&after.status, &after.reasons)
        })
        .map(|(before, after)| GateDiff {
            gate: after.gate,
            label: after.label,
            before: before.status,
            after: after.status,
            before_reasons: before.reasons,
            after_reasons: after.reasons,
        })
        .collect();
    let (before, after) = (content(&tx, base_id)?, content(&tx, target_id)?);
    let (figures, unchanged) = figures(&before, &after);
    Ok(ReportDiff {
        params: params_diff(&before, &after, &figures),
        identical: base.report.content_hash == target.report.content_hash
            && gates.is_empty()
            && assessments.is_none(),
        assessments,
        figures,
        gates,
        texts: texts(&before, &after),
        unchanged,
        base: left,
        target: right,
    })
}

type Used = BTreeMap<(String, String, String, u32), ParamRefView>;

/// 一版内容里引用过的全部参数版本，按表和键排列。
fn used_params(value: &Value, used: &mut Used) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                if name != "params" {
                    used_params(value, used);
                    continue;
                }
                for param in array(value).flat_map(ParamRefView::deserialize) {
                    let ParamRefView {
                        table,
                        key,
                        id,
                        version,
                        ..
                    } = param.clone();
                    used.insert((table, key, id, version), param);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| used_params(item, used)),
        _ => {}
    }
}

fn params_diff(base: &Value, target: &Value, figures: &[FigureDiff]) -> ParamsDiff {
    let (mut before, mut after) = (Used::new(), Used::new());
    used_params(base, &mut before);
    used_params(target, &mut after);
    // 只有一版有的数字不列参数变化，它用到的参数仍要在这里写出来。
    let listed: Vec<&ParamRefView> = figures
        .iter()
        .filter_map(|figure| figure.before.as_ref().zip(figure.after.as_ref()))
        .flat_map(|(before, after)| before.params.iter().chain(&after.params))
        .collect();
    let only = |used: &Used, other: &Used| -> Vec<ParamRefView> {
        used.iter()
            .filter(|(id, param)| !other.contains_key(*id) && !listed.contains(param))
            .map(|(_, param)| param.clone())
            .collect()
    };
    ParamsDiff {
        before: only(&before, &after),
        after: only(&after, &before),
    }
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
    let used = |entry: &Option<Entry>| -> Vec<ParamRefView> {
        let params = entry.iter().flat_map(|entry| &entry.value.params);
        params.cloned().collect()
    };
    let (old, new) = (used(&before), used(&after));
    // 有一版没有记全时，只对比两版都写明的参数，其余不能当成新引用或不再引用。
    let partial = [&before, &after]
        .into_iter()
        .flatten()
        .any(|entry| !entry.value.params_recorded);
    let (label, group) = after
        .as_ref()
        .or(before.as_ref())
        .map(|entry| (entry.label.clone(), entry.group.clone()))
        .unwrap_or_default();
    let side = |entry: Option<Entry>, other: &[ParamRefView]| {
        entry.map(|entry| {
            let mut value = entry.value;
            value.params.retain(|param| {
                let same =
                    |other: &ParamRefView| (&other.id, other.version) == (&param.id, param.version);
                let comparable =
                    |other: &ParamRefView| (&other.table, &other.key) == (&param.table, &param.key);
                !other.iter().any(same) && (!partial || other.iter().any(comparable))
            });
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
        params_recorded: true,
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
        params_recorded: true,
    };
    let entry = Entry {
        label: label.into(),
        group: group.into(),
        value,
        counted: false,
    };
    Some((key, entry))
}

/// 微小市场财务门槛里的数字，不在各段的数字里。前四项由成本和参数算出，后两项直接取自假设。
const FINANCE: [(&str, &str, &str); 6] = [
    ("workflowGross", "流程毛利率", "比例"),
    ("workflowNet", "流程净利率", "比例"),
    ("breakEvenGross", "盈亏平衡毛利率", "比例"),
    ("breakEvenNet", "盈亏平衡净利率", "比例"),
    ("paybackDays", "回款周期", "天"),
    ("investmentCny", "首批投入", "CNY"),
];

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
    // 发货日不变、淡旺季参数改了时，靠这一条说明成本为什么换了时段。
    let season = match content["plannedSeason"].as_str() {
        Some("offPeak") => json!("淡季"),
        Some("peak") => json!("旺季"),
        _ => Value::Null,
    };
    all.extend(fact(
        "options.plannedSeason".into(),
        "计划发货时段",
        "生成条件",
        &season,
    ));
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
    let finance = &content["rules"]["finance"];
    for (field, label, unit) in FINANCE {
        let assumed = matches!(field, "paybackDays" | "investmentCny");
        let figure = json!({ "key": format!("finance.{field}"), "label": label, "unit": unit,
            "state": "ready", "value": finance["details"][field] });
        if figure["value"].is_string() {
            let params = params(&finance["lines"], |item| !assumed || item == label);
            all.push(entry(&figure, "微小市场财务", params));
        }
    }
    let mut add = |figure: &Value, group: &str, recorded: bool| {
        let (key, mut item) = entry(figure, group, source_params(content, figure));
        item.value.params_recorded = recorded;
        all.push((key, item));
    };
    for shock in array(&scenarios["shocks"]) {
        add(shock, "敏感性冲击", true);
    }
    for row in array(&scenarios["rows"]) {
        let group = format!("三档情景 · {}", text(&row["label"]));
        add(&row["units"], &group, true);
        for (side, label) in [("base", "基准"), ("stressed", "压力")] {
            for figure in array(&row[side]) {
                // 单件成本的参数和成本试算的编号一起记录，早期版本两样都没有。
                let recorded = figure["source"]["costCalculationId"].is_string();
                add(figure, &format!("{group} · {label}"), recorded);
            }
        }
    }
    for price in array(&content["sample"]["prices"]) {
        add(price, "Top100 价格", true);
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
                // 与界面的 riskStatus 同一套说法。
                let status = match (risk["decision"].as_str(), risk["status"].as_str()) {
                    (Some("release"), _) => "已放行",
                    (Some("continueWithConditions"), _) => "有条件继续",
                    (Some("needMoreInfo"), _) => "待补资料",
                    (_, Some("exclude")) => "排除",
                    (_, Some("review")) => "须复核",
                    (_, Some("pass")) => "通过",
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
