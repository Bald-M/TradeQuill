//! 商品档案（#170）。店铺、厂家和编码都是合成数据。
use super::*;
use crate::products::{
    self, Attribute, BindInput, Code, CodeRow, CorrectInput, EndInput, Error, Lookup, OwnerInput,
    OwnerKind, PageQuery, ProductPage, Revision, StyleInput, VariantInput,
};

const TODAY: &str = "2026-12-12";

/// 两个店铺、一个厂家，以及分红、蓝两种规格的款式。
struct Archive {
    store: String,
    other_store: String,
    factory: String,
    style: String,
    red: String,
    blue: String,
}

fn archive(conn: &mut Connection) -> Archive {
    let style = add_style(conn, "SAMPLE-A");
    Archive {
        store: add_owner(conn, OwnerKind::Store, "示例一店"),
        other_store: add_owner(conn, OwnerKind::Store, "示例二店"),
        factory: add_owner(conn, OwnerKind::Factory, "示例厂甲"),
        red: add_variant(conn, &style, "SAMPLE-A-RED", &[("颜色", "红")]),
        blue: add_variant(conn, &style, "SAMPLE-A-BLUE", &[("颜色", "蓝")]),
        style,
    }
}

fn new_owner(kind: OwnerKind, name: &str) -> OwnerInput {
    OwnerInput {
        kind,
        revision: None,
        name: name.into(),
    }
}

fn add_owner(conn: &mut Connection, kind: OwnerKind, name: &str) -> String {
    products::save_owner(conn, &human(), new_owner(kind, name))
        .unwrap()
        .id
}

fn new_style(code: &str) -> StyleInput {
    StyleInput {
        revision: None,
        code: code.into(),
        name: format!("样品 {code}"),
        notes: String::new(),
    }
}

fn add_style(conn: &mut Connection, code: &str) -> String {
    products::save_style(conn, &human(), new_style(code))
        .unwrap()
        .id
}

fn attributes(values: &[(&str, &str)]) -> Vec<Attribute> {
    let attribute = |(name, value): &(&str, &str)| Attribute {
        name: (*name).into(),
        value: (*value).into(),
    };
    values.iter().map(attribute).collect()
}

fn new_variant(style: &str, code: &str, values: &[(&str, &str)]) -> VariantInput {
    VariantInput {
        revision: None,
        style_id: style.into(),
        code: code.into(),
        attributes: attributes(values),
    }
}

fn add_variant(conn: &mut Connection, style: &str, code: &str, values: &[(&str, &str)]) -> String {
    products::save_variant(conn, &human(), new_variant(style, code, values))
        .unwrap()
        .id
}

fn sku(store: &str, sku: &str) -> Code {
    listed(store, sku, None, None)
}

fn listed(store: &str, sku: &str, asin: Option<&str>, fnsku: Option<&str>) -> Code {
    Code::StoreSku {
        store_id: store.into(),
        sku: sku.into(),
        asin: asin.map(Into::into),
        fnsku: fnsku.map(Into::into),
    }
}

fn article(factory: &str, article_no: &str, spec: &str) -> Code {
    Code::Factory {
        factory_id: factory.into(),
        article_no: article_no.into(),
        spec: spec.into(),
    }
}

fn binding(variant: &str, code: Code, from: &str) -> BindInput {
    BindInput {
        variant_id: variant.into(),
        code,
        effective_from: from.into(),
        source: "店铺后台".into(),
    }
}

fn bind(conn: &mut Connection, variant: &str, code: Code, from: &str) -> Result<Revision, Error> {
    products::bind_code(conn, &human(), binding(variant, code, from), date(TODAY))
}

fn correction(old: &Revision, variant: &str, code: Code, from: &str) -> CorrectInput {
    CorrectInput {
        revision: old.clone(),
        variant_id: variant.into(),
        code,
        effective_from: from.into(),
        source: "仓库核对".into(),
        reason: "贴标时发现关联错误".into(),
    }
}

fn correct(
    conn: &mut Connection,
    old: &Revision,
    variant: &str,
    code: Code,
    from: &str,
) -> Result<Revision, Error> {
    let input = correction(old, variant, code, from);
    products::correct_code(conn, &human(), input, date(TODAY))
}

fn ending(old: &Revision, to: &str) -> EndInput {
    EndInput {
        kind: OwnerKind::Store,
        revision: old.clone(),
        effective_to: to.into(),
        reason: "不再使用".into(),
    }
}

fn end(conn: &mut Connection, old: &Revision, to: &str) -> Result<(), Error> {
    products::end_code(conn, &human(), ending(old, to), date(TODAY))
}

/// 某天该店铺 SKU 对应的子款。
fn on(conn: &Connection, store: &str, sku: &str, day: &str) -> Option<String> {
    products::resolve_store_sku(conn, store, sku, date(day))
        .unwrap()
        .map(|row| row.variant_id)
}

fn stored(conn: &Connection, id: &str) -> CodeRow {
    products::get_code(conn, OwnerKind::Store, id).unwrap()
}

/// 每个候选子款的编号和依据，保持返回顺序。
fn reasons(found: &Lookup) -> Vec<(&str, Vec<&str>)> {
    let mut listed = Vec::new();
    for candidate in &found.candidates {
        let codes = candidate.reasons.iter().map(|r| r.code.as_str()).collect();
        listed.push((candidate.variant_code.as_str(), codes));
    }
    listed
}

fn page(conn: &Connection, page: u32, filter: &str) -> ProductPage {
    let query = PageQuery {
        page,
        filter: filter.into(),
    };
    products::page(conn, query, date(TODAY)).unwrap()
}

/// 商品档案和审计的全部内容。
fn dump(conn: &Connection) -> String {
    let mut text = String::new();
    for table in [
        "ops_stores",
        "ops_factories",
        "ops_styles",
        "ops_variants",
        "ops_factory_codes",
        "ops_store_skus",
        "ops_audit_log",
    ] {
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY id"))
            .unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for column in 0..columns {
                text.push_str(&format!("{table}|{:?}\n", row.get_ref(column).unwrap()));
            }
        }
    }
    text
}

/// 操作被拒绝，且没有留下任何改动。
fn rejected<T: std::fmt::Debug>(
    conn: &mut Connection,
    operation: impl FnOnce(&mut Connection) -> Result<T, Error>,
) -> Error {
    let before = dump(conn);
    let error = operation(conn).unwrap_err();
    assert_eq!(dump(conn), before, "{error:?}");
    error
}

/// 六张表各写至少一行，含一次补录 ASIN 的更正。
pub(super) fn write_archive(conn: &mut Connection) {
    let a = archive(conn);
    let code = article(&a.factory, "F-100", "红");
    bind(conn, &a.red, code, "2026-03-01").unwrap();
    let old = bind(conn, &a.red, sku(&a.store, "SAMPLE-1"), "2026-03-01").unwrap();
    let code = listed(&a.store, "SAMPLE-1", Some("B0TEST0001"), None);
    correct(conn, &old, &a.red, code, "2026-04-01").unwrap();
}

