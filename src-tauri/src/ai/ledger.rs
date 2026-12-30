//! 模型用量账本与每月上限（#70）。每次计费请求先按最高可能费用预留，收到用量后按实际结算。
//! 账本在接入记录库里，只属于本机；单价在业务库里，随业务备份恢复，记账时抄进账本。

use super::{chat::Message, normalize, AiSettings, Provider};
use crate::{
    agents::store,
    storage::{self, commerce::money},
};
use amazon_ops::model_prices::{self, NewPrice, Price, PriceView};
use chrono::{DateTime, Local, NaiveDate, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tauri::async_runtime::spawn_blocking;

/// 金额以微美元记账，即 6 位小数的美元。
const USD_PLACES: u32 = 6;

/// 返回给界面的稳定错误码和说明。
#[derive(Debug, Serialize)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

type Result<T> = std::result::Result<T, Error>;

impl Error {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn unavailable() -> Self {
        Self::busy("模型用量记录暂不可用，请稍后重试。")
    }

    fn busy(message: impl Into<String>) -> Self {
        Self::new("MODEL_USAGE_UNAVAILABLE", message)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::unavailable()
    }
}

fn usd(micros: i64) -> String {
    money::format(micros, USD_PLACES)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

fn local_date(now: DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&Local).date_naive()
}

fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// 恢复或导入业务库期间不读写单价。
fn business<T>(dir: &Path, operation: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
    let _access = storage::shared_access().map_err(Error::busy)?;
    operation(&mut storage::open(dir.to_owned()).map_err(|_| Error::unavailable())?)
}

fn open(dir: &Path) -> Result<Connection> {
    store::open(dir).map_err(Error::busy)
}

// ---- 发送前预留，收到用量后结算 ----

#[derive(Debug, Clone, Copy)]
pub(super) enum Purpose {
    Chat,
    Generation,
    Test,
}

impl Purpose {
    fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Generation => "generation",
            Self::Test => "test",
        }
    }
}

/// 每个请求计划都必须带账本，新的调用入口不会漏记，也绕不过每月上限。
pub(super) struct Ledger {
    /// 数据目录。只有测试可以留空，表示不记账。
    dir: Option<PathBuf>,
    purpose: Purpose,
}

struct Request {
    purpose: Purpose,
    provider: Provider,
    model: String,
    body_bytes: u64,
    max_output: u64,
}

/// 厂商返回的模型和计费 token 数。没有返回的项为空，不按 0 计。
#[derive(Debug, Default)]
pub(super) struct Reported {
    pub model: Option<String>,
    pub input: Option<u64>,
    pub output: Option<u64>,
}

impl Ledger {
    pub(super) fn new(dir: &Path, purpose: Purpose) -> Self {
        Self {
            dir: Some(dir.to_owned()),
            purpose,
        }
    }

    #[cfg(test)]
    pub(super) fn untracked() -> Self {
        Self {
            dir: None,
            purpose: Purpose::Test,
        }
    }

    /// 发送前调用。返回错误时不得发送请求。
    pub(super) async fn reserve(
        &self,
        provider: Provider,
        model: &str,
        body: &Value,
    ) -> Result<Reservation> {
        let Some(dir) = self.dir.clone() else {
            return Ok(Reservation(None));
        };
        let limit = ["max_completion_tokens", "max_tokens"]
            .into_iter()
            .find_map(|name| body[name].as_u64());
        let request = Request {
            purpose: self.purpose,
            provider,
            model: model.into(),
            // 一个 token 至少对应一个字节，请求体的字节数不会低估输入。
            body_bytes: body.to_string().len() as u64,
            max_output: limit.ok_or_else(Error::unavailable)?,
        };
        spawn_blocking(move || Ok(Reservation(Some(reserve(&dir, &request, Utc::now())?))))
            .await
            .unwrap_or_else(|_| Err(Error::unavailable()))
            .map_err(|error| Error {
                message: format!("{}未发送任何请求。", error.message),
                ..error
            })
    }
}

