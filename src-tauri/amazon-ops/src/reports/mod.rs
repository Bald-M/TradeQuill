//! 选品报告（需求-01 F3、F4、F8 和第 6.6 节，#68）：版本、综合评分、评审、结论和定款交接。
//!
//! - 报告由平台按固定模板渲染成快照，只追加。进入评审、确认费率重算和人手动生成时，内容有
//!   变化才另存一版；评分、评审和结论都留在当时那一版上。
//! - 数字由平台计算并带出处，Agent 只提供数据和分析文字。
//! - 评分、评审、结论、排雷和定款只能由人操作。评审人名字是自填的，不代表已核实的身份。

mod diff;
mod handoff;
mod render;
mod template;
mod verdict;

pub use diff::{compare, ReportDiff};
pub use render::{GateView, ReportOptions};
pub use verdict::{
    conclude, finalize, update_vetting, Blocker, CompetitorInput, ConcludeInput, FinalizeInput,
    Verdict, VettingInput,
};
#[cfg(test)]
pub(crate) use verdict::{conclude_in, finalize_in, record_finalization};

use std::collections::{BTreeMap, BTreeSet};

use amazon_core::selection::{
    self, DimensionScore, Gate, RuleStatus, ScoreBand, ScoreResult, SCREEN_RULE_TABLE,
};
use amazon_core::{Calculation, ParamKey, ParamSnapshot};
use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use self::render::{Board, Draft};
use crate::params as param_store;
use crate::rates::{self, OwnerStore};
use crate::shortlist::{self, d, review_reason, ParamRefView, RiskReview};
use crate::tasks::{self, Hold, Stage, Task};
use crate::{audit, candidates, db_error, expect_current, new_id, now, tools, Actor};

pub use crate::rates::Access;

/// `message` 可以直接显示，不含 SQL、路径或外部内容。
#[derive(Debug, Serialize)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
    /// 出错的输入项，名字与提交的参数一致，多条里的一条写成「编号-字段」。说不清是哪一项时没有。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field: None,
        }
    }

    fn at(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }
}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self::new("OPS_REPORT_UNAVAILABLE", message)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        db_error(error).into()
    }
}

type Result<T> = std::result::Result<T, Error>;

/// 读到的版本已经不是当前状态。
fn changed(message: impl Into<String>) -> Error {
    Error::new("OPS_REPORT_CHANGED", message)
}

fn not_generated(message: impl Into<String>) -> Error {
    Error::new("OPS_REPORT_GENERATE_FAILED", message)
}

fn invalid_score(message: impl Into<String>) -> Error {
    Error::new("OPS_INVALID_SCORE", message)
}

fn invalid_review(message: impl Into<String>) -> Error {
    Error::new("OPS_INVALID_REVIEW_INPUT", message)
}

fn transact<T>(conn: &mut Connection, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let value = f(&tx)?;
    tx.commit()?;
    Ok(value)
}

// ---------- 版本 ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// 进入评审时生成。
    Review,
    /// 确认费率重算后生成。
    RateUpdate,
    /// 人手动生成。
    Manual,
}

impl Origin {
    fn as_str(self) -> &'static str {
        match self {
            Self::Review => "review",
            Self::RateUpdate => "rateUpdate",
            Self::Manual => "manual",
        }
    }
}

/// 一版报告的列和内容里常用的几项。完整内容较大，要显示或对比时才用 [`content`] 读取。
struct Stored {
    id: String,
    candidate_id: String,
    report_no: i64,
    origin: String,
    options: ReportOptions,
    title: Option<String>,
    /// 生成时的 G1–G7。
    gates: Vec<GateView>,
    content_hash: String,
    created_by: String,
    created_at: String,
}

fn unreadable() -> Error {
    "报告内容无法读取，请核对数据库或备份。".to_string().into()
}

fn stored(conn: &Connection, filter: &str, key: &str) -> Result<Option<Stored>> {
    let row = conn
        .query_row(
            &format!(
                "SELECT uid, candidate_id, report_no, origin, ship_on, channel, daily_sales,
                        json_extract(content, '$.peakStartOn'), json_extract(content, '$.gates'),
                        json_extract(content, '$.candidate.title'), content_hash, updated_by,
                        updated_at
                 FROM ops_reports WHERE deleted = 0 AND {filter} ORDER BY report_no DESC LIMIT 1"
            ),
            [key],
            |r| {
                Ok((
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, String>(8)?,
                    Stored {
                        id: r.get(0)?,
                        candidate_id: r.get(1)?,
                        report_no: r.get(2)?,
                        origin: r.get(3)?,
                        options: ReportOptions {
                            ship_on: NaiveDate::default(),
                            channel: r.get(5)?,
                            daily_sales: r.get(6)?,
                            peak_start_on: None,
                        },
                        title: r.get(9)?,
                        gates: Vec::new(),
                        content_hash: r.get(10)?,
                        created_by: r.get(11)?,
                        created_at: r.get(12)?,
                    },
                ))
            },
        )
        .optional()?;
    let Some((ship_on, peak_start_on, gates, mut report)) = row else {
        return Ok(None);
    };
    report.options.ship_on = ship_on.parse().map_err(|_| unreadable())?;
    report.options.peak_start_on = peak_start_on
        .map(|day| day.parse().map_err(|_| unreadable()))
        .transpose()?;
    report.gates = serde_json::from_str(&gates).map_err(|_| unreadable())?;
    Ok(Some(report))
}