#[test]
fn first_style_without_asin_binds_each_spec_separately() {
    let mut conn = db();
    let a = archive(&mut conn);
    // 厂家的两种颜色共用一个款号，靠厂家规格区分。
    for (variant, spec, text) in [(&a.red, "红", "SAMPLE-RED"), (&a.blue, "蓝", "SAMPLE-BLUE")] {
        let code = article(&a.factory, "F-100", spec);
        bind(&mut conn, variant, code, "2026-03-01").unwrap();
        bind(&mut conn, variant, sku(&a.store, text), "2026-03-01").unwrap();

        let made = products::resolve_factory_code(&conn, &a.factory, "F-100", spec, date(TODAY));
        assert_eq!(made.unwrap().unwrap().variant_id, *variant);
        assert_eq!(on(&conn, &a.store, text, TODAY).as_ref(), Some(variant));
    }

    let detail = products::detail(&conn, &a.style).unwrap();
    assert_eq!(detail.style.code, "SAMPLE-A");
    let codes = |index: usize| -> Vec<Code> {
        let rows = detail.variants[index].codes.iter();
        rows.map(|row| row.code.code.clone()).collect()
    };
    assert_eq!(detail.variants.len(), 2);
    assert_eq!(detail.variants[0].attributes, attributes(&[("颜色", "红")]));
    assert_eq!(
        codes(0),
        [
            sku(&a.store, "SAMPLE-RED"),
            article(&a.factory, "F-100", "红")
        ]
    );
    assert_eq!(
        codes(1),
        [
            sku(&a.store, "SAMPLE-BLUE"),
            article(&a.factory, "F-100", "蓝")
        ]
    );

    let item = page(&conn, 1, "").items.remove(0);
    assert_eq!(
        (item.variant_count, item.sku_count, item.factory_count),
        (2, 2, 1)
    );
}

#[test]
fn a_style_holds_each_spec_once() {
    let mut conn = db();
    let style = add_style(&mut conn, "SAMPLE-A");
    let other = add_style(&mut conn, "SAMPLE-B");
    let spec = [("Color", "Red"), ("Size", "M")];
    add_variant(&mut conn, &style, "A-1", &spec);
    // 顺序、大小写和首尾空白不同仍是同一规格。
    let same = new_variant(&style, "A-2", &[(" size", "m "), ("COLOR", "red")]);
    let error = rejected(&mut conn, |c| products::save_variant(c, &human(), same));
    assert_eq!(
        (error.code, error.field),
        ("product_duplicate", Some("attributes"))
    );
    add_variant(&mut conn, &other, "B-1", &spec);
    // 单一规格不填属性，每款一个。
    add_variant(&mut conn, &style, "A-3", &[]);
    let single = new_variant(&style, "A-4", &[]);
    let error = rejected(&mut conn, |c| products::save_variant(c, &human(), single));
    assert_eq!(
        (error.code, error.field),
        ("product_duplicate", Some("attributes"))
    );
}

#[test]
fn later_asin_keeps_the_period_without_asin() {
    let mut conn = db();
    let a = archive(&mut conn);
    let old = bind(
        &mut conn,
        &a.red,
        listed(&a.store, "SAMPLE-1", Some(" "), None),
        "2026-03-01",
    )
    .unwrap();
    let code = listed(
        &a.store,
        "SAMPLE-1",
        Some(" b0test0001 "),
        Some("x0test0001"),
    );
    correct(&mut conn, &old, &a.red, code, "2026-04-01").unwrap();
    let code = |day: &str| {
        let row = products::resolve_store_sku(&conn, &a.store, "SAMPLE-1", date(day)).unwrap();
        row.unwrap().code.code
    };
    assert_eq!(code("2026-03-31"), sku(&a.store, "SAMPLE-1"));
    assert_eq!(
        code("2026-04-01"),
        listed(&a.store, "SAMPLE-1", Some("B0TEST0001"), Some("X0TEST0001"))
    );
}

#[test]
fn same_store_same_sku_is_blocked_and_other_store_is_isolated() {
    let mut conn = db();
    let a = archive(&mut conn);
    bind(&mut conn, &a.red, sku(&a.store, "SAMPLE-1"), "2026-03-01").unwrap();
    // 换子款或重复提交同一子款，都不能并入原映射。
    for variant in [&a.blue, &a.red] {
        for from in ["2026-02-01", "2026-03-01", "2026-04-01"] {
            let code = sku(&a.store, " SAMPLE-1 ");
            let error = rejected(&mut conn, |c| bind(c, variant, code, from));
            assert_eq!(
                (error.code, error.field, error.style_id.as_ref()),
                ("product_code_conflict", Some("sku"), Some(&a.style))
            );
        }
    }
    let code = sku(&a.other_store, "SAMPLE-1");
    bind(&mut conn, &a.blue, code, "2026-03-01").unwrap();
    assert_eq!(on(&conn, &a.store, "SAMPLE-1", TODAY), Some(a.red.clone()));
    assert_eq!(
        on(&conn, &a.other_store, "SAMPLE-1", TODAY),
        Some(a.blue.clone())
    );

    // 厂家款号同理，规格不同时可以另外关联。
    let other_factory = add_owner(&mut conn, OwnerKind::Factory, "示例厂乙");
    let code = article(&a.factory, "F-100", "");
    bind(&mut conn, &a.red, code.clone(), "2026-03-01").unwrap();
    let error = rejected(&mut conn, |c| bind(c, &a.blue, code, "2026-04-01"));
    assert_eq!(
        (error.code, error.field, error.style_id.as_ref()),
        ("product_code_conflict", Some("articleNo"), Some(&a.style))
    );
    for code in [
        article(&a.factory, "F-100", "蓝"),
        article(&other_factory, "F-100", ""),
    ] {
        bind(&mut conn, &a.blue, code, "2026-03-01").unwrap();
    }
}

/// 绕过业务代码直接写库时，唯一索引仍拦住第二条有效映射。
#[test]
fn open_index_blocks_a_direct_duplicate_insert() {
    let mut conn = db();
    let a = archive(&mut conn);
    bind(&mut conn, &a.red, sku(&a.store, "SAMPLE-1"), "2026-03-01").unwrap();
    let code = article(&a.factory, "F-100", "红");
    bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    for (table, key) in [
        ("ops_store_skus", "store_id, sku"),
        ("ops_factory_codes", "factory_id, article_no, spec"),
    ] {
        let sql = format!(
            "INSERT INTO {table} (uid, {key}, variant_id, source, effective_from, entered_by,
                entered_at, updated_by, updated_at)
             SELECT 'copy', {key}, variant_id, source, '2026-05-01', entered_by, entered_at,
                updated_by, updated_at FROM {table}"
        );
        let error = conn.execute(&sql, []).unwrap_err();
        assert_eq!(
            error.sqlite_error_code(),
            Some(ErrorCode::ConstraintViolation)
        );
    }
}

