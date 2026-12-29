//! 交接与备份时按确认时的规则复原每条报价应发布的参数，阻止错配报价、原件和费率。
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub fn check_integrity(conn: &Connection) -> Result<()> {
    let policies = params::policy_records(conn).map_err(|_| storage_error())?;
    let mut published: BTreeMap<_, _> = params::published_rates(conn)
        .map_err(|_| storage_error())?
        .into_iter()
        .map(|record| ((record.id.clone(), record.version), record))
        .collect();
    let mut checked = BTreeSet::new();
    let mut stmt = conn.prepare(SELECT_ENTRIES)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let mut entry = read_entry(row)?;
        if checked.insert(entry.source.id.clone()) {
            original_bytes(conn, &entry.source.id)?;
        }
        let day = date(&entry.draft.effective_from)?;
        let valid = entry
            .draft
            .validate(&ParamSnapshot::resolve(&policies, day))?;
        if valid.key != entry.key {
            return Err(stale());
        }
        if entry.status == "pending" && entry.params.is_empty() {
            continue;
        }
        if entry.status != "confirmed" || valid.values.len() != entry.params.len() {
            return Err(stale());
        }
        let document = format!("ops-rate:{}/{}", entry.source.id, entry.id);
        for ((key, value), revision) in valid.values.into_iter().zip(entry.params) {
            // 逐条移除，重复和缺失的引用均无法通过。
            let record = published
                .remove(&(revision.id, revision.version))
                .ok_or_else(stale)?;
            if record.key != key
                || record.status != ParamStatus::Active
                || record.effective_from != valid.from
                || record.effective_to != Some(valid.to)
                || record.source.document.as_deref() != Some(document.as_str())
                || record.source.entered_by != entry.source.entered_by
                || record.source.confirmed_by != entry.confirmed_by
                || record.value != ParamValue::Json(value)
            {
                return Err(stale());
            }
        }
    }
    if !published.is_empty() {
        return Err(stale());
    }
    Ok(())
}
