//! 从报告各段已引用的商品证据读取选填指标，不读取别的任务、商品或未引用的查询。
//! 月销量榜只有在 BSR 名次也恰好覆盖 1–100 时才同时是 BSR 前百。

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::Transaction;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{d, from_evidence, Figure, Sample, Suggestion};
use crate::tools::{self, submit};

const NO_BSR: &str = "缺少同一类目 BSR 第 1–100 名的完整样本，不能用月销量排名代替。";

fn price_range(mut prices: impl Iterator<Item = Decimal>) -> Option<String> {
    let first = prices.next()?;
    let (low, high) = prices.fold((first, first), |(low, high), price| {
        (low.min(price), high.max(price))
    });
    Some(format!("{}–{} USD", d(low), d(high)))
}

impl Sample {
    fn bsr_sample(&self) -> Result<Option<&str>, &'static str> {
        let mut ranks = BTreeSet::new();
        for rank in self.rows.iter().filter_map(|row| row.bsr.as_ref()) {
            ranks.insert(
                *rank
                    .as_ref()
                    .map_err(|_| "样本中的 BSR 名次必须是正整数。")?,
            );
        }
        Ok(self
            .evidence_id
            .as_deref()
            .filter(|_| ranks.into_iter().eq(1..=100)))
    }

    pub(super) fn bsr_prices(&self) -> Figure {
        let key = "cost.bsrPriceRange";
        let label = "BSR 前 100 售价区间";
        let id = match self.bsr_sample() {
            Ok(Some(id)) => id,
            Ok(None) => return Figure::missing(key, label, NO_BSR),
            Err(reason) => return Figure::invalid(key, label, reason),
        };
        if self.invalid_price() {
            return Figure::invalid(key, label, "BSR 前 100 中有商品的美元售价不是有效的正数。");
        }
        let prices = self
            .rows
            .iter()
            .map(|row| row.price.as_ref()?.as_ref().ok().copied())
            .collect::<Option<Vec<_>>>();
        match prices.and_then(|prices| price_range(prices.into_iter())) {
            Some(range) => Figure::ready(key, label, range, "", from_evidence(id)),
            None => Figure::missing(key, label, "BSR 前 100 中有商品缺少美元售价。"),
        }
    }

    fn total_units(&self) -> u64 {
        self.rows.iter().map(|r| u64::from(r.monthly_sales)).sum()
    }

    pub(super) fn bsr_units(&self) -> Figure {
        let key = "competition.bsrUnits";
        let label = "BSR 前 100 近 30 天销量（畅销变体）";
        let id = match self.bsr_sample() {
            Ok(Some(id)) => id,
            Ok(None) => return Figure::missing(key, label, NO_BSR),
            Err(reason) => return Figure::invalid(key, label, reason),
        };
        Figure::ready(
            key,
            label,
            self.total_units().to_string(),
            "件",
            from_evidence(id),
        )
        .estimated()
    }

    pub(super) fn retail_share(&self) -> Figure {
        let (key, label) = ("competition.retailShare", "自营份额");
        let Some(id) = self.evidence_id.as_deref() else {
            return Figure::missing(key, label, "缺少月销量前百的完整样本。");
        };
        if self
            .rows
            .iter()
            .any(|row| matches!(row.retail, Some(Err(_))))
        {
            return Figure::invalid(key, label, "样本中是否为亚马逊自营的标记必须是布尔值。");
        }
        if self.rows.iter().any(|row| row.retail.is_none()) {
            return Figure::missing(
                key,
                label,
                "月销量前百的卖家类型不全，无法计算自营销量占比。Top5 自营个数另列。",
            );
        }
        let retail: u64 = self
            .rows
            .iter()
            .filter(|r| matches!(r.retail, Some(Ok(true))))
            .map(|r| u64::from(r.monthly_sales))
            .sum();
        let Some(share) = Decimal::from(retail).checked_div(Decimal::from(self.total_units()))
        else {
            return Figure::missing(key, label, "前百销量合计为零，无法计算自营份额。");
        };
        let mut figure = Figure::ready(key, label, d(share), "比例", from_evidence(id)).estimated();
        figure
            .notes
            .push("自营份额按月销量前百的畅销代表变体计算，用自营销量除以前百总销量。".into());
        figure
    }
}

/// 商品证据中的补充字段只供报告使用，不进入筛选规则或定款门槛。
#[derive(Default)]
pub(super) struct Attached {
    values: BTreeMap<&'static str, Result<(String, String), &'static str>>,
    pub(super) trend: Vec<Figure>,
}

