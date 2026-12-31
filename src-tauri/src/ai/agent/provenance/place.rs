//! 平台数字在工具结果里的位置，写成用户看得懂的话，如“B0TEST0001 · 淡季 · 到岸成本 · 渠道 air”。
//! 名称与简化表、费率库和计算明细一致。只认平台工具实际返回的字段；认不出的部分省略，
//! 不给出内部的键名、编号和路径。

use amazon_ops::candidates::Candidate;
use serde_json::{Map, Value};

const OFF_PEAK: &str = "淡季";
const PEAK: &str = "旺季";

/// 外层对象写明的归属，里层写了就以里层为准。
#[derive(Clone, Default)]
pub(super) struct Place<'a> {
    /// 用来把候选编号换成 ASIN。
    candidates: &'a [Candidate],
    asin: Option<&'a str>,
    season: Option<&'static str>,
    channel: Option<&'a str>,
    /// 指标、规则或明细行的名称。
    name: Option<&'a str>,
}

impl<'a> Place<'a> {
    pub fn among(candidates: &'a [Candidate]) -> Self {
        Self {
            candidates,
            ..Self::default()
        }
    }

    /// `outside` 是外部内容，只认商品自己的 ASIN。
    pub fn enter(&self, object: &'a Map<String, Value>, outside: bool) -> Self {
        let own = |key: &str| object.get(key).and_then(Value::as_str);
        let id = own("candidateId").filter(|_| !outside);
        let listed = id.and_then(|id| self.candidates.iter().find(|c| c.id == id));
        let mut place = self.clone();
        place.asin = listed
            .map(|candidate| candidate.asin.as_str())
            .or(own("asin").filter(|text| is_asin(text)))
            .or(self.asin);
        if outside {
            return place;
        }
        place.channel = own("channel").or(self.channel);
        if let Some(name) = own("name").or(own("metric")) {
            place.name = metric(name);
        }
        if let Some(key) = own("key") {
            place.name = rule(key);
        }
        let item = own("item");
        let quote = object.get("parameter").and_then(|row| row["key"].as_str());
        let cell = item.or(quote).and_then(cell);
        if let Some((channel, season, _)) = cell {
            (place.channel, place.season) = (Some(channel), Some(season));
        }
        if let Some(item) = item {
            let line = cell.map_or(item, |(.., line)| line);
            // 名称后面是算式。算不出的一格写着“不可计价，原因”，原因里有参数的键名。
            let name = line.split(" = ").next();
            place.name = name.and_then(|name| name.split('，').next());
        }
        place
    }

    /// `path` 是数字在结果里的路径。什么都认不出时为空。
    pub fn describe(&self, tool: &str, path: &str, outside: bool) -> Option<String> {
        let cell = [(".offPeak.", OFF_PEAK), (".peak.", PEAK)]
            .into_iter()
            .find_map(|(key, season)| Some((season, path.split_once(key)?.1)));
        let (season, label) = match cell {
            Some((season, field)) if !outside => (Some(season), cost(field).map(Into::into)),
            _ => (self.season, self.label(tool, path, outside)),
        };
        let parts = [
            self.asin.map(Into::into),
            season.map(Into::into),
            label,
            self.channel.map(|channel| format!("渠道 {channel}")),
        ];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    fn label(&self, tool: &str, path: &str, outside: bool) -> Option<String> {
        let mut keys = path
            .rsplit('.')
            .map(|key| key.split('[').next().unwrap_or(key));
        let (field, parent) = (keys.next()?, keys.next().unwrap_or(""));
        let part = |part: &str| Some(format!("{} · {part}", self.name?));
        let known = match (tool, parent, field) {
            ("quote_get", ..) => quote(field),
            (_, "tiers", "priceCny") if outside => Some("阶梯价"),
            (_, "tiers", "minQuantity") if outside => Some("阶梯起订量"),
            (_, "data" | "items", _) if outside => metric(field),
            _ if outside => None,
            ("rules_get", ..) => return Some(format!("筛选规则 · {}", self.name?)),
            ("rules_evaluate", "output", _) => verdict(field),
            ("metrics_summary", "", "mean") => return part("平均值"),
            ("metrics_summary", "", "count") => return part("候选数"),
            ("metrics_summary", "distribution", "value") => return part("分布"),
            ("metrics_summary", "distribution", "count") => return part("取值相同的候选数"),
            (_, _, "quotaUsed") => Some("消耗次数"),
            (_, _, "value") => self.name,
            _ => None,
        };
        known.map(Into::into)
    }
}

/// `place` 是不是已经写明的同一处。成本明细和 1688 报价里没有候选，会少开头一段。
pub(super) fn covers(known: &str, place: &str) -> bool {
    let head = known.strip_suffix(place);
    head.is_some_and(|head| head.is_empty() || head.ends_with(" · "))
}

fn is_asin(text: &str) -> bool {
    text.len() == 10 && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// 拆开报价的键“渠道/时段”，或成本明细行“渠道/时段/名称 = 算式”。渠道名里可以有斜线。
fn cell(text: &str) -> Option<(&str, &'static str, &str)> {
    let split = |key: &str, season| {
        let line = text.split_once(&format!("/{key}/"));
        let whole = || Some((text.strip_suffix(key)?.strip_suffix('/')?, ""));
        let (channel, line) = line.or_else(whole)?;
        Some((channel, season, line))
    };
    split("off_peak", OFF_PEAK).or_else(|| split("peak", PEAK))
}

/// 成本试算一格里的项目。
fn cost(field: &str) -> Option<&'static str> {
    Some(match field.trim_end_matches(".amount") {
        "shippingWeightLb" => "FBA 计费重",
        "handling" => "国内处理费",
        "freight.total" => "头程总额",
        "freight.perUnit" => "单件头程",
        "freight.transitDays" => "头程时效",
        "duty" => "关税",
        "baseFulfillment" => "计阶后配送费",
        "fulfillment" => "FBA 配送费",
        "fuel" => "燃油附加费",
        "commission" => "佣金",
        "storage" => "单件在库成本",
        "placement" => "单件入库配置费",
        "lowInventory" => "低库存水平费",
        "landed" => "到岸成本",
        "complete" => "单件完整成本",
        "breakEven" => "盈亏平衡点",
        "capitalCost" => "资金占用成本",
        "cashTied" => "压款",
        "purchaseCeiling" => "采购价上限",
        "grossProfit" => "毛利",
        "grossMargin" => "毛利率",
        "roi" => "ROI",
        _ => return None,
    })
}

/// 候选的指标，以及原始证据里含义相同的字段。
fn metric(name: &str) -> Option<&'static str> {
    Some(match name {
        "price" => "售价",
        "purchase_price" | "priceCny" => "采购价",
        "moq" => "起订量",
        "monthly_units" | "monthlyUnits" | "monthlySales" => "月销量",
        "representative_monthly_units" => "代表变体月销量",
        "weight" | "weightG" => "重量",
        "length" | "lengthCm" => "长",
        "width" | "widthCm" => "宽",
        "height" | "heightCm" => "高",
        "bsr" => "BSR",
        "rating" => "评分",
        "core_keyword_cpc" | "coreKeywordCpcUsd" => "核心词 CPC",
        "top100_monthly_units" | "top100MonthlyUnits" => "Top100 月销量",
        "rank5_monthly_units" | "rank5MonthlyUnits" => "第 5 名月销量",
        "listing_top3_units" | "listingTop3Units" => "Listing 口径前 3 名销量",
        "listing_top100_units" | "listingTop100Units" => "Listing 口径前 100 名销量",
        "brand_top3_units" | "brandTop3Units" => "品牌口径前 3 名销量",
        "brand_top100_units" | "brandTop100Units" => "品牌口径前 100 名销量",
        "seller_top3_units" | "sellerTop3Units" => "卖家口径前 3 名销量",
        "seller_top100_units" | "sellerTop100Units" => "卖家口径前 100 名销量",
        "amazon_retail_top5" | "amazonRetailTop5" => "Amazon 自营 Top5 个数",
        "amazon_basics_in_head" | "amazonBasicsInHead" => "Amazon Basics 头部个数",
        "vc_in_head" | "vcInHead" => "VC 头部个数",
        _ => return None,
    })
}

