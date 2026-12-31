//! Text checks shared by model previews: numbers by value, Chinese quantities, and
//! claim words that are asserted rather than negated or part of an ordinary word.

/// Ordinary words that merely contain a claim or ranking word.
pub(super) const HARMLESS: [&str; 11] = [
    "第一批",
    "第一档",
    "第一代",
    "第一款",
    "第一个",
    "第一次",
    "第一步",
    "第一时间",
    "第一期",
    "高价值",
    "最受欢迎",
];
/// A word preceded by one of these within a few characters says the thing is missing
/// or to be avoided, not that it is true: "未提供销量", "避免打低价战".
pub(super) const NEGATIONS: [&str; 7] = ["未", "没", "缺", "无", "不", "避免", "别"];
/// A Chinese numeral followed by a magnitude, ratio or ten, e.g. "三成", "两倍", "三十".
pub(super) const CHINESE_DIGITS: &str = "零一二两三四五六七八九十百千万半";
pub(super) const CHINESE_UNITS: &str = "成倍十万千百亿";
/// Ordinary words that contain such a pair: "半成品", "一成不变", "成本", "千万不要", "八成新".
pub(super) const NOT_QUANTITIES: [&str; 6] = ["成品", "成不", "成本", "成新", "千万不", "千万别"];

/// Full-width digits and separators are read as ASCII ones.
pub(super) fn ascii_digits(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '．' => '.',
            '，' => ',',
            _ => c,
        })
        .collect()
}

/// Numeric values written with digits, wherever they appear ("500mL", "1,000").
/// Digits attached to letters before them form a model name ("A100", "XR-500") and
/// are kept whole, so "100" cannot be borrowed from "A100".
/// A thousands separator is read as part of the number; any other comma ends it.
pub(in crate::ai) fn numbers(text: &str) -> Vec<String> {
    let text = ascii_digits(text);
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        // Letters right before the digits (optionally joined by '-') name a model.
        let mut start = i;
        if start > 0
            && chars[start - 1] == '-'
            && start > 1
            && chars[start - 2].is_ascii_alphabetic()
        {
            start -= 1;
        }
        let mut prefix = String::new();
        let mut k = start;
        while k > 0 && chars[k - 1].is_ascii_alphabetic() {
            k -= 1;
        }
        if k < start {
            prefix = chars[k..start]
                .iter()
                .filter(|c| c.is_ascii_alphabetic())
                .map(|c| c.to_ascii_uppercase())
                .collect();
        }
        let mut value = String::new();
        while i < chars.len() {
            let c = chars[i];
            let next_digits = chars[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            if c.is_ascii_digit() {
                value.push(c);
            } else if c == ',' && next_digits == 3 {
                // "1,000" is one number; "500,重量" is not.
            } else if c == '.' && next_digits > 0 && !value.contains('.') {
                value.push('.');
            } else {
                break;
            }
            i += 1;
        }
        found.push(format!("{prefix}{}", normalize_number(&value)));
    }
    found
}

/// English month names and abbreviations, January first.
pub(in crate::ai) const MONTHS: [&[&str]; 12] = [
    &["january", "jan"],
    &["february", "feb"],
    &["march", "mar"],
    &["april", "apr"],
    &["may"],
    &["june", "jun"],
    &["july", "jul"],
    &["august", "aug"],
    &["september", "sept", "sep"],
    &["october", "oct"],
    &["november", "nov"],
    &["december", "dec"],
];

#[derive(Debug, PartialEq, Eq)]
pub(in crate::ai) enum MonthPart {
    Day(u32),
    Early,
    Mid,
    Late,
    End,
    Month,
}

pub(in crate::ai) fn day_number(word: &str) -> Option<u32> {
    let digits = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|suffix| word.strip_suffix(suffix))
        .unwrap_or(word);
    digits.parse().ok().filter(|d| (1..=31).contains(d))
}

