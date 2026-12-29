//! 先筛选轻量索引，只反序列化当前页的完整档位。页码从 1 开始，每页 30 条。
use super::*;
use serde::Deserialize;

const PAGE_SIZE: usize = 30;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Scope {
    Freight,
    Fulfillment,
    Storage,
    Expiring,
    Pending,
    Impact,
    History,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PageQuery {
    scope: Scope,
    page: u32,
    #[serde(default)]
    filter: String,
    rate_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RatePage {
    pub entries: Vec<Entry>,
    pub page: u32,
    pub page_size: usize,
    pub total: usize,
}

pub(super) struct Catalog {
    pub page: RatePage,
    pub pending: usize,
    pub expiring: usize,
}

fn status(
    row: &rusqlite::Row<'_>,
    today: NaiveDate,
    remind: u32,
) -> Result<(&'static str, &'static str)> {
    if row.get::<_, String>(1)? == "pending" {
        return Ok(("pending", "待确认"));
    }
    let start = date(&row.get::<_, String>(2)?)?;
    let end = date(&row.get::<_, String>(3)?)?;
    Ok(window_status(start, Some(end), today, remind))
}

pub(super) fn window_status(
    start: NaiveDate,
    end: Option<NaiveDate>,
    today: NaiveDate,
    remind: u32,
) -> (&'static str, &'static str) {
    if today < start {
        ("upcoming", "即将生效")
    } else if end.is_some_and(|d| today >= d) {
        ("expired", "已过期")
    } else if end.is_some_and(|d| (d - today).num_days() <= i64::from(remind)) {
        ("expiring", "即将到期")
    } else {
        ("active", "生效中")
    }
}

pub(super) fn catalog(
    conn: &Connection,
    today: NaiveDate,
    policy: &Policy,
    query: Option<PageQuery>,
) -> Result<Catalog> {
    let page = query.as_ref().map_or(1, |q| q.page);
    let filter = query
        .as_ref()
        .map_or("", |q| q.filter.trim())
        .to_lowercase();
    let scope = query.as_ref().map(|q| &q.scope);
    let rate_id = query.as_ref().and_then(|q| q.rate_id.as_deref());
    if !(1..=1_000_000).contains(&page)
        || filter.chars().count() > 200
        || rate_id.is_some_and(|id| id.len() != 36)
    {
        return Err(invalid("请检查页码、筛选内容和报价编号。"));
    }
    let offset = (page as usize - 1) * PAGE_SIZE;
    // 先按稳定顺序确定范围，历史只读同类型、同键的已确认记录。
    let mut stmt = conn.prepare(
        "SELECT e.uid,e.status,e.effective_from,e.effective_to,e.rate_table,e.rate_key,s.name
         FROM ops_rate_entries e LEFT JOIN ops_rate_sources s ON s.uid=e.source_uid AND s.deleted=0
         WHERE e.deleted=0 AND (NOT ?1 OR (e.rate_table,e.rate_key) = (
           SELECT rate_table,rate_key FROM ops_rate_entries WHERE uid=?2 AND deleted=0))
         ORDER BY (e.uid=?3) DESC, e.effective_from DESC,e.id DESC",
    )?;
    let mut rows = stmt.query(params![
        matches!(scope, Some(Scope::History)),
        rate_id,
        rate_id.filter(|_| matches!(scope, Some(Scope::Impact)))
    ])?;
    let mut total = 0;
    let mut pending = 0;
    let mut expiring = 0;
    let mut selected = Vec::new();
    while let Some(row) = rows.next()? {
        let (state, label) = status(row, today, policy.remind_days)?;
        pending += usize::from(state == "pending");
        expiring += usize::from(state == "expiring");
        let included = match scope {
            None => true,
            Some(Scope::Pending) => state == "pending",
            Some(Scope::Expiring) => state == "expiring",
            _ if state == "pending" => false,
            Some(Scope::Freight) => row.get::<_, String>(4)? == "freight_quote",
            Some(Scope::Fulfillment) => row.get::<_, String>(4)? == "fba_fulfillment_fee",
            Some(Scope::Storage) => row.get::<_, String>(4)? == "storage_monthly",
            Some(Scope::Impact | Scope::History) => true,
        };
        if !included
            || (!filter.is_empty()
                && !label.contains(&filter)
                && !row.get::<_, String>(5)?.to_lowercase().contains(&filter)
                && !row.get::<_, String>(6)?.to_lowercase().contains(&filter))
        {
            continue;
        }
        if total >= offset && selected.len() < PAGE_SIZE {
            selected.push((row.get::<_, String>(0)?, state));
        }
        total += 1;
    }
    let mut entries = Vec::new();
    // 小库一次加载，超过一页后按分区再取，避免初始响应带回用不到的整套费率。
    if !selected.is_empty() && (query.is_some() || total <= PAGE_SIZE) {
        let mut stmt = conn.prepare(&format!(
            "{SELECT_ENTRIES} AND e.uid IN (SELECT json_extract(value,'$[0]') FROM json_each(?1))"
        ))?;
        let mut data = stmt.query([serde_json::to_string(&selected)?])?;
        while let Some(row) = data.next()? {
            let mut entry = read_entry(row)?;
            let (_, state) = selected
                .iter()
                .find(|(id, _)| *id == entry.id)
                .ok_or_else(stale)?;
            entry.status = (*state).into();
            entries.push(entry);
        }
        if entries.len() != selected.len() {
            return Err(stale());
        }
        entries.sort_by_key(|e| selected.iter().position(|(id, _)| *id == e.id));
    }
    Ok(Catalog {
        page: RatePage {
            entries,
            page,
            page_size: PAGE_SIZE,
            total,
        },
        pending,
        expiring,
    })
}

pub fn rate_page(conn: &Connection, today: NaiveDate, query: PageQuery) -> Result<RatePage> {
    let policy = model::policy(&ParamSnapshot::resolve(
        &params::policy_records(conn).map_err(|_| storage_error())?,
        today,
    ))?;
    Ok(catalog(conn, today, &policy, Some(query))?.page)
}