#[test]
fn same_store_asin_or_fnsku_cannot_point_to_two_variants() {
    let mut conn = db();
    let a = archive(&mut conn);
    let (asin, fnsku) = (Some("B0TEST0001"), Some("X0TEST0001"));
    let first = bind(
        &mut conn,
        &a.red,
        listed(&a.store, "SAMPLE-1", asin, fnsku),
        "2026-03-01",
    )
    .unwrap();
    // 同一子款的多个 SKU 可以共用。
    let code = listed(&a.store, "SAMPLE-1-FBM", asin, fnsku);
    let second = bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    for (code, field) in [
        (
            listed(&a.store, "SAMPLE-2", Some("b0test0001"), None),
            "asin",
        ),
        (
            listed(&a.store, "SAMPLE-2", None, Some("x0test0001")),
            "fnsku",
        ),
    ] {
        let error = rejected(&mut conn, |c| bind(c, &a.blue, code, "2026-04-01"));
        assert_eq!(
            (error.code, error.field, error.style_id.as_ref()),
            ("product_code_conflict", Some(field), Some(&a.style))
        );
    }
    // 其他店铺不检查。停用后，同店铺也可从停用日起改给别的子款。
    let code = listed(&a.other_store, "SAMPLE-2", asin, fnsku);
    bind(&mut conn, &a.blue, code, "2026-04-01").unwrap();
    for row in [&first, &second] {
        end(&mut conn, row, "2026-05-01").unwrap();
    }
    let code = listed(&a.store, "SAMPLE-2", asin, fnsku);
    let error = rejected(&mut conn, |c| bind(c, &a.blue, code.clone(), "2026-04-30"));
    assert_eq!(error.field, Some("asin"));
    bind(&mut conn, &a.blue, code, "2026-05-01").unwrap();
}

#[test]
fn sku_lookup_ranks_reasons_and_never_writes() {
    let mut conn = db();
    let a = archive(&mut conn);
    let third = add_owner(&mut conn, OwnerKind::Store, "示例三店");
    let style = add_style(&mut conn, "SAMPLE-B");
    // 编号顺序与依据强弱相反，确认按依据排序。
    let mut variants = Vec::new();
    for code in ["V-8", "V-7", "V-6", "V-5", "V-4", "V-3", "V-2", "sample-x"] {
        variants.push(add_variant(&mut conn, &style, code, &[("款", code)]));
    }
    let (asin, fnsku) = (Some("B0TEST0001"), Some("X0TEST0001"));
    let mut bound = |variant: usize, code: Code, from: &str| {
        bind(&mut conn, &variants[variant], code, from).unwrap()
    };
    bound(0, listed(&a.store, "SAMPLE-1", None, fnsku), "2026-03-01");
    bound(1, listed(&a.store, "SAMPLE-2", asin, None), "2026-03-01");
    bound(2, sku(&a.store, "Sample-X"), "2026-03-01");
    let past = bound(3, sku(&a.store, "SAMPLE-X"), "2026-01-01");
    bound(
        5,
        listed(&a.other_store, "SAMPLE-3", asin, None),
        "2026-03-01",
    );
    bound(6, listed(&third, "SAMPLE-X", asin, None), "2026-03-01");
    end(&mut conn, &past, "2026-02-01").unwrap();
    let later = sku(&a.store, "SAMPLE-X");
    bind(&mut conn, &variants[4], later, "2026-07-01").unwrap();

    let asked = || listed(&a.store, "SAMPLE-X", asin, fnsku);
    let before = conn.total_changes();
    let found = products::lookup(&conn, asked(), date("2026-06-01")).unwrap();
    assert_eq!(found.resolved, None);
    assert_eq!(
        reasons(&found),
        [
            ("V-8", vec!["sameStoreFnsku"]),
            ("V-7", vec!["sameStoreAsin"]),
            ("V-6", vec!["sameStoreSkuCase"]),
            ("V-5", vec!["sameStoreSkuPast"]),
            ("V-4", vec!["sameStoreSkuLater"]),
            ("V-2", vec!["otherStoreAsin", "otherStoreSku"]),
            ("V-3", vec!["otherStoreAsin"]),
            ("sample-x", vec!["variantCode"]),
        ]
    );
    let first = &found.candidates[0];
    assert_eq!(
        (&first.style_code[..], &first.style_name[..]),
        ("SAMPLE-B", "样品 SAMPLE-B")
    );
    assert_eq!(first.attributes, attributes(&[("款", "V-8")]));
    assert!(found.candidates[5].reasons[1]
        .text
        .contains("不代表同一商品"));
    let again = products::lookup(&conn, asked(), date("2026-06-01")).unwrap();
    assert_eq!(again, found);

    // 查到当时的映射时不给候选。
    let found = products::lookup(&conn, asked(), date("2026-07-01")).unwrap();
    assert_eq!(found.resolved.unwrap().variant_code, "V-4");
    assert!(found.candidates.is_empty());
    assert_eq!(conn.total_changes(), before);
}

#[test]
fn article_lookup_ranks_reasons() {
    let mut conn = db();
    let a = archive(&mut conn);
    let other = add_owner(&mut conn, OwnerKind::Factory, "示例厂乙");
    let style = add_style(&mut conn, "SAMPLE-B");
    let mut variants = Vec::new();
    for code in ["V-5", "V-4", "V-3", "V-2", "f-100"] {
        variants.push(add_variant(&mut conn, &style, code, &[("款", code)]));
    }
    let mut bound = |variant: usize, code: Code, from: &str| {
        bind(&mut conn, &variants[variant], code, from).unwrap()
    };
    bound(0, article(&a.factory, "F-100", "红"), "2026-03-01");
    let past = bound(1, article(&a.factory, "F-100", "蓝"), "2026-01-01");
    bound(2, article(&a.factory, "F-100", "绿"), "2026-07-01");
    bound(3, article(&other, "F-100", "蓝"), "2026-03-01");
    let input = EndInput {
        kind: OwnerKind::Factory,
        ..ending(&past, "2026-02-01")
    };
    products::end_code(&mut conn, &human(), input, date(TODAY)).unwrap();

    let asked = article(&a.factory, "F-100", "蓝");
    let found = products::lookup(&conn, asked, date("2026-06-01")).unwrap();
    assert_eq!(found.resolved, None);
    assert_eq!(
        reasons(&found),
        [
            ("V-5", vec!["sameFactoryArticle"]),
            ("V-4", vec!["sameFactoryArticlePast"]),
            ("V-3", vec!["sameFactoryArticleLater"]),
            ("V-2", vec!["otherFactoryArticle"]),
            ("f-100", vec!["styleOrVariantCode"]),
        ]
    );

    // 款号等于款式编号时，该款的子款都是候选，最多返回 20 个。
    let wide = add_style(&mut conn, "F-200");
    for index in 10..35 {
        let code = format!("W-{index}");
        add_variant(&mut conn, &wide, &code, &[("款", &code)]);
    }
    let asked = article(&a.factory, "f-200", "");
    let found = products::lookup(&conn, asked, date("2026-06-01")).unwrap();
    assert_eq!(found.candidates.len(), 20);
    assert_eq!(reasons(&found)[0], ("W-10", vec!["styleOrVariantCode"]));
    assert_eq!(reasons(&found)[19].0, "W-29");
}