fn month_part(before: &str, previous: &str, word: &str, next: &str) -> Option<MonthPart> {
    use MonthPart::*;
    // A dash joins "mid-March" or "15-Mar". In "March 15 - April 20",
    // the second month already has a day of its own.
    let previous = if previous == "-"
        && (matches!(before, "early" | "mid" | "late")
            || (day_number(before).is_some() && day_number(next).is_none()))
    {
        before
    } else {
        previous
    };
    match previous {
        "of" if before == "end" => return Some(End),
        "of" => {
            if let Some(day) = day_number(before) {
                return Some(Day(day));
            }
        }
        "early" => return Some(Early),
        "mid" => return Some(Mid),
        "late" => return Some(Late),
        _ => {}
    }
    let context = matches!(previous, "in" | "by" | "before" | "until" | "from" | "for")
        || matches!(next, "delivery" | "shipment");
    let year = next.len() == 4 && next.bytes().all(|b| b.is_ascii_digit());
    // Lowercase "may" is usually a verb, even before a number.
    if word == "may" && !context && !year {
        return None;
    }
    day_number(previous)
        .or_else(|| day_number(next))
        .map(Day)
        .or_else(|| (context || year).then_some(Month))
}

/// Keep each month paired with its day or period. Chinese characters and
/// punctuation bound English phrases even when there are no spaces.
pub(in crate::ai) fn english_dates(text: &str) -> Vec<(u32, MonthPart)> {
    let text = ascii_digits(text).replace('-', " - ");
    let mut dates = Vec::new();
    for phrase in text.split(|c: char| {
        matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
            || (!c.is_ascii_alphanumeric() && !c.is_whitespace() && !matches!(c, '-' | '.'))
    }) {
        let words: Vec<_> = phrase.split_whitespace().collect();
        for (i, token) in words.iter().enumerate() {
            let word = token.strip_suffix('.').unwrap_or(token);
            let name = word.to_ascii_lowercase();
            let Some(index) = MONTHS
                .iter()
                .position(|names| names.contains(&name.as_str()))
            else {
                continue;
            };
            let mut prior = words[..i].iter().rev().map(|w| w.to_ascii_lowercase());
            let previous = prior.next().unwrap_or_default();
            let before = prior.next().unwrap_or_default();
            // "Sept. 3rd" is one date. "in March. 15 pcs" ends at March.
            // Keep the dot on the preceding token so "MOQ 20." cannot supply a day.
            let sentence_end = token.ends_with('.') && name == MONTHS[index][0];
            let next = if sentence_end {
                String::new()
            } else {
                words
                    .get(i + 1)
                    .copied()
                    .unwrap_or_default()
                    .trim_end_matches('.')
                    .to_ascii_lowercase()
            };
            if let Some(part) = month_part(&before, &previous, word, &next) {
                dates.push((index as u32 + 1, part));
            }
        }
    }
    dates
}

fn matches_date(digits: &str, rest: &str, dates: &[(u32, MonthPart)]) -> bool {
    use MonthPart::*;
    let Some(after) = rest.trim_start().strip_prefix('月') else {
        return false;
    };
    let Ok(month) = digits.parse() else {
        return false;
    };
    let after = after.trim_start();
    // A month-only source cannot justify a day written as 五日 or 初五.
    let day_text = after.strip_prefix('初').unwrap_or(after).trim_start();
    if day_text.starts_with(|c| CHINESE_DIGITS.contains(c)) {
        return false;
    }
    let part = if after.starts_with(['底', '末']) {
        End
    } else if after.starts_with('初') || after.starts_with("上旬") {
        Early
    } else if after.starts_with('中') {
        Mid
    } else if after.starts_with("下旬") {
        Late
    } else if after.starts_with(|c: char| c.is_ascii_digit()) {
        let suffix = after.trim_start_matches(|c: char| c.is_ascii_digit());
        let day = &after[..after.len() - suffix.len()];
        if day.len() > 2 || !suffix.trim_start().starts_with(['日', '号']) {
            return false;
        }
        Day(day.parse().expect("one or two ASCII digits"))
    } else {
        Month
    };
    (part == End && dates.contains(&(month, Late))) || dates.contains(&(month, part))
}

