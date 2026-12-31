//! 发货日历：某渠道哪天发货、几号到仓、几号上架，以及要赶在某天前上架，最晚哪天发。
//!
//! 首批方案的「最晚发出日」（#61）和报告的「最晚发货日」（#68）都由这里给出。
//! 两边传同样的淡旺季、报价记录和计划日参数，日期和说明就相同。
//!
//! 核对某天发货用当天有效的报价。当天没有时，用计划日（首批方案是下单日）有效的同时段报价估算，
//! 并写明发货前要重新询价。计划日也没有的日子跳过并写明，不借用另一个时段的时效。
use std::collections::BTreeSet;

use chrono::NaiveDate;
use serde::Deserialize;

use super::rules::Receiving;
use super::schedule::{add, sub};
use crate::cost::detail::{bad, invalid, Result};
use crate::cost::freight::transit_days;
use crate::cost::Season;
use crate::{BreakdownLine, CoreError, ParamKey, ParamRecord, ParamRef, ParamSnapshot};

/// 一段淡旺季，到下一段开始为止。
#[derive(Debug, Clone, PartialEq)]
pub struct SeasonSpan {
    pub from: NaiveDate,
    /// 时段和它的出处，没有出处时为空。参数没有覆盖这一段时是原因。
    pub season: Result<(Season, Option<ParamRef>)>,
}

impl SeasonSpan {
    /// 由 `cost_rule/season` 各条记录的生效期拼出，第一段从能表示的最早一天起。
    pub fn read(records: &[ParamRecord]) -> Vec<Self> {
        let key = ParamKey::new("cost_rule", "season");
        let records: Vec<_> = records.iter().filter(|r| r.key == key).cloned().collect();
        let read = |from| {
            let on = ParamSnapshot::resolve(&records, from);
            let (value, source) = on.json(&key)?;
            match Season::deserialize(value) {
                Ok(season) => Ok((season, Some(source))),
                Err(_) => Err(bad(&source, "须为 off_peak 或 peak")),
            }
        };
        let changes = changes(&records).into_iter();
        changes
            .map(|from| Self {
                from,
                season: read(from),
            })
            .collect()
    }
}

/// 参数会变的日子，两次变化之间每天都一样。最早一段之前什么都没有，也算一段。
fn changes(records: &[ParamRecord]) -> BTreeSet<NaiveDate> {
    let ends = records
        .iter()
        .flat_map(|r| [Some(r.effective_from), r.effective_to]);
    [NaiveDate::MIN].into_iter().chain(ends.flatten()).collect()
}

/// 最晚发货日和它的依据。
#[derive(Debug, Clone, PartialEq)]
pub struct LatestShip {
    pub ship_on: NaiveDate,
    /// 那天用的报价。
    pub quote: ParamRef,
    pub lines: Vec<BreakdownLine>,
    /// 这个日期的前提，明细里也写了。
    pub notes: Vec<String>,
}

/// 某渠道某时段的一份报价。
#[derive(Clone)]
pub(super) struct Quote {
    pub transit_days: u32,
    pub source: ParamRef,
    /// 只含这一份报价，计价时用它。
    pub params: ParamSnapshot,
}

impl Quote {
    fn read(channel: &str, season: Season, on: &ParamSnapshot) -> Result<Self> {
        let (transit_days, source) = transit_days(channel, season, on)?;
        let record = on.get(&source.key)?.clone();
        Ok(Self {
            transit_days,
            params: ParamSnapshot::resolve(&[record], source.effective_from),
            source,
        })
    }
}

/// 没有可用报价的原因。
#[derive(Clone)]
pub(super) struct Unquoted {
    /// 那段日子第一天的情况。
    on: CoreError,
    /// 计划日的情况。同一渠道各段的原因都写它，不会只差一个日期就重复列。
    pub planned: CoreError,
}

impl From<CoreError> for Box<Unquoted> {
    fn from(error: CoreError) -> Self {
        Box::new(Unquoted {
            on: error.clone(),
            planned: error,
        })
    }
}

/// 时段和报价都不变的一段日子，到下一段开始为止。
struct Span {
    from: NaiveDate,
    season: Result<(Season, Option<ParamRef>)>,
    quote: std::result::Result<Quote, Box<Unquoted>>,
    /// 两个时段的报价里最短的时效。
    fastest: Option<u32>,
}

