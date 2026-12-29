use std::collections::BTreeMap;

use amazon_core::{cost, ParamKey, ParamSnapshot};
use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{invalid, Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Revision {
    pub id: String,
    pub version: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Period {
    OffPeak,
    Peak,
    Both,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Detail {
    Freight {
        forwarder: String,
        contact: String,
        channel: String,
        destination: String,
        period: Period,
        quote: Value,
    },
    Fulfillment {
        group: String,
        tier: String,
        period: Period,
        bands: Value,
    },
    Storage {
        storage_class: String,
        schedule: Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Draft {
    pub detail: Detail,
    pub effective_from: String,
    pub effective_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mapping {
    pub forwarder: String,
    pub columns: BTreeMap<String, String>,
}

/// Only the import boundary supplies the bytes and selects the extraction tool.
pub struct Source {
    pub name: String,
    pub tool: String,
    pub content: Vec<u8>,
    pub mapping: Option<Mapping>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub tool: String,
    pub sha256: String,
    pub entered_by: String,
    pub entered_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub version: u32,
    pub draft: Draft,
    pub key: String,
    pub status: String,
    pub source: SourceInfo,
    pub params: Vec<Revision>,
    pub confirmed_by: Option<String>,
    pub confirmed_at: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub valid_days: u32,
    pub remind_days: u32,
}

pub(super) fn policy(snapshot: &ParamSnapshot) -> Result<Policy> {
    let (v, _) = snapshot
        .json(&ParamKey::new("logistics_policy", "quote_window"))
        .map_err(|_| invalid("当前日期没有有效的报价期限参数，请核对参数表。"))?;
    let p: Policy =
        serde_json::from_value(v.clone()).map_err(|_| invalid("报价期限参数格式有误。"))?;
    if p.valid_days == 0 || p.valid_days > 3650 || p.remind_days > 3650 {
        return Err(invalid("报价期限参数超出可用范围。"));
    }
    Ok(p)
}

pub fn date(value: &str) -> Result<NaiveDate> {
    value
        .parse::<NaiveDate>()
        .ok()
        .filter(|d| value.len() == 10 && d.to_string() == value)
        .ok_or_else(|| invalid("请填写有效的 YYYY-MM-DD 日期。"))
}

fn part(input: &mut String, field: &str) -> Result<String> {
    *input = input.trim().to_owned();
    if input.is_empty()
        || input.chars().count() > 40
        || input.contains(['|', '/'])
        || input.chars().any(char::is_control)
    {
        return Err(invalid(format!(
            "{field}须为 1–40 个字符，不能包含分隔符 | 或 /。"
        )));
    }
    Ok(input.clone())
}

pub(super) struct Validated {
    pub key: String,
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub values: Vec<(ParamKey, Value)>,
}

impl Draft {
    /// A route identifies one forwarder, service and destination. The season suffix is
    /// only for the cost matrix. Changing it cannot circumvent an overlapping window.
    pub(super) fn validate(&mut self, snapshot: &ParamSnapshot) -> Result<Validated> {
        if crate::tools::contains_credential(&serde_json::to_string(&self.detail)?) {
            return Err(invalid("报价中可能含有凭据，请移除后重试。"));
        }
        let from = date(&self.effective_from)?;
        let to = match &self.effective_to {
            Some(s) => date(s)?,
            None if matches!(self.detail, Detail::Freight { .. }) => {
                let days = policy(snapshot)?.valid_days;
                let end = from
                    .checked_add_days(Days::new(days.into()))
                    .filter(|d| d.to_string().len() == 10)
                    .ok_or_else(|| invalid("报价到期日超出可用范围。"))?;
                self.effective_to = Some(end.to_string());
                end
            }
            None => return Err(invalid("请填写费率结束日（不含当天）。")),
        };
        if to <= from {
            return Err(invalid("结束日须晚于生效日，结束日当天不计入。"));
        }
        let (table, key, period, raw) = match &mut self.detail {
            Detail::Freight {
                forwarder,
                contact,
                channel,
                destination,
                period,
                quote,
            } => {
                if contact.chars().count() > 120 || contact.chars().any(char::is_control) {
                    return Err(invalid("请检查联系人，最多 120 字。"));
                }
                let key = format!(
                    "{}|{}|{}",
                    part(forwarder, "货代")?,
                    part(channel, "渠道")?,
                    part(destination, "目的地")?
                );
                // 货代、渠道与仓库忽略大小写。亚马逊费组和仓储编码应与成本引擎精确匹配。
                ("freight_quote", key.to_lowercase(), Some(*period), quote)
            }
            Detail::Fulfillment {
                group,
                tier,
                period,
                bands,
            } => {
                let key = format!("{}/{}", part(group, "配送费组")?, part(tier, "尺寸档")?);
                ("fba_fulfillment_fee", key, Some(*period), bands)
            }
            Detail::Storage {
                storage_class,
                schedule,
            } => (
                "storage_monthly",
                part(storage_class, "仓储类型")?,
                None,
                schedule,
            ),
        };
        if raw.to_string().len() > 64 * 1024 || key.chars().count() > 128 {
            return Err(invalid("费率内容过长，请分批录入。"));
        }
        cost::validate_rate(table, raw).map_err(invalid)?;
        let suffix = if table == "fba_fulfillment_fee" {
            "_usd"
        } else {
            ""
        };
        let periods: &[&str] = match period {
            None => &[""],
            Some(Period::OffPeak) => &["/off_peak"],
            Some(Period::Peak) => &["/peak"],
            Some(Period::Both) => &["/off_peak", "/peak"],
        };
        let values = periods
            .iter()
            .map(|s| {
                (
                    ParamKey::new(table, format!("{key}{s}{suffix}")),
                    raw.clone(),
                )
            })
            .collect();
        Ok(Validated {
            key,
            from,
            to,
            values,
        })
    }
}

impl Source {
    pub fn check_text(bytes: &[u8]) -> Result<&str> {
        let text = std::str::from_utf8(bytes).map_err(|_| invalid("请使用 UTF-8 文本。"))?;
        if text.trim_start_matches('\u{feff}').trim().is_empty()
            || text.len() > 256 * 1024
            || text.contains('\0')
        {
            return Err(invalid("请选择非空且不超过 256 KiB 的 UTF-8 文本。"));
        }
        if crate::tools::contains_credential(text) {
            return Err(invalid("报价原文中可能含有凭据，请移除后重试。"));
        }
        Ok(text)
    }

    pub(super) fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 200
            || self.name.contains(['/', '\\', ':'])
            || self.name.chars().any(char::is_control)
            || self.content.is_empty()
            || self.content.len() > 5 * 1024 * 1024
        {
            return Err(invalid("请选择文件名有效、非空且不超过 5 MiB 的原件。"));
        }
        if !matches!(
            self.tool.as_str(),
            "text" | "xlsx" | "image" | "pdf" | "pdfOcr" | "manual"
        ) {
            return Err(invalid("不支持的原件来源。"));
        }
        if self.tool == "text" || self.name.to_ascii_lowercase().ends_with(".txt") {
            Self::check_text(&self.content)?;
        }
        if crate::tools::contains_credential(&self.name) {
            return Err(invalid("请提供不含凭据的原件和文件名。"));
        }
        if let Some(m) = &self.mapping {
            if self.tool != "xlsx"
                || m.forwarder.trim().is_empty()
                || m.forwarder.chars().count() > 40
                || m.columns.len() > 32
                || m.columns.iter().any(|(k, v)| {
                    k.is_empty() || k.len() > 64 || v.is_empty() || v.chars().count() > 100
                })
            {
                return Err(invalid("请检查货代和 Excel 列映射。"));
            }
        }
        Ok(())
    }
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        invalid("物流费率记录格式无效。")
    }
}