// Distinguish "单价 3 月结" from "3月结算". The verb after the month
// alone does not tell us whether the preceding number is a price.
fn amount_prefix(before: &str) -> bool {
    let before = before.trim_end();
    let code = before
        .rsplit(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    let label = before[..before.len() - code.len()]
        .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：'));
    before.ends_with(['$', '€', '£', '¥', '￥'])
        || ["单价", "价格", "金额", "报价", "预算"]
            .iter()
            .any(|part| label.ends_with(part))
        || [
            "USD", "EUR", "GBP", "CNY", "RMB", "JPY", "HKD", "CAD", "AUD",
        ]
        .iter()
        .any(|currency| code.eq_ignore_ascii_case(currency))
}

/// Exempt only the translated month at this position. Leave the day and all
/// other occurrences of the same digits for the ordinary number checks.
pub(super) fn without_months(text: &str, dates: &[(u32, MonthPart)]) -> String {
    let text = ascii_digits(text);
    let mut kept = String::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let (before, number) = rest.split_at(start);
        kept.push_str(before);
        rest = number.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = &number[..number.len() - rest.len()];
        let attached = before.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '.');
        if attached
            || digits.len() > 2
            || amount_prefix(before)
            || !matches_date(digits, rest, dates)
        {
            kept.push_str(digits);
        }
    }
    kept.push_str(rest);
    kept
}

/// "3.20" and "3.2", "007" and "7" are the same value.
pub(super) fn normalize_number(value: &str) -> String {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let whole = whole.trim_start_matches('0');
    let fraction = fraction.trim_end_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    if fraction.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{fraction}")
    }
}

pub(super) fn chinese_quantities(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len().saturating_sub(1))
        .filter(|&i| CHINESE_DIGITS.contains(chars[i]) && CHINESE_UNITS.contains(chars[i + 1]))
        .filter(|&i| {
            let rest: String = chars[i + 1..].iter().take(3).collect();
            !NOT_QUANTITIES.iter().any(|w| rest.starts_with(w))
        })
        .map(|i| chars[i..i + 2].iter().collect())
        .collect()
}

/// Occurrences of `word` in `text` that are not part of a harmless word and not negated.
pub(super) fn asserts(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let harmless = HARMLESS.iter().filter(|h| h.contains(word)).any(|h| {
            let offset = h.find(word).expect("contains");
            at >= offset && text[at - offset..].starts_with(h)
        });
        let before: String = text[..at]
            .chars()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        // Recognize only these complete final disclaimer clauses. Arbitrary outer
        // negations or trailing qualifications could reverse their meaning.
        let clause_prefix = text[..at]
            .rsplit(['。', '；', ';', '\n'])
            .next()
            .unwrap_or("")
            .trim();
        let suffix = text[at + word.len()..].trim();
        let price_disclaimer = word == "价格优势"
            && matches!(clause_prefix, "不支持宣传" | "现有材料不支持宣传")
            && matches!(suffix, "" | "。");
        !harmless && !price_disclaimer && !NEGATIONS.iter().any(|n| before.contains(n))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_dates_require_context() {
        assert_eq!(
            english_dates("before March 15, or Sept 3rd"),
            [(3, MonthPart::Day(15)), (9, MonthPart::Day(3))]
        );
        assert_eq!(english_dates("end of APRIL; dec."), [(4, MonthPart::End)]);
        // Parts of other words are not months.
        assert!(english_dates("marketing, decent, octopus, junk, we may ship").is_empty());
    }

    #[test]
    fn only_matching_date_months_are_dropped() {
        assert_eq!(
            without_months("3月15日前, 共3件", &[(3, MonthPart::Day(15))]),
            "月15日前, 共3件"
        );
        let dates = english_dates("March 15 or end of April");
        assert_eq!(
            without_months("３ 月 15 日、4月末", &dates),
            " 月 15 日、月末"
        );
        for text in [
            "13月15日",
            "A3月15日",
            "3个月",
            "4月15日",
            "3月底",
            "3.3月15日",
        ] {
            assert_eq!(without_months(text, &dates), text);
        }
    }
}
