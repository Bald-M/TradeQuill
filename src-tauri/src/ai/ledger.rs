//! 模型用量账本与每月上限（#70）。每次计费请求先按最高可能费用预留，收到用量后按实际结算。
//! 账本在接入记录库里，只属于本机；单价在业务库里，随业务备份恢复，记账时抄进账本。

use super::{
    chat::{self, Message},
    generation, load_settings, normalize, AiSettings, Provider,
};
use crate::{
    agents::store,
    storage::{self, commerce::money},
};
use amazon_ops::model_prices::{self, NewPrice, Price, PriceView};
use chrono::{DateTime, Local, NaiveDate, SecondsFormat, TimeDelta, Utc};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
};
use tauri::async_runtime::{spawn_blocking, JoinHandle};

mod jobs;
pub(super) use jobs::job_cost;

/// 金额以微美元记账，即 6 位小数的美元。
const USD_PLACES: u32 = 6;
pub(super) const NOTHING_SENT: &str = "未发送任何请求。";

/// 返回给界面的稳定错误码和说明。
#[derive(Debug, Serialize)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(super) fn new(code: &'static str, message: impl Into<String>) -> Self {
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
    let (_, _guard) = storage::Workspace::read(dir).map_err(Error::busy)?;
    operation(&mut storage::open(dir.to_owned()).map_err(|_| Error::unavailable())?)
}

fn open(dir: &Path) -> Result<Connection> {
    store::open(dir).map_err(Error::busy)
}

// ---- 发送前预留，收到用量后结算 ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Purpose {
    Chat,
    /// 内置 Agent 在后台做选品任务。
    Task,
    /// 内置 Agent 在后台识别报价。
    Quote,
    Generation,
    Test,
}

impl Purpose {
    fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Task => "task",
            Self::Quote => "quote",
            Self::Generation => "generation",
            Self::Test => "test",
        }
    }
}

/// 每个请求计划都必须带账本，新的调用入口不会漏记，也绕不过每月上限。
pub(super) struct Ledger {
    /// 数据目录。只有测试可以留空，表示不记账。
    dir: Option<PathBuf>,
    workspace: Option<storage::Workspace>,
    purpose: Purpose,
    /// 后台任务的编号。对话的回复保存后才有编号，由 [`link`] 补记。
    reference: Option<String>,
    /// 第一次没有获准发送的错误码。
    refused: OnceLock<&'static str>,
}

struct Request {
    purpose: Purpose,
    provider: Provider,
    model: String,
    body_bytes: u64,
    max_output: u64,
    reference: Option<String>,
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
            workspace: None,
            purpose,
            reference: None,
            refused: OnceLock::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn untracked() -> Self {
        Self {
            dir: None,
            workspace: None,
            purpose: Purpose::Test,
            reference: None,
            refused: OnceLock::new(),
        }
    }

    fn request(&self, provider: Provider, model: &str, body: &Value) -> Result<Request> {
        let limit = ["max_completion_tokens", "max_tokens", "max_output_tokens"]
            .into_iter()
            .find_map(|name| body[name].as_u64());
        Ok(Request {
            purpose: self.purpose,
            provider,
            model: model.into(),
            // 一个 token 至少对应一个字节，请求体的字节数不会低估输入。
            body_bytes: body.to_string().len() as u64,
            max_output: limit.ok_or_else(Error::unavailable)?,
            reference: self.reference.clone(),
        })
    }

    /// 多轮请求每次预留前都要核对资料和单价仍属于最初打开的库。
    pub(super) fn bind(&mut self, workspace: storage::Workspace) {
        self.workspace = Some(workspace);
    }

    /// 发送前调用。返回错误时不得发送请求，说明以 `NOTHING_SENT` 结尾。
    pub(super) async fn reserve(
        &self,
        provider: Provider,
        model: &str,
        body: &Value,
    ) -> Result<Reservation> {
        let Some(dir) = self.dir.clone() else {
            return Ok(Reservation(None));
        };
        let request = self.request(provider, model, body)?;
        let expected = self.workspace;
        spawn_blocking(move || {
            let (current, _guard) = storage::Workspace::read(&dir).map_err(Error::busy)?;
            if expected.is_some_and(|workspace| workspace != current) {
                return Err(Error::new(
                    "SETTINGS_CHANGED",
                    "本地数据已被替换，请重新选择资料。",
                ));
            }
            Ok(Reservation(Some(reserve(&dir, &request, Utc::now())?)))
        })
        .await
        .unwrap_or_else(|_| Err(Error::unavailable()))
        .map_err(|error| {
            let _ = self.refused.set(error.code);
            Error {
                message: format!("{}{NOTHING_SENT}", error.message),
                ..error
            }
        })
    }
}