#[test]
fn binding_records_its_source_and_matching_reasons() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = sku(&a.other_store, "SK-RED-001");
    bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    // 形似密钥的 SKU 照常保存。
    let code = sku(&a.store, "SK-RED-001");
    let row = bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    let entries = audit::list(&conn).unwrap();
    let entry = entries.iter().find(|e| e.entity_id == row.id).unwrap();
    assert_eq!(
        (&entry.action[..], &entry.entity[..]),
        ("create", "ops_store_skus")
    );
    assert_eq!(
        entry.detail,
        Some(json!({ "source": "店铺后台", "candidateReasons": ["otherStoreSku"] }))
    );
    let row = stored(&conn, &row.id);
    assert_eq!(
        (&row.source[..], &row.entered_by[..], &row.updated_by[..]),
        ("店铺后台", "human:local", "human:local")
    );
    assert_eq!(row.entered_at, row.updated_at);
}

#[test]
fn correction_keeps_old_dates_and_old_row() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = sku(&a.store, "SAMPLE-1");
    let old = bind(&mut conn, &a.red, code.clone(), "2026-03-01").unwrap();
    let new = correct(&mut conn, &old, &a.blue, code.clone(), "2026-04-01").unwrap();
    for (day, expected) in [
        ("2026-02-28", None),
        ("2026-03-01", Some(&a.red)),
        ("2026-03-31", Some(&a.red)),
        ("2026-04-01", Some(&a.blue)),
        (TODAY, Some(&a.blue)),
    ] {
        assert_eq!(
            on(&conn, &a.store, "SAMPLE-1", day).as_ref(),
            expected,
            "{day}"
        );
    }
    // 旧订单保存的映射编号仍读到当时的内容。
    let kept = stored(&conn, &old.id);
    assert_eq!(
        (kept.version, &kept.variant_id, &kept.code.code),
        (2, &a.red, &code)
    );
    assert_eq!(
        (&kept.effective_from[..], kept.effective_to.as_deref()),
        ("2026-03-01", Some("2026-04-01"))
    );
    assert_eq!(kept.ended_reason.as_deref(), Some("贴标时发现关联错误"));
    let current = stored(&conn, &new.id);
    assert_eq!((current.version, current.effective_to), (1, None));
    assert_eq!(current.replaces_id, Some(old.id.clone()));
    // 关闭前后的内容进审计。
    let entries = audit::list(&conn).unwrap();
    let closed = entries.iter().find(|e| e.entity_id == old.id).unwrap();
    let detail = closed.detail.as_ref().unwrap();
    assert_eq!((&closed.action[..], closed.entity_version), ("update", 2));
    assert_eq!(detail["before"]["effectiveTo"], json!(null));
    assert_eq!(detail["after"]["effectiveTo"], "2026-04-01");
    // 历史里当前映射在前。
    let detail = products::detail(&conn, &a.style).unwrap();
    assert_eq!(detail.variants[0].codes, [kept]);
    assert_eq!(detail.variants[1].codes[0].id, new.id);
}

#[test]
fn corrections_can_start_on_or_before_the_old_start() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = sku(&a.store, "SAMPLE-1");
    let ended = bind(&mut conn, &a.blue, code.clone(), "2026-01-01").unwrap();
    end(&mut conn, &ended, "2026-02-01").unwrap();
    let first = bind(&mut conn, &a.red, code.clone(), "2026-03-01").unwrap();
    // 同一天更正：旧映射不再匹配任何日期，但保留在历史里。
    let second = correct(&mut conn, &first, &a.blue, code.clone(), "2026-03-01").unwrap();
    assert_eq!(
        on(&conn, &a.store, "SAMPLE-1", "2026-03-01"),
        Some(a.blue.clone())
    );
    // 生效日提前，但不能盖住更早的历史。
    let error = rejected(&mut conn, |c| {
        correct(c, &second, &a.blue, code.clone(), "2026-01-31")
    });
    assert_eq!(
        (error.code, error.field, error.style_id.as_ref()),
        (
            "product_code_conflict",
            Some("effectiveFrom"),
            Some(&a.style)
        )
    );
    assert!(error.message.contains("2026-02-01"), "{}", error.message);
    let third = correct(&mut conn, &second, &a.blue, code.clone(), "2026-02-01").unwrap();
    assert_eq!(
        on(&conn, &a.store, "SAMPLE-1", "2026-02-15"),
        Some(a.blue.clone())
    );
    for row in [&first, &second] {
        let kept = stored(&conn, &row.id);
        assert_eq!(kept.effective_to.as_deref(), Some("2026-03-01"));
        assert_eq!(kept.effective_from, "2026-03-01");
    }
    let detail = products::detail(&conn, &a.style).unwrap();
    let blue: Vec<_> = detail.variants[1].codes.iter().map(|c| &c.id).collect();
    assert_eq!(blue, [&third.id, &second.id, &ended.id]);

    // 内容相同且生效日不提前，不产生新行。
    let error = rejected(&mut conn, |c| {
        correct(c, &third, &a.blue, code.clone(), "2026-05-01")
    });
    assert_eq!((error.code, error.field), ("product_invalid", None));
    let error = rejected(&mut conn, |c| {
        correct(c, &third, &a.red, code, "2026-12-13")
    });
    assert_eq!(
        (error.code, error.field),
        ("product_invalid", Some("effectiveFrom"))
    );
}

/// SKU 本身录错时，从更正日起改用新 SKU，旧 SKU 在旧日期仍可查。
#[test]
fn correction_can_replace_the_code_itself() {
    let mut conn = db();
    let a = archive(&mut conn);
    let old = bind(&mut conn, &a.red, sku(&a.store, "SAMPLE-1"), "2026-03-01").unwrap();
    bind(&mut conn, &a.blue, sku(&a.store, "SAMPLE-2"), "2026-03-01").unwrap();
    let error = rejected(&mut conn, |c| {
        correct(c, &old, &a.red, sku(&a.store, "SAMPLE-2"), "2026-04-01")
    });
    assert_eq!(
        (error.code, error.field),
        ("product_code_conflict", Some("sku"))
    );
    let code = sku(&a.other_store, "SAMPLE-3");
    correct(&mut conn, &old, &a.red, code, "2026-04-01").unwrap();
    assert_eq!(
        on(&conn, &a.store, "SAMPLE-1", "2026-03-31"),
        Some(a.red.clone())
    );
    assert_eq!(on(&conn, &a.store, "SAMPLE-1", "2026-04-01"), None);
    assert_eq!(
        on(&conn, &a.other_store, "SAMPLE-3", "2026-04-01"),
        Some(a.red.clone())
    );
}