/// 某天发货的到仓日和上架日。
#[derive(Clone, Copy)]
pub(super) struct Dates {
    pub ship_on: NaiveDate,
    pub arrive_on: NaiveDate,
    pub shelf_on: NaiveDate,
    pub transit_days: u32,
}

/// 可能来得及，但没有报价而跳过的一段日子。
pub(super) struct Gap<'a> {
    from: NaiveDate,
    to: NaiveDate,
    span: &'a Span,
    pub reason: &'a Unquoted,
}

/// 某渠道的发货日历。
pub struct ShipCalendar {
    /// 第一段从能表示的最早一天起，所以每一天都落在某一段里。
    spans: Vec<Span>,
    receiving: Receiving,
}

impl ShipCalendar {
    /// - `seasons`：淡旺季分段，日期递增。早于第一段的日子按第一段算。
    /// - `quotes`：头程报价的全部记录，只看这个渠道的。
    /// - `planned`：计划日的参数。当天没有报价时用它估算，收货上架天数也取自它。
    pub fn new(
        channel: &str,
        seasons: &[SeasonSpan],
        quotes: &[ParamRecord],
        planned: &ParamSnapshot,
    ) -> Result<Self> {
        if seasons.is_empty() {
            return Err(invalid("seasons", "至少提供一段淡旺季"));
        }
        let both = [Season::OffPeak, Season::Peak];
        let keys = both.map(|s| ParamKey::new("freight_quote", format!("{channel}/{}", s.key())));
        let records = quotes.iter().filter(|r| keys.contains(&r.key));
        let records: Vec<_> = records.cloned().collect();
        let estimates = both.map(|season| Quote::read(channel, season, planned));

        let mut days = changes(&records);
        days.extend(seasons.iter().map(|span| span.from));
        let spans = days.into_iter().map(|from| {
            let on = ParamSnapshot::resolve(&records, from);
            let quotes = both.map(|season| match Quote::read(channel, season, &on) {
                Err(
                    on @ (CoreError::MissingParam { .. }
                    | CoreError::ExpiredParam { .. }
                    | CoreError::NotYetEffective { .. }),
                ) => {
                    let estimate = estimates[season as usize].clone();
                    estimate.map_err(|planned| Box::new(Unquoted { on, planned }))
                }
                // 报价互相冲突或取值有误时，不能悄悄改用计划日的那份。
                quote => quote.map_err(Box::from),
            });
            let fastest = quotes.iter().flatten().map(|q| q.transit_days).min();
            let started = seasons.partition_point(|span| span.from <= from);
            let season = seasons[started.saturating_sub(1)].season.clone();
            let [off_peak, peak] = quotes;
            let quote = match &season {
                Ok((Season::OffPeak, _)) => off_peak,
                Ok((Season::Peak, _)) => peak,
                Err(error) => Err(error.clone().into()),
            };
            Span {
                from,
                season,
                quote,
                fastest,
            }
        });
        Ok(Self {
            spans: spans.collect(),
            receiving: Receiving::read(planned)?,
        })
    }

    /// `day` 落在第几段。
    pub(super) fn position(&self, day: NaiveDate) -> usize {
        self.spans.partition_point(|span| span.from <= day) - 1
    }

    /// 从 `last` 往回，依次给出每一段和它的末日。
    fn back(&self, mut last: NaiveDate) -> impl Iterator<Item = (NaiveDate, &Span)> {
        let spans = self.spans[..=self.position(last)].iter().rev();
        spans.map(move |span| {
            let found = (last, span);
            last = span.from.pred_opt().unwrap_or(last);
            found
        })
    }

    /// 那天发货用的报价。
    pub(super) fn quote(&self, ship_on: NaiveDate) -> Result<&Quote> {
        let quote = self.spans[self.position(ship_on)].quote.as_ref();
        quote.map_err(|reason| reason.planned.clone())
    }

