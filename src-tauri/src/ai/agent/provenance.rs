//! 对话里数字的出处：`collect` 从平台工具结果取出带来源的数字，`cite` 逐个核对回复里的数字。
//! 只比对数值、币种和单位，不判断整句话是否正确；对不上的一律算未核实。

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 数字能追溯到的平台记录，或当场算出它的平台工具。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum SourceRef {
    Evidence {
        id: String,
    },
    Calculation {
        id: String,
    },
    Parameter {
        id: String,
        version: u32,
        table: String,
        key: String,
    },
    /// 平台当场算出、没有单独存档。工具名和时间在同一条结果的 `tool`、`at` 里。
    Tool,
}

/// 平台工具给出的一个数字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fact {
    pub value: Decimal,
    pub unit: Option<String>,
    /// 在工具结果里的位置，如 output.rows[0].offPeak.landed.amount。
    pub path: String,
    pub tool: String,
    /// 取数或计算的时间；参数是生效日期。成本明细没有带时间。
    pub at: Option<String>,
    pub source: SourceRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum State {
    /// 与平台工具给出的数字一致。
    Sourced,
    /// 来自用户自己的输入。
    User,
    Unverified,
}

/// 回复里一处数字的核对结果。start、end 按 UTF-16 计，前端可直接截取。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Citation {
    pub start: u32,
    pub end: u32,
    pub text: String,
    pub state: State,
    // 以下只有 state 为 sourced 时才有。
    pub source: Option<SourceRef>,
    pub tool: Option<String>,
    pub at: Option<String>,
    /// 平台的原值，不是显示时四舍五入后的数。
    pub value: Option<String>,
    pub unit: Option<String>,
    pub path: Option<String>,
}

impl Citation {
    /// 取回平台数字，供同一会话后面的回复核对。
    pub(crate) fn fact(&self) -> Option<Fact> {
        Some(Fact {
            value: decimal(self.value.as_deref()?)?,
            unit: self.unit.clone(),
            path: self.path.clone()?,
            tool: self.tool.clone()?,
            at: self.at.clone(),
            source: self.source.clone()?,
        })
    }
}

/// 取出一次成功的工具结果里带来源的数字。来源取最近一层的记录，没有来源的数字不算；
/// 汇总和规则判断当场算出的数没有记录，来源就是工具本身。
pub(crate) fn collect(tool: &str, result: &Value) -> Vec<Fact> {
    let mut facts = Vec::new();
    let scope = Scope {
        tool,
        ..Scope::default()
    };
    walk(result, "", "", &scope, &mut facts);
    facts
}

/// 核对回复里的数字。facts 先放本轮的工具结果，再放之前回复里已有出处的数字；
/// user_text 是用户自己写的内容。依次认：与平台数字完全相等、与用户写的数相等、
/// 平台数字四舍五入后相等。
pub(crate) fn cite(text: &str, facts: &[Fact], user_text: &str) -> Vec<Citation> {
    let entered = scan(user_text);
    let chars: Vec<char> = text.chars().collect();
    let mut offsets = vec![0];
    for (i, c) in chars.iter().enumerate() {
        offsets.push(offsets[i] + c.len_utf16() as u32);
    }
    scan(text)
        .into_iter()
        // “3 个渠道”这样的单个数字太容易碰巧相同，不标注。
        .filter(|mention| !mention.small() || mention.unit.is_some())
        .filter(|mention| !recent_period(&chars, mention))
        .map(|mention| {
            let from_user = entered.iter().any(|other| mention.same(other));
            let fact = mention
                .best(facts)
                .filter(|(exact, _)| *exact || !from_user)
                .map(|(_, fact)| fact);
            let state = if fact.is_some() {
                State::Sourced
            } else if from_user {
                State::User
            } else {
                State::Unverified
            };
            Citation {
                start: offsets[mention.start],
                end: offsets[mention.end],
                text: chars[mention.start..mention.end].iter().collect(),
                state,
                source: fact.map(|f| f.source.clone()),
                tool: fact.map(|f| f.tool.clone()),
                at: fact.and_then(|f| f.at.clone()),
                value: fact.map(|f| f.value.to_string()),
                unit: fact.and_then(|f| f.unit.clone()),
                path: fact.map(|f| f.path.clone()),
            }
        })
        .collect()
}

// ---- 平台数字 ----

/// 外层对象对里层数字的说明，里层写了就以里层为准。
#[derive(Clone, Default)]
struct Scope<'a> {
    tool: &'a str,
    /// 在标着 untrusted 的内容里。它自称的来源和时间不能信，只取币种和单位。
    outside: bool,
    source: Option<SourceRef>,
    at: Option<&'a str>,
    table: Option<&'a str>,
    currency: Option<&'a str>,
    unit: Option<&'a str>,
}

