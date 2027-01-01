//! 报价原文里写出来的数字和日期。模型填进草稿的每一个都要能在这里找到：
//! 换算、合计和推测出来的都不算。只核对有没有，不核对属于哪一条报价。

use std::collections::HashSet;

use chrono::{Datelike, Days, NaiveDate};
use rust_decimal::Decimal;
use serde_json::{json, Value};

use crate::ai::{
    agent::provenance::{digits, half_width},
    generation::checks::{day_number, MONTHS},
};

/// 币种、单位和说明。紧贴在数字前面也不算编号，如“RMB45.5”“KG12”“MOQ21”。
const LABELS: [&str; 14] = [
    "RMB", "CNY", "USD", "KG", "KGS", "LB", "LBS", "CBM", "MOQ", "PCS", "CTN", "CTNS", "DAY",
    "DAYS",
];
/// 连接起止两头的符号和字。
const RANGE: &str = "-–—~〜至到";

pub(super) struct Figures {
    numbers: HashSet<Decimal>,
    /// 年、月、日，没有写年份时年为空。
    days: HashSet<(Option<i32>, u32, u32)>,
    /// 原文提到的年份。
    years: HashSet<i32>,
    /// 含数字的词，如“ONT8”，名称里的数字按整个词核对。
    words: HashSet<String>,
    today: NaiveDate,
}

impl Figures {
    pub fn new(text: &str, today: NaiveDate) -> Self {
        let mut chars = half_width(text);
        let mut figures = Self {
            numbers: HashSet::new(),
            days: HashSet::new(),
            years: HashSet::new(),
            words: HashSet::new(),
            today,
        };
        let mut at = 0;
        while at < chars.len() {
            at = if let Some(end) = figures.english_date(&chars, at) {
                chars[at..end].fill(' ');
                end
            } else if chars[at].is_ascii_digit() {
                let date = figures.date(&chars, at);
                date.unwrap_or_else(|| figures.number(&chars, at))
            } else {
                at + 1
            };
        }
        figures.words = words(&chars).collect();
        figures
    }

    /// 草稿里在原文找不到的数字和日期。读不出来的值不在这里，由平台说明哪里不对。
    pub fn missing(&self, drafts: &[Value]) -> Vec<Value> {
        let mut missing = Vec::new();
        for (index, draft) in drafts.iter().enumerate() {
            let mut lack = |field: &str, value: &str| {
                missing.push(json!({ "draft": index + 1, "field": field, "value": value }));
            };
            let text = |field: &str| draft[field].as_str().unwrap_or_default();
            for field in ["forwarder", "contact", "channel", "destination"] {
                for word in words(&half_width(text(field))).filter(|word| !self.has_word(word)) {
                    lack(field, &word);
                }
            }
            for field in ["effectiveFrom", "effectiveTo"] {
                let Ok(date) = text(field).parse::<NaiveDate>() else {
                    continue;
                };
                // 结束日不含当天，原文写的多半是最后一天，往后推一天也对。
                let last = (field == "effectiveTo").then(|| date.checked_sub_days(Days::new(1)));
                if !self.has_day(date) && !last.flatten().is_some_and(|last| self.has_day(last)) {
                    lack(field, text(field));
                }
            }
            walk(&draft["quote"], "quote", &mut |field, value| {
                let number = Decimal::from_str_exact(value).ok();
                // 0 表示原文没有写这项费用或起点，单价、除数和时效为 0 时平台不接受。
                let number = number.filter(|number| !number.is_zero());
                if number.is_some_and(|number| !self.numbers.contains(&number)) {
                    lack(field, value);
                }
            });
        }
        missing
    }

    fn has_word(&self, word: &str) -> bool {
        let number = Decimal::from_str_exact(word);
        self.words.contains(word) || number.is_ok_and(|number| self.numbers.contains(&number))
    }

