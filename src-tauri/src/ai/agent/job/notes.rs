//! 补充资料：负责人随任务填写的采购信息，只随这次任务发送，不保存，也不写进日志。
//! 内置 Agent 看不到 1688 页面，采购价只能照抄这里的内容。

use amazon_ops::tools::ToolError;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::ai::generation::checks;

pub(super) struct Notes {
    pub text: String,
    /// 文字里的数字，不含网址里的。
    numbers: Vec<Decimal>,
}

/// `price_1688_submit` 里要核对的参数，类型与平台工具一致。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Price {
    url: String,
    price_cny: String,
    moq: u32,
    #[serde(default)]
    tiers: Vec<Tier>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tier {
    min_quantity: u32,
    price_cny: String,
}

impl Notes {
    pub fn new(text: String) -> Self {
        let number = |text: String| {
            // “RMB7.5”“MOQ10”里的字母是说明，不是型号。
            let label = |label| text.strip_prefix(label);
            let digits = ["RMB", "CNY", "MOQ"].into_iter().find_map(label);
            Decimal::from_str_exact(digits.unwrap_or(&text)).ok()
        };
        let numbers = checks::numbers(&without_links(&text));
        Self {
            numbers: numbers.into_iter().filter_map(number).collect(),
            text,
        }
    }

    /// 商品链接、单价、起订量和每一档阶梯都要能在资料里找到。只核对有没有，不核对属于哪个商品。
    pub fn check(&self, arguments: &Map<String, Value>) -> Result<(), ToolError> {
        // 读不出来的参数，平台工具同样读不出来，由它说明哪里不对。
        let Ok(price) = serde_json::from_value::<Price>(arguments.clone().into()) else {
            return Ok(());
        };
        let missing = |message| Err(ToolError::new("price_not_in_notes", message));
        if self.text.trim().is_empty() {
            return missing("这次没有补充资料，采购价无从核对。不要编造，也不要再提交采购价。");
        }
        let page = price.url.strip_prefix("https://detail.");
        if page.is_some_and(|page| !self.text.contains(page)) {
            return missing(
                "补充资料里没有这个商品链接。请照抄资料里的链接；资料里没有就不要提交。",
            );
        }
        let has = |number: Decimal| self.numbers.contains(&number);
        let absent = |text: &str| Decimal::from_str_exact(text).is_ok_and(|number| !has(number));
        if absent(&price.price_cny) {
            return missing(
                "补充资料里没有这个单价。请照抄起订量对应的单价；资料里没有就不要提交。",
            );
        }
        if !has(price.moq.into()) {
            return missing(
                "补充资料里没有这个起订量。请照抄资料里的起订量；资料里没有就不要提交。",
            );
        }
        let mut tiers = price.tiers.iter();
        if tiers.any(|tier| !has(tier.min_quantity.into()) || absent(&tier.price_cny)) {
            return missing(
                "补充资料里没有其中一档阶梯的件数或价格。请逐档照抄，资料里没有的档不要写。",
            );
        }
        Ok(())
    }
}

/// 去掉网址：商品编号和跟踪参数里的数字不能当作价格或起订量。
fn without_links(text: &str) -> String {
    let ends = |c: char| c.is_whitespace() || !c.is_ascii() || "|,;<>\"'()[]{}`".contains(c);
    let mut kept = String::new();
    let mut rest = text;
    while let Some(start) = ["://", "1688.com"]
        .iter()
        .filter_map(|mark| rest.find(mark))
        .min()
    {
        kept.push_str(&rest[..start]);
        kept.push(' ');
        rest = &rest[start..];
        rest = &rest[rest.find(ends).unwrap_or(rest.len())..];
    }
    kept + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LINK: &str = "https://detail.1688.com/offer/612345678901.html";

    /// 核对一次提交，返回缺少的那一项，找得到时为空。
    fn missing(notes: &str, arguments: Value) -> &'static str {
        let Value::Object(arguments) = arguments else {
            panic!("参数必须是对象")
        };
        match Notes::new(notes.into()).check(&arguments) {
            Ok(()) => "",
            Err(error) => {
                assert_eq!(error.code, "price_not_in_notes");
                let parts = ["没有补充资料", "商品链接", "单价", "起订量", "阶梯"];
                let found = |part: &&&str| error.message.contains(**part);
                parts.iter().find(found).unwrap()
            }
        }
    }

    fn offer(price: &str, moq: u32, tiers: Value) -> Value {
        json!({"candidateId":"c1","evidenceId":"e1","url":LINK,"priceCny":price,"moq":moq,"tiers":tiers})
    }

    #[test]
    fn a_price_is_accepted_only_when_every_part_is_in_the_notes() {
        let notes = format!("合成样品 {LINK}?spm=a26352.45.1 起订 10 件，单价 7.50 元；100-499 件 6.8 元，≥1,000 件 6 元");
        let tiers =
            json!([{"minQuantity":100,"priceCny":"6.80"},{"minQuantity":1000,"priceCny":"6"}]);
        assert_eq!(missing(&notes, offer("7.5", 10, tiers)), "");
        assert_eq!(missing(&notes, offer("7.50", 10, json!([]))), "");
        assert_eq!(missing(&notes, offer("7.4", 10, json!([]))), "单价");
        assert_eq!(missing(&notes, offer("7.5", 20, json!([]))), "起订量");
        for tier in [
            json!([{"minQuantity":100,"priceCny":"6.5"}]),
            json!([{"minQuantity":200,"priceCny":"6.8"}]),
            // 数组也会被平台工具读成一档。
            json!([[200, "6.8"]]),
        ] {
            assert_eq!(missing(&notes, offer("7.5", 10, tier)), "阶梯");
        }
        let mut other = offer("7.5", 10, json!([]));
        other["url"] = json!("https://detail.1688.com/offer/61234567890.html");
        assert_eq!(missing(&notes, other), "商品链接");
        for empty in ["", " \n"] {
            assert_eq!(missing(empty, offer("7.5", 10, json!([]))), "没有补充资料");
        }
    }

    #[test]
    fn numbers_inside_links_and_model_names_are_not_prices() {
        // 链接里的 45、1，型号里的 100，都不能当作价格或起订量。
        let notes = format!("型号 A100 {LINK}?spm=a2.45.1，detail.1688.com/offer/7.html?n=8");
        for (price, moq) in [("45", 1), ("100", 1), ("8", 1), ("1688", 1), ("7", 1)] {
            assert_eq!(
                missing(&notes, offer(price, moq, json!([]))),
                "单价",
                "{price}"
            );
        }
        let notes = format!("RMB7.5，MOQ10，{LINK}");
        assert_eq!(missing(&notes, offer("7.5", 10, json!([]))), "");
        // 全角数字和手机版链接也认。
        let notes = "https://m.1688.com/offer/612345678901.html 起订１０件，单价７．５元";
        assert_eq!(missing(notes, offer("7.5", 10, json!([]))), "");
    }

    #[test]
    fn malformed_arguments_are_left_to_the_platform_tool() {
        // 平台工具同样读不出这些参数，不会写入。
        let mut price = offer("7.5", 10, json!([]));
        price["priceCny"] = json!(7.5);
        assert_eq!(missing("无关", price), "");
        let mut url = offer("7.5", 10, json!([]));
        url["url"] = json!("http://example.com/7.5");
        assert_eq!(missing("单价 7.5，起订 10", url), "");
        assert_eq!(missing(LINK, offer("约 7 元", 10, json!([]))), "起订量");
    }
}