impl<'a> Scope<'a> {
    fn enter(&self, object: &'a Map<String, Value>) -> Self {
        let own = |key: &str| object.get(key).and_then(Value::as_str);
        let mut scope = Self {
            outside: self.outside || own("trust") == Some("untrusted"),
            currency: own("currency").or(self.currency),
            unit: own("unit")
                .filter(|unit| !unit.is_empty())
                .or_else(|| own("key").and_then(key_unit))
                .or(self.unit),
            ..self.clone()
        };
        if scope.outside {
            return scope;
        }
        let inner = |holder: &str, key: &str| object.get(holder)?.get(key)?.as_str();
        let evidence = |id: &str| SourceRef::Evidence { id: id.into() };
        let calculation = |id: &str| SourceRef::Calculation { id: id.into() };
        scope.table = own("table").or(self.table);
        scope.source = own("calculationId")
            .map(calculation)
            .or_else(|| inner("origin", "evidenceId").map(evidence))
            .or_else(|| inner("origin", "calculationId").map(calculation))
            .or_else(|| own("evidenceId").map(evidence))
            .or_else(|| parameter(object.get("parameter")?.as_object()?, None))
            // rules_get 的每一行就是一个参数，表名写在外层。
            .or_else(|| parameter(object, scope.table))
            .or_else(|| self.source.clone())
            // 规则判断不存计算记录，明细行只写了所用的参数。
            .or_else(|| parameter(object.get("params")?.get(0)?.as_object()?, None));
        scope.at = inner("origin", "fetchedAt")
            .or(inner("origin", "calculatedAt"))
            .or(own("fetchedAt"))
            .or(own("calculatedAt"))
            .or(inner("parameter", "effectiveFrom"))
            .or(own("effectiveFrom"))
            .or(self.at);
        scope
    }

    fn source_of(&self, key: &str) -> Option<SourceRef> {
        if self.outside || !matches!(self.tool, "metrics_summary" | "rules_evaluate") {
            return self.source.clone();
        }
        // 名次从 1 连着往后排，几乎什么整数都对得上，不能证明别的数。
        (key != "rank").then(|| self.source.clone().unwrap_or(SourceRef::Tool))
    }

    fn unit_of(&self, key: &str) -> Option<&str> {
        match key {
            "value" | "mean" => self.unit,
            "amount" | "price" | "rate" | "extra_flat" | "extra_per_carton" => self.currency,
            _ => key_unit(key),
        }
    }
}

fn parameter(row: &Map<String, Value>, table: Option<&str>) -> Option<SourceRef> {
    Some(SourceRef::Parameter {
        id: row.get("id")?.as_str()?.into(),
        version: row.get("version")?.as_u64()?.try_into().ok()?,
        table: row.get("table").and_then(Value::as_str).or(table)?.into(),
        key: row.get("key")?.as_str()?.into(),
    })
}

fn walk<'a>(value: &'a Value, key: &str, path: &str, scope: &Scope<'a>, facts: &mut Vec<Fact>) {
    let number = match value {
        Value::Object(object) => {
            let scope = scope.enter(object);
            for (key, value) in object.iter().filter(|(key, _)| !skipped(key)) {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                walk(value, key, &path, &scope, facts);
            }
            return;
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                walk(item, key, &format!("{path}[{index}]"), scope, facts);
            }
            return;
        }
        // 原始证据是包在文字里的 JSON。
        Value::String(text) if text.starts_with(['{', '[']) => {
            if let Ok(inner) = serde_json::from_str(text) {
                walk(&inner, key, path, scope, facts);
            }
            return;
        }
        Value::String(text) => decimal(text),
        Value::Number(number) => decimal(&number.to_string()),
        Value::Null | Value::Bool(_) => None,
    };
    if let (Some(value), Some(source)) = (number, scope.source_of(key)) {
        facts.push(Fact {
            value,
            unit: scope.unit_of(key).map(Into::into),
            path: path.into(),
            tool: scope.tool.into(),
            at: scope.at.map(Into::into),
            source,
        });
    }
}

/// 编号、页码、行数、版本和日期不是业务数字，出处字段只用来定来源。
fn skipped(key: &str) -> bool {
    matches!(
        key,
        "origin"
            | "parameter"
            | "params"
            | "paramRefs"
            | "source"
            | "id"
            | "uid"
            | "asin"
            | "version"
            | "page"
            | "pageSize"
            | "breakdownCount"
            | "date"
            | "month"
            | "year"
            | "time"
            | "timestamp"
    ) || ["Id", "Ids", "_id", "Date", "At"]
        .iter()
        .any(|suffix| key.ends_with(suffix))
}

/// 键名末尾的单位，如 purchasePriceCny、cpc_low_price_max_usd、transitDays。
fn key_unit(key: &str) -> Option<&'static str> {
    let start = key.rfind(|c: char| c == '_' || c.is_ascii_uppercase());
    platform_unit(key[start.unwrap_or(0)..].trim_start_matches('_'))
}

