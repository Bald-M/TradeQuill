//! 首批备货分批方案（需求-04 第 2–7 节、需求-01 F8，#61）。
//!
//! 输入取自证据和参数，数字全部由 `amazon-core` 计算；这里负责取数、保存计算记录，
//! 并在定款前核对方案是否仍然有效。
//!
//! - 渠道多时计算要几秒，所以取数和保存各开一个短事务，计算时不占数据库锁。
//! - 人工填写的数写进计算记录并标明来源，不写回参数表。
//! - Agent 保存的试算只供报告引用，界面和定款只认人保存的方案。
//! - 报告用 [`standing`] 显示能否定款；真正定款按候选走 [`Finalizable`]，以当天重算的结果为准。

mod input;
mod view;

pub use input::{Defaults, Options, Phase};
pub use view::*;

use std::collections::BTreeSet;

use amazon_core::cost::Season;
use amazon_core::replenish::{first_batch, order_units};
use amazon_core::{Calculation, CoreError, ParamKey, ParamRecord, ParamSnapshot};
use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::Serialize;
use serde_json::Value;

use crate::shortlist::{self, ParamRefView};
use crate::tasks::Stage;
use crate::{params as param_store, Actor};
use input::{
    gather, metric_label, missing_rules, param_name, seasons, Gap, Inputs, Record, FREIGHT_QUOTE,
};
use view::{season_text, SeasonView};

/// 计算记录的类型。
pub(crate) const KIND: &str = "replenish.firstBatch";
/// 列表每页条数，页码从 1 开始。
pub const PAGE_SIZE: u32 = 30;

#[derive(Debug, PartialEq, Serialize)]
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
}

fn storage() -> Error {
    Error::new("storage_unavailable", "运营数据暂不可用，请稍后重试。")
}

// 存储层的错误可能带表名或外部值，不往外传。
impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        storage()
    }
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        storage()
    }
}

impl From<String> for Error {
    fn from(_: String) -> Self {
        storage()
    }
}

/// 输入不合法时只给原因；参数类错误带参数键名，方便去参数表核对。
fn core_error(error: &CoreError) -> Error {
    match error {
        CoreError::InvalidInput { reason, .. } => Error::new("first_batch_invalid", reason.clone()),
        CoreError::NoChannel(reasons) => {
            let text = |(channel, error): &(String, CoreError)| {
                quote_reason(error)
                    .unwrap_or_else(|| format!("渠道 {channel}：{}", core_error(error).message))
            };
            let reasons: Vec<_> = reasons.iter().map(text).collect();
            Error::new("rate_unavailable", reasons.join("；"))
        }
        _ => {
            let reason = quote_reason(error).unwrap_or_else(|| error.to_string());
            Error::new("rate_unavailable", reason)
        }
    }
}

/// 头程报价的键是「渠道/时段」，写成渠道和淡旺季，不用人去认键名。其他错误返回空。
fn quote_reason(error: &CoreError) -> Option<String> {
    let key = error.param().filter(|key| key.table == "freight_quote")?;
    let (channel, season) = key.key.rsplit_once('/')?;
    let mut seasons = [Season::OffPeak, Season::Peak].into_iter().map(season_text);
    let (_, name) = seasons.find(|(key, _)| *key == season)?;
    let name = format!("{name}头程报价");
    let reason = match error {
        CoreError::MissingParam { as_of, .. } => format!("{as_of} 没有已生效的{name}"),
        CoreError::ExpiredParam { as_of, ended, .. } => {
            format!("{name}已于 {ended} 结束，{as_of} 没有可用版本")
        }
        CoreError::NotYetEffective { as_of, starts, .. } => {
            format!("{name}自 {starts} 起生效，{as_of} 尚未生效")
        }
        CoreError::ConflictingParams { as_of, .. } => {
            format!("{as_of} 有多条同时生效的{name}，请核对生效期")
        }
        CoreError::InvalidParamValue { reason, .. } => format!("{name}的值无效：{reason}"),
        _ => return None,
    };
    Some(format!("渠道 {channel}：{reason}"))
}

/// 美国站的选品候选和它所在的任务。
struct Candidate {
    id: String,
    task_id: String,
    task_title: String,
    stage: Stage,
    asin: String,
    title: String,
}

