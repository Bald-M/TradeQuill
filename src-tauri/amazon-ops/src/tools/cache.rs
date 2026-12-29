//! 只消费当前选品任务下已有的证据。#63 的联网查询和限额控制还未接入。

use super::{
    asin, evidence_missing, invalid, page, text_ok, untrusted, Caller, Input, Result, ToolError,
};
use crate::{
    evidence::{self, Evidence, NewUsage},
    params,
};
use amazon_core::{ParamKey, ParamSnapshot};
use chrono::{Duration, Local, Utc};
use rusqlite::{params, Transaction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

// 读证据和提交报告共用归属规则。评论、趋势等原文可能没有产生任何数值指标。
pub(super) const RELATED: &str = "e.task_id=c.task_id AND (
    EXISTS (SELECT 1 FROM ops_metrics m
            WHERE m.evidence_id=e.uid AND m.candidate_id=c.uid AND m.deleted=0)
    OR (e.source='sellersprite' AND json_extract(e.arguments,'$.marketplace')=c.marketplace
        AND (json_extract(e.arguments,'$.asin')=c.asin OR EXISTS (
          SELECT 1 FROM json_each(e.arguments,'$.asins') WHERE value=c.asin))))";

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum Source {
    Asin,
    Keyword,
    Category,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Lookup {
    task_id: String,
    source: Source,
    /// ASIN、完整关键词或完整类目路径。
    value: String,
    /// 从 1 开始。
    page: Option<u32>,
    /// 默认 20，最多 50。
    page_size: Option<u32>,
}

fn lifetime(tx: &Transaction<'_>) -> Result<(Duration, Value)> {
    let records = params::records(tx)?;
    let key = ParamKey::new("selection.cache", "days");
    if !records.iter().any(|r| r.key == key) {
        // 技术方案第 6 节的初始策略。配置过此键之后，过期或作废不能回退到默认值。
        return Ok((
            Duration::days(7),
            json!({"id":"selection.cache.days","version":1,"days":7}),
        ));
    }
    let unavailable = || {
        ToolError::new(
            "cache_policy_unavailable",
            "请检查缓存天数的生效日期和取值。",
        )
    };
    let snapshot = ParamSnapshot::resolve(&records, Local::now().date_naive());
    let (days, reference) = snapshot.number(&key).map_err(|_| unavailable())?;
    let days = days
        .normalize()
        .to_string()
        .parse::<i64>()
        .ok()
        .filter(|n| (1..=365).contains(n))
        .ok_or_else(unavailable)?;
    Ok((
        Duration::days(days),
        json!({"id":reference.id,"version":reference.version,"days":days}),
    ))
}

pub(crate) fn verified(tx: &rusqlite::Connection, task_id: &str, id: &str) -> Result<Evidence> {
    let row = evidence::get(tx, id).map_err(|_| evidence_missing())?;
    if row.task_id.as_deref() != Some(task_id)
        || super::contains_credential(&row.response)
        || format!("{:x}", Sha256::digest(row.response.as_bytes())) != row.response_hash
    {
        return Err(evidence_missing());
    }
    Ok(row)
}

pub(super) fn view(row: &Evidence) -> Value {
    json!({"taskId":row.task_id, "evidenceId":row.id, "source":row.source, "tool":row.tool,
        "fetchedAt":row.fetched_at, "requestedBy":row.requested_by, "responseHash":row.response_hash,
        "response":untrusted(&row.response)})
}

fn hit(tx: &Transaction<'_>, caller: &Caller, task_id: &str, id: &str) -> Result<Value> {
    let row = verified(tx, task_id, id)?;
    let mut result = view(&row);
    let usage = evidence::insert_usage(
        tx,
        &caller.actor(),
        NewUsage {
            task_id: row.task_id,
            evidence_id: Some(row.id),
            source: row.source,
            tool: row.tool,
            quota_used: 0,
            cached: true,
        },
    )?;
    result["usageId"] = json!(usage);
    result["cached"] = json!(true);
    result["quotaUsed"] = json!(0);
    Ok(result)
}

impl Input for Lookup {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        if !text_ok(&self.task_id, 64) || !text_ok(&self.value, 256) {
            return Err(invalid("请填写 taskId 和要查询的 value。"));
        }
        let (page, size) = page(self.page, self.page_size)?;
        let (duration, policy) = lifetime(tx)?;
        let now = Utc::now();
        let (field, array, value) = match self.source {
            Source::Asin => ("$.asin", "$.asins", asin(&self.value)?),
            Source::Keyword => ("$.keyword", "$.keywords", self.value.trim().to_owned()),
            Source::Category => (
                "$.categoryId",
                "$.categoryIds",
                self.value.trim().to_owned(),
            ),
        };
        let mut stmt = tx.prepare(
            "SELECT e.uid FROM ops_evidence e JOIN ops_tasks t ON e.task_id=t.uid
             WHERE t.uid=?1 AND t.module='selection' AND t.deleted=0 AND e.deleted=0
               AND e.source='sellersprite'
               AND json_extract(e.arguments,'$.marketplace')='US'
               AND (json_extract(e.arguments,?2)=?4 OR EXISTS (
                 SELECT 1 FROM json_each(e.arguments,?3) WHERE value=?4))
               AND julianday(e.fetched_at)>julianday(?5) AND julianday(e.fetched_at)<=julianday(?6)
             ORDER BY julianday(e.fetched_at) DESC, e.uid DESC LIMIT ?7 OFFSET ?8",
        )?;
        let ids = stmt
            .query_map(
                params![
                    self.task_id,
                    field,
                    array,
                    value,
                    (now - duration).to_rfc3339(),
                    now.to_rfc3339(),
                    size + 1,
                    (page - 1) * size
                ],
                |r| r.get::<_, String>(0),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut items = Vec::new();
        for id in ids.iter().take(size as usize) {
            items.push(hit(tx, caller, &self.task_id, id)?);
        }
        Ok(
            json!({"items":items,"page":page,"pageSize":size,"hasMore":ids.len()>size as usize,
            "policy":policy, "quotaUsed":0}),
        )
    }
}

#[derive(Deserialize, JsonSchema)]
enum Tool {
    #[serde(rename = "asin_list")]
    List,
    #[serde(rename = "asin_detail")]
    Detail,
    #[serde(rename = "asin_review_list")]
    Reviews,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Arguments {
    /// 仅 US。
    marketplace: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    category_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    keyword: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    best_selling_variant: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asins: Option<Vec<String>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SourceQuery {
    task_id: String,
    tool: Tool,
    arguments: Arguments,
}

impl SourceQuery {
    fn validate(&self) -> Result<&'static str> {
        let args = &self.arguments;
        let category_or_term = args.category_id.is_some() || args.keyword.is_some();
        let single = args.asin.is_some();
        let batch = args.asins.is_some();
        if !text_ok(&self.task_id, 64)
            || args.marketplace != "US"
            || args
                .category_id
                .iter()
                .chain(args.keyword.iter())
                .any(|s| !text_ok(s, 256))
            || args.asin.as_ref().is_some_and(|a| asin(a).is_err())
            || args.asins.as_ref().is_some_and(|list| {
                list.is_empty() || list.len() > 20 || list.iter().any(|a| asin(a).is_err())
            })
        {
            return Err(invalid("请核对任务、美国站、查询词和 ASIN。"));
        }
        let by_asin = !category_or_term && args.best_selling_variant.is_none();
        match self.tool {
            Tool::List if category_or_term && !single && !batch => Ok("asin_list"),
            Tool::Detail if by_asin && (single ^ batch) => Ok("asin_detail"),
            Tool::Reviews if by_asin && single && !batch => Ok("asin_review_list"),
            _ => Err(invalid("查询参数与数据源工具不符。")),
        }
    }
}

impl Input for SourceQuery {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        let tool = self.validate()?;
        let arguments = json!(self.arguments);
        let (duration, policy) = lifetime(tx)?;
        let now = Utc::now();
        // 复用前逐项比较参数，JSON 对象键的写入顺序不影响命中。
        let mut stmt = tx.prepare(
            "SELECT e.uid,e.arguments FROM ops_evidence e JOIN ops_tasks t ON t.uid=e.task_id
             WHERE t.module='selection' AND t.uid=?1 AND t.deleted=0 AND e.deleted=0
               AND e.source='sellersprite' AND e.tool=?2
               AND julianday(e.fetched_at)>julianday(?3) AND julianday(e.fetched_at)<=julianday(?4)
             ORDER BY julianday(e.fetched_at) DESC,e.uid DESC",
        )?;
        let mut rows = stmt.query(params![
            self.task_id,
            tool,
            (now - duration).to_rfc3339(),
            now.to_rfc3339()
        ])?;
        while let Some(row) = rows.next()? {
            let saved = row.get::<_, String>(1)?;
            if serde_json::from_str::<Value>(&saved).ok().as_ref() == Some(&arguments) {
                let mut result = hit(tx, caller, &self.task_id, &row.get::<_, String>(0)?)?;
                result["policy"] = policy;
                return Ok(result);
            }
        }
        Err(ToolError::new(
            "source_unavailable",
            "没有同参数有效缓存，联网代理暂不可用。未发起查询或扣费。",
        ))
    }
}