fn platform_unit(word: &str) -> Option<&'static str> {
    let found = UNITS
        .iter()
        .find(|(alias, _)| alias.eq_ignore_ascii_case(word));
    found.map(|(_, unit)| *unit)
}

fn decimal(text: &str) -> Option<Decimal> {
    let plain = |b: u8| b.is_ascii_digit() || matches!(b, b'.' | b'-');
    let number = Decimal::from_str_exact(text).ok()?;
    text.bytes().all(plain).then_some(number)
}

// ---- 文字里的数字 ----

/// 单位的各种写法和平台记录里的单位，币种也可以写在数字前面。
/// “个”“名”“星”不列入：它们多用来计数或排序，跟着的单个数字不必核对。
const UNITS: [(&str, &str); 87] = [
    ("$", "USD"),
    ("US$", "USD"),
    ("USD", "USD"),
    ("dollars", "USD"),
    ("美元", "USD"),
    ("美金", "USD"),
    ("¥", "CNY"),
    ("CNY", "CNY"),
    ("RMB", "CNY"),
    ("yuan", "CNY"),
    ("人民币", "CNY"),
    ("元", "CNY"),
    ("块钱", "CNY"),
    ("€", "EUR"),
    ("EUR", "EUR"),
    ("euros", "EUR"),
    ("欧元", "EUR"),
    ("£", "GBP"),
    ("GBP", "GBP"),
    ("英镑", "GBP"),
    ("JPY", "JPY"),
    ("日元", "JPY"),
    ("HKD", "HKD"),
    ("港元", "HKD"),
    ("港币", "HKD"),
    ("CAD", "CAD"),
    ("加元", "CAD"),
    ("AUD", "AUD"),
    ("澳元", "AUD"),
    // 亚马逊其他站点的币种。
    ("MXN", "MXN"),
    ("BRL", "BRL"),
    ("SEK", "SEK"),
    ("PLN", "PLN"),
    ("AED", "AED"),
    ("SAR", "SAR"),
    ("INR", "INR"),
    ("SGD", "SGD"),
    ("g", "g"),
    ("grams", "g"),
    ("克", "g"),
    ("kg", "kg"),
    ("kgs", "kg"),
    ("千克", "kg"),
    ("公斤", "kg"),
    ("斤", "斤"),
    ("吨", "吨"),
    ("oz", "oz"),
    ("ounces", "oz"),
    ("盎司", "oz"),
    ("lb", "lb"),
    ("lbs", "lb"),
    ("pounds", "lb"),
    ("磅", "lb"),
    ("cm", "cm"),
    ("厘米", "cm"),
    ("mm", "mm"),
    ("毫米", "mm"),
    ("m", "m"),
    ("米", "m"),
    ("in", "in"),
    ("inch", "in"),
    ("inches", "in"),
    ("英寸", "in"),
    ("ft", "ft"),
    ("feet", "ft"),
    ("英尺", "ft"),
    ("m³", "m³"),
    ("m3", "m³"),
    ("CBM", "m³"),
    ("立方米", "m³"),
    ("ft³", "ft³"),
    ("立方英尺", "ft³"),
    ("小时", "小时"),
    ("hours", "小时"),
    ("天", "天"),
    ("日", "天"),
    ("days", "天"),
    ("周", "周"),
    ("weeks", "周"),
    ("月", "月"),
    ("个月", "月"),
    ("months", "月"),
    ("件", "件"),
    ("units", "件"),
    ("pcs", "件"),
    ("倍", "倍"),
    ("个百分点", "百分点"),
];
const SCALES: [(&str, i32); 7] = [
    ("万亿", 12),
    ("亿", 8),
    ("千万", 7),
    ("百万", 6),
    ("十万", 5),
    ("万", 4),
    ("千", 3),
];
/// 连接区间两头的符号和字。
const RANGE: &str = "-–—~至到";
// 以下三项与 ai/generation/checks.rs 的中文数词规则一致，那边的模块不对外开放。
const CHINESE_DIGITS: &str = "零一二两三四五六七八九十百千万半";
const CHINESE_UNITS: &str = "成倍十万千百亿";
const NOT_QUANTITIES: [&str; 6] = ["成品", "成不", "成本", "成新", "千万不", "千万别"];
/// 数字后面常见的英文虚词，“x”是乘号。其余三个字母以内的词当作没认出来的单位。
const PROSE: [&str; 19] = [
    "a", "an", "and", "are", "as", "at", "but", "by", "for", "if", "is", "of", "on", "or", "per",
    "to", "vs", "was", "x",
];

/// 认不出的外币记作“$”，不会与任何平台单位相同。
fn is_currency(unit: &str) -> bool {
    unit == "$" || unit.len() == 3 && unit.bytes().all(|b| b.is_ascii_uppercase())
}