    /// 没有写年份的，只认离今天半年以内的，或原文提到的年份。
    fn has_day(&self, date: NaiveDate) -> bool {
        let written = |year| self.days.contains(&(year, date.month(), date.day()));
        let near = (date - self.today).num_days().abs() <= 183;
        written(Some(date.year())) || (near || self.years.contains(&date.year())) && written(None)
    }

    /// 读一处数字，返回读到哪里。
    fn number(&mut self, chars: &[char], start: usize) -> usize {
        let run = chars[start..].iter();
        let run: String = run.take_while(|c| digit_or(c, ",")).collect();
        let run = run.trim_end_matches(',');
        let whole = start + run.len();
        let decimals = digits(chars, whole + 1);
        let fraction = match chars.get(whole) {
            Some('.') if decimals > 0 => &chars[whole..=whole + decimals],
            _ => &[],
        };
        let end = whole + fraction.len();
        let next = next(chars, end);

        let mut values: Vec<String> = run.split(',').map(Into::into).collect();
        let before = chars[..start].iter().rev();
        let before = start - before.take_while(|c| c.is_ascii_alphabetic()).count();
        // “ONT8”“CM3”里的数字属于编号。“DDP15天”后面有单位，仍是数。
        let counted = values.len() == 1 && "天日元%".contains(next);
        let code = before < start && !labelled(chars, before) && !counted;
        // “1,234”是一个数，“21,45,100”是三个。
        let grouped = values[0].len() <= 3 && values[1..].iter().all(|group| group.len() == 3);
        if grouped && !code {
            // “43,300KG”“99,100-299”也可能是前后两个数，两种读法都认。
            let ranged = RANGE.contains(next) || start > 0 && RANGE.contains(chars[start - 1]);
            if fraction.is_empty() && (ranged || "KkLl公千磅+".contains(next)) {
                let groups = values.iter();
                self.numbers
                    .extend(groups.filter_map(|group| Decimal::from_str_exact(group).ok()));
            }
            values = vec![values.concat()];
        }
        let last = values.len() - 1;
        values[last].extend(fraction);
        for (index, value) in values.iter().enumerate().skip(usize::from(code)) {
            if let Ok(year @ 2000..=2099) = value.parse() {
                self.years.insert(year);
            }
            let Ok(number) = Decimal::from_str_exact(value) else {
                continue;
            };
            match next {
                // 百分数只当比例用，“15%”不能当作 15。
                '%' if index == last => self.numbers.insert(number / Decimal::ONE_HUNDRED),
                '年' | '月' if index == last => continue,
                _ => self.numbers.insert(number),
            };
        }
        end
    }

    /// 读一处日期，返回读到哪里。“12/20”“26.12.20”这样有歧义的也记下，但返回空：
    /// 同样的数字还可能是单价或重量。
    fn date(&mut self, chars: &[char], start: usize) -> Option<usize> {
        self.chinese_date(chars, start)
            .or_else(|| self.numeric_date(chars, start))
    }

