//! 只投影当前任务、当前 ASIN 对应的商品字段。外部 URL 不作为 WebView 图片地址。
use super::Metric;
use crate::tools::{self, submit, text_ok};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductInfo {
    pub title_zh: Option<String>,
    pub title_en: Option<String>,
    pub category: Option<String>,
    pub notes: Option<String>,
    pub image: Option<String>,
    pub offer_url: Option<String>,
}

fn local_image(url: &str) -> bool {
    let Some((mime, data)) = url.split_once(',') else {
        return false;
    };
    matches!(
        mime,
        "data:image/png;base64" | "data:image/jpeg;base64" | "data:image/webp;base64"
    ) && (1..=128 * 1024).contains(&data.len())
        && data
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

pub(super) fn read(
    conn: &Connection,
    task_id: &str,
    candidate_id: &str,
    asin: &str,
    metrics: &mut BTreeMap<String, Metric>,
) -> (ProductInfo, BTreeMap<String, String>) {
    let mut info = ProductInfo::default();
    let mut sources = BTreeMap::new();
    let mut valid = BTreeSet::new();
    // 商品通常只对应一条卖家精灵证据和一条 1688 摘录。每个来源只校验一次。
    let mut ids = metrics
        .values()
        .filter_map(|m| m.evidence_id.as_deref())
        .collect::<Vec<_>>();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        let Ok(e) = tools::verified(conn, task_id, id) else {
            continue;
        };
        match e.source.as_str() {
            "sellersprite" => {
                let Ok(item) = submit::product(&e, asin) else {
                    // 老版单品详情凭证没有列表结构，只供原指标追溯，不作为试算商品输入。
                    if e.tool == "asin_detail" && e.arguments["asin"] == asin {
                        valid.insert(id.to_string());
                    }
                    continue;
                };
                let text = |name| submit::text(&item, name).filter(|s| text_ok(s, 512));
                info.title_zh = text("titleZh").or(info.title_zh);
                info.title_en = text("titleEn").or(info.title_en);
                info.category = text("category").or(info.category);
                info.notes = text("notes").or(info.notes);
                info.image = submit::text(&item, "image")
                    .filter(|s| local_image(s))
                    .or(info.image);
            }
            "1688"
                if e.arguments["candidateId"] == candidate_id && e.tool == "price_1688_submit" =>
            {
                let Some(value) = serde_json::from_str::<Value>(&e.response).ok() else {
                    continue;
                };
                info.offer_url = value["url"]
                    .as_str()
                    .filter(|s| submit::valid_offer(s))
                    .map(String::from);
                if info.offer_url.is_none() {
                    continue;
                }
            }
            "1688" => continue,
            _ => {}
        }
        valid.insert(id.to_string());
        sources.insert(id.to_owned(), e.source);
    }
    // 原始凭证已被移除或校验失败时，隐藏对应数值，避免它继续参与门槛判断。
    metrics.retain(|_, m| match (&m.evidence_id, &m.calculation_id) {
        (Some(id), None) => valid.contains(id),
        (None, Some(id)) => crate::params::get_calculation(conn, id)
            .is_ok_and(|c| c.task_id.as_deref() == Some(task_id)),
        _ => false,
    });
    (info, sources)
}
