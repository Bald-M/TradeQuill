//! s70cq：把报价文字交给内置 Agent 识别。
//!
//! 数据与 s70b 相同。候选 B0TEST0001 的成本方案多一个渠道，它的报价要等识别并确认后才有，
//! 所以还补上从本月起四个月的仓储费，按今天发货也能试算。

use super::super::{logged, StepError};
use super::s70b::{self, Outcome};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{Local, Months};
use rusqlite::Connection;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, ZipWriter};

/// 由合成报价里的货代、渠道和目的地组成。
const CHANNEL: &str = "示例货代|空派|美西";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "识别报价的数据准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    match step {
        "base" => {
            let mut tables = s70b::tables()?;
            let mut entry = |table: &str, key: &str| {
                let entries = tables.get_mut(table).and_then(|t| t.get_mut(key));
                entries.map(std::mem::take).ok_or("缺少参数。")
            };
            let mut plan = entry("selection.costPlan", "US/B0TEST0001")?;
            let mut storage = entry("storage_monthly", "standard")?;
            plan["channels"]
                .as_array_mut()
                .ok_or("成本方案没有渠道。")?
                .push(json!(CHANNEL));
            for ahead in 0..4 {
                let month = Local::now().date_naive() + Months::new(ahead);
                storage["per_ft3_usd"][month.format("%Y-%m").to_string()] = json!("0.75");
            }
            tables
                .entry("selection.costPlan".into())
                .or_default()
                .insert("US/B0TEST0001".into(), plan);
            tables
                .entry("storage_monthly".into())
                .or_default()
                .insert("standard".into(), storage);
            s70b::base(&mut crate::storage::open(dir.to_path_buf())?, tables)?;
            Ok(None)
        }
        "workbook" => Ok(Some(STANDARD.encode(workbook()?))),
        _ => {
            let id = step.strip_prefix("original-").ok_or("没有这个步骤。")?;
            original(&crate::storage::open(dir.to_path_buf())?, id).map(Some)
        }
    }
}

/// 保存的一份原件：内容、登记的 SHA-256，和按内容重新算的 SHA-256。
fn original(db: &Connection, id: &str) -> Outcome<String> {
    let (content, recorded): (Vec<u8>, String) = db.query_row(
        "SELECT content, sha256 FROM ops_rate_sources WHERE uid = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let computed = format!("{:x}", Sha256::digest(&content));
    let content = STANDARD.encode(content);
    Ok(json!({ "content": content, "recorded": recorded, "computed": computed }).to_string())
}

/// 一份最小的 Excel 报价表。
fn workbook() -> Outcome<Vec<u8>> {
    let cell =
        |at: &str, text: &str| format!(r#"<c r="{at}" t="inlineStr"><is><t>{text}</t></is></c>"#);
    let row = |number: u32, texts: [&str; 3]| {
        let cells: String = ["A", "B", "C"]
            .iter()
            .zip(texts)
            .map(|(column, text)| cell(&format!("{column}{number}"), text))
            .collect();
        format!(r#"<row r="{number}">{cells}</row>"#)
    };
    let sheet = format!(
        "<worksheet><sheetData>{}{}</sheetData></worksheet>",
        row(1, ["渠道", "目的地", "单价"]),
        row(2, ["空派", "美西", "45"]),
    );
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="报价" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="rId1" Target="/xl/worksheets/sheet1.xml"/></Relationships>"#,
        ),
        ("xl/sharedStrings.xml", "<sst></sst>"),
        ("xl/worksheets/sheet1.xml", sheet.as_str()),
    ] {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(text.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}