/// 文字里的一处数字。下标按字符计，范围包括正负号、币种、万/亿、百分号和单位。
struct Mention {
    start: usize,
    end: usize,
    /// 写出来的数，未计入 exponent。中文数词和“1.2k”没有把握换算，留空。
    number: Option<Decimal>,
    decimals: u32,
    /// 有效数字的个数。
    significant: usize,
    /// 10 的几次方：“万”是 4，“%”是 -2，“成”是 -1。
    exponent: i32,
    unit: Option<&'static str>,
    /// 隔着空格写的、不在 UNITS 里的缩写，如“12 yd”“12 THB”“12 SKU”，换成小写。
    unknown: Option<String>,
    one_digit: bool,
    /// 换成半角后的原文。
    written: String,
}

impl Mention {
    /// 单个数字，且没有万、% 这样的放大或缩小。
    fn small(&self) -> bool {
        self.one_digit && self.exponent == 0
    }

    /// 写明的单位，不论认不认识。
    fn written_unit(&self) -> Option<&str> {
        self.unit.or(self.unknown.as_deref())
    }

    /// 一致的来源里最合适的一个，以及是否完全相等。先认完全相等的，再认有存档的，
    /// 再取最新的，都一样时取排在前面的。
    fn best<'a>(&self, facts: &'a [Fact]) -> Option<(bool, &'a Fact)> {
        let mut best = None;
        for fact in facts {
            let Some(exact) = self.agrees(fact) else {
                continue;
            };
            let stored = fact.source != SourceRef::Tool;
            let rank = (exact, stored, fact.at.as_deref().and_then(moment));
            if best.is_none_or(|(top, _)| rank > top) {
                best = Some((rank, fact));
            }
        }
        best.map(|((exact, ..), fact)| (exact, fact))
    }

    /// 平台数字换成这里的写法后是否一致，true 表示不用四舍五入也相等。
    fn agrees(&self, fact: &Fact) -> Option<bool> {
        // “CNY/USD”“USD/件”以分子为准。外部数据可能写成“usd”，先换成平台的写法。
        let recorded = fact.unit.as_deref().and_then(|unit| unit.split('/').next());
        let recorded = recorded.map(|unit| platform_unit(unit).unwrap_or(unit));
        // 前一项是单位能否对上，后一项是能否四舍五入：容易碰巧相同的只认完全相等。
        let (same_unit, rounds) = match (self.unit, recorded) {
            // “12 yd”对不上平台的 12 cm。平台没有记单位时仍可一致，如“12 SKU”。
            (None, Some(recorded)) if self.unknown.is_some() => {
                (self.written_unit() == Some(&recorded.to_lowercase()), true)
            }
            // 如“12 家”
            (None, _) => (true, self.decimals > 0 || self.exponent != 0),
            (Some("%"), recorded) => (matches!(recorded, None | Some("比例")), true),
            (Some(unit), Some(recorded)) => (unit == recorded, true),
            // 平台没有记单位，不能证明币种，也证明不了单个数字。
            (Some(unit), None) => (!is_currency(unit) && !self.small(), false),
        };
        let number = self.number.filter(|_| same_unit)?;
        let value = scale(fact.value, -self.exponent)?;
        let shown =
            value.round_dp_with_strategy(self.decimals, RoundingStrategy::MidpointAwayFromZero);
        let exact = value == number;
        (exact || rounds && self.significant > 1 && shown == number).then_some(exact)
    }

    /// 是否就是用户写过的那个数。数值要相等，写明的币种和单位不能冲突。
    fn same(&self, other: &Self) -> bool {
        let (Some(number), Some(entered)) = (self.number, other.number) else {
            return self.written == other.written;
        };
        let (unit, others) = (self.written_unit(), other.written_unit());
        let same_unit = unit == others || !self.small() && (unit.is_none() || others.is_none());
        same_unit && scale(number, self.exponent) == scale(entered, other.exponent)
    }
}

fn scale(value: Decimal, exponent: i32) -> Option<Decimal> {
    let power = Decimal::from(10u64.pow(exponent.unsigned_abs()));
    if exponent < 0 {
        value.checked_div(power)
    } else {
        value.checked_mul(power)
    }
}

/// 各模块的时间格式不同，先解析再比较。
fn moment(at: &str) -> Option<DateTime<Utc>> {
    let midnight = |day: NaiveDate| day.and_hms_opt(0, 0, 0).map(|at| at.and_utc());
    let time = DateTime::parse_from_rfc3339(at).map(|at| at.to_utc());
    time.ok().or_else(|| at.parse().ok().and_then(midnight))
}

/// “近 30 天”“过去 3 个月”说的是统计区间，不是要核对的数；“接近 30 天”仍要核对。
fn recent_period(chars: &[char], mention: &Mention) -> bool {
    let before = &chars[..back_over_gap(chars, 0, mention.start)];
    let recent = match before {
        [.., '过', '去'] => true,
        [.., word, '近'] => !"接将附临靠逼贴邻".contains(*word),
        _ => before == ['近'],
    };
    let year = || chars.get(skip_gap(chars, mention.end)) == Some(&'年');
    recent && (matches!(mention.unit, Some("天" | "周" | "月")) || year())
}