    /// “Dec 20, 2025”“20th of December”“20-Dec-2025”。连年份一次读完，
    /// 避免把日和年再当成金额或时效，也不能把有年份的日期当成本年度。
    fn english_date(&mut self, chars: &[char], start: usize) -> Option<usize> {
        if !chars[start].is_ascii_alphanumeric()
            || start > 0 && chars[start - 1].is_ascii_alphanumeric()
        {
            return None;
        }
        let token = |at: usize| {
            let text: String = chars[at..]
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric())
                .take(10)
                .collect();
            let end = at + text.len();
            (!text.is_empty() && !chars.get(end).is_some_and(char::is_ascii_alphanumeric))
                .then(|| (text.to_ascii_lowercase(), end))
        };
        let gap = |at: usize, marks: &str| {
            let at = skip(chars, at);
            if chars.get(at).is_some_and(|c| marks.contains(*c)) {
                skip(chars, at + 1)
            } else {
                at
            }
        };
        let month = |name: &str| {
            MONTHS
                .iter()
                .position(|names| names.contains(&name))
                .map(|m| m as u32 + 1)
        };
        let (first, end) = token(start)?;
        let first_month = month(&first);
        let hyphenated = chars.get(end) == Some(&'-');
        let (month, day, mut end) = if let Some(month) = first_month {
            if first == "may" && chars[start] == 'm' {
                return None;
            }
            let (second, end) = token(gap(end, ".-"))?;
            // 月份也会用在价目表标题里。“Dec 20.50 USD/kg”不能截出日期和单价 50。
            if amount_after_month(chars, end) {
                return None;
            }
            (month, day_number(&second)?, end)
        } else {
            let day = day_number(&first)?;
            let (mut second, mut end) = token(gap(end, "-"))?;
            if second == "of" {
                (second, end) = token(skip(chars, end))?;
            }
            let end = end + usize::from(chars.get(end) == Some(&'.'));
            (month(&second)?, day, end)
        };
        // “Dec 20-25, 2026”是同月的起止日。“Dec-20-25”和“20-Dec-25”才是短年份。
        let mut last_day = None;
        if first_month.is_some() && !hyphenated && RANGE.contains(next(chars, end)) {
            let at = gap(end, RANGE);
            if let Some((last, after)) = part(chars, at)
                .filter(|(last, after)| *after - at <= 2 && (day..=31).contains(last))
            {
                if amount_after_month(chars, after) {
                    return None;
                }
                last_day = Some(last);
                end = after;
            }
        }
        let year_at = gap(end, ",，-");
        let year = part(chars, year_at).and_then(|(year, after)| {
            if amount_after_month(chars, after) {
                return None;
            }
            match after - year_at {
                4 if (2000..2100).contains(&year) => Some((year, after)),
                2 if hyphenated && chars.get(end) == Some(&'-') => Some((2000 + year, after)),
                _ => None,
            }
        });
        let (year, end) = year.map_or((None, end), |(year, after)| (Some(year as i32), after));
        if !self.insert(year, month, day) {
            return None;
        }
        if let Some(last) = last_day {
            self.insert(year, month, last);
        }
        Some(end)
    }

    /// “2026年12月20日”“12月20号”“12月20-26日”，字之间可以有空格。
    fn chinese_date(&mut self, chars: &[char], start: usize) -> Option<usize> {
        let first = part(chars, start)?;
        let (year, month) = match followed(chars, first, "年") {
            Some((year, end)) => (Some(year), part(chars, skip(chars, end))?),
            None => (None, first),
        };
        // “26年”就是 2026 年。
        let year = year.map(|year| if year < 100 { 2000 + year } else { year } as i32);
        let (month, end) = followed(chars, month, "月")?;
        let written = part(chars, skip(chars, end))?;
        let named = followed(chars, written, "日号");
        let (day, end) = named.unwrap_or(written);
        // “12月20日至26日”的后一头沿用月份。
        let range = followed(chars, (day, end), RANGE);
        let last = range.and_then(|(_, at)| followed(chars, part(chars, skip(chars, at))?, "日号"));
        // “3月30元”说的是三月的价格。
        let price = named.is_none() && last.is_none() && quantity(chars, end);
        if price || !self.insert(year, month, day) {
            return None;
        }
        let last = last.filter(|(day, _)| self.insert(year, month, *day));
        Some(last.map_or(end, |(_, end)| end))
    }

    /// “2026-12-20”“12/20/2026”“20261220”，以及没有写年份、但看得出是日期的“12/20”。
    fn numeric_date(&mut self, chars: &[char], start: usize) -> Option<usize> {
        let (first, end) = part(chars, start)?;
        let year = |value: u32| Some(value as i32);
        if end - start == 8 {
            let (month, day) = (first / 100 % 100, first % 100);
            return self.insert(year(first / 10_000), month, day).then_some(end);
        }
        let separator = *chars.get(end).filter(|c| matches!(c, '-' | '/' | '.'))?;
        let (second, middle) = part(chars, end + 1)?;
        let short = |from: usize, to: usize| to - from <= 2;
        if !short(end + 1, middle) {
            return None;
        }
        let third = (chars.get(middle) == Some(&separator)).then(|| part(chars, middle + 1));
        let Some((third, last)) = third.flatten() else {
            if short(start, end) && dated(chars, start, middle) {
                let _ = self.insert(None, first, second) || self.insert(None, second, first);
            }
            return None;
        };
        match (end - start, last - middle - 1) {
            (4, 1..=2) => self.insert(year(first), second, third).then_some(last),
            (1..=2, 4) => {
                let monthly = self.insert(year(third), first, second);
                (self.insert(year(third), second, first) || monthly).then_some(last)
            }
            (1..=2, 1..=2) => {
                self.insert(year(2000 + first), second, third);
                self.insert(year(2000 + third), first, second);
                self.insert(year(2000 + third), second, first);
                None
            }
            _ => None,
        }
    }

    /// 不是本世纪真实的日期就不记，返回是否记下。没有写年份时按闰年算。
    fn insert(&mut self, year: Option<i32>, month: u32, day: u32) -> bool {
        let date = NaiveDate::from_ymd_opt(year.unwrap_or(2024), month, day);
        let real = date.is_some_and(|date| (2000..2100).contains(&date.year()));
        if real {
            self.years.extend(year);
            self.days.insert((year, month, day));
        }
        real
    }
}

