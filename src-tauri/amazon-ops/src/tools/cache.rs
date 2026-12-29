//! 缓存优先。只为持有效租约、明确要求联网的调用构造卖家精灵请求。

use super::{
    asin, evidence_missing, invalid, page, text_ok, untrusted, Caller, Input, Result, ToolError,
};
use crate::{
    evidence::{self, Evidence, NewUsage},
    params,
};
use amazon_core::{ParamKey, ParamSnapshot};
use chrono::{Duration, Local, Utc};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use rust_decimal::{prelude::ToPrimitive, Decimal};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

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
        None,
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
    #[serde(rename = "category_search")]
    Category,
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
    /// 留空只查本任务缓存。传当前租约时允许在本机预算内查询并扣次。
    lease_id: Option<String>,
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
            Tool::Category
                if category_or_term
                    && !single
                    && !batch
                    && args.best_selling_variant.is_none()
                    && (args.category_id.is_some() ^ args.keyword.is_some()) =>
            {
                Ok("category_search")
            }
            Tool::List if category_or_term && !single && !batch => Ok("asin_list"),
            Tool::Detail if by_asin && (single ^ batch) => Ok("asin_detail"),
            Tool::Reviews if by_asin && single && !batch => Ok("asin_review_list"),
            _ => Err(invalid("查询参数与数据源工具不符。")),
        }
    }

    // 旧证据可能只有简化参数，只允许在原任务命中。跨任务必须持有效租约，
    // 且完整请求一致。目标任务保留一份独立证据，不延长有效期或复制其他业务数据。
    fn cached(
        &self,
        tx: &Transaction<'_>,
        caller: &Caller,
        tool: &str,
        wire: &Value,
        duration: Duration,
    ) -> Result<Option<Value>> {
        let arguments = json!(self.arguments);
        let now = Utc::now();
        let mut stmt = tx.prepare(
            "SELECT e.uid,e.task_id,e.arguments FROM ops_evidence e
             JOIN ops_tasks t ON t.uid=e.task_id AND t.module='selection' AND t.deleted=0
             WHERE e.source='sellersprite' AND e.tool=?2 AND e.deleted=0
               AND (e.task_id=?1 OR (?3 AND e.arguments=?4))
               AND julianday(e.fetched_at)>julianday(?5) AND julianday(e.fetched_at)<=julianday(?6)
             ORDER BY (e.task_id=?1) DESC,julianday(e.fetched_at) DESC,e.uid DESC",
        )?;
        let mut rows = stmt.query(params![
            self.task_id,
            tool,
            self.lease_id.is_some(),
            wire.to_string(),
            (now - duration).to_rfc3339(),
            now.to_rfc3339(),
        ])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let task: String = row.get(1)?;
            if task == self.task_id {
                let saved: String = row.get(2)?;
                if serde_json::from_str::<Value>(&saved).is_ok_and(|v| v == arguments || v == *wire)
                {
                    return hit(tx, caller, &self.task_id, &id).map(Some);
                }
                continue;
            }
            verified(tx, &task, &id)?;
            let copy = crate::new_id();
            tx.execute(
                "INSERT INTO ops_evidence(uid,task_id,source,tool,arguments,response,response_hash,
                    fetched_at,device,requested_by,quota_used,updated_by,updated_at)
                 SELECT ?1,?2,source,tool,arguments,response,response_hash,fetched_at,
                    device,requested_by,0,?3,?4 FROM ops_evidence WHERE uid=?5",
                params![
                    copy,
                    self.task_id,
                    caller.actor().to_string(),
                    crate::now(),
                    id
                ],
            )?;
            crate::audit::created(tx, &caller.actor(), "ops_evidence", &copy, 1)?;
            return hit(tx, caller, &self.task_id, &copy).map(Some);
        }
        Ok(None)
    }

    fn normalize(&mut self) -> Result<&'static str> {
        let tool = self.validate()?;
        let args = &mut self.arguments;
        if let Some(kw) = &mut args.keyword {
            *kw = kw.trim().into();
        }
        if let Some(id) = &mut args.asin {
            *id = asin(id)?;
        }
        if let Some(ids) = &mut args.asins {
            for id in ids.iter_mut() {
                *id = asin(id)?;
            }
            ids.sort();
            if ids.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err(invalid("请去掉重复的 ASIN。"));
            }
        }
        Ok(tool)
    }

    fn wire(&self) -> Value {
        let mut args = json!(self.arguments);
        match self.tool {
            Tool::List => {
                if self.arguments.category_id.is_some()
                    && self.arguments.keyword.is_none()
                    && self.arguments.best_selling_variant == Some(true)
                {
                    args["categoryIdExact"] = json!(true);
                    args["orderField"] = json!("total_units");
                    args["desc"] = json!(true);
                    args["page"] = json!({"size":100});
                } else {
                    args["page"] = json!({"size":20});
                }
                args["includeFields"] = json!([
                    "asin",
                    "title",
                    "currency",
                    "price",
                    "bsr",
                    "rating",
                    "monthlySales",
                    "monthlySalesScope",
                    "pkgDimensions",
                    "pkgWeight",
                    "nodeIdPath"
                ]);
            }
            Tool::Detail => {
                if let Some(id) = &self.arguments.asin {
                    args.as_object_mut().unwrap().remove("asin");
                    args["asins"] = json!([id]);
                }
                args["includeFields"] = json!([
                    "asin",
                    "title",
                    "currency",
                    "price",
                    "bsr",
                    "rating",
                    "monthlySales",
                    "categoryPath"
                ]);
            }
            Tool::Reviews => args["size"] = json!(100),
            Tool::Category => args["page"] = json!({"size":10}),
        }
        args
    }
}

