//! 排雷清单、对标竞品数量和抽样名次。内置第 1 版，负责人可用带生效期的参数替换。

use std::collections::BTreeSet;

use amazon_core::{ParamKey, ParamRecord, ParamSnapshot};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{shortlist::ParamRefView, tools::text_ok};

pub(super) const RECALCULATE: &str = "recalculate";
const CODES: [&str; 5] = [
    "trialListing",
    "samples",
    "negotiate",
    RECALCULATE,
    "ipCheck",
];

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Template {
    /// 由平台解析的参数引用，配置内容不能自行指定。
    #[serde(skip)]
    reference: Option<ParamRefView>,
    pub(super) items: Vec<Item>,
    /// 定款要挑的对标竞品数量。
    pub(super) competitor_min: usize,
    pub(super) competitor_max: usize,
    pub(super) sample_ranks: Ranks,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Item {
    pub(super) code: String,
    pub(super) label: String,
}

/// 从 Top100 样本里取头、腰、尾竞品的名次。
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ranks {
    head: Vec<usize>,
    mid: Vec<usize>,
    tail: Vec<usize>,
}

impl Ranks {
    pub(super) fn iter(&self) -> impl Iterator<Item = (&'static str, usize)> + '_ {
        [
            ("head", &self.head),
            ("mid", &self.mid),
            ("tail", &self.tail),
        ]
        .into_iter()
        .flat_map(|(tier, ranks)| ranks.iter().map(move |rank| (tier, *rank)))
    }
}

pub(super) fn builtin() -> Template {
    let label = |code: &str| match code {
        "trialListing" => "试发布观察 2–3 天",
        "samples" => "至少 3 家供应商拿样",
        "negotiate" => "砍价",
        RECALCULATE => "按样品和谈定的采购价重算利润",
        _ => "人工查询 USPTO 商标与专利",
    };
    Template {
        reference: None,
        items: CODES
            .into_iter()
            .map(|code| Item {
                code: code.into(),
                label: label(code).into(),
            })
            .collect(),
        competitor_min: 3,
        competitor_max: 7,
        sample_ranks: Ranks {
            head: vec![1, 2, 5],
            mid: vec![20, 30],
            tail: vec![70, 90],
        },
    }
}

impl Template {
    /// 让模板要求和生效版本一起参与报告摘要与版本对比。
    pub(super) fn snapshot(&self) -> Value {
        json!({
            "builtinVersion": self.reference.is_none().then_some(1),
            "params": self.reference.as_slice(),
            "settings": self,
        })
    }
}

pub(super) fn saved(content: &Value) -> Option<Template> {
    parse(&content["vettingTemplate"]["settings"])
}

fn parse(value: &Value) -> Option<Template> {
    let template = Template::deserialize(value).ok()?;
    let codes: BTreeSet<_> = template.items.iter().map(|i| i.code.as_str()).collect();
    let ranks: Vec<usize> = template.sample_ranks.iter().map(|(_, rank)| rank).collect();
    let valid = !codes.is_empty()
        && codes.len() == template.items.len()
        && template
            .items
            .iter()
            .all(|i| CODES.contains(&i.code.as_str()) && text_ok(&i.label, 200))
        && template.competitor_min > 0
        && template.competitor_min <= template.competitor_max
        && template.competitor_max <= ranks.len()
        && ranks.iter().all(|rank| (1..=100).contains(rank))
        && ranks.iter().collect::<BTreeSet<_>>().len() == ranks.len();
    valid.then_some(template)
}

/// 从未配置时用内置版本。配置过但未生效或格式不对时报错，不悄悄退回默认值。
pub(super) fn load(records: &[ParamRecord], snapshot: &ParamSnapshot) -> Result<Template, String> {
    let key = ParamKey::new("selection.vetting", "checklist");
    if !records.iter().any(|record| record.key == key) {
        return Ok(builtin());
    }
    let (value, reference) = snapshot
        .json(&key)
        .map_err(|error| format!("排雷清单模板不可用：{error}"))?;
    let mut template = parse(value).ok_or_else(|| {
        "排雷清单模板的内容不符合要求，请负责人核对清单项、竞品数量和抽样名次。".to_string()
    })?;
    template.reference = Some(ParamRefView::from(&reference));
    Ok(template)
}