/// 核对上限，返回最高可能费用；没有单价时为空。
fn admit(
    db: &Connection,
    request: &Request,
    price: Option<&Price>,
    today: NaiveDate,
) -> Result<Option<i64>> {
    let estimate = price.and_then(|price| price.cost(request.body_bytes, request.max_output));
    if let (Some(cap), _) = policy(db)? {
        let Some(estimate) = estimate else {
            return Err(Error::new(
                "MODEL_PRICE_MISSING",
                format!(
                    "已设每月上限，但 {} 没有今天生效的单价，无法估算费用。请在设置页填写单价。",
                    request.model
                ),
            ));
        };
        let left = remaining(cap, spent(db, today)?);
        if estimate > left {
            let fits = |body_bytes, max_output| {
                let cost = price.and_then(|price| price.cost(body_bytes, max_output));
                cost.is_some_and(|cost| cost <= left)
            };
            let plain = chat::MAX_OUTPUT_TOKENS.into();
            let attached = request.max_output > plain;
            let advice = match request.purpose {
                // 普通对话的请求体只会更小，按现在的大小算，照做就一定发得出。
                Purpose::Chat if attached && fits(request.body_bytes, plain) => {
                    "附带资料的对话要预留更多，可以调高上限，或移除附带的资料后发送。"
                }
                // 会话里的历史会一起发送，要新建会话才能缩短。只算输出也不够时，再短也发不出。
                Purpose::Chat if !attached && fits(0, request.max_output) => {
                    "请在设置页核对用量或调高上限，也可以新建会话发送更短的内容。"
                }
                _ => "请在设置页核对用量或调高上限。",
            };
            return Err(Error::new(
                "MODEL_BUDGET_EXCEEDED",
                format!(
                    "这次请求最多可能花费 ${}，每月上限只剩 ${}。{advice}",
                    usd(estimate),
                    usd(left)
                ),
            ));
        }
    } else if matches!(request.purpose, Purpose::Task | Purpose::Quote) {
        return Err(Error::new(
            "MODEL_CAP_REQUIRED",
            "后台任务需要先设每月上限。请在设置页的「模型用量与费用」中填写。",
        ));
    }
    Ok(estimate)
}

fn price(dir: &Path, request: &Request, today: NaiveDate) -> Result<Option<Price>> {
    let key = (request.provider.account(), request.model.as_str());
    business(dir, |db| {
        model_prices::resolve(db, key, today).map_err(|_| Error::unavailable())
    })
}