const CANDIDATES: &str = "SELECT c.uid, t.uid, t.title, t.status, c.asin, c.title
    FROM ops_candidates c JOIN ops_tasks t ON t.uid = c.task_id
    WHERE c.deleted = 0 AND c.marketplace = 'US' AND t.deleted = 0 AND t.module = 'selection'";

fn candidate_row(r: &Row<'_>) -> rusqlite::Result<Candidate> {
    let stage: String = r.get(3)?;
    Ok(Candidate {
        id: r.get(0)?,
        task_id: r.get(1)?,
        task_title: r.get(2)?,
        stage: Stage::parse(&stage).ok_or(rusqlite::Error::InvalidQuery)?,
        asin: r.get(4)?,
        title: r.get(5)?,
    })
}

fn candidate(conn: &Connection, id: &str) -> Result<Candidate> {
    conn.query_row(&format!("{CANDIDATES} AND c.uid = ?1"), [id], candidate_row)
        .optional()?
        .ok_or_else(|| Error::new("candidate_missing", "没有找到这个候选。"))
}

/// 不能再给这个候选保存方案的原因。任务可能还在等另一个产品，已定款的产品同样不能换方案。
fn closed(conn: &Connection, candidate: &Candidate) -> Result<Option<&'static str>> {
    if crate::reports::finalized(conn, &candidate.id).map_err(|_| storage())? {
        return Ok(Some("该产品已定款，不能再保存首批方案。"));
    }
    let closed = candidate.stage.closed();
    Ok(closed.then_some("任务已定款或已淘汰，不能再保存首批方案。"))
}

fn require_open(conn: &Connection, candidate: &Candidate) -> Result<()> {
    match closed(conn, candidate)? {
        Some(reason) => Err(Error::new("task_closed", reason)),
        None => Ok(()),
    }
}

// ---------- 测算与保存 ----------

/// 算好但还没保存的方案。
pub(crate) struct Draft {
    inputs: Inputs,
    calculation: Calculation<Outcome>,
    /// 缺失或取值无效、让某些渠道或拆法没能比较的参数。
    lacking: Vec<ParamKey>,
}

fn gap_text(gaps: Vec<Gap>) -> String {
    let reasons: Vec<_> = gaps.into_iter().map(|gap| gap.message).collect();
    reasons.join("；")
}

fn unready(gaps: Vec<Gap>) -> Error {
    let code = gaps.first().map_or("evidence_missing", |gap| gap.code);
    Error::new(code, format!("还不能测算：{}。", gap_text(gaps)))
}

/// 读出测算要用的全部输入，有缺口时列出原因。
fn read(
    conn: &Connection,
    candidate: &Candidate,
    options: &Options,
    today: NaiveDate,
) -> Result<Inputs> {
    let records = param_store::records(conn)?;
    let gathered = gather(conn, candidate, options, &records, today)?;
    gathered.ready().map_err(unready)
}

/// 在一个短读事务里取数，事务结束后再计算。
pub(crate) fn compute(
    conn: &mut Connection,
    candidate_id: &str,
    options: &Options,
    today: NaiveDate,
) -> Result<Draft> {
    let inputs = {
        let tx = conn.transaction()?;
        read(&tx, &candidate(&tx, candidate_id)?, options, today)?
    };
    Draft::new(inputs)
}

impl Draft {
    fn new(inputs: Inputs) -> Result<Self> {
        let Calculation {
            result,
            mut breakdown,
        } = first_batch(&inputs.core, &inputs.snapshot).map_err(|e| core_error(&e))?;
        breakdown.lines.extend(inputs.lines.iter().cloned());
        Ok(Self {
            calculation: Calculation {
                result: Outcome::new(&result),
                breakdown,
            },
            lacking: result.lacking,
            inputs,
        })
    }

    /// 计算期间没有占着数据库，写入前先确认用到的证据和参数没有变。
    fn unchanged(
        &self,
        tx: &Transaction<'_>,
        candidate: &Candidate,
        today: NaiveDate,
    ) -> Result<bool> {
        let record = &self.inputs.record;
        match read(tx, candidate, &record.options, today) {
            Ok(now) => Ok(now.record == *record
                && now.snapshot == self.inputs.snapshot
                && now.core.seasons == self.inputs.core.seasons
                && now.core.quotes == self.inputs.core.quotes),
            Err(error) if error.code == storage().code => Err(error),
            Err(_) => Ok(false),
        }
    }