impl Attached {
    pub(super) fn read(
        tx: &Transaction<'_>,
        task: &str,
        asin: &str,
        drafts: &BTreeMap<String, Suggestion>,
    ) -> Self {
        let mut sources = BTreeMap::<&str, BTreeSet<&str>>::new();
        for section in ["cost", "competition", "lifecycle"] {
            if let Some(draft) = drafts.get(section) {
                for id in &draft.basis.evidence {
                    sources.entry(id).or_default().insert(section);
                }
            }
        }
        let mut result = Self::default();
        // 相同凭证只读一次。多个版本同时有值时，按入库编号保留后一个。
        for (id, sections) in sources {
            let Ok(evidence) = tools::verified(tx, task, id) else {
                continue;
            };
            let Ok(item) = submit::product(&evidence, asin) else {
                continue;
            };
            let field = |name: &str| item.get(name).copied().filter(|v| v.get() != "null");
            if sections.contains("cost") {
                if let Some(raw) = field("searchPagePricesUsd") {
                    match search_prices(raw) {
                        Ok(Some(range)) => result.insert("cost.searchPriceRange", id, Ok(range)),
                        Ok(None) => {}
                        Err(reason) => result.insert("cost.searchPriceRange", id, Err(reason)),
                    }
                }
            }
            if sections.contains("competition") {
                for (name, key, metric, unit) in [
                    (
                        "coreKeywordMonthlySearches",
                        "competition.searchVolume",
                        "monthly_searches",
                        "次",
                    ),
                    (
                        "coreKeywordSearchResults",
                        "competition.searchResults",
                        "search_results",
                        "个",
                    ),
                    (
                        "keywordConcentrationRatio",
                        "competition.keywordConcentration",
                        "keyword_concentration",
                        "比例",
                    ),
                ] {
                    let Some(raw) = field(name) else { continue };
                    let value = submit::value_for(metric, unit, raw).map(d).map_err(|_| {
                        if unit == "比例" {
                            "关键词集中度应为 0 到 1 之间的比率。"
                        } else {
                            "搜索次数和结果数须为有效范围内的非负整数。"
                        }
                    });
                    result.insert(key, id, value);
                }
            }
            if sections.contains("lifecycle") {
                if let Some(raw) = field("monthlySearchTrend") {
                    result.lifecycle(id, raw, field("lifecycleType"));
                }
            }
        }
        result
    }

    fn insert(&mut self, key: &'static str, id: &str, value: Result<String, &'static str>) {
        self.values
            .insert(key, value.map(|value| (value, id.to_owned())));
    }

    fn lifecycle(&mut self, id: &str, raw: &RawValue, kind: Option<&RawValue>) {
        // 类型须与趋势来自同一份证据，不能凭单个月份或一段分析猜测。
        const KEY: &str = "lifecycle.type";
        self.values.remove(KEY);
        self.trend.clear();
        match trend(raw, id) {
            Err(reason) => self.insert(KEY, id, Err(reason)),
            Ok(rows) if rows.len() >= 2 => {
                self.trend = rows;
                if let Some(kind) = kind {
                    let kind = serde_json::from_str::<String>(kind.get())
                        .ok()
                        .filter(|kind| {
                            matches!(kind.as_str(), "刚需型" | "季节型" | "爆发型" | "不稳定型")
                        })
                        .ok_or("生命周期类型应为刚需型、季节型、爆发型或不稳定型。");
                    self.insert(KEY, id, kind);
                }
            }
            Ok(_) => {}
        }
    }

    pub(super) fn figure(&self, key: &str, label: &str, unit: &str, missing: &str) -> Figure {
        match self.values.get(key) {
            Some(Ok((value, id))) => Figure::ready(key, label, value, unit, from_evidence(id)),
            Some(Err(reason)) => Figure::invalid(key, label, reason),
            None => Figure::missing(key, label, missing),
        }
    }
}

/// 按页保存的美元原价，必须有完整的前两页或前三页。任一价格不合法就不报区间。
fn search_prices(raw: &RawValue) -> Result<Option<String>, &'static str> {
    let pages: Vec<Vec<&RawValue>> =
        serde_json::from_str(raw.get()).map_err(|_| "搜索结果应按页提供美元售价。")?;
    if pages.len() > 3 {
        return Err("搜索售价只接受前两页或前三页。");
    }
    let incomplete = pages.len() < 2 || pages.iter().any(Vec::is_empty);
    let prices = pages
        .into_iter()
        .flatten()
        .map(|v| submit::value_for("price", "USD", v))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "搜索结果中的每个美元售价都应是有效的正数。")?;
    Ok(if incomplete {
        None
    } else {
        price_range(prices.into_iter())
    })
}

fn trend(raw: &RawValue, id: &str) -> Result<Vec<Figure>, &'static str> {
    #[derive(Deserialize)]
    struct Point<'a> {
        month: String,
        #[serde(borrow)]
        searches: &'a RawValue,
    }
    let points: Vec<Point<'_>> =
        serde_json::from_str(raw.get()).map_err(|_| "搜索趋势须按月列出月份和搜索量。")?;
    let mut months = BTreeMap::new();
    for Point { month, searches } in points {
        let searches = submit::value_for("monthly_searches", "次", searches)
            .map_err(|_| "各月搜索量须为有效范围内的非负整数。")?;
        if !NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")
            .is_ok_and(|date| date.format("%Y-%m").to_string() == month)
        {
            return Err("搜索趋势的月份应为有效的 YYYY-MM。");
        }
        if months.insert(month, searches).is_some() {
            return Err("搜索趋势中同一个月份重复出现。");
        }
    }
    Ok(months
        .into_iter()
        .map(|(month, searches)| {
            Figure::ready(
                format!("lifecycle.trend.{month}"),
                format!("{month} 搜索量"),
                d(searches),
                "次",
                from_evidence(id),
            )
        })
        .collect())
}