/// 检查上限和登记预留在同一个写事务里，并发请求不能同时用掉最后一笔额度。
fn reserve(dir: &Path, request: &Request, now: DateTime<Utc>) -> Result<Entry> {
    let today = local_date(now);
    let price = price(dir, request, today)?;
    let mut db = open(dir)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let estimate = admit(&tx, request, price.as_ref(), today)?;
    let entry = Entry {
        dir: dir.to_owned(),
        uid: uuid::Uuid::now_v7().to_string(),
        price,
        sent: Arc::default(),
        refused: false,
    };
    let price = entry.price.as_ref();
    tx.execute(
        "INSERT INTO model_requests(uid,purpose,provider,model,started_at,local_date,
            estimated_micros,input_price,output_price,price_uid,price_version,reference,status)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'pending')",
        params![
            entry.uid,
            request.purpose.as_str(),
            request.provider.account(),
            request.model,
            stamp(now),
            today.to_string(),
            estimate,
            price.map(|p| p.input.to_string()),
            price.map(|p| p.output.to_string()),
            price.map(|p| p.id.as_str()),
            price.map(|p| p.version),
            request.reference,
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
    /// 请求体开始发送时置位。
    sent: Arc<AtomicBool>,
    /// 厂商在处理前就拒绝了请求。
    refused: bool,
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

/// 400 也会在生成开始后返回：输出额度用完，或生成的内容被过滤。
const GENERATED: [&str; 2] = [
    "Could not finish the message because max_tokens or model output limit was reached",
    "Output blocked by content filtering policy",
];

/// 厂商是否在处理前就拒绝了请求。按未计费处理是推断，仍以厂商账单为准。
/// 400 要看完整的错误说明；其余 4xx（如 408、409）可能在处理途中发生，不算。
fn refused(status: u16, detail: Option<&str>) -> bool {
    match status {
        400 => detail.is_some_and(|detail| !GENERATED.iter().any(|text| detail.contains(text))),
        401..=405 | 413 | 415 | 422 | 429 => true,
        _ => false,
    }
}

/// 已预留、待结算的请求。写不进结果时预留仍然计入，不会少算。
#[must_use]
pub(super) struct Reservation(Option<Entry>);

impl Reservation {
    /// 这次请求的请求体。内容必须从这里发出，才知道有没有开始发送。
    pub(super) fn body(&self, body: &Value) -> reqwest::Body {
        let entry = self.0.as_ref();
        let sent = entry.map(|entry| entry.sent.clone()).unwrap_or_default();
        let body = Full::<Bytes>::from(body.to_string());
        reqwest::Body::wrap(body.inspect_frame(move |_| sent.store(true, Ordering::Relaxed)))
    }

    /// 收到响应状态时调用，读完错误说明后再调用一次。处理前就被拒绝的，结算时退回预留。
    pub(super) fn answered(&mut self, status: reqwest::StatusCode, detail: Option<&str>) {
        if let Some(entry) = &mut self.0 {
            entry.refused = refused(status.as_u16(), detail);
        }
    }

    /// 请求体已经丢弃而且从未读取，说明内容没有发出，也不会再发，和被拒绝的一样退回预留。
    /// 其余情况厂商可能已经处理，按用量结算，没有用量的留作待核实。
    fn finish(&mut self, reported: Reported) -> Option<JoinHandle<Option<String>>> {
        let mut entry = self.0.take()?;
        let unsent = Arc::get_mut(&mut entry.sent).is_some_and(|sent| !*sent.get_mut());
        Some(spawn_blocking(move || {
            if unsent || entry.refused {
                let _ = entry.close("released", None, &reported);
                return None;
            }
            let _ = entry.settle(&reported);
            Some(entry.uid)
        }))
    }

    /// 返回账本编号，用来把费用对应到保存后的回复。退回的没有用量和费用，返回空。
    pub(super) async fn settle(mut self, reported: Reported) -> Option<String> {
        self.finish(reported)?.await.ok()?
    }
}

impl Drop for Reservation {
    /// 取消会直接丢弃等待中的请求，这时没有用量。
    fn drop(&mut self) {
        self.finish(Reported::default());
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
    pub shortfall: Option<Shortfall>,
    pub unknown_count: u32,
    pub unpriced_count: u32,
    pub by_model: Vec<ModelRow>,
    pub prices: Vec<PriceView>,
}

/// 剩余额度不够用设置里所选的模型再发一次对话或生成。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortfall {
    pub provider: Provider,
    pub model: String,
    /// 至少要预留的金额，只算输出，加上输入还会更高。
    pub minimum: String,
}

/// 一个模型的合计。token 只加已收到的部分，一次都没有收到时为空，不按 0 计。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRow {
    pub provider: String,
    pub model: String,
    pub requests: u32,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    /// 没有收到完整用量的请求，不论有没有单价。进行中的不算。
    pub missing_usage_count: u32,
    pub used: String,
    pub unknown_count: u32,
    pub unpriced_count: u32,
}

/// 一次请求通常几分钟内结束。超过这个时长仍没有结果的，多半是应用异常退出留下的，列为待核实。
const PENDING_MINUTES: i64 = 15;
/// 显示用的状态，`?3` 是 `overdue` 的结果。库里的状态不变，晚到的用量仍能结算。
const SHOWN_STATUS: &str =
    "CASE WHEN status='pending' AND started_at<?3 THEN 'unknown' ELSE status END";