    pub(crate) fn save(
        &self,
        tx: &Transaction<'_>,
        actor: &Actor,
        today: NaiveDate,
    ) -> Result<String> {
        let record = &self.inputs.record;
        let candidate = candidate(tx, &record.candidate_id)?;
        require_open(tx, &candidate)?;
        if !self.unchanged(tx, &candidate, today)? {
            return Err(Error::new(
                "first_batch_changed",
                "测算期间证据或参数有更新，这次没有保存，请再试一次。",
            ));
        }
        let mut record = record.clone();
        for key in &self.lacking {
            match self.inputs.snapshot.get(key) {
                Ok(invalid) => record.rejected.push((&invalid.reference()).into()),
                Err(_) => record.missing.push((key.table.clone(), key.key.clone())),
            }
        }
        Ok(param_store::record_calculation_in(
            tx,
            actor,
            Some(self.inputs.task_id.clone()),
            KIND,
            &record,
            &self.calculation,
        )?)
    }
}

/// 只试算，不写库。
pub fn preview(
    conn: &mut Connection,
    candidate_id: &str,
    options: &Options,
    today: NaiveDate,
) -> Result<FirstBatch> {
    let draft = compute(conn, candidate_id, options, today)?;
    Ok(FirstBatch {
        calculation_id: None,
        calculated_at: None,
        calculated_by: None,
        stale: false,
        stale_reason: None,
        lines: shortlist::lines(&draft.calculation.breakdown),
        outcome: draft.calculation.result,
        inputs: draft.inputs.record.inputs,
    })
}

/// 重新计算并保存，返回保存后的方案。
pub fn record(
    conn: &mut Connection,
    actor: &Actor,
    candidate_id: &str,
    options: &Options,
    today: NaiveDate,
) -> Result<FirstBatch> {
    // 已经结束的先拒绝，不用等算完，也不会先报资料不全。
    require_open(conn, &candidate(conn, candidate_id)?)?;
    let draft = compute(conn, candidate_id, options, today)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let id = draft.save(&tx, actor, today)?;
    let saved = tx.query_row(&format!("{SAVED} AND uid = ?1"), [&id], saved_row)?;
    let view = parse(saved)?.view(&tx, &param_store::records(&tx)?, today)?;
    tx.commit()?;
    Ok(view)
}

// ---------- 读取保存过的方案 ----------

/// 一条保存过的方案。
pub(crate) struct Saved {
    pub(crate) id: String,
    pub(crate) at: String,
    pub(crate) by: String,
    record: Record,
    refs: Vec<ParamRefView>,
    pub(crate) outcome: Outcome,
}

const SAVED: &str = "SELECT uid, updated_at, updated_by, input, param_refs, output
    FROM ops_calculations WHERE kind = 'replenish.firstBatch' AND deleted = 0";

fn saved_row(r: &Row<'_>) -> rusqlite::Result<[String; 6]> {
    Ok([
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
    ])
}

fn parse([id, at, by, input, refs, output]: [String; 6]) -> Result<Saved> {
    Ok(Saved {
        id,
        at,
        by,
        record: serde_json::from_str(&input)?,
        refs: serde_json::from_str(&refs)?,
        outcome: serde_json::from_str(&output)?,
    })
}

/// 最近一次人保存的方案。
fn latest_saved(conn: &Connection, task_id: &str, candidate_id: &str) -> Result<Option<Saved>> {
    conn.query_row(
        &format!(
            "{SAVED} AND task_id = ?1 AND json_extract(input, '$.candidateId') = ?2
             AND updated_by GLOB 'human:?*'
             ORDER BY julianday(updated_at) DESC, uid DESC LIMIT 1"
        ),
        [task_id, candidate_id],
        saved_row,
    )
    .optional()?
    .map(parse)
    .transpose()
}

