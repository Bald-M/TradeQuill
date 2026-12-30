//! 留一份业务库的副本，稍后逐表逐列比较。对应步骤 `keep-<名>` 和 `compare-<名>`。

use super::{logged, StepError, DATABASES};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Serialize)]
pub(super) struct Comparison {
    /// 当前库的 user_version。
    version: i64,
    /// 文件字节相同。
    identical: bool,
    /// 这些表里原有的行少了、改了，或表结构变了。
    lost: Vec<String>,
    /// 这些表是新增的，或多出了行。改动一行时两边都会列出。
    added: Vec<String>,
}

pub(super) fn kept(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("kept-{name}.sqlite3"))
}

pub(super) fn keep(dir: &Path, name: &str) -> Result<(), StepError> {
    fs::copy(dir.join(DATABASES[0]), kept(dir, name))
        .map(|_| ())
        .map_err(logged("QA_FILE", "无法复制业务库。"))
}

/// 只读打开，不会改动被比较的文件。
pub(super) fn compare(before: &Path, after: &Path) -> Result<Comparison, StepError> {
    let bytes = |path| fs::read(path).map_err(logged("QA_FILE", "读不到要比较的库。"));
    let identical = bytes(before)? == bytes(after)?;
    let db = Connection::open_with_flags(after, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute("ATTACH DATABASE ?1 AS kept", [before.to_string_lossy()])?;
    let version = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    // 改名再改回来会给表名加上引号，比较结构时去掉。
    let tables = |side: &str| -> rusqlite::Result<BTreeMap<String, String>> {
        db.prepare(&format!(
            "SELECT name, replace(sql, '\"', '') FROM {side}.sqlite_schema
             WHERE type = 'table' AND name NOT GLOB 'sqlite_*'"
        ))?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
    };
    let (old, new) = (tables("kept")?, tables("main")?);
    let (mut lost, mut added) = (Vec::new(), Vec::new());
    for table in old
        .keys()
        .chain(new.keys().filter(|t| !old.contains_key(*t)))
    {
        let same_shape = old.get(table) == new.get(table);
        // quote 保留类型和大小写，NOCASE 列也按原文比较。
        let columns: String = db.query_row(
            "SELECT group_concat('quote(\"' || name || '\")') FROM pragma_table_info(?1)",
            [table],
            |row| row.get(0),
        )?;
        let extra = |left: &str, right: &str| {
            db.prepare(&format!(
                "SELECT {columns} FROM {left}.\"{table}\"
                 EXCEPT SELECT {columns} FROM {right}.\"{table}\""
            ))?
            .exists([])
        };
        if old.contains_key(table) && (!same_shape || extra("kept", "main")?) {
            lost.push(table.clone());
        }
        if new.contains_key(table) && (!same_shape || extra("main", "kept")?) {
            added.push(table.clone());
        }
    }
    Ok(Comparison {
        version,
        identical,
        lost,
        added,
    })
}
