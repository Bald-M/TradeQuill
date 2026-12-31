//! 模型单价（#70）。由用户按厂商官网填写，存为带生效期的参数；平台不带价格表，也不给建议值。
//! 单位是美元 / 百万 tokens，数值上等于微美元 / token，与 token 数相乘即得微美元。

use std::collections::BTreeMap;

use amazon_core::{ParamKey, ParamRecord, ParamSnapshot, ParamSource, ParamStatus, ParamValue};
use chrono::NaiveDate;
use rusqlite::Connection;
use rust_decimal::{prelude::ToPrimitive, Decimal};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{new_id, params, write, Actor};

pub(crate) const TABLE: &str = "model.price";
/// 只用来拦截填错单位的输入，不是价格参考。
const MAX_PRICE: u32 = 10_000;

/// 厂商和模型 ID。
type Model<'a> = (&'a str, &'a str);

fn key((provider, model): Model) -> ParamKey {
    ParamKey::new(TABLE, format!("{provider}/{model}_usd"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Content {
    input_per_million: String,
    output_per_million: String,
}

fn content(value: &ParamValue) -> Option<(Decimal, Decimal)> {
    let ParamValue::Json(value) = value else {
        return None;
    };
    let content = Content::deserialize(value).ok()?;
    Some((
        amount(&content.input_per_million)?,
        amount(&content.output_per_million)?,
    ))
}

fn amount(text: &str) -> Option<Decimal> {
    if text.len() > 24 || !text.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let value: Decimal = text.parse().ok()?;
    (value > Decimal::ZERO && value <= MAX_PRICE.into() && value.scale() <= 6)
        .then(|| value.normalize())
}

/// 某一天生效的单价。编号和版本供账本抄录。
#[derive(Debug, Clone, PartialEq)]
pub struct Price {
    pub id: String,
    pub version: u32,
    pub input: Decimal,
    pub output: Decimal,
}

impl Price {
    /// 费用，单位微美元，不足 1 的部分进位。超出可记录的范围时返回空。
    pub fn cost(&self, input: u64, output: u64) -> Option<i64> {
        let input = self.input.checked_mul(input.into())?;
        let output = self.output.checked_mul(output.into())?;
        input.checked_add(output)?.ceil().to_i64()
    }
}

/// 没有填写、尚未生效或已结束时返回空，调用方不得按 0 计费。
pub fn resolve(conn: &Connection, model: Model, on: NaiveDate) -> Result<Option<Price>, String> {
    let snapshot = ParamSnapshot::resolve(&params::model_price_records(conn)?, on);
    Ok(snapshot.get(&key(model)).ok().and_then(|record| {
        let (input, output) = content(&record.value)?;
        Some(Price {
            id: record.id.clone(),
            version: record.version,
            input,
            output,
        })
    }))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceView {
    pub provider: String,
    pub model: String,
    pub id: String,
    pub version: u32,
    pub input: String,
    pub output: String,
    pub effective_from: String,
    /// 不含这一天。
    pub effective_to: Option<String>,
    pub status: &'static str,
}

/// 每条单价的最新版本。
fn latest(conn: &Connection) -> Result<Vec<ParamRecord>, String> {
    // 按版本升序读取，后面的版本覆盖前面的。
    let latest: BTreeMap<String, ParamRecord> = params::model_price_records(conn)?
        .into_iter()
        .map(|record| (record.id.clone(), record))
        .collect();
    Ok(latest
        .into_values()
        .filter(|record| record.status == ParamStatus::Active)
        .collect())
}

/// 全部单价，按模型排列，新的在前。状态按 `on` 这一天判断。
pub fn list(conn: &Connection, on: NaiveDate) -> Result<Vec<PriceView>, String> {
    let mut prices: Vec<PriceView> = latest(conn)?
        .iter()
        .filter_map(|record| {
            let (provider, model) = record.key.key.strip_suffix("_usd")?.split_once('/')?;
            let (input, output) = content(&record.value)?;
            Some(PriceView {
                provider: provider.into(),
                model: model.into(),
                id: record.id.clone(),
                version: record.version,
                input: input.to_string(),
                output: output.to_string(),
                effective_from: record.effective_from.to_string(),
                effective_to: record.effective_to.map(|date| date.to_string()),
                status: if record.covers(on) {
                    "active"
                } else if record.effective_from > on {
                    "upcoming"
                } else {
                    "expired"
                },
            })
        })
        .collect();
    prices.sort_by(|a, b| {
        (&a.provider, &a.model, &b.effective_from).cmp(&(&b.provider, &b.model, &a.effective_from))
    });
    Ok(prices)
}

/// 校验过的新单价。
#[derive(Debug)]
pub struct NewPrice {
    key: ParamKey,
    value: ParamValue,
    from: NaiveDate,
}

impl NewPrice {
    pub fn parse(model: Model, input: &str, output: &str, from: &str) -> Result<Self, String> {
        let price = |field: &str, text: &str| {
            amount(text.trim()).ok_or_else(|| {
                format!("{field}须大于 0 且不超过 {MAX_PRICE} 美元 / 百万 tokens，最多 6 位小数。")
            })
        };
        let (input, output) = (price("输入单价", input)?, price("输出单价", output)?);
        Ok(Self {
            key: key(model),
            value: ParamValue::Json(json!({
                "inputPerMillion": input.to_string(),
                "outputPerMillion": output.to_string(),
            })),
            from: from
                .parse::<NaiveDate>()
                .ok()
                .filter(|date| from.len() == 10 && date.to_string() == from)
                .ok_or("请填写有效的生效日期（YYYY-MM-DD）。")?,
        })
    }
}

/// 从生效日起使用新单价，返回保存后的全部单价。之前的一段在这一天结束，之后已有的单价不变；
/// 同一天重填是原记录的新版本。各版本都保留，已经记账的费用不重算。
pub fn save(
    conn: &mut Connection,
    price: NewPrice,
    on: NaiveDate,
) -> Result<Vec<PriceView>, String> {
    let actor = Actor::local_human();
    let NewPrice { key, value, from } = price;
    write(conn, |tx| {
        let mut others = latest(tx)?;
        others.retain(|record| record.key == key);
        let mut record = ParamRecord {
            id: new_id(),
            version: 1,
            key,
            value,
            effective_from: from,
            effective_to: others
                .iter()
                .map(|other| other.effective_from)
                .filter(|start| *start > from)
                .min(),
            status: ParamStatus::Active,
            source: ParamSource {
                document: None,
                entered_by: actor.to_string(),
                confirmed_by: Some(actor.to_string()),
                confirmed_at: Some(params::confirmed_now()),
            },
        };
        let mut existing = false;
        if let Some(current) = others.into_iter().find(|other| other.covers(from)) {
            if current.effective_from == from {
                existing = true;
                record.id = current.id;
                record.version = current.version + 1;
            } else {
                let ended = ParamRecord {
                    version: current.version + 1,
                    effective_to: Some(from),
                    source: record.source.clone(),
                    ..current
                };
                params::insert_version(tx, &actor, ended, true)?;
            }
        }
        params::insert_version(tx, &actor, record, existing)?;
        list(tx, on)
    })
}