fn content(conn: &Connection, report_id: &str) -> Result<Value> {
    let text: String = conn.query_row(
        "SELECT content FROM ops_reports WHERE uid = ?1 AND deleted = 0",
        [report_id],
        |r| r.get(0),
    )?;
    serde_json::from_str(&text).map_err(|_| unreadable())
}

fn find(conn: &Connection, id: &str) -> Result<Stored> {
    stored(conn, "uid = ?1", id)?.ok_or_else(|| "找不到该报告。".to_string().into())
}

fn latest(conn: &Connection, candidate_id: &str) -> Result<Option<Stored>> {
    stored(conn, "candidate_id = ?1", candidate_id)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Generated {
    pub id: String,
    pub report_no: i64,
    /// 内容与最新版相同时不新增，返回最新版。
    pub created: bool,
}

/// 同一批生成里按任务和条件复用简化表。
#[derive(Default)]
struct Boards(BTreeMap<String, Board>);

impl Boards {
    fn get(
        &mut self,
        tx: &Transaction<'_>,
        task_id: &str,
        options: &ReportOptions,
    ) -> Result<&Board> {
        let key = json!([
            task_id,
            options.ship_on.to_string(),
            options.channel,
            options.daily_sales
        ])
        .to_string();
        if !self.0.contains_key(&key) {
            let board = Board::read(tx, task_id, options)?;
            self.0.insert(key.clone(), board);
        }
        Ok(&self.0[&key])
    }
}

fn round(tx: &Transaction<'_>, task_id: &str) -> Result<i64> {
    tools::report::round(tx, task_id)
        .map_err(|error| error.message.to_string())?
        .ok_or_else(|| not_generated("任务还没有进入过报告阶段。"))
}

fn save(
    tx: &Transaction<'_>,
    actor: &Actor,
    draft: &Draft<'_>,
    candidate_id: &str,
    round: i64,
    origin: Origin,
) -> Result<Generated> {
    let content_hash = draft.hash();
    let previous = latest(tx, candidate_id)?;
    if let Some(report) = &previous {
        if report.content_hash == content_hash {
            return Ok(Generated {
                id: report.id.clone(),
                report_no: report.report_no,
                created: false,
            });
        }
    }
    let (cost, scenarios) = draft.record(tx, actor)?;
    let content = draft.content(cost.as_deref(), scenarios.as_deref());
    crate::require_reference(tx, "ops_candidates", Some(candidate_id))?;
    crate::require_reference(tx, "ops_calculations", cost.as_deref())?;
    crate::require_reference(tx, "ops_calculations", scenarios.as_deref())?;
    let id = new_id();
    let report_no = previous.map_or(0, |report| report.report_no) + 1;
    let options = draft.options();
    tx.execute(
        "INSERT INTO ops_reports
            (uid, candidate_id, report_no, round, template_version, origin, ship_on, channel,
             daily_sales, cost_calculation_id, scenario_calculation_id, content, content_hash,
             updated_by, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            id,
            candidate_id,
            report_no,
            round,
            render::TEMPLATE_VERSION,
            origin.as_str(),
            options.ship_on.to_string(),
            options.channel,
            options.daily_sales,
            cost,
            scenarios,
            content.to_string(),
            content_hash,
            actor.to_string(),
            now()
        ],
    )?;
    let detail = json!({
        "candidateId": candidate_id,
        "reportNo": report_no,
        "origin": origin.as_str(),
        "shipOn": options.ship_on.to_string(),
        "contentHash": content_hash,
    });
    audit::created_with(tx, actor, ("ops_reports", &id, 1), &detail)?;
    Ok(Generated {
        id,
        report_no,
        created: true,
    })
}

fn local_today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// 该任务的风险判定。`today` 是本地日期，风险规则按当天生效的版本。
fn risks(conn: &Connection, task_id: &str, today: NaiveDate) -> Result<RiskReview> {
    let mut reviews = shortlist::risk_reviews_on(conn, Some(task_id), today)?;
    Ok(reviews.remove(task_id).unwrap_or_default())
}

/// 任务进入评审时，为每个未被排除的候选生成一版。发货日取成本段落引用的最近一份成本试算，
/// 同时引用的首批方案按下单日计算，不能当发货日。
pub(crate) fn generate_for_review(
    tx: &Transaction<'_>,
    task_id: &str,
    excluded: &BTreeSet<String>,
) -> Result<()> {
    let round = round(tx, task_id)?;
    let mut boards = Boards::default();
    for candidate in candidates::list(tx, task_id)? {
        if excluded.contains(&candidate.id) {
            continue;
        }
        let drafts = tools::report::drafts(tx, task_id, &candidate.id, round)
            .map_err(|error| error.message.to_string())?;
        let mut trial = None;
        for id in drafts
            .get("cost")
            .into_iter()
            .flat_map(|d| &d.basis.calculations)
        {
            let cited = param_store::get_calculation(tx, id)?;
            if cited.kind == "cost.estimate" {
                trial = trial.max(Some((cited.id, cited.as_of)));
            }
        }
        let (_, ship_on) = trial.ok_or_else(|| not_generated("成本段落没有引用试算。"))?;
        let options = ReportOptions {
            ship_on: ship_on
                .parse()
                .map_err(|_| not_generated("成本试算的发货日无效。"))?,
            channel: None,
            daily_sales: None,
            peak_start_on: None,
        };
        let board = boards.get(tx, task_id, &options)?;
        let draft = Draft::prepare(tx, board, &candidate.id, round, &options)?;
        save(
            tx,
            &Actor::Platform,
            &draft,
            &candidate.id,
            round,
            Origin::Review,
        )?;
    }
    Ok(())
}

/// 确认费率重算后，为已有报告、还在评审或排雷的候选按新的发货日另存一版。
/// 其他生成条件沿用上一版；方案里已经没有原来的渠道时改用方案的首选渠道。
pub(crate) fn generate_for_rates(
    tx: &Transaction<'_>,
    actor: &Actor,
    candidate_ids: &[&str],
    ship_on: NaiveDate,
) -> Result<()> {
    let mut boards = Boards::default();
    for id in candidate_ids {
        let Some(previous) = latest(tx, id)? else {
            continue;
        };
        let task = tasks::get(tx, &shortlist::candidate_task(tx, id)?)?;
        if !in_review(task.status)
            || task.hold == Some(Hold::Cancelled)
            || finalized(tx, id)?
            || verdict::active(tx, id)?.is_some_and(|d| d.decision == Verdict::Drop)
            || risks(tx, &task.id, local_today())?.excludes(id)
        {
            continue;
        }
        let round = round(tx, &task.id)?;
        let mut options = ReportOptions {
            ship_on,
            ..previous.options
        };
        let board = boards.get(tx, &task.id, &options)?;
        if !Draft::prepare(tx, board, id, round, &options)?.channel_known() {
            options.channel = None;
        }
        let board = boards.get(tx, &task.id, &options)?;
        let draft = Draft::prepare(tx, board, id, round, &options)?;
        save(tx, actor, &draft, id, round, Origin::RateUpdate)?;
    }
    Ok(())
}

/// 人按指定的发货日、渠道和日销生成一版。内容没有变化时返回最新版。
pub fn generate(
    conn: &mut Connection,
    actor: &Actor,
    candidate_id: &str,
    options: &ReportOptions,
) -> Result<Generated> {
    actor.require_human("生成报告").map_err(not_generated)?;
    transact(conn, |tx| {
        let task_id = shortlist::candidate_task(tx, candidate_id).map_err(not_generated)?;
        let task = tasks::get(tx, &task_id)?;
        if let Some(reason) = task_lock(&task) {
            return Err(not_generated(reason));
        }
        if finalized(tx, candidate_id)? {
            return Err(not_generated("该产品已定款，不再生成新版本。"));
        }
        if risks(tx, &task_id, local_today())?.excludes(candidate_id) {
            return Err(not_generated("该产品已被风险规则排除，不生成报告。"));
        }
        let round = round(tx, &task_id)?;
        let board = Board::read(tx, &task_id, options).map_err(not_generated)?;
        let draft = Draft::prepare(tx, &board, candidate_id, round, options)?;
        if !draft.channel_known() {
            return Err(not_generated("该产品的已确认方案不含所选渠道。").at("channel"));
        }
        save(tx, actor, &draft, candidate_id, round, Origin::Manual)
    })
}

// ---------- 状态 ----------

fn in_review(stage: Stage) -> bool {
    matches!(
        stage,
        Stage::Reviewing | Stage::Undecided | Stage::Kept | Stage::Vetting
    )
}

/// 任务现在不能评审的原因。
fn task_lock(task: &Task) -> Option<&'static str> {
    match (task.hold, task.status) {
        (Some(Hold::Paused), _) => Some("任务已暂停，请先在任务看板继续。"),
        (Some(Hold::Cancelled), _) => Some("任务已取消。"),
        (Some(Hold::Exception), _) => Some("任务有未处理的异常，请先在任务看板处理。"),
        (None, Stage::Dropped) => Some("任务已砍，结论不能再改。"),
        (None, Stage::Finalized) => Some("任务已定款，不能再改。"),
        (None, stage) if in_review(stage) => None,
        (None, _) => Some("任务还没有进入评审。"),
    }
}