pub(super) fn offline() -> ToolError {
    ToolError::new(
        "source_unavailable",
        "没有有效缓存。请检查联网设置和当前任务租约。",
    )
}

pub struct SourceRequest {
    pub task_id: String,
    pub tool: &'static str,
    pub arguments: Value,
    pub estimate: u32,
    pub budget: Option<u32>,
    pub usage_id: String,
    lease_id: String,
}

pub struct SourceReply {
    pub raw: String,
    pub device: String,
    pub units: u32,
}

/// 只在平台内部核对两本账。恢复旧备份不会退回本机额度，已有的扣次也不重复算。
pub struct SourceBudget {
    pub needed: u32,
    pub used: i64,
    pub booked: HashSet<String>,
}

impl SourceRequest {
    /// 等候排队、系统钥匙串或服务初始化后，发请求前重新校验。
    pub fn check(&self, db: &mut Connection, caller: &Caller) -> Result<SourceBudget> {
        let tx = db.transaction()?;
        let (task, _) = super::work::check(&tx, caller, &self.task_id, &self.lease_id)?;
        let budget = super::playbook::for_stage(&tx, &task, caller)?["quotaBudget"]
            .as_u64()
            .map(|n| n as u32);
        if budget != self.budget {
            return Err(ToolError::new(
                "playbook_changed",
                "任务预算已变更，请重新读取说明书。",
            ));
        }
        let mut booked = HashSet::new();
        let mut used = 0i64;
        let mut needed = self.estimate;
        let mut stmt = tx.prepare(
            "SELECT uid,quota_used FROM ops_usage
             WHERE task_id=?1 AND source='sellersprite' AND deleted=0 AND cached=0",
        )?;
        let mut rows = stmt.query([&self.task_id])?;
        // 纯缓存任务无需预算。首次联网核对整单预估，只为本次请求预留实际可能消耗的次数。
        if let Some(first) = rows.next()? {
            if budget.is_some() {
                let mut account = |row: &rusqlite::Row<'_>| -> Result<()> {
                    let uid: String = row.get(0)?;
                    booked.insert(format!("{:x}", Sha256::digest(uid.as_bytes())));
                    used = used.saturating_add(row.get::<_, i64>(1)?);
                    Ok(())
                };
                account(first)?;
                while let Some(row) = rows.next()? {
                    account(row)?;
                }
            }
        } else {
            let input: crate::tasks::SelectionInput =
                serde_json::from_value(task.input).map_err(|_| invalid("选品任务参数无效。"))?;
            if let crate::tasks::QuotaEstimate::Ready { units, .. } =
                crate::tasks::estimate_quota(&tx, input.source, Local::now().date_naive())?
            {
                let estimate = units
                    .parse::<Decimal>()
                    .ok()
                    .filter(|v| !v.is_sign_negative())
                    .and_then(|v| v.ceil().to_u32())
                    .ok_or_else(|| {
                        ToolError::new("invalid_budget", "请核对选品任务的预估次数。")
                    })?;
                needed = needed.max(estimate);
            }
        }
        if budget.is_some_and(|limit| used.saturating_add(i64::from(needed)) > i64::from(limit)) {
            return Err(ToolError::new(
                "quota_exhausted",
                "任务预算不足，请负责人核对说明书后继续。",
            ));
        }
        Ok(SourceBudget {
            needed,
            used,
            booked,
        })
    }

    fn charge(&self) -> evidence::Charge<'_> {
        evidence::Charge {
            run_id: &self.lease_id,
            usage_id: &self.usage_id,
        }
    }

    /// 收到明确计费但正文不可信时只记账，不保存正文或伪造证据。
    pub fn record_rejected(&self, db: &mut Connection, caller: &Caller, units: u32) -> Result<()> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        evidence::insert_usage(
            &tx,
            &caller.actor(),
            NewUsage {
                task_id: Some(self.task_id.clone()),
                evidence_id: None,
                source: "sellersprite".into(),
                tool: self.tool.into(),
                quota_used: units,
                cached: false,
            },
            Some(self.charge()),
        )?;
        tx.commit()?;
        Ok(())
    }

    fn pause(&self, db: &mut Connection, caller: &Caller, reason: &str) -> Result<()> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (task, run) = super::work::check(&tx, caller, &self.task_id, &self.lease_id)?;
        let actor = crate::Actor::Platform;
        crate::tasks::report_exception_in(
            &tx,
            &actor,
            &task.id,
            task.version,
            crate::tasks::ExceptionKind::QuotaExhausted,
            Some(reason.into()),
        )?;
        crate::tasks::end_run(&tx, &run, &actor, Some(reason))?;
        tx.commit()?;
        Ok(())
    }
}