/// 找出文字里的数字，日期、序号、型号和编号除外。
fn scan(text: &str) -> Vec<Mention> {
    let chars = half_width(text);
    let mut found: Vec<Mention> = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let line_start = i == 0 || matches!(chars[i - 1], '\n' | '\r');
        if let Some(end) = line_start.then(|| ordinal_end(&chars, i)).flatten() {
            i = end;
        } else if c.is_ascii_digit() {
            if let Some(end) = date_end(&chars, i).or_else(|| code_end(&chars, i)) {
                i = end;
                continue;
            }
            let floor = found.last().map_or(0, |last| last.end);
            let mention = read_number(&chars, floor, i);
            // “前 100 名”与平台写的“Top100”一样是名称，单写的“1688”是采购网站名。
            let ranking = chars[..back_over_gap(&chars, floor, i)].ends_with(&['前'])
                && chars.get(skip_gap(&chars, mention.end)) == Some(&'名');
            i = mention.end;
            if !ranking && mention.written != "1688" {
                found.push(mention);
            }
        } else if c.is_ascii_alphabetic() && !(i > 0 && chars[i - 1].is_ascii_alphanumeric()) {
            i = word_end(&chars, i);
        } else if let Some(end) = numeral_end(&chars, i) {
            let (length, unit) = unit_at(&chars, end).unzip();
            let end = end + length.unwrap_or(0);
            found.push(Mention {
                start: i,
                end,
                number: None,
                decimals: 0,
                significant: 0,
                exponent: 0,
                unit,
                unknown: None,
                one_digit: false,
                written: chars[i..end].iter().collect(),
            });
            i = end;
        } else {
            i += 1;
        }
    }
    // “30-45%”“$5-10”“18 × 12 × 2 cm”只在一头写了单位，另一头也按它算。
    for i in (1..found.len()).rev() {
        let (before, after) = found.split_at_mut(i);
        let (left, right) = (&mut before[i - 1], &mut after[0]);
        let size = matches!(right.unit, Some("cm" | "mm" | "m" | "in" | "ft"));
        let joins = |c: &char| RANGE.contains(*c) || size && matches!(c, '×' | 'x' | 'X');
        let mut between = chars[left.end..right.start].iter().filter(|c| !gap(**c));
        let joined = between.next().is_some_and(joins);
        if !joined || between.next().is_some() {
            continue;
        }
        if left.unit.is_none() && left.exponent == 0 {
            (left.unit, left.exponent) = (right.unit, right.exponent);
        } else if right.unit.is_none() && left.unit.is_some_and(is_currency) {
            right.unit = left.unit;
        }
    }
    found
}

/// 全角字符按半角读，一个字符仍占一位。
pub(super) fn half_width(text: &str) -> Vec<char> {
    let chars: Vec<char> = text.chars().collect();
    let wide_digit = |i: usize| matches!(chars.get(i), Some('０'..='９'));
    let convert = |(i, &c): (usize, &char)| match c {
        // 全角数字之间的“，”是千分位，别处的是断句。
        '，' if i > 0 && wide_digit(i - 1) && wide_digit(i + 1) => ',',
        '，' => c,
        '！'..='～' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '￥' => '¥',
        '−' => '-',
        _ => c,
    };
    chars.iter().enumerate().map(convert).collect()
}

/// 数字和单位之间可以跳过的字符。加粗符号常夹在中间，如“**12.39** 元”。
fn gap(c: char) -> bool {
    matches!(c, '*' | '`') || c.is_whitespace() && !matches!(c, '\n' | '\r')
}

fn skip_gap(chars: &[char], at: usize) -> usize {
    at + chars[at..].iter().take_while(|c| gap(**c)).count()
}

fn back_over_gap(chars: &[char], floor: usize, at: usize) -> usize {
    let skipped = chars[floor..at].iter().rev().take_while(|c| gap(**c));
    at - skipped.count()
}

pub(super) fn digits(chars: &[char], at: usize) -> usize {
    let rest = chars.get(at..).unwrap_or_default();
    rest.iter().take_while(|c| c.is_ascii_digit()).count()
}

/// 从这个位置开始的一串字母和数字。
fn latin(chars: &[char], at: usize) -> String {
    let rest = chars.get(at..).unwrap_or_default().iter();
    rest.take_while(|c| c.is_ascii_alphanumeric()).collect()
}

fn reads(chars: &[char], at: usize, word: &str) -> bool {
    let mut rest = chars.get(at..).unwrap_or_default().iter();
    word.chars()
        .all(|w| rest.next().is_some_and(|c| c.eq_ignore_ascii_case(&w)))
}