#[test]
fn ended_code_leaves_a_gap_and_can_be_rebound() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = sku(&a.store, "SAMPLE-1");
    let old = bind(&mut conn, &a.red, code.clone(), "2026-03-01").unwrap();
    for (to, field) in [("2026-02-28", "effectiveTo"), ("2026-12-13", "effectiveTo")] {
        let error = rejected(&mut conn, |c| end(c, &old, to));
        assert_eq!((error.code, error.field), ("product_invalid", Some(field)));
    }
    end(&mut conn, &old, "2026-04-01").unwrap();
    let error = rejected(&mut conn, |c| bind(c, &a.blue, code.clone(), "2026-03-31"));
    assert_eq!(
        (error.code, error.field),
        ("product_code_conflict", Some("effectiveFrom"))
    );
    assert!(error.message.contains("2026-04-01"), "{}", error.message);
    bind(&mut conn, &a.blue, code, "2026-05-01").unwrap();
    for (day, expected) in [
        ("2026-03-31", Some(&a.red)),
        ("2026-04-01", None),
        ("2026-04-30", None),
        ("2026-05-01", Some(&a.blue)),
    ] {
        assert_eq!(
            on(&conn, &a.store, "SAMPLE-1", day).as_ref(),
            expected,
            "{day}"
        );
    }
    // 生效当天停用等于作废，同一天可以重新关联。
    let code = sku(&a.store, "SAMPLE-2");
    let wrong = bind(&mut conn, &a.red, code.clone(), "2026-03-01").unwrap();
    end(&mut conn, &wrong, "2026-03-01").unwrap();
    assert_eq!(on(&conn, &a.store, "SAMPLE-2", "2026-03-01"), None);
    bind(&mut conn, &a.blue, code, "2026-03-01").unwrap();
}

#[test]
fn stale_versions_and_closed_rows_are_rejected() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = sku(&a.store, "SAMPLE-1");
    let old = bind(&mut conn, &a.red, code.clone(), "2026-03-01").unwrap();
    let changed = |id: &str, version| Revision {
        id: id.into(),
        version,
    };
    let stale = changed(&old.id, 2);
    let missing = changed("missing", 1);
    for row in [&stale, &missing] {
        let error = rejected(&mut conn, |c| {
            correct(c, row, &a.blue, code.clone(), "2026-04-01")
        });
        assert_eq!(error.code, "product_changed");
        let error = rejected(&mut conn, |c| end(c, row, "2026-04-01"));
        assert_eq!(error.code, "product_changed");
    }
    // 店铺 SKU 不能更正成厂家款号。
    let error = rejected(&mut conn, |c| {
        let code = article(&a.factory, "F-100", "");
        correct(c, &old, &a.red, code, "2026-04-01")
    });
    assert_eq!(error.code, "product_changed");
    end(&mut conn, &old, "2026-04-01").unwrap();
    let closed = changed(&old.id, 2);
    let error = rejected(&mut conn, |c| {
        correct(c, &closed, &a.blue, code.clone(), "2026-05-01")
    });
    assert_eq!(error.code, "product_changed");
    let error = rejected(&mut conn, |c| end(c, &closed, "2026-05-01"));
    assert_eq!(error.code, "product_changed");

    let error = rejected(&mut conn, |c| {
        let input = OwnerInput {
            revision: Some(changed(&a.store, 2)),
            ..new_owner(OwnerKind::Store, "示例三店")
        };
        products::save_owner(c, &human(), input)
    });
    assert_eq!(error.code, "product_changed");
    let error = rejected(&mut conn, |c| {
        let input = StyleInput {
            revision: Some(changed(&a.style, 2)),
            ..new_style("SAMPLE-C")
        };
        products::save_style(c, &human(), input)
    });
    assert_eq!(error.code, "product_changed");
    let error = rejected(&mut conn, |c| {
        let input = VariantInput {
            revision: Some(changed(&a.red, 2)),
            ..new_variant(&a.style, "SAMPLE-C", &[])
        };
        products::save_variant(c, &human(), input)
    });
    assert_eq!(error.code, "product_changed");
}

#[test]
fn only_people_can_change_the_archive() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = sku(&a.store, "SAMPLE-1");
    let old = bind(&mut conn, &a.red, code.clone(), "2026-03-01").unwrap();
    let today = date(TODAY);
    for actor in [agent(), Actor::Platform] {
        let errors = [
            rejected(&mut conn, |c| {
                products::save_owner(c, &actor, new_owner(OwnerKind::Store, "示例三店"))
            }),
            rejected(&mut conn, |c| {
                products::save_style(c, &actor, new_style("SAMPLE-C"))
            }),
            rejected(&mut conn, |c| {
                products::save_variant(c, &actor, new_variant(&a.style, "SAMPLE-C", &[]))
            }),
            rejected(&mut conn, |c| {
                let input = binding(&a.red, sku(&a.store, "SAMPLE-2"), "2026-03-01");
                products::bind_code(c, &actor, input, today)
            }),
            rejected(&mut conn, |c| {
                let input = correction(&old, &a.blue, code.clone(), "2026-04-01");
                products::correct_code(c, &actor, input, today)
            }),
            rejected(&mut conn, |c| {
                products::end_code(c, &actor, ending(&old, "2026-04-01"), today)
            }),
        ];
        assert!(errors.iter().all(|e| e.code == "product_human_required"));
    }
}

#[test]
fn failed_correction_rolls_back_the_closed_row() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = sku(&a.store, "SAMPLE-1");
    let old = bind(&mut conn, &a.red, code.clone(), "2026-03-01").unwrap();
    // 旧行已关闭、新行写入失败。
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_insert BEFORE INSERT ON ops_store_skus
         BEGIN SELECT RAISE(ABORT, 'ops_store_skus broken'); END",
    )
    .unwrap();
    let error = rejected(&mut conn, |c| {
        correct(c, &old, &a.blue, code.clone(), "2026-04-01")
    });
    assert_eq!(error.code, "product_storage");
    assert!(!error.message.contains("ops_"), "{}", error.message);
    conn.execute_batch("DROP TRIGGER fail_insert").unwrap();
    correct(&mut conn, &old, &a.blue, code, "2026-04-01").unwrap();
}

#[test]
fn two_mappings_on_one_day_are_reported_instead_of_picked() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = sku(&a.store, "SAMPLE-1");
    let old = bind(&mut conn, &a.red, code.clone(), "2026-03-01").unwrap();
    correct(&mut conn, &old, &a.blue, code.clone(), "2026-04-01").unwrap();
    conn.execute(
        "UPDATE ops_store_skus SET effective_to = '2026-05-01' WHERE uid = ?1",
        [&old.id],
    )
    .unwrap();
    let day = date("2026-04-15");
    let resolved = products::resolve_store_sku(&conn, &a.store, "SAMPLE-1", day);
    assert_eq!(resolved.unwrap_err().code, "product_history_invalid");
    let found = products::lookup(&conn, code, day);
    assert_eq!(found.unwrap_err().code, "product_history_invalid");
    assert_eq!(on(&conn, &a.store, "SAMPLE-1", TODAY), Some(a.blue));
}