/// 检查上限和登记预留在同一个写事务里，并发请求不能同时用掉最后一笔额度。
fn reserve(dir: &Path, request: &Request, now: DateTime<Utc>) -> Result<Entry> {
    let today = local_date(now);
    let provider = request.provider.account();
    let price = business(dir, |db| {
        model_prices::resolve(db, (provider, &request.model), today)
            .map_err(|_| Error::unavailable())
    })?;
    let estimate = price
        .as_ref()
        .and_then(|price| price.cost(request.body_bytes, request.max_output));
    let mut db = open(dir)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let (Some(cap), _) = policy(&tx)? {
        let Some(estimate) = estimate else {
            return Err(Error::new(
                "MODEL_PRICE_MISSING",
                format!(
                    "已设每月上限，但 {} 没有今天生效的单价，无法估算费用。请在设置页填写单价。",
                    request.model
                ),
            ));
        };
        let left = remaining(cap, spent(&tx, today)?);
        if estimate > left {
            return Err(Error::new(
                "MODEL_BUDGET_EXCEEDED",
                format!(
                    "这次请求最多可能花费 ${}，每月上限只剩 ${}。请在设置页核对用量或调高上限，也可以缩短内容。",
                    usd(estimate),
                    usd(left)
                ),
            ));
        }
    }
    let entry = Entry {
        dir: dir.to_owned(),
        uid: uuid::Uuid::now_v7().to_string(),
        price,
    };
    let price = entry.price.as_ref();
    tx.execute(
        "INSERT INTO model_requests(uid,purpose,provider,model,started_at,local_date,
            estimated_micros,input_price,output_price,price_uid,price_version,status)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'pending')",
        params![
            entry.uid,
            request.purpose.as_str(),
            provider,
            request.model,
            stamp(now),
            today.to_string(),
            estimate,
            price.map(|p| p.input.to_string()),
            price.map(|p| p.output.to_string()),
            price.map(|p| p.id.as_str()),
            price.map(|p| p.version),
        ],
    )?;
    tx.commit()?;
    Ok(entry)
}

/// 账本里的一次请求。单价取自预留时，发送期间改价不影响这一次。
struct Entry {
    dir: PathBuf,
    uid: String,
    price: Option<Price>,
}

impl Entry {
    /// 用量不全时保留预留金额，留作待核实。
    fn settle(&self, reported: &Reported) -> Result<()> {
        let (status, charged) = match (reported.input, reported.output, &self.price) {
            (Some(input), Some(output), Some(price)) => match price.cost(input, output) {
                Some(cost) => ("settled", Some(cost)),
                None => ("unknown", None),
            },
            (Some(_), Some(_), None) => ("settled", None),
            _ => ("unknown", None),
        };
        self.close(status, charged, reported)
    }

    fn close(&self, status: &str, charged: Option<i64>, reported: &Reported) -> Result<()> {
        let count = |tokens: Option<u64>| tokens.and_then(|n| i64::try_from(n).ok());
        open(&self.dir)?.execute(
            "UPDATE model_requests SET status=?2,charged_micros=?3,input_tokens=?4,output_tokens=?5,
                reported_model=?6,finished_at=?7 WHERE uid=?1 AND status='pending'",
            params![
                self.uid,
                status,
                charged,
                count(reported.input),
                count(reported.output),
                reported.model,
                stamp(Utc::now())
            ],
        )?;
        Ok(())
    }
}

/// 已预留、待结算的请求。写不进结果时预留仍然计入，不会少算。
#[must_use]
pub(super) struct Reservation(Option<Entry>);

impl Reservation {
    /// 账本编号，用来把费用对应到保存后的回复。
    pub(super) fn id(&self) -> Option<String> {
        self.0.as_ref().map(|entry| entry.uid.clone())
    }

    pub(super) async fn settle(mut self, reported: Reported) {
        if let Some(entry) = self.0.take() {
            let _ = spawn_blocking(move || entry.settle(&reported)).await;
        }
    }

    /// 收到响应状态后、读正文前调用。4xx 表示厂商拒绝了请求，没有生成内容，退回预留，
    /// 之后的结算不再生效。按未计费处理是推断，仍以厂商账单为准。
    /// 其他状态厂商可能已经处理，留到结算。
    pub(super) async fn release_if_rejected(self, status: reqwest::StatusCode) -> Self {
        if !status.is_client_error() {
            return self;
        }
        self.release().await;
        Self(None)
    }

    /// 只在没有连上服务、内容没有发出，或请求被拒绝时调用。
    pub(super) async fn release(mut self) {
        if let Some(entry) = self.0.take() {
            let _ =
                spawn_blocking(move || entry.close("released", None, &Reported::default())).await;
        }
    }
}

impl Drop for Reservation {
    /// 取消会直接丢弃等待中的请求。内容可能已经发出，按待核实处理。
    fn drop(&mut self) {
        if let Some(entry) = self.0.take() {
            spawn_blocking(move || entry.settle(&Reported::default()));
        }
    }
}

// ---- 用量、上限和单价 ----

/// 上限为美元文本，空表示未设上限。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Policy {
    pub monthly_cap: Option<String>,
    pub revision: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PriceInput {
    pub provider: Provider,
    pub model: String,
    pub input: String,
    pub output: String,
    pub effective_from: String,
}