pub(crate) fn finalized(conn: &Connection, candidate_id: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM ops_finalizations WHERE candidate_id = ?1 AND deleted = 0)",
        [candidate_id],
        |r| r.get(0),
    )?)
}

/// 一版报告及其当前状态。读取和写入共用同一套限制。
struct Target {
    report: Stored,
    task: Task,
    latest: bool,
    finalized: bool,
}

impl Target {
    fn read(tx: &Transaction<'_>, report_id: &str) -> Result<Self> {
        let report = find(tx, report_id)?;
        let task = tasks::get(tx, &shortlist::candidate_task(tx, &report.candidate_id)?)?;
        let latest = latest(tx, &report.candidate_id)?.is_some_and(|last| last.id == report.id);
        Ok(Self {
            latest,
            finalized: finalized(tx, &report.candidate_id)?,
            report,
            task,
        })
    }

    /// 还会继续评审的版本才核对数据、日期、排除和评分规则有没有变化，其余只供查看。
    fn changing(&self) -> bool {
        self.latest && !self.finalized && in_review(self.task.status)
    }

    /// 评分之后规则换了版本，旧分数不能再算通过。
    fn rescore(&self, score: Option<&param_store::CalculationRecord>, now: &ParamSnapshot) -> bool {
        self.changing() && score.is_some_and(|score| scoring_rules_changed(score, now))
    }

    fn lock(&self) -> Option<&'static str> {
        if self.finalized {
            Some("该产品已定款，不能再改。")
        } else if !self.latest {
            Some("这不是最新版，请在最新版上操作。")
        } else {
            task_lock(&self.task)
        }
    }

    fn open(tx: &Transaction<'_>, report_id: &str) -> Result<Self> {
        let target = Self::read(tx, report_id)?;
        match target.lock() {
            Some(reason) => Err(changed(reason)),
            None => Ok(target),
        }
    }

    fn snapshot(&self, tx: &Transaction<'_>) -> Result<ParamSnapshot> {
        let records = param_store::records(tx)?;
        Ok(ParamSnapshot::resolve(
            &records,
            self.report.options.ship_on,
        ))
    }
}