#[test]
fn edits_are_versioned_and_unchanged_input_writes_nothing() {
    let mut conn = db();
    let a = archive(&mut conn);
    bind(&mut conn, &a.red, sku(&a.store, "SAMPLE-1"), "2026-03-01").unwrap();
    let current = |id: &str, version| {
        Some(Revision {
            id: id.into(),
            version,
        })
    };
    let store = |version, name: &str| OwnerInput {
        revision: current(&a.store, version),
        ..new_owner(OwnerKind::Store, name)
    };
    let style = |version, code: &str| StyleInput {
        revision: current(&a.style, version),
        ..new_style(code)
    };
    let red = |version, code: &str, color: &str| VariantInput {
        revision: current(&a.red, version),
        ..new_variant(&a.style, code, &[("颜色", color)])
    };
    // 先按原内容保存，再改，再按改后的内容重复保存。
    let unchanged = dump(&conn);
    let saved = [
        products::save_owner(&mut conn, &human(), store(1, " 示例一店 ")),
        products::save_style(&mut conn, &human(), style(1, "SAMPLE-A")),
        products::save_variant(&mut conn, &human(), red(1, "SAMPLE-A-RED", "红")),
    ];
    assert!(saved.into_iter().all(|r| r.unwrap().version == 1));
    assert_eq!(dump(&conn), unchanged);
    for version in [1, 2] {
        let saved = [
            products::save_owner(&mut conn, &human(), store(version, "示例旗舰店")),
            products::save_style(&mut conn, &human(), style(version, "sample-a")),
            products::save_variant(&mut conn, &human(), red(version, "SAMPLE-A-R", "正红")),
        ];
        assert!(saved.into_iter().all(|r| r.unwrap().version == 2));
    }
    let detail = products::detail(&conn, &a.style).unwrap();
    assert_eq!(
        (detail.style.version, &detail.style.code[..]),
        (2, "sample-a")
    );
    assert_eq!(detail.stores[0].name, "示例旗舰店");
    assert_eq!(detail.variants[0].code, "SAMPLE-A-R");
    assert_eq!(detail.variants[0].codes[0].code.owner_name, "示例旗舰店");
    let entries = audit::list(&conn).unwrap();
    let edits: Vec<_> = entries.iter().filter(|e| e.action == "update").collect();
    assert_eq!(edits.len(), 3);
    assert_eq!(
        edits[2].detail,
        Some(json!({ "before": { "name": "示例一店" }, "after": { "name": "示例旗舰店" } }))
    );

    // 编号和名称忽略大小写判重。
    add_owner(&mut conn, OwnerKind::Factory, "Factory B");
    let other = add_style(&mut conn, "SAMPLE-B");
    let error = rejected(&mut conn, |c| {
        products::save_owner(c, &human(), new_owner(OwnerKind::Factory, "factory b"))
    });
    assert_eq!(
        (error.code, error.field),
        ("product_duplicate", Some("name"))
    );
    let error = rejected(&mut conn, |c| {
        products::save_style(c, &human(), style(2, "sample-b"))
    });
    assert_eq!(
        (error.code, error.field),
        ("product_duplicate", Some("code"))
    );
    let error = rejected(&mut conn, |c| {
        let input = new_variant(&other, "sample-a-blue", &[]);
        products::save_variant(c, &human(), input)
    });
    assert_eq!(
        (error.code, error.field),
        ("product_duplicate", Some("code"))
    );
    // 子款不能改到别的款式下。
    let error = rejected(&mut conn, |c| {
        let input = VariantInput {
            style_id: other.clone(),
            ..red(2, "SAMPLE-A-R", "正红")
        };
        products::save_variant(c, &human(), input)
    });
    assert_eq!(
        (error.code, error.field),
        ("product_invalid", Some("styleId"))
    );
}

#[test]
fn rejected_input_names_the_field() {
    let mut conn = db();
    let a = archive(&mut conn);
    let long = |length: usize| "字".repeat(length);
    let invalid = |error: Error, field: &str| {
        assert_eq!(
            (error.code, error.field),
            ("product_invalid", Some(field)),
            "{error:?}"
        );
    };
    for (kind, name) in [
        (OwnerKind::Store, long(81)),
        (OwnerKind::Factory, long(161)),
        (OwnerKind::Store, " ".into()),
        (OwnerKind::Store, "一店\n二店".into()),
        (OwnerKind::Store, "一店\u{200b}二店".into()),
    ] {
        let error = rejected(&mut conn, |c| {
            products::save_owner(c, &human(), new_owner(kind, &name))
        });
        invalid(error, "name");
    }
    for (field, code, name, notes) in [
        ("code", long(41), long(1), String::new()),
        ("code", "\t".into(), long(1), String::new()),
        ("name", "S".into(), long(201), String::new()),
        ("name", "S".into(), String::new(), String::new()),
        ("notes", "S".into(), long(1), long(2001)),
        ("notes", "S".into(), long(1), "a\0b".into()),
    ] {
        let input = StyleInput {
            revision: None,
            code,
            name,
            notes,
        };
        let error = rejected(&mut conn, |c| products::save_style(c, &human(), input));
        invalid(error, field);
    }
    let style = a.style.as_str();
    let many: Vec<_> = (0..11).map(|i| (i.to_string(), long(1))).collect();
    let pair = |name: String, value: String| vec![(name, value)];
    for (field, style, code, values) in [
        ("styleId", "not-an-id", "V".into(), vec![]),
        ("code", style, long(41), vec![]),
        ("attributes", style, "V".into(), many),
        ("attributes", style, "V".into(), pair(long(41), long(1))),
        ("attributes", style, "V".into(), pair(long(1), long(81))),
        ("attributes", style, "V".into(), pair(long(1), " ".into())),
        (
            "attributes",
            style,
            "V".into(),
            vec![("Size".into(), "M".into()), ("size".into(), "L".into())],
        ),
    ] {
        let values: Vec<_> = values.iter().map(|(n, v)| (&n[..], &v[..])).collect();
        let input = new_variant(style, &code, &values);
        let error = rejected(&mut conn, |c| products::save_variant(c, &human(), input));
        invalid(error, field);
    }
    let good = || binding(&a.red, sku(&a.store, "SAMPLE-1"), "2026-03-01");
    let with = |code: Code| BindInput { code, ..good() };
    for (field, input) in [
        ("variantId", binding("1", sku(&a.store, "S"), "2026-03-01")),
        ("storeId", with(sku("示例一店", "S"))),
        ("sku", with(sku(&a.store, ""))),
        ("sku", with(sku(&a.store, &long(41)))),
        ("sku", with(sku(&a.store, "A\u{202e}B"))),
        ("asin", with(listed(&a.store, "S", Some("B0TEST001"), None))),
        (
            "asin",
            with(listed(&a.store, "S", Some("B0TEST-001"), None)),
        ),
        (
            "fnsku",
            with(listed(&a.store, "S", None, Some("X0TEST00012"))),
        ),
        ("factoryId", with(article("", "F-1", ""))),
        ("articleNo", with(article(&a.factory, " ", ""))),
        ("articleNo", with(article(&a.factory, &long(81), ""))),
        ("spec", with(article(&a.factory, "F-1", &long(121)))),
        (
            "effectiveFrom",
            binding(&a.red, sku(&a.store, "S"), "2026-3-1"),
        ),
        (
            "effectiveFrom",
            binding(&a.red, sku(&a.store, "S"), "2026-02-30"),
        ),
        (
            "effectiveFrom",
            binding(&a.red, sku(&a.store, "S"), "2026-12-13"),
        ),
        (
            "source",
            BindInput {
                source: " ".into(),
                ..good()
            },
        ),
        (
            "source",
            BindInput {
                source: long(201),
                ..good()
            },
        ),
    ] {
        let today = date(TODAY);
        let error = rejected(&mut conn, |c| {
            products::bind_code(c, &human(), input, today)
        });
        invalid(error, field);
    }
    let old = bind(&mut conn, &a.red, sku(&a.store, "SAMPLE-1"), "2026-03-01").unwrap();
    for reason in [" ".to_string(), long(201)] {
        let input = CorrectInput {
            reason: reason.clone(),
            ..correction(&old, &a.blue, sku(&a.store, "SAMPLE-1"), "2026-04-01")
        };
        let error = rejected(&mut conn, |c| {
            products::correct_code(c, &human(), input, date(TODAY))
        });
        invalid(error, "reason");
        let input = EndInput {
            reason,
            ..ending(&old, "2026-04-01")
        };
        let error = rejected(&mut conn, |c| {
            products::end_code(c, &human(), input, date(TODAY))
        });
        invalid(error, "reason");
    }
    let error = products::detail(&conn, "missing").unwrap_err();
    invalid(error, "styleId");
    for (field, page, filter) in [
        ("page", 0, String::new()),
        ("page", 1_000_001, String::new()),
        ("filter", 1, long(201)),
    ] {
        let error = products::page(&conn, PageQuery { page, filter }, date(TODAY)).unwrap_err();
        invalid(error, field);
    }
    let error = products::lookup(&conn, sku(&a.store, " "), date(TODAY)).unwrap_err();
    invalid(error, "sku");
}