/// 本机这个月的用量。金额都是美元文本。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsage {
    pub policy: Policy,
    pub month: String,
    pub used: String,
    pub pending: String,
    pub remaining: Option<String>,
    pub unknown_count: u32,
    pub unpriced_count: u32,
    pub by_model: Vec<ModelRow>,
    pub prices: Vec<PriceView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRow {
    pub provider: String,
    pub model: String,
    pub requests: u32,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub used: String,
    pub unknown_count: u32,
    pub unpriced_count: u32,
}

/// 上限（微美元）和修订号。
fn policy(db: &Connection) -> Result<(Option<i64>, u32)> {
    Ok(db.query_row(
        "SELECT monthly_cap_micros,revision FROM model_policy WHERE id=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

/// 账本按本机日期归月，取值范围是 `[月, 月~)`。
fn month(today: NaiveDate) -> [String; 2] {
    let month = today.format("%Y-%m").to_string();
    let end = format!("{month}~");
    [month, end]
}

/// 本月已结算和仍在预留的金额。
fn spent(db: &Connection, today: NaiveDate) -> Result<(i64, i64)> {
    Ok(db.query_row(
        "SELECT coalesce(sum(charged_micros),0),
                coalesce(sum(CASE WHEN status IN ('pending','unknown') THEN estimated_micros END),0)
         FROM model_requests WHERE local_date>=?1 AND local_date<?2",
        month(today),
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

fn remaining(cap: i64, (used, pending): (i64, i64)) -> i64 {
    cap.saturating_sub(used.saturating_add(pending)).max(0)
}

fn summary(db: &Connection, today: NaiveDate, prices: Vec<PriceView>) -> Result<ModelUsage> {
    let (cap, revision) = policy(db)?;
    let (used, pending) = spent(db, today)?;
    let by_model = db
        .prepare(
            "SELECT provider,model,count(*),coalesce(sum(input_tokens),0),
                    coalesce(sum(output_tokens),0),coalesce(sum(charged_micros),0),
                    sum(status='unknown' AND estimated_micros IS NOT NULL),
                    sum(estimated_micros IS NULL)
             FROM model_requests WHERE local_date>=?1 AND local_date<?2 AND status!='released'
             GROUP BY provider,model ORDER BY 6 DESC,1,2",
        )?
        .query_map(month(today), |r| {
            Ok(ModelRow {
                provider: r.get(0)?,
                model: r.get(1)?,
                requests: r.get(2)?,
                input_tokens: r.get(3)?,
                output_tokens: r.get(4)?,
                used: usd(r.get(5)?),
                unknown_count: r.get(6)?,
                unpriced_count: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let [month, _] = month(today);
    Ok(ModelUsage {
        policy: Policy {
            monthly_cap: cap.map(usd),
            revision,
        },
        month,
        used: usd(used),
        pending: usd(pending),
        remaining: cap.map(|cap| usd(remaining(cap, (used, pending)))),
        unknown_count: by_model.iter().map(|row| row.unknown_count).sum(),
        unpriced_count: by_model.iter().map(|row| row.unpriced_count).sum(),
        by_model,
        prices,
    })
}

fn prices(dir: &Path, today: NaiveDate) -> Result<Vec<PriceView>> {
    business(dir, |db| {
        model_prices::list(db, today).map_err(|_| Error::unavailable())
    })
}

pub fn usage(dir: &Path) -> Result<ModelUsage> {
    let today = local_date(Utc::now());
    let prices = prices(dir, today)?;
    let mut db = open(dir)?;
    let tx = db.transaction()?;
    summary(&tx, today, prices)
}

pub fn save_policy(dir: &Path, input: Policy) -> Result<ModelUsage> {
    let cap = match &input.monthly_cap {
        None => None,
        Some(text) => Some(
            money::parse(text, USD_PLACES, "每月上限")
                .ok()
                .filter(|cap| *cap > 0)
                .ok_or_else(|| {
                    Error::new(
                        "MODEL_POLICY_INVALID",
                        "每月上限须大于 0，最多 6 位小数；不设上限请留空。",
                    )
                })?,
        ),
    };
    let now = Utc::now();
    let today = local_date(now);
    let prices = prices(dir, today)?;
    let mut db = open(dir)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.execute(
        "UPDATE model_policy SET monthly_cap_micros=?1,revision=revision+1,updated_at=?2
         WHERE id=1 AND revision=?3",
        params![cap, stamp(now), input.revision],
    )? != 1
    {
        return Err(Error::new(
            "MODEL_POLICY_CHANGED",
            "上限已在其他窗口变更，请刷新后重试。",
        ));
    }
    let result = summary(&tx, today, prices)?;
    tx.commit()?;
    Ok(result)
}

pub fn save_price(dir: &Path, input: PriceInput) -> Result<ModelUsage> {
    let invalid = |message| Error::new("MODEL_PRICE_INVALID", message);
    let AiSettings {
        provider, model, ..
    } = normalize(AiSettings {
        enabled: true,
        provider: input.provider,
        model: input.model,
    })
    .map_err(invalid)?;
    let price = NewPrice::parse(
        (provider.account(), &model),
        &input.input,
        &input.output,
        &input.effective_from,
    )
    .map_err(invalid)?;
    let today = local_date(Utc::now());
    // 先读账本再写单价，写入成功后不会因为读取失败而报错。
    let mut result = summary(&open(dir)?, today, vec![])?;
    result.prices = business(dir, |db| {
        model_prices::save(db, price, today)
            .map_err(|_| Error::new("MODEL_PRICE_SAVE_FAILED", "保存单价失败，请刷新后重试。"))
    })?;
    Ok(result)
}

// ---- 逐次列出 ----

/// 每页条数。页码从 1 开始。
const PAGE_SIZE: i64 = 20;
const MAX_PAGE: i64 = 1_000_000;
/// 一次请求通常几分钟内结束。超过这个时长仍没有结果的，多半是应用异常退出留下的，列为待核实。
const PENDING_MINUTES: i64 = 15;

/// 一次请求。金额是美元文本，没有值时为空，不能当作 0。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestRow {
    pub id: String,
    pub started_at: String,
    pub purpose: String,
    pub provider: String,
    pub model: String,
    pub reported_model: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    /// 发送前预留的最高可能费用。
    pub estimated_usd: Option<String>,
    /// 收到用量后结算的费用。
    pub cost_usd: Option<String>,
    pub status: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPage {
    pub entries: Vec<RequestRow>,
    pub total: i64,
    pub page: i64,
    pub page_size: i64,
}

/// 全部请求，不限本月，新的在前。
pub fn requests(dir: &Path, page: i64) -> Result<RequestPage> {
    if !(1..=MAX_PAGE).contains(&page) {
        return Err(Error::new(
            "MODEL_PAGE_INVALID",
            format!("页码须为 1 至 {MAX_PAGE} 的整数。"),
        ));
    }
    let overdue = stamp(Utc::now() - chrono::TimeDelta::minutes(PENDING_MINUTES));
    let mut db = open(dir)?;
    // 总数和这一页在同一个读事务里取，不会互相矛盾。
    let tx = db.transaction()?;
    let total = tx.query_row("SELECT count(*) FROM model_requests", [], |r| r.get(0))?;
    let entries = tx
        .prepare(
            "SELECT uid,started_at,purpose,provider,model,reported_model,input_tokens,
                    output_tokens,estimated_micros,charged_micros,
                    CASE WHEN status='pending' AND started_at<?3 THEN 'unknown' ELSE status END
             FROM model_requests ORDER BY started_at DESC,id DESC LIMIT ?1 OFFSET ?2",
        )?
        .query_map(params![PAGE_SIZE, (page - 1) * PAGE_SIZE, overdue], |r| {
            Ok(RequestRow {
                id: r.get(0)?,
                started_at: r.get(1)?,
                purpose: r.get(2)?,
                provider: r.get(3)?,
                model: r.get(4)?,
                reported_model: r.get(5)?,
                input_tokens: r.get(6)?,
                output_tokens: r.get(7)?,
                estimated_usd: r.get::<_, Option<i64>>(8)?.map(usd),
                cost_usd: r.get::<_, Option<i64>>(9)?.map(usd),
                status: r.get(10)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(RequestPage {
        entries,
        total,
        page,
        page_size: PAGE_SIZE,
    })
}

// ---- 每条对话回复的费用 ----

/// 恢复旧备份后回复编号会重新使用，加上保存时间才能确定是同一条。
fn reference(message: &Message) -> String {
    let text = format!("chat:{}:{}", message.id, message.created_at);
    format!("{:x}", Sha256::digest(text))
}

/// 记下这次请求保存成了哪条回复。
pub(super) fn link(dir: &Path, request: &str, message: &Message) -> Result<()> {
    open(dir)?.execute(
        "UPDATE model_requests SET reference=?2 WHERE uid=?1",
        params![request, reference(message)],
    )?;
    Ok(())
}

/// 给回复补上本机记录的估算费用。没有记录或用量待核实的保持未知。
pub fn attach_costs(dir: &Path, messages: &mut [Message]) -> Result<()> {
    let db = open(dir)?;
    let mut stmt = db.prepare(
        "SELECT charged_micros,estimated_micros IS NULL FROM model_requests WHERE reference=?1",
    )?;
    for message in messages.iter_mut().filter(|m| m.role == "assistant") {
        let row: Option<(Option<i64>, bool)> = stmt
            .query_row([reference(message)], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        message.cost_usd = match row {
            Some((Some(charged), _)) => Some(Some(usd(charged))),
            Some((None, true)) => Some(None),
            _ => None,
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests;