/// 风险排除结果变化时，在写入它的同一事务里重新核对任务阶段。
pub(crate) fn recheck_stage(
    tx: &Transaction<'_>,
    actor: &Actor,
    task_id: &str,
) -> std::result::Result<(), String> {
    let task = tasks::get(tx, task_id)?;
    if task.module != tasks::Module::Selection {
        return Ok(());
    }
    verdict::settle(tx, actor, &task, local_today()).map_err(|error| error.message)
}

// ---------- 综合评分与门禁 ----------

const DIMENSIONS: [(&str, &str); 6] = [
    ("market_top5", "市场与 Top5"),
    ("demand_keywords", "需求与关键词"),
    ("competition_entry", "竞争与进入"),
    ("product_differentiation", "产品与差异化"),
    ("economics_cash", "经济性与现金流"),
    ("execution_compliance", "执行与合规"),
];

const SCORE_KIND: &str = "selection.score";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dimension {
    pub code: String,
    pub label: &'static str,
    pub max: String,
    pub min: String,
    pub param: ParamRefView,
}

/// 六个维度的满分和最低分。用各维度最低分走一遍评分，由核心核对参数是否完整。
fn dimensions(snapshot: &ParamSnapshot) -> std::result::Result<Vec<Dimension>, String> {
    let key = ParamKey::new(SCREEN_RULE_TABLE, "score_dimensions");
    let (config, reference) = snapshot.json(&key).map_err(|error| error.to_string())?;
    let number = |value: &Value| match value {
        Value::Number(number) => number.to_string().parse::<Decimal>().ok(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    };
    let lowest: Vec<DimensionScore> = config
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(DimensionScore {
                code: entry["code"].as_str()?.into(),
                score: number(&entry["min"])?,
            })
        })
        .collect();
    let checked = selection::score(&lowest, snapshot).map_err(|error| error.to_string())?;
    Ok(checked
        .result
        .dimensions
        .into_iter()
        .map(|dimension| Dimension {
            label: dimension_label(&dimension.code),
            max: d(dimension.max),
            min: d(dimension.min),
            code: dimension.code,
            param: ParamRefView::from(&reference),
        })
        .collect())
}

fn dimension_label(code: &str) -> &'static str {
    DIMENSIONS
        .iter()
        .find(|(known, _)| *known == code)
        .map_or("未知维度", |(_, label)| label)
}

fn band_text(band: ScoreBand) -> &'static str {
    match band {
        ScoreBand::Eliminated => "eliminated",
        ScoreBand::NeedsEvidence => "needsEvidence",
        ScoreBand::Conditional => "conditional",
        ScoreBand::Strong => "strong",
    }
}