/// 从数字的第一位开始读，向前带上正负号和币种，向后带上万/亿、百分号和单位。
/// floor 是上一处数字的结尾。
fn read_number(chars: &[char], floor: usize, first: usize) -> Mention {
    let mut end = first + digits(chars, first);
    if end - first <= 3 {
        while chars.get(end) == Some(&',') && digits(chars, end + 1) == 3 {
            end += 4;
        }
    }
    let mut decimals = 0;
    if chars.get(end) == Some(&'.') && digits(chars, end + 1) > 0 {
        decimals = digits(chars, end + 1);
        end += 1 + decimals;
    }
    let plain: String = chars[first..end].iter().filter(|c| **c != ',').collect();
    let mut number = Decimal::from_str_exact(&plain).ok();

    let mut minus = minus_before(chars, floor, first);
    let mut start = minus.unwrap_or(first);
    let mut unit = None;
    if let Some((at, currency)) = currency_before(chars, floor, start) {
        (start, unit) = (at, Some(currency));
        if minus.is_none() {
            minus = minus_before(chars, floor, start);
            start = minus.unwrap_or(start);
        }
    }
    if minus.is_some() {
        number = number.map(|n| -n);
    }

    let mut exponent = 0;
    let next = skip_gap(chars, end);
    // “千克”是单位，不是数量级。
    let found = SCALES.iter().find(|(word, _)| reads(chars, next, word));
    if let (Some((word, power)), None) = (found, unit_at(chars, next)) {
        exponent = *power;
        end = next + word.chars().count();
    }
    let next = skip_gap(chars, end);
    // “$12.39 CAD”以后面写的币种为准。
    let written_unit = unit_at(chars, next).filter(|(_, name)| unit.is_none() || is_currency(name));
    let letters = chars[end..].iter().take_while(|c| c.is_ascii_alphabetic());
    let letters = letters.count();
    let by = letters == 1 && matches!(chars[end], 'x' | 'X') && digits(chars, end + 1) > 0;
    let ratio = match chars.get(next) {
        Some('%') => Some(-2),
        // “3 成”是 30%，“3 成本项”不是。
        Some('成') if !NOT_QUANTITIES.iter().any(|word| reads(chars, next, word)) => Some(-1),
        _ => None,
    };
    if let (Some(power), None, 0) = (ratio, unit, exponent) {
        (unit, exponent, end) = (Some("%"), power, next + 1);
    } else if let Some((length, name)) = written_unit {
        (unit, end) = (Some(name), next + length);
    } else if letters > 0 && !by {
        // “1.2k”“500mL”：不认识后缀，就不能只拿前面的数去比。
        (number, end) = (None, end + letters);
    }
    let word = latin(chars, next).to_lowercase();
    let short = (1..=3).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_lowercase());
    let unknown = unit.is_none() && short && !PROSE.contains(&word.as_str());

    let one_digit = plain.len() == 1;
    let significant = plain.replace('.', "").trim_start_matches('0').len();
    Mention {
        start,
        end,
        number,
        decimals: decimals as u32,
        significant,
        exponent,
        unit,
        unknown: unknown.then_some(word),
        one_digit,
        written: chars[start..end].iter().collect(),
    }
}

/// 紧贴数字或币种的负号。
fn minus_before(chars: &[char], floor: usize, at: usize) -> Option<usize> {
    let word = back_over_gap(chars, floor, at);
    if word > floor && chars[word - 1] == '负' {
        // “自负 30% 运费”不是负数。
        return (word < 2 || chars[word - 2] != '自').then_some(word - 1);
    }
    let minus = at.checked_sub(1)?;
    if minus < floor || chars[minus] != '-' {
        return None;
    }
    // “5-10”“5元-10元”“5个-10个”是区间，“A-5”“--5”也不是负数。
    let after_number =
        floor > 0 && (minus == floor || minus == floor + 1 && chars[floor].is_alphabetic());
    let after_word =
        minus > 0 && (chars[minus - 1].is_ascii_alphanumeric() || chars[minus - 1] == '-');
    (!after_number && !after_word).then_some(minus)
}

/// 数字前面的币种，如“$5”“USD 5”“人民币 5”。返回开始位置和币种。
fn currency_before(chars: &[char], floor: usize, at: usize) -> Option<(usize, &'static str)> {
    let end = back_over_gap(chars, floor, at);
    let (length, unit) = UNITS
        .iter()
        // “元”总是跟在数字后面。
        .filter(|(alias, unit)| is_currency(unit) && *alias != "元")
        .map(|(alias, unit)| (alias.chars().count(), alias, *unit))
        .filter(|(length, alias, _)| end >= floor + length && reads(chars, end - length, alias))
        .map(|(length, _, unit)| (length, unit))
        .max()?;
    let start = end - length;
    let letters = chars[floor..start].iter().rev();
    let letters = letters.take_while(|c| c.is_ascii_alphabetic()).count();
    match chars[start] {
        // “HK$”“NT$”是别的币种。
        '$' if letters > 0 => Some((start - letters, "$")),
        c if c.is_ascii_alphabetic() && letters > 0 => None,
        _ => Some((start, unit)),
    }
}