fn overdue(now: DateTime<Utc>) -> String {
    stamp(now - TimeDelta::minutes(PENDING_MINUTES))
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

/// `prices` 在读完账本后才调用。
fn summary(
    db: &Connection,
    now: DateTime<Utc>,
    prices: impl FnOnce() -> Result<Prices>,
) -> Result<ModelUsage> {
    let today = local_date(now);
    let (cap, revision) = policy(db)?;
    let (used, pending) = spent(db, today)?;
    let [month, end] = month(today);
    let by_model = db
        .prepare(&format!(
            "SELECT provider,model,count(*),sum(input_tokens),sum(output_tokens),
                    coalesce(sum(charged_micros),0),
                    sum(shown='unknown' AND estimated_micros IS NOT NULL),
                    sum(estimated_micros IS NULL),
                    sum(shown!='pending' AND (input_tokens IS NULL OR output_tokens IS NULL))
             FROM (SELECT *,{SHOWN_STATUS} AS shown FROM model_requests
                   WHERE local_date>=?1 AND local_date<?2 AND status!='released')
             GROUP BY provider,model ORDER BY 6 DESC,1,2"
        ))?
        .query_map([&month, &end, &overdue(now)], |r| {
            Ok(ModelRow {
                provider: r.get(0)?,
                model: r.get(1)?,
                requests: r.get(2)?,
                input_tokens: r.get(3)?,
                output_tokens: r.get(4)?,
                used: usd(r.get(5)?),
                unknown_count: r.get(6)?,
                unpriced_count: r.get(7)?,
                missing_usage_count: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let left = cap.map(|cap| remaining(cap, (used, pending)));
    let (prices, minimum) = prices()?;
    let shortfall = match (left, minimum) {
        (Some(left), Some((settings, minimum))) if left < minimum => Some(Shortfall {
            provider: settings.provider,
            model: settings.model,
            minimum: usd(minimum),
        }),
        _ => None,
    };
    Ok(ModelUsage {
        policy: Policy {
            monthly_cap: cap.map(usd),
            revision,
        },
        month,
        used: usd(used),
        pending: usd(pending),
        remaining: left.map(usd),
        shortfall,
        unknown_count: by_model.iter().map(|row| row.unknown_count).sum(),
        unpriced_count: by_model.iter().map(|row| row.unpriced_count).sum(),
        by_model,
        prices,
    })
}

/// 单价列表，以及用设置里所选的模型发一次对话或生成至少要预留的金额。
type Prices = (Vec<PriceView>, Option<(AiSettings, i64)>);

fn prices(dir: &Path, today: NaiveDate) -> Result<Prices> {
    business(dir, |db| {
        let prices = model_prices::list(db, today).map_err(|_| Error::unavailable())?;
        Ok((prices, minimum(dir, db, today)))
    })
}

/// 没有生效的单价，或设置读不出来时为空。
fn minimum(dir: &Path, db: &Connection, today: NaiveDate) -> Option<(AiSettings, i64)> {
    let settings = load_settings(dir).ok()?;
    let model = (settings.provider.account(), settings.model.as_str());
    let price = model_prices::resolve(db, model, today).ok()??;
    let output = chat::MAX_OUTPUT_TOKENS.min(generation::MAX_OUTPUT_TOKENS);
    let minimum = price.cost(0, output.into())?;
    Some((settings, minimum))
}

pub fn usage(dir: &Path) -> Result<ModelUsage> {
    let now = Utc::now();
    let prices = prices(dir, local_date(now))?;
    let mut db = open(dir)?;
    let tx = db.transaction()?;
    summary(&tx, now, || Ok(prices))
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
    let prices = prices(dir, local_date(now))?;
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
    let result = summary(&tx, now, || Ok(prices))?;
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
    let now = Utc::now();
    let today = local_date(now);
    // 先读账本再写单价，写入成功后不会因为读取失败而报错。
    summary(&open(dir)?, now, || {
        business(dir, |db| {
            let prices = model_prices::save(db, price, today).map_err(|_| {
                Error::new("MODEL_PRICE_SAVE_FAILED", "保存单价失败，请刷新后重试。")
            })?;
            Ok((prices, minimum(dir, db, today)))
        })
    })
}

// ---- 逐次列出 ----

/// 每页条数。页码从 1 开始。
const PAGE_SIZE: i64 = 20;
const MAX_PAGE: i64 = 1_000_000;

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
    let overdue = overdue(Utc::now());
    let mut db = open(dir)?;
    // 总数和这一页在同一个读事务里取，不会互相矛盾。
    let tx = db.transaction()?;
    let total = tx.query_row("SELECT count(*) FROM model_requests", [], |r| r.get(0))?;
    let entries = tx
        .prepare(&format!(
            "SELECT uid,started_at,purpose,provider,model,reported_model,input_tokens,
                    output_tokens,estimated_micros,charged_micros,{SHOWN_STATUS}
             FROM model_requests ORDER BY started_at DESC,id DESC LIMIT ?1 OFFSET ?2"
        ))?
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

/// 记下这些请求保存成了哪条回复。要么全部记上，要么都不记，费用不会只合计一部分。
pub(super) fn link(dir: &Path, requests: &[String], message: &Message) -> Result<()> {
    let mut db = open(dir)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for request in requests {
        tx.execute(
            "UPDATE model_requests SET reference=?2 WHERE uid=?1",
            params![request, reference(message)],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// 给回复补上本机记录的估算费用，多次请求取合计，没有发出的不算。
/// 任一次没有单价就是未填单价；没有记录，或任一次用量待核实的保持未知。
pub fn attach_costs(dir: &Path, messages: &mut [Message]) -> Result<()> {
    let db = open(dir)?;
    let mut stmt = db.prepare(
        "SELECT count(*),count(estimated_micros),count(charged_micros),sum(charged_micros)
         FROM model_requests WHERE reference=?1 AND status!='released'",
    )?;
    for message in messages.iter_mut().filter(|m| m.role == "assistant") {
        let (requests, priced, charged, total): (u32, u32, u32, Option<i64>) = stmt
            .query_row([reference(message)], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
        message.cost_usd = match total {
            _ if priced < requests => Some(None),
            Some(total) if charged == requests => Some(Some(usd(total))),
            _ => None,
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests;