    /// `from` 到 `until` 各天发货会用到的报价，每份只列一次。
    pub(super) fn quotes(&self, from: NaiveDate, until: NaiveDate) -> Vec<(Season, &Quote)> {
        let mut found: Vec<(Season, &Quote)> = Vec::new();
        for (_, span) in self.back(until).take_while(|(last, _)| *last >= from) {
            if let (Ok((season, _)), Ok(quote)) = (&span.season, &span.quote) {
                if found.iter().all(|(_, known)| known.source != quote.source) {
                    found.push((*season, quote));
                }
            }
        }
        found.sort_by_key(|(season, quote)| (*season as u8, quote.source.effective_from));
        found
    }

    fn shelf_on(&self, arrive_on: NaiveDate) -> Result<NaiveDate> {
        add(arrive_on, self.receiving.after(arrive_on).n)
    }

    pub(super) fn dates(&self, ship_on: NaiveDate) -> Result<Dates> {
        let transit_days = self.quote(ship_on)?.transit_days;
        let arrive_on = add(ship_on, transit_days)?;
        Ok(Dates {
            ship_on,
            arrive_on,
            shelf_on: self.shelf_on(arrive_on)?,
            transit_days,
        })
    }

    /// 上架日不晚于 `shelf_by` 的最后一个发货日，以及比它晚、可能来得及却没有报价的各段。
    /// 时效随发货那天的时段和报价变，上架天数随签收月份变，所以逐段往回找，不直接相减。
    pub(super) fn search(&self, shelf_by: NaiveDate) -> Result<(Option<Dates>, Vec<Gap<'_>>)> {
        // 赶得上的最晚签收日。
        let mut arrive_by = shelf_by;
        while self.shelf_on(arrive_by)? > shelf_by {
            arrive_by = sub(arrive_by, 1)?;
        }
        let (mut found, mut fastest) = (None, None);
        for (last, span) in self.back(arrive_by) {
            fastest = span.fastest.into_iter().chain(fastest).min();
            let Ok(quote) = &span.quote else { continue };
            let mut day = last.min(sub(arrive_by, quote.transit_days)?);
            while found.is_none() && day >= span.from {
                found = Some(self.dates(day)?).filter(|dates| dates.shelf_on <= shelf_by);
                day = sub(day, 1)?;
            }
            if found.is_some() {
                break;
            }
        }
        // 没有报价的日子按不快于已知最短的时效处理：剩下的天数比它还少就算赶不上，不影响结果。
        let limit = sub(arrive_by, fastest.unwrap_or(0))?;
        let later = self
            .back(limit)
            .take_while(|(last, _)| found.is_none_or(|dates| dates.ship_on < *last));
        let gaps = later.filter_map(|(to, span)| {
            Some(Gap {
                from: span.from,
                to,
                span,
                reason: span.quote.as_ref().err()?,
            })
        });
        Ok((found, gaps.collect()))
    }

    /// 要在 `shelf_by` 之前或当天上架，最晚哪天发货。算不出时返回原因。
    pub fn latest(&self, shelf_by: NaiveDate) -> std::result::Result<LatestShip, String> {
        let (found, gaps) = self.search(shelf_by).map_err(|error| error.to_string())?;
        for gap in &gaps {
            let (on, reason) = (gap.to, dated(gap.reason.on.clone(), gap.to));
            match &gap.span.season {
                // 不知道时段的日子可能赶得上，不能猜。
                Err(_) => return Err(format!("不知道 {on} 属于淡季还是旺季：{reason}")),
                Ok((season, _)) if found.is_none() => {
                    let name = season.label();
                    return Err(format!("{on} 属于{name}，没有可用报价：{reason}"));
                }
                Ok(_) => {}
            }
        }
        let dates = found.ok_or("没有能按时上架的发货日")?;
        self.explain(&dates, &gaps, shelf_by)
            .map_err(|error| error.to_string())
    }

