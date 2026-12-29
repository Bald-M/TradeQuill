//! 只读取 xlsx 首个工作表的值。保留原始十进制文本，不求值公式、不解析外部关系、不解包到磁盘。
use super::{fail, Response};
use roxmltree::{Document, Node, ParsingOptions};
use serde::Serialize;
use std::{
    collections::HashSet,
    io::{Cursor, Read},
};
use zip::ZipArchive;

#[derive(Debug, Serialize)]
pub(super) struct Sheet {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub date1904: bool,
}

type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

fn xml(zip: &mut Archive<'_>, name: &str) -> Response<String> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let mut text = String::new();
    zip.by_name(name)
        .map_err(|_| fail("Excel 缺少工作表或引用关系，请另存为标准 .xlsx。"))?
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(|_| fail("无法读取表格内容，请检查编码或重新导出。"))?;
    if text.len() as u64 > LIMIT {
        return Err(fail("工作表或共享文字超过 4 MiB，请拆分后导入。"));
    }
    Ok(text)
}

fn document(text: &str) -> Response<Document<'_>> {
    let options = ParsingOptions {
        nodes_limit: 100_000,
        ..Default::default()
    };
    Document::parse_with_options(text, options)
        .map_err(|_| fail("Excel 结构异常或内容过多，请检查原件。"))
}

fn first_sheet(zip: &mut Archive<'_>) -> Response<(String, bool)> {
    let book = xml(zip, "xl/workbook.xml")?;
    let doc = document(&book)?;
    let date1904 = doc.descendants().any(|n| {
        n.has_tag_name("workbookPr") && matches!(n.attribute("date1904"), Some("true" | "1"))
    });
    let id = doc
        .descendants()
        .find(|n| n.has_tag_name("sheet") && n.attribute("state").is_none_or(|s| s == "visible"))
        .and_then(|n| n.attributes().find(|a| a.name() == "id"))
        .map(|a| a.value())
        .ok_or_else(|| fail("没有可读取的可见工作表。"))?;
    let rels = xml(zip, "xl/_rels/workbook.xml.rels")?;
    let doc = document(&rels)?;
    let target = doc
        .descendants()
        .find(|n| {
            n.has_tag_name("Relationship")
                && n.attribute("Id") == Some(id)
                && n.attribute("TargetMode") != Some("External")
        })
        .and_then(|n| n.attribute("Target"))
        .ok_or_else(|| fail("无法定位工作表。"))?;
    let path = target.strip_prefix("/xl/").unwrap_or(target);
    if !path.starts_with("worksheets/")
        || !path.ends_with(".xml")
        || path.contains("..")
        || path.contains('\\')
    {
        return Err(fail("只接受工作簿内的普通工作表。"));
    }
    Ok((format!("xl/{path}"), date1904))
}

fn rich_text(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(|c| c.has_tag_name("t"))
        .filter_map(|c| c.text())
        .collect()
}

fn column(cell: Node<'_, '_>) -> Response<usize> {
    let label = cell
        .attribute("r")
        .unwrap_or_default()
        .bytes()
        .take_while(u8::is_ascii_uppercase);
    let col = label.fold(0usize, |col, b| {
        col.saturating_mul(26)
            .saturating_add(usize::from(b - b'A' + 1))
    });
    if !(1..=64).contains(&col) {
        return Err(fail("请保留前 64 列内的报价数据，并检查单元格列号。"));
    }
    Ok(col - 1)
}

fn cell_text(cell: Node<'_, '_>, shared: &[String]) -> Response<String> {
    if cell.children().any(|n| n.has_tag_name("f")) {
        return Err(fail(
            "工作表含公式，请先在 Excel 中复制并粘贴为值，避免使用过期缓存。",
        ));
    }
    let raw = cell
        .children()
        .find(|n| n.has_tag_name("v"))
        .and_then(|n| n.text())
        .unwrap_or_default();
    let value = match cell.attribute("t").unwrap_or("n") {
        "s" => raw
            .parse::<usize>()
            .ok()
            .and_then(|i| shared.get(i))
            .cloned()
            .ok_or_else(|| fail("Excel 文字引用丢失。"))?,
        "inlineStr" => rich_text(cell),
        "b" | "d" | "n" | "str" => raw.to_owned(),
        _ => return Err(fail("工作表含错误或不支持的单元格，请核对原表。")),
    };
    if value.len() > 1024 {
        return Err(fail("单元格文字过长，请简化报价表。"));
    }
    Ok(value.trim().to_owned())
}

pub(super) fn parse(bytes: &[u8]) -> Response<Sheet> {
    let mut zip = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| fail("无法打开报价表，请选择未加密的 .xlsx 文件。"))?;
    if zip.len() > 512
        || zip
            .file_names_raw()
            .any(|name| name.ends_with(b"vbaProject.bin"))
    {
        return Err(fail(
            "工作簿内容过多或包含宏，请另存为简单的 .xlsx 报价表。",
        ));
    }
    let (path, date1904) = first_sheet(&mut zip)?;
    let mut shared = Vec::new();
    if zip.index_for_name("xl/sharedStrings.xml").is_some() {
        let s = xml(&mut zip, "xl/sharedStrings.xml")?;
        shared = document(&s)?
            .descendants()
            .filter(|n| n.has_tag_name("si"))
            .map(rich_text)
            .collect();
    }
    let data = xml(&mut zip, &path)?;
    let doc = document(&data)?;
    let mut headers: Vec<String> = Vec::new();
    let mut rows = Vec::new();
    for row in doc.descendants().filter(|n| n.has_tag_name("row")) {
        let mut values = Vec::new();
        for cell in row.children().filter(|c| c.has_tag_name("c")) {
            let index = column(cell)?;
            if index < values.len() {
                return Err(fail("单元格列号重复或顺序异常。"));
            }
            values.resize(index, String::new());
            values.push(cell_text(cell, &shared)?);
        }
        while values.last().is_some_and(String::is_empty) {
            values.pop();
        }
        if values.is_empty() {
            continue;
        }
        if headers.is_empty() {
            if values
                .iter()
                .any(|h| h.is_empty() || h.chars().count() > 100)
                || values.iter().collect::<HashSet<_>>().len() != values.len()
            {
                return Err(fail("首行请使用非空、互不重复的列名，每列最多 100 字。"));
            }
            headers = values;
        } else {
            if rows.len() >= 200 || values.len() > headers.len() {
                return Err(fail("仅支持 200 条以内、每列都有标题的报价单。"));
            }
            values.resize(headers.len(), String::new());
            rows.push(values);
        }
    }
    if rows.is_empty() {
        return Err(fail("首个可见工作表没有报价，请检查表头和数据行。"));
    }
    Ok(Sheet {
        headers,
        rows,
        date1904,
    })
}