/// 这个位置写的单位有几个字、是哪个单位。
fn unit_at(chars: &[char], at: usize) -> Option<(usize, &'static str)> {
    // “3 in 1”“12 in stock”里的 in 是介词，“12 in x 8 in”是尺寸。
    let preposition = |end: usize| {
        let after = latin(chars, skip_gap(chars, end));
        !after.is_empty() && !after.eq_ignore_ascii_case("x")
    };
    let fits = |alias: &str, length: usize| {
        if !reads(chars, at, alias) {
            return false;
        }
        let next = chars.get(at + length).copied().unwrap_or(' ');
        let last = alias.chars().next_back().unwrap_or(' ');
        // “12 good”里没有克，“12 $5”里的“$”属于后一个数。
        let separate = !last.is_ascii() && last.is_alphabetic() || !next.is_ascii_alphanumeric();
        // “2 件装”“3 件套”说的是规格，“米色”是颜色，“5G”是网络。
        let other = alias == "件" && matches!(next, '装' | '套')
            || alias == "米" && next == '色'
            || alias == "g" && chars.get(at) == Some(&'G')
            || alias == "in" && preposition(at + length);
        separate && !other
    };
    UNITS
        .iter()
        .map(|(alias, unit)| (alias, alias.chars().count(), *unit))
        .filter(|(alias, length, _)| fits(alias, *length))
        .map(|(_, length, unit)| (length, unit))
        .max()
}

/// 中文数词写到哪里，如“三成”“两倍”“一百二十”。只有一个字的不算。
fn numeral_end(chars: &[char], start: usize) -> Option<usize> {
    let part = |c: &&char| CHINESE_DIGITS.contains(**c) || CHINESE_UNITS.contains(**c);
    let end = start + chars[start..].iter().take_while(part).count();
    let quantity = |i: usize| {
        CHINESE_DIGITS.contains(chars[i - 1])
            && CHINESE_UNITS.contains(chars[i])
            && !NOT_QUANTITIES
                .iter()
                .any(|word| reads(chars, i, word) || reads(chars, i - 1, word))
    };
    (start + 1..end).any(quantity).then_some(end)
}

/// 行首的序号写到哪里，如“1. ”“2、”“（3）”“## 1.2 小结”。前面可以有标题、引用和列表符号。
fn ordinal_end(chars: &[char], line: usize) -> Option<usize> {
    let mark = |c: &&char| matches!(c, '#' | '>' | '+' | '-' | '•') || gap(**c);
    let mut at = line + chars[line..].iter().take_while(mark).count();
    let heading = chars[line..at].contains(&'#');
    let open = chars.get(at) == Some(&'(');
    at += usize::from(open);
    let first = at;
    let count = digits(chars, at);
    if !(1..=3).contains(&count) {
        return None;
    }
    at += count;
    // 序号后面要有内容，且“1.8 元”不是序号。
    let followed = |c: &char| !c.is_ascii_digit() && !matches!(c, '\n' | '\r');
    let closed = match chars.get(at) {
        Some(')') => true,
        Some('.' | '、') => !open,
        _ => false,
    };
    if closed && chars.get(at + 1).is_some_and(followed) {
        return Some(at + 1);
    }
    let whole = at;
    while heading && chars.get(at) == Some(&'.') && digits(chars, at + 1) > 0 {
        at += 1 + digits(chars, at + 1);
    }
    // “## 1.2 元档”“## 1.2 万件”带单位或数量级，不是小节号。
    let section = at > whole && chars.get(at).is_some_and(|c| gap(*c)) && {
        let number = read_number(chars, first, first);
        number.unit.is_none() && number.exponent == 0
    };
    section.then_some(at)
}