fn digit_or(c: &char, others: &str) -> bool {
    c.is_ascii_digit() || others.contains(*c)
}

/// 跳过空格，不跨行。
fn skip(chars: &[char], at: usize) -> usize {
    let blank = |c: &&char| c.is_whitespace() && !matches!(c, '\n' | '\r');
    let rest = chars.get(at..).unwrap_or_default();
    at + rest.iter().take_while(blank).count()
}

/// 空格之后的字，没有时按换行算。
fn next(chars: &[char], at: usize) -> char {
    chars.get(skip(chars, at)).copied().unwrap_or('\n')
}

/// 从这里开始的一段数字，不超过 8 位，返回数值和结尾。
fn part(chars: &[char], at: usize) -> Option<(u32, usize)> {
    let end = at + digits(chars, at);
    let text: String = chars.get(at..end)?.iter().collect();
    Some((text.parse().ok().filter(|_| end - at <= 8)?, end))
}

/// 数字后面（可以隔着空格）是不是这些字之一，返回数值和这个字之后的位置。
fn followed(chars: &[char], (value, end): (u32, usize), words: &str) -> Option<(u32, usize)> {
    let at = skip(chars, end);
    let found = chars.get(at).is_some_and(|c| words.contains(*c));
    found.then_some((value, at + 1))
}

/// 这里写的英文词是不是币种、单位或说明。
fn labelled(chars: &[char], at: usize) -> bool {
    let rest = chars.get(at..).unwrap_or_default().iter();
    let word: String = rest.take_while(|c| c.is_ascii_alphabetic()).collect();
    LABELS.contains(&word.to_ascii_uppercase().as_str())
}

/// 起止区间后一头的结尾。不是区间时就是这里。
fn far_end(chars: &[char], end: usize) -> usize {
    let at = skip(chars, end);
    if !chars.get(at).is_some_and(|c| RANGE.contains(*c)) {
        return end;
    }
    let at = skip(chars, at + 1);
    at + chars[at..].iter().take_while(|c| digit_or(c, "./")).count()
}

/// 月份旁的数字可能是金额或数量。保留小数和千分位，区分“20 USD/kg”和“Dec 20 USD 9/kg”。
fn amount_after_month(chars: &[char], end: usize) -> bool {
    if chars.get(end) == Some(&'.') && chars.get(end + 1).is_some_and(char::is_ascii_digit)
        || chars.get(end) == Some(&',') && digits(chars, end + 1) == 3
    {
        return true;
    }
    let at = skip(chars, far_end(chars, end));
    let code: String = chars[at..].iter().take(3).collect();
    let price_at = match chars.get(at) {
        Some('$' | '¥') => at + 1,
        _ if matches!(code.to_ascii_uppercase().as_str(), "USD" | "RMB" | "CNY") => at + 3,
        _ => return quantity(chars, end),
    };
    !next(chars, price_at).is_ascii_digit()
}

