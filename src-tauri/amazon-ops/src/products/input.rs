//! 输入结构与检查。文字一律去掉首尾空白，出错时指明字段。
use std::ops::RangeInclusive;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::{invalid, Result, Revision};

const MAX_ATTRIBUTES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OwnerKind {
    Store,
    Factory,
}

impl OwnerKind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Store => "店铺",
            Self::Factory => "厂家",
        }
    }

    pub(super) fn table(self) -> &'static str {
        match self {
            Self::Store => "ops_stores",
            Self::Factory => "ops_factories",
        }
    }

    pub(super) fn code_table(self) -> &'static str {
        match self {
            Self::Store => "ops_store_skus",
            Self::Factory => "ops_factory_codes",
        }
    }
}

/// 店铺 SKU 或厂家款号。比较时区分大小写。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Code {
    StoreSku {
        store_id: String,
        sku: String,
        asin: Option<String>,
        fnsku: Option<String>,
    },
    Factory {
        factory_id: String,
        article_no: String,
        /// 厂家的款号本身已区分规格时为空字符串。
        spec: String,
    },
}

impl Code {
    pub(super) fn kind(&self) -> OwnerKind {
        match self {
            Self::StoreSku { .. } => OwnerKind::Store,
            Self::Factory { .. } => OwnerKind::Factory,
        }
    }

    /// 去掉首尾空白并检查格式。
    pub(super) fn checked(self) -> Result<Self> {
        Ok(match self {
            Self::StoreSku {
                store_id,
                sku,
                asin,
                fnsku,
            } => Self::StoreSku {
                store_id: id(store_id, "storeId", "店铺")?,
                sku: text(&sku, "sku", "店铺 SKU 编码", 1..=40)?,
                asin: listing_code(asin, "asin", "ASIN", "B0XXXXXXXX")?,
                fnsku: listing_code(fnsku, "fnsku", "FNSKU", "X0XXXXXXXX")?,
            },
            Self::Factory {
                factory_id,
                article_no,
                spec,
            } => Self::Factory {
                factory_id: id(factory_id, "factoryId", "厂家")?,
                article_no: text(&article_no, "articleNo", "厂家款号", 1..=80)?,
                spec: text(&spec, "spec", "厂家规格", 0..=120)?,
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Attribute {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OwnerInput {
    pub kind: OwnerKind,
    /// 读取时的版本。为空表示新建。
    pub revision: Option<Revision>,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StyleInput {
    pub revision: Option<Revision>,
    pub code: String,
    pub name: String,
    pub notes: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VariantInput {
    pub revision: Option<Revision>,
    pub style_id: String,
    pub code: String,
    /// 空数组表示单一规格。
    pub attributes: Vec<Attribute>,
}

pub(super) fn id(value: String, field: &'static str, label: &str) -> Result<String> {
    if value.len() == 36 && uuid::Uuid::parse_str(&value).is_ok() {
        Ok(value)
    } else {
        Err(invalid(format!("请选择{label}。")).at(field))
    }
}

/// 去掉首尾空白，按字符数检查长度。
fn sized(
    value: &str,
    field: &'static str,
    label: &str,
    length: RangeInclusive<usize>,
) -> Result<String> {
    let value = value.trim();
    let actual = value.chars().count();
    if actual < *length.start() {
        return Err(invalid(format!("请填写{label}。")).at(field));
    }
    if actual > *length.end() {
        return Err(invalid(format!("{label}最多 {} 个字符。", length.end())).at(field));
    }
    Ok(value.into())
}

/// 单行文字。看不见的字符会让两个编码看起来相同，一律拒绝。
pub(super) fn text(
    value: &str,
    field: &'static str,
    label: &str,
    length: RangeInclusive<usize>,
) -> Result<String> {
    let value = sized(value, field, label, length)?;
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}')
    };
    if value.chars().any(hidden) {
        return Err(invalid(format!("{label}不能包含换行或不可见字符。")).at(field));
    }
    Ok(value)
}

/// 备注可以换行。
pub(super) fn notes(value: &str) -> Result<String> {
    let value = sized(value, "notes", "备注", 0..=2000)?;
    if value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(invalid("备注不能包含控制字符。").at("notes"));
    }
    Ok(value)
}

/// ASIN 或 FNSKU。空白按未填处理，统一转大写。
fn listing_code(
    value: Option<String>,
    field: &'static str,
    label: &str,
    example: &str,
) -> Result<Option<String>> {
    let value = value.unwrap_or_default().trim().to_ascii_uppercase();
    if value.is_empty() {
        return Ok(None);
    }
    if value.len() != 10 || !value.chars().all(|c| c.is_ascii_alphanumeric()) {
        let message = format!("{label} 应为 10 位字母或数字，例如 {example}。");
        return Err(invalid(message).at(field));
    }
    Ok(Some(value))
}

/// 严格的 YYYY-MM-DD。
pub fn date(value: &str, field: &'static str, label: &str) -> Result<NaiveDate> {
    value
        .parse::<NaiveDate>()
        .ok()
        .filter(|d| value.len() == 10 && d.to_string() == value)
        .ok_or_else(|| invalid(format!("请填写有效的{label}，格式为 YYYY-MM-DD。")).at(field))
}

/// 生效或停用日期，不晚于今天。
pub(super) fn past_date(
    value: &str,
    field: &'static str,
    label: &str,
    today: NaiveDate,
) -> Result<String> {
    let date = date(value, field, label)?;
    if date > today {
        return Err(invalid(format!("{label}不能晚于今天。")).at(field));
    }
    Ok(date.to_string())
}

pub(super) fn checked_attributes(attributes: &[Attribute]) -> Result<Vec<Attribute>> {
    let reject = |message: String| Err(invalid(message).at("attributes"));
    if attributes.len() > MAX_ATTRIBUTES {
        return reject(format!("规格最多 {MAX_ATTRIBUTES} 项。"));
    }
    let mut checked: Vec<Attribute> = Vec::new();
    for attribute in attributes {
        let name = text(&attribute.name, "attributes", "规格名称", 1..=40)?;
        let value = text(&attribute.value, "attributes", "规格内容", 1..=80)?;
        if checked
            .iter()
            .any(|a| a.name.to_lowercase() == name.to_lowercase())
        {
            return reject(format!("规格名称「{name}」重复。"));
        }
        checked.push(Attribute { name, value });
    }
    Ok(checked)
}

/// 规格的判重键，不受填写顺序和大小写影响。
pub(super) fn spec_key(attributes: &[Attribute]) -> Result<String> {
    let mut pairs: Vec<_> = attributes
        .iter()
        .map(|a| (a.name.to_lowercase(), a.value.to_lowercase()))
        .collect();
    pairs.sort();
    Ok(serde_json::to_string(&pairs)?)
}