/// 原因里最多列五项，其余只报个数。
fn shorten<T: AsRef<str>>(items: impl IntoIterator<Item = T>) -> String {
    let items: Vec<_> = items.into_iter().collect();
    let shown: Vec<_> = items.iter().take(5).map(AsRef::as_ref).collect();
    let more = items.len() - shown.len();
    let shown = shown.join("、");
    if more == 0 {
        shown
    } else {
        format!("{shown} 等 {} 项", items.len())
    }
}

impl Saved {
    /// 所用参数、淡旺季分段和证据只要有一项不是现在这一版，现在取数会用到别的来源，
    /// 或者当时缺的参数补齐了，就要重新测算。这里只取数，不重排方案；
    /// 过了几天占用和推荐有没有变，由定款关口重算。逐条返回过期的原因，没有过期时为空。
    fn stale_reasons(
        &self,
        conn: &Connection,
        records: &[ParamRecord],
        today: NaiveDate,
    ) -> Result<Vec<String>> {
        let mut reasons = Vec::new();
        let candidate = candidate(conn, &self.record.candidate_id)?;
        let mut now = gather(conn, &candidate, &self.record.options, records, today)?;
        let metrics = std::mem::take(&mut now.metrics);
        let current = ParamSnapshot::resolve(records, today);
        let valid = |r: &ParamRefView| {
            // 未来报价在首次能采用的那天核对。旧数据有重叠时，可能晚于报价的生效日。
            let check = if r.table == FREIGHT_QUOTE {
                self.record.quote_check_dates.get(&r.id)
            } else {
                None
            };
            let Ok(day) = check.unwrap_or(&r.effective_from).parse::<NaiveDate>() else {
                return false;
            };
            let later = (day > today).then(|| ParamSnapshot::resolve(records, day));
            let on = later.as_ref().unwrap_or(&current);
            let found = on.get(&ParamKey::new(&r.table, &r.key));
            found.is_ok_and(|now| now.id == r.id && now.version == r.version)
        };
        let name = |r: &ParamRefView| param_name(r, &self.record.order_on);
        let read = self.record.quotes.iter().chain(&self.record.rejected);
        let used = self.refs.iter().chain(read);
        let changed: BTreeSet<_> = used.filter(|r| !valid(r)).map(name).collect();
        if !changed.is_empty() {
            reasons.push(format!("所用参数已更新或失效：{}", shorten(changed)));
        }
        let ordered = self.record.order_on.parse().map_err(|_| storage())?;
        let same = seasons(records, ordered).is_ok_and(|(now, _)| {
            now.iter()
                .map(SeasonView::from)
                .eq(self.record.seasons.iter().cloned())
        });
        if !same {
            reasons.push("淡旺季参数已更新".into());
        } else if let Ok((segments, _)) = seasons(records, today) {
            if !valid(&self.record.seasons[0].reference) {
                let season = season_text(segments[0].0.season).1;
                reasons.push(format!("淡旺季已换段，现在是{season}"));
            }
        }
        // 日期都是 YYYY-MM-DD，按文本比先后。
        let first = &self.outcome.plan.batches[0].ship_on;
        if *first < today.to_string() {
            reasons.push(format!("首批发出日 {first} 已过"));
        }
        let key = |m: &Value| {
            let evidence = &m["origin"]["evidenceId"];
            [&m["name"], &m["value"], &m["unit"], evidence].map(Value::clone)
        };
        let replaced: Vec<_> = self
            .record
            .metrics
            .iter()
            .filter(|used| !metrics.iter().any(|now| key(&now.data) == key(used)))
            .filter_map(|used| used["name"].as_str().map(metric_label))
            .collect();
        if !replaced.is_empty() {
            reasons.push(format!("所用证据已更新或失效：{}", shorten(replaced)));
        }
        match now.ready() {
            Ok(now) => {
                if now.quote_conflicts_changed(&self.record, ordered) {
                    reasons.push("候选渠道的头程报价冲突有变化".into());
                }
                let ordered = &self.record.order_on;
                let mut known = self.record.sources(ordered);
                known.extend(self.refs.iter().map(name));
                let now = now.record.sources(ordered);
                let added: Vec<_> = now.difference(&known).cloned().collect();
                // 头程报价连同以后才生效的都另外记着，增减和改动上面已经查过。
                let missing = self.record.missing.iter();
                let filled: Vec<_> = missing
                    .filter(|(table, _)| table != FREIGHT_QUOTE)
                    .map(|(table, key)| ParamKey::new(table, key))
                    .filter(|key| current.get(key).is_ok())
                    .map(|key| key.to_string())
                    .collect();
                if !added.is_empty() {
                    reasons.push(format!("保存后有了新的来源：{}", shorten(added)));
                }
                if !filled.is_empty() {
                    reasons.push(format!("保存后补齐了参数：{}", shorten(filled)));
                }
            }
            Err(gaps) if reasons.is_empty() => {
                reasons.extend(gaps.into_iter().map(|gap| gap.message));
            }
            Err(_) => {}
        }
        Ok(reasons)
    }