/// 后面跟着单位的是单价、重量或天数，区间看后一头的单位。
fn quantity(chars: &[char], end: usize) -> bool {
    let at = skip(chars, far_end(chars, end));
    labelled(chars, at) || "元天日个工千公磅方立票箱件%¥$/".contains(next(chars, at))
}

/// 没有写年份的“12/20”“12.20”是不是日期：后面写着“日”“号”，在起止区间里，
/// 或前后有“有效期”“起”“更新”这样的字。
fn dated(chars: &[char], start: usize, end: usize) -> bool {
    let gap = |c: &&char| **c == ':' || c.is_whitespace() && **c != '\n';
    let before = chars[..start].iter().rev().find(|c| !gap(c));
    let before = before.copied().unwrap_or('\n');
    let after = next(chars, end);
    let opened = RANGE.contains(before) || "期自从于止".contains(before);
    let marked = opened || RANGE.contains(after) || "起前止截生失更执开".contains(after);
    match next(chars, far_end(chars, end)) {
        '号' => true,
        // “12-15日达”多半是时效。
        '日' => opened || !chars[start..end].contains(&'-'),
        _ => marked && !"$¥".contains(before) && !quantity(chars, end),
    }
}

/// 含数字的词，不分大小写。
fn words(chars: &[char]) -> impl Iterator<Item = String> + '_ {
    chars
        .split(|c| !c.is_ascii_alphanumeric())
        .filter(|word| word.iter().any(char::is_ascii_digit))
        .map(|word| word.iter().map(char::to_ascii_uppercase).collect())
}