fn parse_band(text: &str) -> Option<ScoreBand> {
    [
        ScoreBand::Eliminated,
        ScoreBand::NeedsEvidence,
        ScoreBand::Conditional,
        ScoreBand::Strong,
    ]
    .into_iter()
    .find(|band| band_text(*band) == text)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DimensionInput {
    pub code: String,
    pub score: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScoreInput {
    pub report_id: String,
    /// 读取时的评分，本版还没有评分时为空。
    pub calculation_id: Option<String>,
    pub scores: Vec<DimensionInput>,
}

/// 人为六个维度打分并写依据，平台核对范围，计算总分、档位和 G8。
pub fn score(conn: &mut Connection, actor: &Actor, input: &ScoreInput) -> Result<()> {
    actor.require_human("综合评分").map_err(invalid_score)?;
    transact(conn, |tx| {
        let target = Target::open(tx, &input.report_id)?;
        let snapshot = target.snapshot(tx)?;
        let dimensions = dimensions(&snapshot).map_err(invalid_score)?;
        if input.scores.len() != dimensions.len() {
            return Err(invalid_score("请为全部六个维度各打一个分。"));
        }
        let mut scores = Vec::new();
        let mut basis = Vec::new();
        for Dimension {
            code, label, max, ..
        } in &dimensions
        {
            let given = input
                .scores
                .iter()
                .find(|given| given.code == *code)
                .ok_or_else(|| invalid_score(format!("请为「{label}」打分。")))?;
            let score = Some(given.score.as_str())
                .filter(|s| s.len() <= 6 && s.bytes().all(|c| c.is_ascii_digit() || c == b'.'))
                .and_then(|s| Decimal::from_str_exact(s).ok())
                .filter(|v| v.scale() <= 2 && max.parse().is_ok_and(|max| *v <= max))
                .ok_or_else(|| {
                    invalid_score(format!(
                        "「{label}」的得分须在 0–{max} 之间，最多两位小数。"
                    ))
                    .at(format!("{code}-score"))
                })?;
            basis.push(DimensionInput {
                code: code.clone(),
                score: d(score),
                reason: review_reason(&given.reason, &format!("「{label}」的打分依据"))
                    .map_err(|message| invalid_score(message).at(format!("{code}-reason")))?,
            });
            scores.push(DimensionScore {
                code: code.clone(),
                score,
            });
        }
        let basis = json!(basis);
        let last = scored(tx, &target.task.id, &target.report.id)?;
        // 原样重发不另存评分。换过规则后必须先读到当前评分，再由人重新确认。
        if last.as_ref().is_some_and(|last| {
            last.input["scores"] == basis && !target.rescore(Some(last), &snapshot)
        }) {
            return Ok(());
        }
        if last.as_ref().map(|last| &last.id) != input.calculation_id.as_ref() {
            return Err(changed("评分已被更新，请刷新后重试。"));
        }
        let Calculation {
            result,
            mut breakdown,
        } = selection::score(&scores, &snapshot).map_err(|e| invalid_score(e.to_string()))?;
        for line in &mut breakdown.lines {
            if let Some(code) = line.item.strip_prefix("评分 ") {
                line.item = format!("评分：{}", dimension_label(code));
            }
        }
        let output = json!({
            "total": d(result.total),
            "band": band_text(result.band),
            "g8Pass": result.g8_pass,
            "dimensions": result.dimensions.iter().map(|dimension| json!({
                "code": dimension.code,
                "label": dimension_label(&dimension.code),
                "score": d(dimension.score),
                "max": d(dimension.max),
                "min": d(dimension.min),
                "meetsMin": dimension.meets_min,
            })).collect::<Vec<_>>(),
        });
        param_store::record_calculation_in(
            tx,
            actor,
            Some(target.task.id),
            SCORE_KIND,
            &json!({
                "reportId": target.report.id,
                "candidateId": target.report.candidate_id,
                "scores": basis,
            }),
            &Calculation {
                result: output,
                breakdown,
            },
        )?;
        Ok(())
    })
}

/// 该版最新的一次评分。
fn scored(
    conn: &Connection,
    task_id: &str,
    report_id: &str,
) -> Result<Option<param_store::CalculationRecord>> {
    let id: Option<String> = conn
        .query_row(
            "SELECT uid FROM ops_calculations
             WHERE task_id = ?1 AND kind = ?2 AND deleted = 0
               AND json_extract(input, '$.reportId') = ?3
             ORDER BY id DESC LIMIT 1",
            params![task_id, SCORE_KIND, report_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(id
        .map(|id| param_store::get_calculation(conn, &id))
        .transpose()?)
}

fn score_view(record: &param_store::CalculationRecord) -> Value {
    let mut dimensions = record.output["dimensions"].clone();
    let inputs = record.input["scores"].as_array().into_iter().flatten();
    for (dimension, input) in dimensions.as_array_mut().into_iter().flatten().zip(inputs) {
        dimension["reason"] = input["reason"].clone();
    }
    json!({
        "calculationId": record.id,
        "total": record.output["total"],
        "band": record.output["band"],
        "g8Pass": record.output["g8Pass"],
        "dimensions": dimensions,
        "lines": record.breakdown,
        "scoredBy": record.calculated_by,
        "scoredAt": record.calculated_at,
    })
}

fn score_result(record: &param_store::CalculationRecord) -> Option<ScoreResult> {
    let output = &record.output;
    Some(ScoreResult {
        total: output["total"].as_str()?.parse().ok()?,
        dimensions: Vec::new(),
        band: parse_band(output["band"].as_str()?)?,
        g8_pass: output["g8Pass"].as_bool()?,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConclusionView {
    /// 任一门禁失败即为淘汰，不被评分抵消。
    pub band: &'static str,
    pub failed_gates: Vec<String>,
    pub open_gates: Vec<String>,
}

const GATES: [(&str, Gate); 9] = [
    ("G1", Gate::G1),
    ("G2", Gate::G2),
    ("G3", Gate::G3),
    ("G4", Gate::G4),
    ("G5", Gate::G5),
    ("G6", Gate::G6),
    ("G7", Gate::G7),
    ("G8", Gate::G8),
    ("G9", Gate::G9),
];

const RESCORE: &str = "评分规则已变化，请重新评分。";

/// 该版的 G1–G9。G1–G7 是生成时的快照，G8 取该版评分，G9 在采购后的测品阶段才开始。
/// `rescore` 见 [`Target::rescore`]。
fn all_gates(
    report: &Stored,
    score: Option<&param_store::CalculationRecord>,
    rescore: bool,
) -> Vec<GateView> {
    let mut gates = report.gates.clone();
    let mut g8 = GateView::new("G8", "综合评分", &[]);
    match score {
        None => g8.add("pending", "尚未综合评分。"),
        Some(_) if rescore => g8.add("pending", RESCORE),
        Some(record) => {
            let output = &record.output;
            let total = output["total"].as_str().unwrap_or_default();
            match (output["band"].as_str(), output["g8Pass"].as_bool()) {
                (Some("eliminated"), _) => {
                    g8.add("exclude", format!("总分 {total}，落入淘汰档。"));
                }
                (_, Some(true)) => {}
                (Some("needsEvidence"), _) => {
                    g8.add("review", format!("总分 {total}，未到有条件通过线。"));
                }
                _ => {}
            }
            for dimension in output["dimensions"].as_array().into_iter().flatten() {
                if dimension["meetsMin"] == false {
                    let text = |field: &str| dimension[field].as_str().unwrap_or_default();
                    g8.add(
                        "review",
                        format!(
                            "{} {} 分，低于最低分 {}。",
                            text("label"),
                            text("score"),
                            text("min")
                        ),
                    );
                }
            }
        }
    }
    gates.push(g8);
    gates.push(GateView {
        status: "notStarted".into(),
        reasons: vec!["定款并采购后才开始测品，不影响定款。".into()],
        ..GateView::new("G9", "测品", &[])
    });
    gates
}

fn conclusion(
    gates: &[GateView],
    score: &param_store::CalculationRecord,
) -> Option<ConclusionView> {
    let statuses: Vec<(Gate, RuleStatus)> = gates
        .iter()
        .filter(|view| view.gate != "G8")
        .filter_map(|view| {
            let (_, gate) = GATES.iter().find(|(code, _)| *code == view.gate)?;
            let status = match view.status.as_str() {
                "pass" => RuleStatus::Pass,
                "review" => RuleStatus::Review,
                "exclude" => RuleStatus::Exclude,
                _ => RuleStatus::Pending,
            };
            Some((*gate, status))
        })
        .collect();
    let result = selection::conclude(&statuses, &score_result(score)?);
    let codes = |gates: Vec<Gate>| {
        gates
            .into_iter()
            .filter_map(|gate| GATES.iter().find(|(_, known)| *known == gate))
            .map(|(code, _)| (*code).to_string())
            .collect()
    };
    Some(ConclusionView {
        band: band_text(result.band),
        failed_gates: codes(result.failed_gates),
        open_gates: codes(result.open_gates),
    })
}

// ---------- 评审 ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub id: String,
    pub version: i64,
    pub reviewer: String,
    pub rating: i64,
    pub comment: String,
    pub updated_at: String,
}

const REVIEW_COLUMNS: &str = "uid, version, reviewer, rating, comment, updated_at";

fn review_row(r: &Row<'_>) -> rusqlite::Result<Review> {
    Ok(Review {
        id: r.get(0)?,
        version: r.get(1)?,
        reviewer: r.get(2)?,
        rating: r.get(3)?,
        comment: r.get(4)?,
        updated_at: r.get(5)?,
    })
}

fn reviews(conn: &Connection, report_id: &str) -> Result<Vec<Review>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {REVIEW_COLUMNS} FROM ops_report_reviews
         WHERE report_id = ?1 AND deleted = 0 ORDER BY id"
    ))?;
    let rows = stmt.query_map([report_id], review_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn average(reviews: &[Review]) -> Option<String> {
    let total: i64 = reviews.iter().map(|review| review.rating).sum();
    let mean = Decimal::from(total).checked_div(Decimal::from(reviews.len()))?;
    Some(d(mean.round_dp(2)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewInput {
    pub report_id: String,
    /// 自填的名字，同一版里一个名字一条评分。
    pub reviewer: String,
    pub rating: i64,
    pub comment: String,
    /// 新评审人为空；修改时带回读到的版本。
    pub version: Option<i64>,
}

pub fn review(conn: &mut Connection, actor: &Actor, input: &ReviewInput) -> Result<()> {
    actor.require_human("评审").map_err(invalid_review)?;
    let reviewer = input.reviewer.trim();
    if !tools::text_ok(reviewer, 80) || reviewer.contains(['\n', '\t']) {
        return Err(invalid_review("评审人名字需要 1–80 个字，不能包含凭据。").at("reviewer"));
    }
    if !(1..=5).contains(&input.rating) {
        return Err(invalid_review("评分须为 1–5 的整数。").at("rating"));
    }
    let comment = input.comment.trim();
    if !comment.is_empty() && !tools::text_ok(comment, 1000) {
        return Err(invalid_review("意见不能超过 1000 字或包含凭据。").at("comment"));
    }
    transact(conn, |tx| {
        let target = Target::open(tx, &input.report_id)?;
        let read = || {
            tx.query_row(
                &format!(
                    "SELECT {REVIEW_COLUMNS} FROM ops_report_reviews
                     WHERE report_id = ?1 AND reviewer = ?2 AND deleted = 0"
                ),
                [target.report.id.as_str(), reviewer],
                review_row,
            )
            .optional()
        };
        let before = read()?;
        match (&before, input.version) {
            (None, None) => {
                let id = new_id();
                tx.execute(
                    "INSERT INTO ops_report_reviews
                        (uid, report_id, reviewer, rating, comment, updated_by, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        id,
                        target.report.id,
                        reviewer,
                        input.rating,
                        comment,
                        actor.to_string(),
                        now()
                    ],
                )?;
                audit::created(tx, actor, "ops_report_reviews", &id, 1)?;
                Ok(())
            }
            (Some(before), Some(version)) if before.version == version => {
                if before.rating == input.rating && before.comment == comment {
                    return Ok(());
                }
                let updated = tx.execute(
                    "UPDATE ops_report_reviews SET rating = ?3, comment = ?4,
                        version = version + 1, updated_by = ?5, updated_at = ?6
                     WHERE uid = ?1 AND version = ?2 AND deleted = 0",
                    params![
                        before.id,
                        version,
                        input.rating,
                        comment,
                        actor.to_string(),
                        now()
                    ],
                )?;
                expect_current(updated).map_err(changed)?;
                let after = read()?.ok_or_else(|| changed("评分已被更新，请刷新后重试。"))?;
                let entity = ("ops_report_reviews", after.id.as_str(), after.version);
                audit::updated(tx, actor, entity, before, &after)?;
                Ok(())
            }
            (Some(_), None) => {
                Err(changed("这个名字在本版已有评分，请刷新后修改那一条。").at("reviewer"))
            }
            _ => Err(changed("评分已被更新，请刷新后重试。")),
        }
    })
}

// ---------- 读取 ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRef {
    pub id: String,
    pub title: String,
    pub stage: Stage,
    pub hold: Option<Hold>,
    pub version: i64,
}

impl From<&Task> for TaskRef {
    fn from(task: &Task) -> Self {
        Self {
            id: task.id.clone(),
            title: task.title.clone(),
            stage: task.status,
            hold: task.hold,
            version: task.version,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportVersion {
    pub id: String,
    pub report_no: i64,
    pub origin: String,
    pub ship_on: String,
    /// 渠道和日销为空表示按产品方案。
    pub channel: Option<String>,
    pub daily_sales: Option<String>,
    pub created_by: String,
    pub created_at: String,
    pub ratings: usize,
    pub average_rating: Option<String>,
    pub total: Option<String>,
    pub band: Option<&'static str>,
}

/// 按该版的计划发货日核对评分时引用的规则。总览、报告和对比都不把旧评分当作新结论。
fn scoring_rules_changed(score: &param_store::CalculationRecord, now: &ParamSnapshot) -> bool {
    score
        .param_refs
        .as_array()
        .into_iter()
        .flatten()
        .any(|used| {
            let text = |field: &str| used[field].as_str().unwrap_or_default();
            let current = now.get(&ParamKey::new(text("table"), text("key")));
            current.map_or(true, |rule| {
                used["id"] != rule.id || used["version"] != rule.version
            })
        })
}

fn version_summary(
    report: &Stored,
    score: Option<&param_store::CalculationRecord>,
    reviews: &[Review],
    conclusion: Option<&ConclusionView>,
) -> ReportVersion {
    ReportVersion {
        id: report.id.clone(),
        report_no: report.report_no,
        origin: report.origin.clone(),
        ship_on: report.options.ship_on.to_string(),
        channel: report.options.channel.clone(),
        daily_sales: report.options.daily_sales.clone(),
        created_by: report.created_by.clone(),
        created_at: report.created_at.clone(),
        ratings: reviews.len(),
        average_rating: average(reviews),
        total: score.and_then(|s| s.output["total"].as_str().map(String::from)),
        band: conclusion.map(|c| c.band),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateReports {
    pub candidate_id: String,
    pub asin: String,
    pub marketplace: String,
    pub title: String,
    /// 被风险规则排除，不生成报告。
    pub excluded: bool,
    /// 排除的原因，写明是哪条风险。没有被排除时为空。
    pub exclusion_reasons: Vec<String>,
    /// P2 已判为「排除」，不能改判也不能放行。
    pub ruled_out: bool,
    /// 新的在前。
    pub versions: Vec<ReportVersion>,
    pub decision: Option<verdict::DecisionView>,
    pub finalized: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportOverview {
    pub task: TaskRef,
    pub access: Access,
    pub candidates: Vec<CandidateReports>,
}

fn access(conn: &Connection, store: &impl OwnerStore) -> Result<Access> {
    rates::access(conn, store).map_err(|error| error.message.into())
}

/// 一个选品任务下每个候选的报告版本和当前结论。
pub fn overview(
    conn: &mut Connection,
    store: &impl OwnerStore,
    task_id: &str,
    today: NaiveDate,
) -> Result<ReportOverview> {
    let tx = conn.transaction()?;
    let task = tasks::get(&tx, task_id)?;
    if task.module != tasks::Module::Selection {
        return Err("请选择选品任务。".to_string().into());
    }
    let risks = risks(&tx, task_id, today)?;
    let mut rows = Vec::new();
    // 同一任务的各候选共用参数记录，仅需为最新、仍在评审的评分解析快照。
    let mut rules = None;
    for candidate in candidates::list(&tx, task_id)? {
        let mut stmt = tx.prepare(
            "SELECT uid FROM ops_reports WHERE candidate_id = ?1 AND deleted = 0
             ORDER BY report_no DESC",
        )?;
        let ids = stmt
            .query_map([&candidate.id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut versions = Vec::new();
        let mut title = None;
        let is_final = finalized(&tx, &candidate.id)?;
        for id in ids {
            let report = find(&tx, &id)?;
            let ratings = reviews(&tx, &id)?;
            let score = scored(&tx, task_id, &id)?;
            let check_rules = versions.is_empty() && !is_final && in_review(task.status);
            let rescore = if let Some(score) = score.as_ref().filter(|_| check_rules) {
                let records = match &rules {
                    Some(records) => records,
                    None => rules.insert(param_store::records(&tx)?),
                };
                scoring_rules_changed(
                    score,
                    &ParamSnapshot::resolve(records, report.options.ship_on),
                )
            } else {
                false
            };
            let verdict = score
                .as_ref()
                .filter(|_| !rescore)
                .and_then(|s| conclusion(&all_gates(&report, Some(s), false), s));
            versions.push(version_summary(
                &report,
                score.as_ref(),
                &ratings,
                verdict.as_ref(),
            ));
            title = title.or(report.title);
        }
        rows.push(CandidateReports {
            asin: candidate.asin,
            marketplace: candidate.marketplace,
            title: title.unwrap_or(candidate.title),
            excluded: risks.excludes(&candidate.id),
            exclusion_reasons: risks.reasons(&candidate.id),
            ruled_out: risks.rules_out(&candidate.id),
            versions,
            decision: verdict::active(&tx, &candidate.id)?,
            finalized: is_final,
            candidate_id: candidate.id,
        });
    }
    Ok(ReportOverview {
        access: access(&tx, store)?,
        task: TaskRef::from(&task),
        candidates: rows,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportView {
    pub version: ReportVersion,
    pub candidate_id: String,
    pub task: TaskRef,
    pub access: Access,
    pub latest: bool,
    /// 按当前数据和参数重新渲染，结果与本版不同。只对还会继续评审的最新版判断。
    pub stale: bool,
    /// 计划发货日早于今天，同样只对最新版判断。
    pub ship_passed: bool,
    pub locked_reason: Option<&'static str>,
    pub content: Value,
    pub gates: Vec<GateView>,
    pub dimensions: Vec<Dimension>,
    pub dimensions_reason: Option<String>,
    pub score: Option<Value>,
    pub previous_score: Option<Value>,
    pub conclusion: Option<ConclusionView>,
    pub reviews: Vec<Review>,
    pub average_rating: Option<String>,
    pub decision: Option<verdict::DecisionView>,
    /// 现在不能选「留」的原因。「待定」「砍」不受影响。
    pub keep_blockers: Vec<Blocker>,
    pub history: Vec<verdict::DecisionView>,
    pub vetting: Vec<verdict::VettingItem>,
    pub handoff: Value,
    pub finalization: Option<Value>,
    pub blockers: Vec<Blocker>,
}

/// 数据、草稿或参数在该版生成后有变化。
fn is_stale(tx: &Transaction<'_>, target: &Target) -> Result<bool> {
    if !target.changing() {
        return Ok(false);
    }
    let report = &target.report;
    let board = Board::read(tx, &target.task.id, &report.options)?;
    let round = round(tx, &target.task.id)?;
    let draft = Draft::prepare(tx, &board, &report.candidate_id, round, &report.options)?;
    Ok(draft.hash() != report.content_hash)
}

/// 同一候选上一次评分的内容，只供界面预填。
fn previous_score(conn: &Connection, target: &Target) -> Result<Option<Value>> {
    let found: Option<(String, i64)> = conn
        .query_row(
            "SELECT c.uid, r.report_no FROM ops_calculations c
             JOIN ops_reports r ON r.uid = json_extract(c.input, '$.reportId')
             WHERE c.task_id = ?1 AND c.kind = ?2 AND c.deleted = 0
               AND r.candidate_id = ?3 AND r.report_no < ?4
             ORDER BY r.report_no DESC, c.id DESC LIMIT 1",
            params![
                target.task.id,
                SCORE_KIND,
                target.report.candidate_id,
                target.report.report_no
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((id, report_no)) = found else {
        return Ok(None);
    };
    let record = param_store::get_calculation(conn, &id)?;
    Ok(Some(
        json!({ "reportNo": report_no, "scores": record.input["scores"] }),
    ))
}

/// 读取一版报告的内容、门禁、评分、评审、结论和定款条件。`today` 是本地日期。
pub fn get(
    conn: &mut Connection,
    store: &impl OwnerStore,
    report_id: &str,
    today: NaiveDate,
) -> Result<ReportView> {
    let tx = conn.transaction()?;
    let access = access(&tx, store)?;
    let target = Target::read(&tx, report_id)?;
    let score = scored(&tx, &target.task.id, report_id)?;
    let state = verdict::State::read(&tx, &target, score.as_ref(), today)?;
    let candidate_id = &target.report.candidate_id;
    let finalization = verdict::finalization(&tx, candidate_id)?;
    // 定款后显示当时交接的方案，之后参数和证据再变也不影响它。
    let (plan, plan_blocker) = match &finalization {
        Some(done) => (Some(done["plan"].clone()), None),
        None => handoff::first_batch(&tx, &target.task, candidate_id, today)?,
    };
    let missing = plan_blocker.as_ref().filter(|_| plan.is_none());
    let plan_reason = missing.map(|blocker| blocker.message.clone());
    // 没有定款的产品在任务结束后也不能再换方案，界面要写明，不引导去重新测算。
    let closed = finalization.is_none() && target.task.status.closed();
    let blockers = state.blockers(plan_blocker);
    let (dimensions, dimensions_reason) = match dimensions(&target.snapshot(&tx)?) {
        Ok(dimensions) => (dimensions, None),
        Err(reason) => (Vec::new(), Some(reason)),
    };
    let reviews = reviews(&tx, report_id)?;
    let mut content = content(&tx, report_id)?;
    // 旧版沿用当时的对标数量。早期报告没有记录模板，无效参数另由阻止项拦住。
    let template = template::saved(&content)
        .or_else(|| state.template.as_ref().ok().cloned())
        .unwrap_or_else(template::builtin);
    if let Some(fields) = content.as_object_mut() {
        fields.remove("gates");
        fields.remove("vettingTemplate");
    }
    let conclusion = score
        .as_ref()
        .filter(|_| !state.rescore)
        .and_then(|score| conclusion(&state.gates, score));
    Ok(ReportView {
        version: version_summary(
            &target.report,
            score.as_ref(),
            &reviews,
            conclusion.as_ref(),
        ),
        candidate_id: target.report.candidate_id.clone(),
        task: TaskRef::from(&target.task),
        access,
        latest: target.latest,
        stale: state.stale,
        ship_passed: state.ship_passed,
        locked_reason: target.lock(),
        content,
        conclusion,
        keep_blockers: state.keep_blockers(),
        dimensions,
        dimensions_reason,
        score: score.as_ref().map(score_view),
        previous_score: previous_score(&tx, &target)?,
        average_rating: average(&reviews),
        reviews,
        history: verdict::history(&tx, &target.report.candidate_id)?,
        handoff: json!({
            "competitorMin": template.competitor_min,
            "competitorMax": template.competitor_max,
            "plan": plan,
            "planReason": plan_reason,
            "closed": closed,
        }),
        finalization,
        blockers,
        gates: state.gates,
        decision: state.decision,
        vetting: state.vetting,
    })
}