    /// 给人和 Agent 看的过期原因。不能再保存新方案时，留下的就是最后一份，不再判断。
    /// 定款关口用 [`Self::stale_reasons`]，不因此放宽。
    fn shown_reasons(
        &self,
        conn: &Connection,
        records: &[ParamRecord],
        today: NaiveDate,
    ) -> Result<Vec<String>> {
        let candidate = candidate(conn, &self.record.candidate_id)?;
        if closed(conn, &candidate)?.is_some() {
            return Ok(Vec::new());
        }
        self.stale_reasons(conn, records, today)
    }

    fn brief(&self, conn: &Connection, records: &[ParamRecord], today: NaiveDate) -> Result<Brief> {
        let plan = &self.outcome.plan;
        Ok(Brief {
            calculation_id: self.id.clone(),
            calculated_at: self.at.clone(),
            units: plan.units,
            batches: plan.batches.len(),
            peak: plan.peak.clone(),
            complete_per_unit: plan.complete_per_unit.clone(),
            finalizable: self.outcome.finalizable,
            stale: !self.shown_reasons(conn, records, today)?.is_empty(),
        })
    }

    fn view(
        self,
        conn: &Connection,
        records: &[ParamRecord],
        today: NaiveDate,
    ) -> Result<FirstBatch> {
        let reasons = self.shown_reasons(conn, records, today)?;
        let breakdown: String = conn.query_row(
            "SELECT breakdown FROM ops_calculations WHERE uid = ?1",
            [&self.id],
            |r| r.get(0),
        )?;
        Ok(FirstBatch {
            calculation_id: Some(self.id),
            calculated_at: Some(self.at),
            calculated_by: Some(self.by),
            stale: !reasons.is_empty(),
            stale_reason: (!reasons.is_empty()).then(|| format!("{}。", reasons.join("；"))),
            outcome: self.outcome,
            inputs: self.record.inputs,
            lines: serde_json::from_str(&breakdown)?,
        })
    }
}

/// 最近一次人保存的方案，没有保存过为空。
pub fn latest(
    conn: &Connection,
    candidate_id: &str,
    today: NaiveDate,
) -> Result<Option<FirstBatch>> {
    let candidate = candidate(conn, candidate_id)?;
    let records = param_store::records(conn)?;
    latest_saved(conn, &candidate.task_id, candidate_id)?
        .map(|saved| saved.view(conn, &records, today))
        .transpose()
}

/// 方案只供查看的原因，还能保存新方案时为空。
pub(crate) fn closed_reason(conn: &Connection, candidate_id: &str) -> Result<Option<&'static str>> {
    closed(conn, &candidate(conn, candidate_id)?)
}

/// 最近一次人保存的方案的摘要。简化表和报告的成本部分用它，没有时要写明尚未测算。
pub(crate) fn brief(
    conn: &Connection,
    task_id: &str,
    candidate_id: &str,
    records: &[ParamRecord],
    today: NaiveDate,
) -> Result<Option<Brief>> {
    latest_saved(conn, task_id, candidate_id)?
        .map(|saved| saved.brief(conn, records, today))
        .transpose()
}

fn entry(
    conn: &Connection,
    candidate: Candidate,
    records: &[ParamRecord],
    today: NaiveDate,
) -> Result<Entry> {
    Ok(Entry {
        latest: brief(conn, &candidate.task_id, &candidate.id, records, today)?,
        candidate_id: candidate.id,
        task_id: candidate.task_id,
        task_title: candidate.task_title,
        stage: candidate.stage,
        asin: candidate.asin,
        title: Some(candidate.title).filter(|title| !title.trim().is_empty()),
    })
}