#[test]
fn longest_input_is_kept_intact() {
    let mut conn = db();
    let long = |length: usize| "字".repeat(length);
    let store = add_owner(&mut conn, OwnerKind::Store, &long(80));
    let factory = add_owner(&mut conn, OwnerKind::Factory, &long(160));
    let input = StyleInput {
        revision: None,
        code: long(40),
        name: long(200),
        notes: format!("第一行\n第二行\t{}", long(1992)),
    };
    let style = products::save_style(&mut conn, &human(), input).unwrap().id;
    let values: Vec<_> = (0..10).map(|i| (i.to_string(), long(80))).collect();
    let values: Vec<_> = values.iter().map(|(n, v)| (&n[..], &v[..])).collect();
    let variant = add_variant(&mut conn, &style, &long(39), &values);
    for code in [
        sku(&store, &long(40)),
        article(&factory, &long(80), &long(120)),
    ] {
        let input = BindInput {
            source: long(200),
            ..binding(&variant, code, TODAY)
        };
        products::bind_code(&mut conn, &human(), input, date(TODAY)).unwrap();
    }
    let detail = products::detail(&conn, &style).unwrap();
    assert!(detail.style.notes.starts_with("第一行\n第二行\t字"));
    assert_eq!(detail.variants[0].attributes, attributes(&values));
    assert_eq!(detail.variants[0].codes.len(), 2);
}

#[test]
fn missing_references_are_named() {
    let mut conn = db();
    let a = archive(&mut conn);
    let missing = new_id();
    let bound = |code: Code| binding(&a.red, code, "2026-03-01");
    for (field, input) in [
        (
            "variantId",
            binding(&missing, sku(&a.store, "S"), "2026-03-01"),
        ),
        ("storeId", bound(sku(&missing, "S"))),
        // 厂家编号不能当店铺用。
        ("storeId", bound(sku(&a.factory, "S"))),
        ("factoryId", bound(article(&missing, "F-1", ""))),
    ] {
        let error = rejected(&mut conn, |c| {
            products::bind_code(c, &human(), input, date(TODAY))
        });
        assert_eq!(
            (error.code, error.field),
            ("product_not_found", Some(field))
        );
    }
    let error = rejected(&mut conn, |c| {
        products::save_variant(c, &human(), new_variant(&missing, "V", &[]))
    });
    assert_eq!(
        (error.code, error.field),
        ("product_not_found", Some("styleId"))
    );
    let error = products::detail(&conn, &missing).unwrap_err();
    assert_eq!(
        (error.code, error.field),
        ("product_not_found", Some("styleId"))
    );
    let error = products::get_code(&conn, OwnerKind::Store, &missing).unwrap_err();
    assert_eq!(error.code, "product_not_found");
}

#[test]
fn archive_size_is_bounded() {
    let mut conn = db();
    let style = add_style(&mut conn, "SAMPLE-A");
    for index in 0..100 {
        let code = format!("V-{index}");
        add_variant(&mut conn, &style, &code, &[("款", &code)]);
    }
    let error = rejected(&mut conn, |c| {
        products::save_variant(c, &human(), new_variant(&style, "V-100", &[]))
    });
    assert_eq!((error.code, error.field), ("product_invalid", None));
    for kind in [OwnerKind::Store, OwnerKind::Factory] {
        for index in 0..200 {
            add_owner(&mut conn, kind, &format!("示例 {index}"));
        }
        let error = rejected(&mut conn, |c| {
            products::save_owner(c, &human(), new_owner(kind, "示例 200"))
        });
        assert_eq!((error.code, error.field), ("product_invalid", None));
    }
}