/// 日期或时刻写到哪里。认年月日、年月、月日和“08:30”；单写的“15 日”按天数核对。
fn date_end(chars: &[char], start: usize) -> Option<usize> {
    let part = |at: usize, max: u32| {
        let count = digits(chars, at);
        let value: String = chars[at..at + count].iter().collect();
        let value = value.parse().ok().filter(|v| (1..=max).contains(v));
        value.filter(|_| count <= 2).map(|_| at + count)
    };
    let followed_by = |at: usize, word: char| {
        let at = skip_gap(chars, at);
        (chars.get(at) == Some(&word)).then_some(at + 1)
    };
    let year =
        digits(chars, start) == 4 && (reads(chars, start, "19") || reads(chars, start, "20"));
    let year = year.then_some(start + 4);
    if let (Some(year), Some(&separator @ ('-' | '/' | '.'))) =
        (year, year.and_then(|year| chars.get(year)))
    {
        if let Some(month) = part(year + 1, 12) {
            let day = (chars.get(month) == Some(&separator)).then(|| part(month + 1, 31));
            if let Some(day) = day.flatten() {
                return Some(time_end(chars, day));
            }
            // “2026.05”更像小数。
            if separator != '.' {
                return Some(month);
            }
        }
    }
    if digits(chars, start) == 2 && digits(chars, start + 3) == 2 {
        // “12-30”可能是区间，补了零的“05-03”才当日期。
        let padded = chars[start] == '0' || chars[start + 3] == '0';
        let day = part(start, 12).and(part(start + 3, 31));
        let clock = matches!(chars[start], '0'..='2') && matches!(chars[start + 3], '0'..='5');
        match chars[start + 2] {
            '-' | '/' if padded && day.is_some() => return day.map(|day| time_end(chars, day)),
            ':' if clock => return Some(time_end(chars, start)),
            _ => {}
        }
    }
    let mut end = year.and_then(|year| followed_by(year, '年'));
    let month = skip_gap(chars, end.unwrap_or(start));
    let month = part(month, 12).map(|first| {
        // “5–6 月”
        let next = skip_gap(chars, first);
        let range = chars.get(next).is_some_and(|c| RANGE.contains(*c));
        let last = range.then(|| part(skip_gap(chars, next + 1), 12));
        last.flatten().unwrap_or(first)
    });
    if let Some(month) = month.and_then(|month| followed_by(month, '月')) {
        let day = part(skip_gap(chars, month), 31);
        let day = day.and_then(|day| followed_by(day, '日').or_else(|| followed_by(day, '号')));
        end = day.or(Some(month));
    }
    end.map(|end| time_end(chars, end))
}

/// 日期后面的时刻，如“T08:30:00Z”“ 08:30”。没有时刻就停在原处。
fn time_end(chars: &[char], at: usize) -> usize {
    let start = if chars.get(at) == Some(&'T') {
        at + 1
    } else {
        skip_gap(chars, at)
    };
    let hour = digits(chars, start);
    if hour == 0 || chars.get(start + hour) != Some(&':') {
        return at;
    }
    let part = |c: &&char| c.is_ascii_digit() || matches!(c, ':' | '.' | '+' | '-' | 'Z');
    start + chars[start..].iter().take_while(part).count()
}

/// 连着写的字母和数字，中间可以有“-”“_”“.”。
fn run_end(chars: &[char], start: usize) -> usize {
    let mut end = start;
    while let Some(c) = chars.get(end) {
        let joins = matches!(c, '-' | '_' | '.')
            && chars.get(end + 1).is_some_and(char::is_ascii_alphanumeric);
        if !c.is_ascii_alphanumeric() && !joins {
            break;
        }
        end += 1;
    }
    end
}

/// 字母开头的一串：型号、ASIN、SKU、UUID 或网址，里面的数字都不核对。
fn word_end(chars: &[char], start: usize) -> usize {
    if reads(chars, start, "http://") || reads(chars, start, "https://") {
        let url = chars[start..].iter().take_while(|c| c.is_ascii_graphic());
        return start + url.count();
    }
    let letters = chars[start..]
        .iter()
        .take_while(|c| c.is_ascii_alphabetic());
    let letters = start + letters.count();
    let word: String = chars[start..letters].iter().collect();
    // “USD12.39”是金额。
    if UNITS
        .iter()
        .any(|(alias, unit)| is_currency(unit) && alias.eq_ignore_ascii_case(&word))
    {
        return letters;
    }
    // “Top 100”与平台写的“Top100”一样是名称。
    if word.eq_ignore_ascii_case("top") {
        let number = skip_gap(chars, letters);
        if digits(chars, number) > 0 {
            return number + digits(chars, number);
        }
    }
    run_end(chars, start)
}

/// 数字开头的型号、编号、版本号、文件名或域名写到哪里；普通数字返回 None。
fn code_end(chars: &[char], start: usize) -> Option<usize> {
    let end = run_end(chars, start);
    let run: String = chars[start..end].iter().collect();
    let parts: Vec<&str> = run.split(['-', '_']).collect();
    // “10-RED-L”
    let capitals = |part: &&str| {
        part.starts_with(|c: char| c.is_ascii_uppercase())
            && !part.contains(|c: char| c.is_ascii_lowercase())
    };
    // “1.2.3”“123.html”“2026Q2”；“18x12”是尺寸。
    let mixed = |part: &&str| {
        part.matches('.').count() > 1
            || part.as_bytes().windows(2).any(|pair| {
                pair[0] == b'.' && pair[1].is_ascii_alphabetic()
                    || pair[1].is_ascii_digit()
                        && pair[0].is_ascii_alphabetic()
                        && !matches!(pair[0], b'x' | b'X')
            })
    };
    let code = parts.len() > 3 || parts[1..].iter().any(capitals) || parts.iter().any(mixed);
    code.then_some(end)
}

#[cfg(test)]
pub(super) mod tests;