    fn explain(&self, dates: &Dates, gaps: &[Gap], shelf_by: NaiveDate) -> Result<LatestShip> {
        let line = |item: String, value: i64, unit: &str, params: Vec<ParamRef>| BreakdownLine {
            item,
            value: value.into(),
            unit: unit.into(),
            params,
        };
        let season = |day| -> Result<(Season, Vec<ParamRef>)> {
            let (season, source) = self.spans[self.position(day)].season.clone()?;
            Ok((season, source.into_iter().collect()))
        };
        let received = |arrive_on| -> Vec<ParamRef> {
            let refs = self.receiving.refs(arrive_on).into_iter();
            refs.map(|source| ParamRef::clone(&source)).collect()
        };
        let Dates {
            ship_on: day,
            arrive_on,
            shelf_on,
            transit_days,
        } = *dates;
        let quote = self.quote(day)?.source.clone();
        let (current, season_refs) = season(day)?;
        let (name, remark) = (current.label(), requote(&quote, day));
        let mut notes = Vec::new();
        if !remark.is_empty() {
            notes.push(format!("{day} 按{name}报价估算{remark}"));
        }
        let peak = i64::from(current == Season::Peak);
        let mut lines = vec![
            line(
                format!("最晚发货日 {day} 属于{name}，按{name}报价时效 {arrive_on} 到仓{remark}"),
                transit_days.into(),
                "天",
                vec![quote.clone()],
            ),
            line(format!("{day} 是否为旺季"), peak, "是=1", season_refs),
            line(
                format!("{arrive_on} 到仓，收货后 {shelf_on} 上架"),
                self.receiving.after(arrive_on).n.into(),
                "天",
                received(arrive_on),
            ),
        ];
        // 上架日早于期限，说明日期是被换季、换报价或旺季收货卡住的。
        let next = day.succ_opt().filter(|_| shelf_on < shelf_by);
        if let Some(Ok(later)) = next.map(|day| self.dates(day)) {
            let source = self.quote(later.ship_on)?.source.clone();
            let (season, season_refs) = season(later.ship_on)?;
            let (name, remark) = (season.label(), requote(&source, later.ship_on));
            let item = format!(
                "再晚一天（{}）属于{name}，按{name}报价时效 {} 到仓、{} 上架，晚于 {shelf_by}{remark}",
                later.ship_on, later.arrive_on, later.shelf_on
            );
            let refs = [vec![source], season_refs, received(later.arrive_on)].concat();
            lines.push(line(item, later.transit_days.into(), "天", refs));
        }
        // 相连又同属一个时段的合成一段写，中途变的是另一个时段的报价，或换了一条淡旺季记录。
        let adjoining = |later: &Gap, earlier: &Gap| {
            let [later_in, earlier_in] = [later, earlier].map(|gap| match &gap.span.season {
                Ok((season, _)) => Some(*season),
                Err(_) => None,
            });
            later_in == earlier_in && earlier.to.succ_opt() == Some(later.from)
        };
        for gaps in gaps.chunk_by(adjoining) {
            let (from, to) = (gaps[gaps.len() - 1].from, gaps[0].to);
            let (season, _) = season(to)?;
            let known = gaps.iter().rev().flat_map(|gap| &gap.span.season);
            let mut season_refs: Vec<_> = known.flat_map(|(_, source)| source.clone()).collect();
            season_refs.dedup();
            let days = if from == to {
                to.to_string()
            } else {
                format!("{from} 至 {to}")
            };
            let note = format!(
                "{days} 属于{}，没有可用报价，没有考虑在这段时间发货，实际可能可以更晚",
                season.label()
            );
            let skipped = (to - from).num_days() + 1;
            lines.push(line(note.clone(), skipped, "天", season_refs));
            notes.push(note);
        }
        Ok(LatestShip {
            ship_on: day,
            quote,
            lines,
            notes,
        })
    }
}

/// 一段日子里缺参数的原因都一样，只有日期不同。
fn dated(mut error: CoreError, day: NaiveDate) -> CoreError {
    if let CoreError::MissingParam { as_of, .. }
    | CoreError::ExpiredParam { as_of, .. }
    | CoreError::NotYetEffective { as_of, .. }
    | CoreError::ConflictingParams { as_of, .. } = &mut error
    {
        *as_of = day;
    }
    error
}

/// 接在说明后面的提醒：发货那天这份报价无效，只能用来估算。有效时为空。
fn requote(quote: &ParamRef, day: NaiveDate) -> String {
    let when = match quote.effective_to {
        _ if day < quote.effective_from => format!("{} 才生效", quote.effective_from),
        Some(end) if end <= day => format!("{end} 失效"),
        _ => return String::new(),
    };
    format!("；该报价 {when}，发货前要重新询价")
}