/// 逐个取出里面的文字和数，附上位置，如 `quote.bands[0].rate`。
fn walk(value: &Value, path: &str, visit: &mut impl FnMut(&str, &str)) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                walk(value, &format!("{path}.{key}"), visit);
            }
        }
        Value::Array(items) => {
            for (index, value) in items.iter().enumerate() {
                walk(value, &format!("{path}[{index}]"), visit);
            }
        }
        Value::String(text) => visit(path, text),
        Value::Number(number) => visit(path, &number.to_string()),
        Value::Null | Value::Bool(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-31";

    fn read(text: &str) -> Figures {
        Figures::new(text, TODAY.parse().unwrap())
    }

    /// 原文里有没有这个数，用作单价。
    fn number(text: &str, value: &str) -> bool {
        let draft = json!({ "quote": { "bands": [{ "from": "0", "rate": value }] } });
        read(text).missing(&[draft]).is_empty()
    }

    /// 原文里有没有这一天，用作生效日。
    fn day(text: &str, value: &str) -> bool {
        read(text)
            .missing(&[json!({ "effectiveFrom": value })])
            .is_empty()
    }

    #[test]
    fn english_months_do_not_split_prices_or_swallow_quantity_units() {
        for text in ["Dec 20.50 USD/kg", "Dec. 20.50", "December 20.50 元/kg"] {
            assert!(number(text, "20.50"), "{text}");
            assert!(!number(text, "50"), "{text}");
            assert!(!day(text, "2026-12-20"), "{text}");
        }
        for text in ["Dec 20 USD/kg", "Dec 20 kg", "Dec 20元"] {
            assert!(number(text, "20"), "{text}");
            assert!(!day(text, "2026-12-20"), "{text}");
        }
        for text in ["valid until Dec 20, 6000 cm³/kg", "20 December 2025 kg"] {
            assert!(day(text, "2026-12-20"), "{text}");
            assert!(!number(text, "20"), "{text}");
        }
        assert!(number("valid until Dec 20, 6000 cm³/kg", "6000"));
        assert!(number("20 December 2025 kg", "2025"));
    }

    #[test]
    fn a_hyphenated_two_digit_year_cannot_be_reused_as_a_price() {
        for text in ["20-Dec-25", "Dec-20-25", "20-Dec-2025"] {
            assert!(day(text, "2025-12-20"), "{text}");
            assert!(!day(text, "2026-12-20"), "{text}");
            assert!(!number(text, "20"), "{text}");
            assert!(!number(text, "25"), "{text}");
        }
    }

    #[test]
    fn currency_before_the_next_amount_does_not_erase_a_date() {
        for text in [
            "valid until Dec 20, 2025 USD 9.50/kg",
            "Dec 20, 2025\tUSD 9.50/kg",
            "20-Dec-25 $9.50/kg",
            "Dec-20-25 USD9.50/kg",
            "20th of December 2025 CNY 9.50/kg",
        ] {
            assert!(day(text, "2025-12-20"), "{text}");
            assert!(!day(text, "2026-12-20"), "{text}");
            assert!(number(text, "9.50"), "{text}");
            for extra in ["20", "25", "2025", "50"] {
                assert!(!number(text, extra), "{text}: {extra}");
            }
        }
        assert!(day("Dec 20 USD 9.50/kg", "2026-12-20"));
    }

    #[test]
    fn an_english_date_range_keeps_both_ends_and_its_explicit_year() {
        for text in ["valid Dec 20-25, 2026", "December 20 – 25, 2026"] {
            assert!(day(text, "2026-12-20"), "{text}");
            assert!(day(text, "2026-12-25"), "{text}");
            assert!(!day(text, "2025-12-20"), "{text}");
            for extra in ["20", "25", "2026"] {
                assert!(!number(text, extra), "{text}: {extra}");
            }
        }
    }

    #[test]
    fn a_month_cannot_split_a_thousands_group_from_a_price() {
        let text = "Dec 20,500.60 USD/kg";
        assert!(number(text, "20500.60"));
        assert!(!number(text, "500.60"));
        assert!(!day(text, "2026-12-20"));
    }

    #[test]
    fn english_date_ranges_do_not_split_the_last_price() {
        for (text, whole, tail) in [
            ("USD/kg Dec 20–25.50", "25.50", "50"),
            ("Dec 20-25,500.60 USD/kg", "25500.60", "500.60"),
        ] {
            assert!(number(text, "20"), "{text}");
            assert!(number(text, whole), "{text}");
            assert!(!number(text, tail), "{text}");
            assert!(!day(text, "2026-12-20"), "{text}");
            assert!(!day(text, "2026-12-25"), "{text}");
        }
    }

    #[test]
    fn only_whole_numbers_written_in_the_text_are_found() {
        let cases: [(&str, &[&str], &[&str]); 20] = [
            (
                "空派 45.50 元/kg",
                &["45.5", "45.50", "45.500"],
                &["45", "50", "5.5", "45.6", "455"],
            ),
            // 千分位是一个数，拆开的几段不能单独用。
            (
                "整柜 1,234.50 元",
                &["1234.5"],
                &["1", "234.5", "234", "1234", "50"],
            ),
            ("整柜 １，２３４．５０ 元", &["1234.5"], &["1", "234.5"]),
            ("运费 12,345,678", &["12345678"], &["12", "345", "12345"]),
            // 逗号隔开的几档不是千分位。
            (
                "21,45,100,300KG",
                &["21", "45", "100", "300"],
                &["2145", "45100300"],
            ),
            ("21，45，100 公斤", &["21", "45", "100"], &["2145100"]),
            // 后面是重量，或在区间里时，逗号也可能是断句，两种读法都认。
            (
                "100KG 43,300KG 41",
                &["43", "300", "41", "43300"],
                &["433", "4330"],
            ),
            (
                "21-44,45-99,100-299,300+",
                &["21", "44", "45", "99", "100", "299", "300"],
                &["2144", "29"],
            ),
            (
                "美西ONT8,100KG起，LAX9,200元一票",
                &["100", "200"],
                &["8", "8100", "9", "9200"],
            ),
            // 带小数的只能是千分位。
            ("整柜 1,234.50KG", &["1234.5"], &["1", "234", "234.5"]),
            // 全角逗号隔开的全角数字按千分位读。
            ("重量 ２１ 至 ４５", &["21", "45"], &["2145"]),
            // 百分数只当比例用。
            ("燃油 15%，税 ３ ％", &["0.15", "0.03"], &["15", "3", "1.5"]),
            // 换算出来的不算：100 磅不是 45.36 kg，2 方不是 334 kg，7.2 元不是 1 美元。
            (
                "100 磅，2 方，7.2 元",
                &["100", "2", "7.2"],
                &["45.36", "334", "1"],
            ),
            // 编号里的数字不能当作费用、重量或时效。
            (
                "ONT8、A100，体积 6000CM3/KG，UN38.3",
                &["6000"],
                &["8", "100", "3", "38.3"],
            ),
            // 币种、单位和说明紧贴数字时照常认。
            (
                "RMB45.5/KG usd8.5 MOQ21 21KG12.5",
                &["45.5", "8.5", "21", "12.5"],
                &["12"],
            ),
            ("美森DDP15天，UPS5日达", &["15", "5"], &["1"]),
            ("空派DDP45.5元/KG", &["45.5"], &["45", "5"]),
            (
                "21-44KG 12.5，45-99KG 11.5，时效12-15天",
                &["21", "44", "45", "99", "12.5", "12", "15"],
                &["2144", "1215"],
            ),
            ("三档 1200/12/20 元", &["1200", "12", "20"], &["1"]),
            // 日期、年份和月份里的数字也不能当作别的数。
            (
                "2026-12-20 起，11月30日止，20261225，2027年1月特价，12月20-26日，3月8元",
                &["8"],
                &[
                    "2026", "12", "20", "11", "30", "20261225", "2027", "1", "26", "3",
                ],
            ),
        ];
        for (text, found, absent) in cases {
            for value in found {
                assert!(number(text, value), "{text}：{value}");
            }
            for value in absent {
                assert!(!number(text, value), "{text}：{value}");
            }
        }
    }

    #[test]
    fn a_date_is_found_however_it_is_written() {
        for text in [
            "2026-12-20",
            "2026/12/20 起",
            "2026.12.20",
            "2026年12月20日",
            "2026 年 12 月 20 号",
            "26年12月20日",
            "２０２６年１２月２０日",
            "20261220",
            "12/20/2026",
            "20/12/2026",
            "26.12.20",
            "12月20日起",
            "12 月 20 号",
            "12月20-26日",
            "12月18日至20日",
            "12月20至12月31日",
            "有效期 12/20-12/31 FBA空派",
            "有效期：12.20-12.31",
            "有效期：12.18～12.20",
            "生效日期：12.20",
            "12-20 起生效",
            "12/20生效，12/31失效",
            "截止 12/20",
            "12.20日起",
            "12/20号",
            "12-20号开船",
            "有效期12.20日-12.31日",
            "有效期 12.20-12.31日",
            "有效期至12-20日",
            "12.20更新",
            "12/20 执行",
            "12.20开始",
            "Dec 20, 2026",
            "valid from 20 December",
        ] {
            assert!(day(text, "2026-12-20"), "{text}");
            assert!(!day(text, "2026-12-21"), "{text}");
            assert!(!day(text, "2025-12-20"), "{text}");
        }
    }

    #[test]
    fn english_dates_keep_explicit_years_and_cannot_supply_prices() {
        for text in [
            "Dec 20, 2025",
            "20 December 2025",
            "Dec. 20th 2025",
            "20-Dec-2025",
        ] {
            assert!(day(text, "2025-12-20"), "{text}");
            assert!(!day(text, "2026-12-20"), "{text}");
            assert!(!number(text, "20"), "{text}");
            assert!(!number(text, "2025"), "{text}");
        }
        assert!(number("Dec 20, 2025, USD 20", "20"));
        assert!(day("valid until Dec 20", "2026-12-20"));
        assert!(!number("valid until Dec 20", "20"));
    }

    #[test]
    fn prices_weights_and_transit_days_are_not_dates() {
        for (text, value) in [
            ("单价 9.5 元/kg", "2026-09-05"),
            ("单价 12.20", "2026-12-20"),
            ("美元报价：$12.20-12.31", "2026-12-20"),
            ("单价 12.20-12.31元/kg", "2026-12-20"),
            ("时效 12-15 天", "2026-12-15"),
            ("时效12-15个工作日", "2026-12-15"),
            ("时效12-15日达", "2026-12-15"),
            ("从 5-10 KG 起", "2027-05-10"),
            ("时效至 1-10 days", "2027-01-10"),
            ("12月特价", "2026-12-01"),
            ("12月20元/kg", "2026-12-20"),
            ("有效期 15 天", "2026-12-15"),
            ("2026年12月", "2026-12-01"),
            ("2026-13-20", "2026-12-20"),
        ] {
            assert!(!day(text, value), "{text}");
        }
        // 看不出是哪一种时，同样的数字两边都认。
        assert!(day("有效期至12.20", "2026-12-20"));
        assert!(number("有效期至12.20", "12.2"));
    }

    #[test]
    fn a_date_without_a_year_means_the_nearest_one_or_a_year_in_the_text() {
        assert!(day("1月5日起", "2027-01-05"));
        assert!(!day("1月5日起", "2026-01-05"));
        assert!(day("2025年报价，1月5日起", "2025-01-05"));
        // 写了年份的只认那一年。
        assert!(!day("2025-12-20 报价", "2026-12-20"));
    }

    #[test]
    fn the_end_date_may_be_the_day_after_the_last_day_written() {
        let end = |text: &str, value: &str| {
            let missing = read(text).missing(&[json!({ "effectiveTo": value })]);
            missing.is_empty()
        };
        for value in ["2026-12-31", "2027-01-01"] {
            assert!(end("有效期至 2026-12-31", value), "{value}");
        }
        for value in ["2026-12-30", "2027-01-02"] {
            assert!(!end("有效期至 2026-12-31", value), "{value}");
        }
        assert!(!day("有效期至 2026-12-31", "2027-01-01"));
    }

    #[test]
    fn every_missing_value_is_listed_with_its_place() {
        let text = "示例货代 空派双清到 ONT8：21KG+ 45.5 元，100KG+ 43 元，÷6000，12 天";
        let quote = |rate: &str, days: u32| {
            json!({ "billing": { "kg": { "divisor_cm3": "6000" } }, "minimum": "21",
                "bands": [{ "from": "21", "rate": "45.50" }, { "from": "100", "rate": rate }],
                "currency": "CNY", "extra_flat": "0", "extra_per_carton": "0", "extra_rate": "0",
                "transit_days": days, "tax_included": true })
        };
        let draft = |destination: &str, quote: Value| {
            json!({ "forwarder": "示例货代", "contact": "", "channel": "空派21kg+、100 kg+",
                "destination": destination, "period": "both", "quote": quote })
        };
        let good = draft("ont8", quote("43", 12));
        let found = std::slice::from_ref(&good);
        assert_eq!(read(text).missing(found), Vec::<Value>::new());
        let mut bad = draft("LGB8", quote("42", 14));
        bad["effectiveTo"] = json!("2027-01-15");
        assert_eq!(
            json!(read(text).missing(&[good, bad])),
            json!([
                { "draft": 2, "field": "destination", "value": "LGB8" },
                { "draft": 2, "field": "effectiveTo", "value": "2027-01-15" },
                { "draft": 2, "field": "quote.bands[1].rate", "value": "42" },
                { "draft": 2, "field": "quote.transit_days", "value": "14" },
            ])
        );
        // “m3”和“divisor_cm3”是平台的写法，不是数字。
        let mut volume = quote("43", 12);
        volume["billing"] = json!("m3");
        assert!(read(text).missing(&[draft("ONT8", volume)]).is_empty());
    }
}