/// 未淘汰、未定款任务里还没定款的候选，最近更新或保存过方案的在前。
pub fn list(conn: &mut Connection, page: u32, today: NaiveDate) -> Result<Page> {
    if !(1..=1_000_000).contains(&page) {
        return Err(Error::new("first_batch_invalid", "页码应从 1 开始。"));
    }
    let tx = conn.transaction()?;
    let open = format!(
        "{CANDIDATES} AND t.status NOT IN ('dropped', 'finalized')
         AND c.uid NOT IN (SELECT candidate_id FROM ops_finalizations WHERE deleted = 0)"
    );
    let total = tx.query_row(&format!("SELECT count(*) FROM ({open})"), [], |r| r.get(0))?;
    let found = {
        // 各表的 UTC 文本写法不一样，换算成时间再比。
        let mut stmt = tx.prepare(&format!(
            "{open} ORDER BY max(julianday(c.updated_at), coalesce((
                SELECT max(julianday(k.updated_at)) FROM ops_calculations k
                WHERE k.task_id = t.uid AND k.kind = 'replenish.firstBatch' AND k.deleted = 0
                  AND k.updated_by GLOB 'human:?*'
                  AND json_extract(k.input, '$.candidateId') = c.uid), 0)) DESC, c.uid DESC
             LIMIT ?1 OFFSET ?2"
        ))?;
        let offset = i64::from(page - 1) * i64::from(PAGE_SIZE);
        let rows = stmt.query_map(params![PAGE_SIZE, offset], candidate_row)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let records = param_store::records(&tx)?;
    let entries = found
        .into_iter()
        .map(|candidate| entry(&tx, candidate, &records, today))
        .collect::<Result<_>>()?;
    Ok(Page {
        entries,
        total,
        page,
        page_size: PAGE_SIZE,
    })
}

/// 一个候选的缺口、表单默认值和最近保存的方案。
pub fn detail(conn: &mut Connection, candidate_id: &str, today: NaiveDate) -> Result<Detail> {
    let tx = conn.transaction()?;
    let candidate = candidate(&tx, candidate_id)?;
    let records = param_store::records(&tx)?;
    let gathered = gather(&tx, &candidate, &Options::default(), &records, today)?;
    let mut missing: Vec<_> = gathered.gaps.iter().map(|g| g.message.clone()).collect();
    let mut defaults = gathered.defaults.clone();
    if let Ok(inputs) = gathered.ready() {
        match order_units(&inputs.core, &inputs.snapshot) {
            Ok(units) => defaults.options.order_units = Some(units),
            // 日销或件数不合适时人可以改，试算会给出原因；只有参数问题才算缺口。
            Err(CoreError::InvalidInput { .. }) => {}
            Err(error) => missing.push(core_error(&error).message),
        }
    }
    Ok(Detail {
        closed_reason: closed(&tx, &candidate)?,
        can_load_rules: !missing_rules(&records, today).is_empty(),
        missing,
        defaults,
        latest: latest_saved(&tx, &candidate.task_id, candidate_id)?
            .map(|saved| saved.view(&tx, &records, today))
            .transpose()?,
        entry: entry(&tx, candidate, &records, today)?,
    })
}

// ---------- 定款 ----------

/// 没有方案时的说法。这一节的原因都不带句号，由显示的一方接成句子。
pub(crate) const MISSING: &str = "还没有人保存过首批方案";

fn blocked(reason: impl Into<String>) -> Error {
    Error::new("first_batch_blocked", reason)
}

/// 最近一次人保存的方案，以及它现在不能定款的原因。
pub(crate) struct Standing {
    pub(crate) saved: Saved,
    pub(crate) stale: bool,
    /// 过期时是过期的原因，其余要重新测算才知道；没有过期时是方案的阻止项。空列表才能定款。
    pub(crate) reasons: Vec<String>,
}

impl Standing {
    fn new(saved: Saved, stale_reasons: Vec<String>) -> Self {
        let stale = !stale_reasons.is_empty();
        Self {
            reasons: if stale {
                stale_reasons
            } else {
                saved.outcome.plan.blocking()
            },
            saved,
            stale,
        }
    }

