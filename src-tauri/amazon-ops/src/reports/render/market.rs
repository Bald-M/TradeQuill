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
    fn covers_bsr(&self) -> bool {
        let ranks: BTreeSet<_> = self.rows.iter().filter_map(|row| row.bsr).collect();
        ranks.into_iter().eq(1..=100)
    }

    pub(super) fn bsr_prices(&self) -> Figure {
        let key = "cost.bsrPriceRange";
        let label = "BSR 前 100 售价区间";
        let Some(id) = self.evidence_id.as_deref().filter(|_| self.covers_bsr()) else {
            return Figure::missing(key, label, NO_BSR);
        };
        let prices = self
            .rows
            .iter()
            .map(|row| row.price)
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
        let Some(id) = self.evidence_id.as_deref().filter(|_| self.covers_bsr()) else {
            return Figure::missing(key, label, NO_BSR);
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
            .filter(|r| r.retail == Some(true))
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
    values: BTreeMap<&'static str, (String, String)>,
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
            if sections.contains("cost") {
                if let Some(value) = item
                    .get("searchPagePricesUsd")
                    .and_then(|raw| search_prices(raw))
                {
                    result
                        .values
                        .insert("cost.searchPriceRange", (value, id.into()));
                }
            }
            if sections.contains("competition") {
                for (field, key, metric, unit) in [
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
                    if let Some(value) = item
                        .get(field)
                        .and_then(|raw| submit::value_for(metric, unit, raw).ok())
                    {
                        result.values.insert(key, (d(value), id.into()));
                    }
                }
            }
            if sections.contains("lifecycle") {
                if let Some(rows) = item
                    .get("monthlySearchTrend")
                    .and_then(|raw| trend(raw, id))
                {
                    result.trend = rows;
                    // 类型须与趋势来自同一份证据，不能凭单个月份或一段分析猜测。
                    result.values.remove("lifecycle.type");
                    if let Some(kind) = submit::text(&item, "lifecycleType").filter(|kind| {
                        matches!(kind.as_str(), "刚需型" | "季节型" | "爆发型" | "不稳定型")
                    }) {
                        result.values.insert("lifecycle.type", (kind, id.into()));
                    }
                }
            }
        }
        result
    }

    pub(super) fn figure(&self, key: &str, label: &str, unit: &str, missing: &str) -> Figure {
        match self.values.get(key) {
            Some((value, id)) => Figure::ready(key, label, value, unit, from_evidence(id)),
            None => Figure::missing(key, label, missing),
        }
    }
}

/// 按页保存的美元原价，必须有完整的前两页或前三页。任一价格不合法就不报区间。
fn search_prices(raw: &RawValue) -> Option<String> {
    let pages: Vec<Vec<&RawValue>> = serde_json::from_str(raw.get()).ok()?;
    if !(2..=3).contains(&pages.len()) || pages.iter().any(Vec::is_empty) {
        return None;
    }
    let prices = pages
        .into_iter()
        .flatten()
        .map(|v| submit::value_for("price", "USD", v).ok())
        .collect::<Option<Vec<_>>>()?;
    price_range(prices.into_iter())
}

fn trend(raw: &RawValue, id: &str) -> Option<Vec<Figure>> {
    #[derive(Deserialize)]
    struct Point<'a> {
        month: String,
        #[serde(borrow)]
        searches: &'a RawValue,
    }
    let points: Vec<Point<'_>> = serde_json::from_str(raw.get()).ok()?;
    let mut months = BTreeMap::new();
    for Point { month, searches } in points {
        let searches = submit::value_for("monthly_searches", "次", searches).ok()?;
        let date = NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d").ok()?;
        if date.format("%Y-%m").to_string() != month || months.insert(month, searches).is_some() {
            return None;
        }
    }
    (months.len() >= 2).then(|| {
        months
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
            .collect()
    })
}