pub(super) fn category_path(value: &str) -> bool {
    value.contains(':')
        && value
            .split(':')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn query(
    db: &mut Connection,
    caller: &Caller,
    mut q: SourceQuery,
    send: impl FnOnce(&mut Connection, &SourceRequest) -> Result<SourceReply>,
) -> Result<Value> {
    let tool = q.normalize()?;
    let wire = q.wire();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let active = q
        .lease_id
        .as_ref()
        .map(|lease| {
            super::work::check(&tx, caller, &q.task_id, lease).map(|(task, _)| (task, lease))
        })
        .transpose()?;
    let (duration, policy) = lifetime(&tx)?;
    if let Some(mut hit) = q.cached(&tx, caller, tool, &wire, duration)? {
        tx.commit()?;
        hit["policy"] = policy;
        return Ok(hit);
    }
    let (task, lease) = active.ok_or_else(offline)?;
    let budget = super::playbook::for_stage(&tx, &task, caller)?["quotaBudget"]
        .as_u64()
        .map(|n| n as u32);
    let args = &q.arguments;
    if args
        .keyword
        .as_ref()
        .is_some_and(|kw| kw.contains("://") || kw.chars().any(char::is_control))
    {
        return Err(invalid("请填写单行关键词，不能包含网址。"));
    }
    if args
        .category_id
        .as_ref()
        .is_some_and(|id| !category_path(id))
        || args
            .asin
            .iter()
            .chain(args.asins.iter().flatten())
            .any(|id| !id.starts_with('B'))
    {
        return Err(invalid("请使用完整数字类目路径或 B 开头的美国站 ASIN。"));
    }
    let req = SourceRequest {
        usage_id: crate::new_id(),
        task_id: task.id,
        lease_id: lease.clone(),
        tool,
        arguments: wire,
        estimate: if matches!(q.tool, Tool::Reviews) {
            5
        } else {
            1
        },
        budget,
    };
    tx.commit()?;
    let reply = match req.check(db, caller).and_then(|_| send(db, &req)) {
        Ok(response) => response,
        Err(e) => {
            if e.code == "quota_exhausted" {
                req.pause(db, caller, e.message)?;
            }
            return Err(e);
        }
    };
    if super::contains_credential(&reply.raw) || reply.raw.len() > 1024 * 1024 {
        req.record_rejected(db, caller, reply.units)?;
        return Err(ToolError::new(
            "invalid_response",
            "响应过大或含凭据，已拒绝保存。",
        ));
    }
    // 在途请求已经消耗次数，任务暂停时仍记账，但不向失效租约交付内容。
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let valid = super::work::check(&tx, caller, &q.task_id, lease);
    let id = evidence::record_in(
        &tx,
        &caller.actor(),
        evidence::NewEvidence {
            task_id: Some(q.task_id.clone()),
            source: "sellersprite".into(),
            tool: req.tool.into(),
            arguments: req.arguments.clone(),
            response: reply.raw,
            device: reply.device,
            quota_used: reply.units,
        },
        Some(req.charge()),
    )?;
    let mut result = view(&verified(&tx, &q.task_id, &id)?);
    tx.commit()?;
    valid?;
    result["usageId"] = json!(req.usage_id);
    result["cached"] = json!(false);
    result["quotaUsed"] = json!(reply.units);
    result["policy"] = policy;
    Ok(result)
}