    /// 不能定款的原因合成一句，能定款时为空。
    pub(crate) fn refusal(&self) -> Option<String> {
        let reasons = self.reasons.join("；");
        if self.stale {
            Some(format!("首批方案已过期（{reasons}）"))
        } else {
            (!reasons.is_empty()).then(|| format!("首批方案有阻止项：{reasons}"))
        }
    }
}

/// 候选能否定款，供报告显示：要有人保存过方案、没有过期，也没有阻止项。没有人保存过方案时返回空。
/// 过期与补货计划页说法一致，不能再保存新方案时不再判断；这时报告已锁定，不会因此放过定款。
/// 这里不重算，写入定款要用 [`Finalizable`]。
pub(crate) fn standing(
    conn: &Connection,
    task_id: &str,
    candidate_id: &str,
    today: NaiveDate,
) -> Result<Option<Standing>> {
    let Some(saved) = latest_saved(conn, task_id, candidate_id)? else {
        return Ok(None);
    };
    let reasons = saved.shown_reasons(conn, &param_store::records(conn)?, today)?;
    Ok(Some(Standing::new(saved, reasons)))
}

/// 定款关口用的 [`standing`]：任务结束后也照常判断过期。
pub(crate) fn require_finalizable(
    conn: &Connection,
    task_id: &str,
    candidate_id: &str,
    today: NaiveDate,
) -> Result<Option<Standing>> {
    let Some(saved) = latest_saved(conn, task_id, candidate_id)? else {
        return Ok(None);
    };
    let reasons = saved.stale_reasons(conn, &param_store::records(conn)?, today)?;
    Ok(Some(Standing::new(saved, reasons)))
}

/// 已按当天重算、可以定款的候选。推迟下单会改变批次日期，占用可能越过上限，推荐也可能换走法，
/// 所以定款以当天的结果为准，并且推荐仍要是保存的走法。
pub struct Finalizable {
    /// 保存的那份方案的计算编号。
    calculation_id: String,
    draft: Draft,
}

impl Finalizable {
    /// 用保存的选项按当天重算一次，超上限、有其他阻止项、换了走法或算不出来都拒绝。
    /// 渠道多时要几秒，不要在写事务里调用。
    pub fn check(
        conn: &mut Connection,
        task_id: &str,
        candidate_id: &str,
        today: NaiveDate,
    ) -> Result<Self> {
        let (saved, inputs) = {
            let tx = conn.transaction()?;
            let standing = require_finalizable(&tx, task_id, candidate_id, today)?;
            let standing = standing.ok_or_else(|| blocked(MISSING))?;
            if let Some(reason) = standing.refusal() {
                return Err(blocked(reason));
            }
            let saved = standing.saved;
            let candidate = candidate(&tx, candidate_id)?;
            let inputs = read(&tx, &candidate, &saved.record.options, today)?;
            (saved, inputs)
        };
        let refused = |reason| blocked(format!("首批方案按今天（{today}）重新测算：{reason}"));
        let draft = Draft::new(inputs).map_err(|error| refused(error.message))?;
        let outcome = &draft.calculation.result;
        if !outcome.finalizable {
            return Err(refused(outcome.plan.blocking().join("；")));
        }
        // 重算只证明当天推荐的走法可以定款，要定下来的是保存的那份。
        if outcome.plan.route() != saved.outcome.plan.route() {
            return Err(refused(format!(
                "推荐方案已变为 {}，请重新测算并保存",
                outcome.plan.route_text()
            )));
        }
        Ok(Self {
            calculation_id: saved.id,
            draft,
        })
    }

    /// 在定款的写事务里再核对一遍，返回所依据方案的计算编号。
    pub fn confirm(&self, tx: &Transaction<'_>, today: NaiveDate) -> Result<String> {
        let candidate = candidate(tx, &self.draft.inputs.record.candidate_id)?;
        let latest = latest_saved(tx, &candidate.task_id, &candidate.id)?;
        let same = latest.is_some_and(|saved| saved.id == self.calculation_id);
        if !same || !self.draft.unchanged(tx, &candidate, today)? {
            return Err(Error::new(
                "first_batch_changed",
                "核对期间日期、首批方案、证据或参数有变化，这次没有定款，请再试一次。",
            ));
        }
        Ok(self.calculation_id.clone())
    }
}
