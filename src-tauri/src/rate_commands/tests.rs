use super::*;
use std::{
    collections::HashMap,
    io::{Cursor, Write},
};
use zip::{write::SimpleFileOptions, ZipWriter};

pub(crate) fn workbook(data: &str) -> Vec<u8> {
    make_book(data, false)
}

/// 选择一份原件，返回预览编号。
pub(crate) fn preview(previews: &Previews, name: &str, bytes: Vec<u8>) -> String {
    previews.prepare(name.into(), bytes).unwrap().token
}

fn make_book(data: &str, old_epoch: bool) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let sheet = format!(
        r#"<worksheet><sheetData>
        <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>联系人</t></is></c><c r="C1" t="s"><v>1</v></c></row>
        <row r="2"><c r="A2" t="inlineStr"><is><t>示例&amp;空派</t></is></c>{data}</row>
        </sheetData></worksheet>"#
    );
    for (name, text) in [
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="测试" r:id="rId2"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="rId2" Target="/xl/worksheets/sheet2.xml"/></Relationships>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst><si><t>渠道</t></si><si><r><t>单</t></r><r><t>价</t></r></si></sst>"#,
        ),
        ("xl/worksheets/sheet2.xml", &sheet),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        let xml = if old_epoch && name == "xl/workbook.xml" {
            text.replace("<sheets>", r#"<workbookPr date1904="1"/><sheets>"#)
        } else {
            text.to_string()
        };
        zip.write_all(xml.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn imports_excel_by_relationship_retains_sparse_columns_and_exact_price_text() {
    let old = make_book(r#"<c r="C2"><v>44904</v></c>"#, true);
    assert!(xlsx::parse(&old).unwrap().date1904);
    let bytes = workbook(r#"<c r="C2"><v>9.0000000000000001</v></c>"#);
    let sheet = xlsx::parse(&bytes).unwrap();
    assert!(!sheet.date1904);
    assert_eq!(sheet.headers, ["渠道", "联系人", "单价"]);
    assert_eq!(sheet.rows[0], ["示例&空派", "", "9.0000000000000001"]);
}

#[test]
fn rejects_formula_cache_out_of_range_or_duplicate_cells_and_disguised_files() {
    for row in [
        r#"<c r="C2"><f>1+1</f><v>2</v></c>"#,
        r#"<c r="XFD2"><v>3</v></c>"#,
        r#"<c r="A2"><v>3</v></c>"#,
        r#"<c r="C2" t="s"><v>100</v></c>"#,
    ] {
        assert!(xlsx::parse(&workbook(row)).is_err());
    }
    for (name, bytes) in [
        ("a.xlsx", &b"wrong"[..]),
        ("a.pdf", b"wrong"),
        ("truncated.pdf", b"%PDF-1.7"),
        ("a.jpeg", b"wrong"),
        ("../a.png", b"wrong"),
        ("e.exe", b"wrong"),
    ] {
        assert!(inspect(name, bytes).is_err(), "{name}");
    }
}

#[test]
fn rejects_truncated_png_even_with_valid_dimensions() {
    let mut file = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(5, 5)
        .write_to(&mut file, image::ImageFormat::Png)
        .unwrap();
    let png = file.into_inner();
    let start = png.windows(4).position(|chunk| chunk == b"IDAT").unwrap();
    let truncated = &png[..start + 4];
    assert_eq!(
        image::ImageReader::with_format(Cursor::new(truncated), image::ImageFormat::Png)
            .into_dimensions()
            .unwrap(),
        (5, 5)
    );
    assert!(inspect("damaged.png", truncated).is_err());
}

#[test]
fn preview_tokens_are_single_use_and_source_bytes_are_not_from_the_submitter() {
    let previews = Previews::default();
    let data = workbook(r#"<c r="C2"><v>10</v></c>"#);
    let first = previews.prepare("示例.xlsx".into(), data.clone()).unwrap();
    let second = previews.prepare("示例.xlsx".into(), data.clone()).unwrap();
    previews.release(&first.token).unwrap();
    let file = |token: String| Original::File {
        token,
        mapping: None,
    };
    assert!(previews.with_original(file(first.token), Ok).is_err());
    let rejected: Response<()> =
        previews.with_original(file(second.token.clone()), |_| Err(fail("retry")));
    assert!(rejected.is_err());
    let original = previews
        .with_original(file(second.token.clone()), Ok)
        .unwrap();
    assert_eq!(original.content, data);
    assert!(previews.with_original(file(second.token), Ok).is_err());
}

#[test]
fn the_extracted_text_stays_with_the_preview_and_reading_it_does_not_use_it_up() {
    let previews = Previews::default();
    let text = |original: &Original| previews.text(original).map_err(|error| error.code);
    let prepare = |name: &str, bytes: Vec<u8>| {
        let shown = previews.prepare(name.into(), bytes).unwrap();
        let file = Original::File {
            token: shown.token,
            mapping: None,
        };
        (file, shown.view.text)
    };
    // 界面显示的就是要发送的，读几次都可以，之后照样能写入。
    let (file, shown) = prepare("示例.txt", "合成空派 9.5 元/kg".into());
    for _ in 0..2 {
        assert_eq!(text(&file), Ok(shown.clone().unwrap()));
    }
    let saved = previews.with_original(file.clone(), Ok).unwrap();
    assert_eq!(saved.content, shown.unwrap().into_bytes());
    assert_eq!(text(&file), Err("preview_expired"));

    // 表格没有提取文字。换了原件，前一份就失效。
    let (first, _) = prepare("示例.txt", b"21 kg".into());
    let (sheet, _) = prepare("示例.xlsx", workbook(r#"<c r="C2"><v>10</v></c>"#));
    assert_eq!(text(&first), Err("preview_expired"));
    assert_eq!(text(&sheet), Err("text_missing"));
}

#[test]
fn pasted_text_is_checked_before_it_is_sent_by_the_same_rules_as_when_it_is_saved() {
    let previews = Previews::default();
    let paste = |text: &str| Original::Text { text: text.into() };
    let text = |original: &Original| previews.text(original).map_err(|error| error.code);
    assert_eq!(text(&paste(" 21 kg\n")), Ok(" 21 kg\n".into()));
    assert_eq!(text(&paste(" \n")), Err("text_missing"));
    for refused in ["价".repeat(30_000), "api_key: synthetic-fixture".into()] {
        let original = paste(&refused);
        assert!(text(&original).is_err());
        let saved = previews.with_original(original, |source| {
            Source::check_text(&source.content).map(|_| ())
        });
        assert!(saved.is_err());
    }
}

#[test]
fn a_file_that_could_not_be_saved_later_is_refused_before_its_text_is_sent() {
    let previews = Previews::default();
    // 文件名里疑似有密钥，写入时会被拒绝。
    let token = preview(&previews, "sk-synthetic.txt", b"21 kg".into());
    let file = Original::File {
        token,
        mapping: None,
    };
    let error = previews.text(&file).unwrap_err();
    let saved = previews.with_original(file, |source| source.validate());
    assert_eq!(error.message, saved.unwrap_err().message);
}

#[derive(Default)]
struct Memory(std::sync::Mutex<HashMap<String, String>>);
impl SecretStore for Memory {
    fn get(&self, k: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().unwrap().get(k).cloned())
    }
    fn set(&self, k: &str, v: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(k.into(), v.into());
        Ok(())
    }
    fn delete(&self, k: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(k);
        Ok(())
    }
}

#[test]
fn copying_a_business_database_does_not_transfer_the_owner_credential() {
    let owner = Keychain(Memory::default());
    let other = Keychain(Memory::default());
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    let tx = db.transaction().unwrap();
    amazon_ops::migrate(&tx).unwrap();
    amazon_ops::migrate_board(&tx).unwrap();
    amazon_ops::migrate_rates(&tx).unwrap();
    amazon_ops::migrate_shortlist(&tx).unwrap();
    amazon_ops::migrate_uids(&tx).unwrap();
    amazon_ops::migrate_usage_runs(&tx).unwrap();
    amazon_ops::migrate_workflow(&tx).unwrap();
    amazon_ops::migrate_products(&tx).unwrap();
    amazon_ops::migrate_conversations(&tx).unwrap();
    amazon_ops::migrate_reports(&tx).unwrap();
    tx.commit().unwrap();
    rates::bind(&mut db, &Actor::local_human(), &owner).unwrap();
    let today = chrono::Local::now().date_naive();
    assert_eq!(
        rates::library(&db, &owner, today).unwrap().access,
        rates::Access::Owner
    );
    assert_eq!(
        rates::library(&db, &other, today).unwrap().access,
        rates::Access::Member
    );
    let (id, reference): (String, String) = db
        .query_row("SELECT uid,identity_ref FROM ops_rate_owner", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_ne!(owner.0.get(&id).unwrap().unwrap(), reference);
    other.0.set(&id, &reference).unwrap();
    assert_eq!(
        rates::library(&db, &other, today).unwrap().access,
        rates::Access::Member
    );
    assert!(rates::bind(&mut db, &Actor::local_human(), &other).is_err());
}

#[test]
fn text_files_must_have_a_reviewable_original_and_never_fall_back_to_manual() {
    for data in [
        vec![b' '; 100],
        vec![b'A'; 256 * 1024 + 1],
        b"api_key: synthetic-fixture".to_vec(),
    ] {
        assert!(inspect("source.txt", &data).is_err());
    }
    assert_eq!(inspect("sample.txt", b"21 kg").unwrap().tool, "text");
}