/// 货代报价的字段。
fn quote(field: &str) -> Option<&'static str> {
    Some(match field {
        "divisor_cm3" => "体积重除数",
        "minimum" => "最低计费",
        "from" => "阶梯起点",
        "rate" => "阶梯单价",
        "extra_flat" => "固定附加费",
        "extra_per_carton" => "每箱附加费",
        "extra_rate" => "附加费率",
        "transit_days" => "承诺时效",
        _ => return None,
    })
}

/// 规则判断的结论，与同一次判断的明细同名。
fn verdict(field: &str) -> Option<&'static str> {
    Some(match field {
        "targetMonthlyUnits" => "目标情景月销量",
        "conservative" => "保守情景月销量",
        "upside" => "上行情景月销量",
        "multiple" => "CPC × 倍数",
        "listing" => "Listing口径垄断系数",
        "brand" => "品牌口径垄断系数",
        "seller" => "卖家口径垄断系数",
        _ => return None,
    })
}

/// 筛选规则的键。
fn rule(key: &str) -> Option<&'static str> {
    Some(match key {
        "market_mid_large_min_units" => "中大市场起点",
        "market_small_min_units" => "小市场起点",
        "top5_target_factor" => "目标情景系数",
        "scenario_conservative_factor" => "保守情景系数",
        "scenario_upside_factor" => "上行情景系数",
        "concentration_preferred_below" => "垄断系数优先线",
        "concentration_acceptable_max" => "垄断系数可接受上限",
        "concentration_review_max" => "垄断系数人工判断上限",
        "cpc_price_multiple" => "CPC 倍数",
        "cpc_low_price_below_usd" => "低价品售价分界线",
        "cpc_low_price_max_usd" => "低价品 CPC 上限",
        "amazon_retail_review_min" => "Amazon 自营人工审查起点",
        "amazon_retail_exclude_min" => "Amazon 自营排除起点",
        "vc_head_review_min" => "VC 人工审查起点",
        "micro_investment_typical_min_cny" => "首批投入常规下限",
        "micro_investment_standard_cny" => "标准首批投入",
        "micro_investment_review_above_cny" => "首批投入单独确认线",
        "micro_gross_margin_min" => "微小市场毛利率下限",
        "micro_net_margin_min" => "微小市场净利率下限",
        "micro_payback_days_max" => "微小市场回款周期上限",
        "sensitivity_price_change" => "敏感性测试的售价变动",
        "sensitivity_ad_change" => "敏感性测试的广告费变动",
        "sensitivity_return_rate_pp" => "敏感性测试的退货率变动",
        "sensitivity_first_leg_change" => "敏感性测试的头程变动",
        "sensitivity_purchase_change" => "敏感性测试的采购价变动",
        "sensitivity_fx_change" => "敏感性测试的汇率变动",
        "sensitivity_volume_change" => "敏感性测试的销量变动",
        "launch_sku_review_above" => "首次上线 SKU 单独确认线",
        "company_sellable_sku_max" => "公司可售子 SKU 上限",
        "score_strong_min" => "综合评分强推荐线",
        "score_conditional_min" => "综合评分有条件通过线",
        "score_evidence_min" => "综合评分补证线",
        "score_dimensions" => "综合评分各维度的满分和最低分",
        _ => return None,
    })
}