#[test]
fn styles_are_paged_and_searched_by_any_code() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = listed(
        &a.store,
        "SAMPLE-OLD",
        Some("B0TEST0001"),
        Some("X0TEST0001"),
    );
    let old = bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    let code = sku(&a.store, "SAMPLE-NEW");
    correct(&mut conn, &old, &a.red, code, "2026-04-01").unwrap();
    for spec in ["红", "蓝"] {
        let code = article(&a.factory, "F_100", spec);
        bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    }
    for index in 1..=30 {
        add_style(&mut conn, &format!("STYLE-{index}"));
    }
    let first = page(&conn, 1, "");
    assert_eq!(
        (first.items.len(), first.total, first.page, first.page_size),
        (30, 31, 1, 30)
    );
    assert_eq!(first.items[0].code, "STYLE-30");
    assert_eq!(first.today, TODAY);
    assert_eq!((first.stores.len(), first.factories.len()), (2, 1));
    assert_eq!(first.stores[0].name, "示例一店");
    let last = page(&conn, 2, "").items;
    assert_eq!(last.len(), 1);
    // 计数只含今天有效的编码，厂家去重。
    assert_eq!(
        (
            last[0].variant_count,
            last[0].sku_count,
            last[0].factory_count
        ),
        (2, 1, 1)
    );
    // 生效日之前不计入。
    let query = PageQuery {
        page: 2,
        filter: String::new(),
    };
    let earlier = products::page(&conn, query, date("2026-02-28")).unwrap();
    assert_eq!(
        (earlier.items[0].sku_count, earlier.items[0].factory_count),
        (0, 0)
    );

    for (filter, total) in [
        ("sample-a", 1),
        ("样品 sample", 1),
        ("a-blue", 1),
        (" sample-old ", 1),
        ("SAMPLE-NEW", 1),
        ("b0test0001", 1),
        ("x0test", 1),
        ("f_100", 1),
        ("f-100", 0),
        ("%", 0),
        ("_", 1),
        ("style-3", 2),
    ] {
        let found = page(&conn, 1, filter);
        assert_eq!(found.total, total, "{filter}");
        assert_eq!(found.items.len() as u32, total, "{filter}");
    }
    assert!(page(&conn, 3, "").items.is_empty());
}

#[test]
fn list_time_follows_every_change_under_a_style() {
    let mut conn = db();
    let a = archive(&mut conn);
    let shown = |conn: &Connection| page(conn, 1, "").items.remove(0).updated_at;
    let mut last = shown(&conn);
    let mut moved = |conn: &Connection, step: &str| {
        let now = shown(conn);
        assert!(now > last, "{step}");
        last = now;
    };
    add_variant(&mut conn, &a.style, "SAMPLE-A-GREEN", &[("颜色", "绿")]);
    moved(&conn, "子款");
    let code = sku(&a.store, "SAMPLE-1");
    bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    moved(&conn, "店铺 SKU");
    let code = article(&a.factory, "F-100", "");
    bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    moved(&conn, "厂家款号");
    let input = StyleInput {
        revision: Some(Revision {
            id: a.style,
            version: 1,
        }),
        name: "改名".into(),
        ..new_style("SAMPLE-A")
    };
    products::save_style(&mut conn, &human(), input).unwrap();
    moved(&conn, "款式");
}

/// 桌面界面按这些键名读写，改动前先同步前端。
#[test]
fn json_matches_the_desktop_contract() {
    let mut conn = db();
    let a = archive(&mut conn);
    let input = serde_json::from_value(json!({
        "variantId": a.red, "effectiveFrom": "2026-03-01", "source": "店铺后台",
        "code": { "kind": "storeSku", "storeId": a.store, "sku": "SAMPLE-1" },
    }))
    .unwrap();
    let old = products::bind_code(&mut conn, &human(), input, date(TODAY)).unwrap();
    let input = serde_json::from_value(json!({
        "revision": { "id": old.id, "version": 1 }, "variantId": a.red, "reason": "补录",
        "effectiveFrom": "2026-04-01", "source": "店铺后台",
        "code": { "kind": "storeSku", "storeId": a.store, "sku": "SAMPLE-1",
            "asin": "B0TEST0001", "fnsku": null },
    }))
    .unwrap();
    let new = products::correct_code(&mut conn, &human(), input, date(TODAY)).unwrap();
    let row = stored(&conn, &new.id);
    let expected = json!({
        "id": new.id, "version": 1, "variantId": a.red, "styleId": a.style,
        "styleCode": "SAMPLE-A", "variantCode": "SAMPLE-A-RED",
        "code": { "kind": "storeSku", "storeId": a.store, "sku": "SAMPLE-1",
            "asin": "B0TEST0001", "fnsku": null, "ownerName": "示例一店" },
        "source": "店铺后台", "effectiveFrom": "2026-04-01", "effectiveTo": null,
        "endedReason": null, "replacesId": old.id, "enteredBy": "human:local",
        "enteredAt": row.entered_at, "updatedBy": "human:local", "updatedAt": row.updated_at,
    });
    assert_eq!(serde_json::to_value(&row).unwrap(), expected);

    let found = products::lookup(&conn, sku(&a.other_store, "SAMPLE-1"), date(TODAY)).unwrap();
    assert_eq!(
        serde_json::to_value(&found).unwrap(),
        json!({ "resolved": null, "candidates": [{
            "variantId": a.red, "styleId": a.style, "styleCode": "SAMPLE-A",
            "styleName": "样品 SAMPLE-A", "variantCode": "SAMPLE-A-RED",
            "attributes": [{ "name": "颜色", "value": "红" }],
            "reasons": [{ "code": "otherStoreSku", "text": found.candidates[0].reasons[0].text }],
        }] })
    );

    let detail = products::detail(&conn, &a.style).unwrap();
    let detail_json = serde_json::to_value(&detail).unwrap();
    assert_eq!(
        detail_json["style"],
        json!({ "id": a.style, "version": 1, "code": "SAMPLE-A", "name": "样品 SAMPLE-A",
            "notes": "", "updatedBy": "human:local", "updatedAt": detail.style.updated_at })
    );
    assert_eq!(
        detail_json["variants"][1],
        json!({ "id": a.blue, "version": 1, "code": "SAMPLE-A-BLUE",
            "attributes": [{ "name": "颜色", "value": "蓝" }], "codes": [] })
    );
    assert_eq!(
        detail_json["factories"],
        json!([{ "id": a.factory, "version": 1, "name": "示例厂甲" }])
    );

    let query: PageQuery = serde_json::from_value(json!({ "page": 1 })).unwrap();
    let shown = products::page(&conn, query, date(TODAY)).unwrap();
    assert_eq!(
        serde_json::to_value(&shown).unwrap(),
        json!({
            "items": [{ "id": a.style, "version": 1, "code": "SAMPLE-A", "name": "样品 SAMPLE-A",
                "variantCount": 2, "skuCount": 1, "factoryCount": 0,
                "updatedAt": shown.items[0].updated_at }],
            "page": 1, "pageSize": 30, "total": 1, "stores": detail_json["stores"],
            "factories": detail_json["factories"], "today": TODAY,
        })
    );

    for rejected in [
        json!({ "kind": "storeSku", "storeId": "s", "sku": "S", "price": "1" }),
        json!({ "kind": "factory", "factoryId": "f", "articleNo": "F" }),
        json!({ "kind": "asin", "asin": "B0TEST0001" }),
    ] {
        assert!(serde_json::from_value::<Code>(rejected).is_err());
    }
    let input = json!({ "kind": "store", "revision": null, "name": "一店", "owner": "x" });
    assert!(serde_json::from_value::<OwnerInput>(input).is_err());
}
