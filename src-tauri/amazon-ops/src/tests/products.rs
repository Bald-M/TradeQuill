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

fn end_article(conn: &mut Connection, old: &Revision, to: &str) {
    let input = EndInput {
        kind: OwnerKind::Factory,
        ..ending(old, to)
    };
    products::end_code(conn, &human(), input, date(TODAY)).unwrap();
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

/// 查厂家款号 F-100 的一种规格，逐条写出候选子款和依据，保持返回顺序。
fn article_reasons(conn: &Connection, a: &Archive, spec: &str, day: &str) -> Vec<String> {
    let found = products::lookup(conn, article(&a.factory, "F-100", spec), date(day)).unwrap();
    assert_eq!(found.resolved, None);
    let mut lines = Vec::new();
    for candidate in &found.candidates {
        for reason in &candidate.reasons {
            lines.push(format!("{} {}", candidate.variant_code, reason.text));
        }
    }
    lines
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
    // 只与已结束的历史重叠时改日期就行，直接给出最早可用的日期。
    let past = bind(&mut conn, &a.blue, sku(&a.store, "SAMPLE-2"), "2026-03-01").unwrap();
    end(&mut conn, &past, "2026-04-10").unwrap();
    for (asin, fnsku, label) in [(asin, None, "ASIN"), (None, fnsku, "FNSKU")] {
        let code = listed(&a.store, "SAMPLE-2", asin, fnsku);
        let error = rejected(&mut conn, |c| bind(c, &a.blue, code, "2026-04-01"));
        assert_eq!(
            (error.code, error.field, error.style_id.as_ref()),
            (
                "product_code_conflict",
                Some("effectiveFrom"),
                Some(&a.style)
            )
        );
        for part in [label, "2026-05-01", "SAMPLE-1"] {
            assert!(error.message.contains(part), "{}", error.message);
        }
    }
    let code = listed(&a.store, "SAMPLE-2", asin, fnsku);
    bind(&mut conn, &a.blue, code, "2026-05-01").unwrap();
}

/// 几个 SKU 共用 ASIN 和 FNSKU 时，按报错给的办法可以整体改到别的子款。
#[test]
fn skus_sharing_a_listing_move_one_by_one() {
    let mut conn = db();
    let a = archive(&mut conn);
    let shared = |text| listed(&a.store, text, Some("B0TEST0001"), Some("X0TEST0001"));
    let first = bind(&mut conn, &a.red, shared("SAMPLE-1"), "2026-03-01").unwrap();
    let second = bind(&mut conn, &a.red, shared("SAMPLE-1-FBM"), "2026-03-01").unwrap();
    let day = "2026-05-01";
    let error = rejected(&mut conn, |c| {
        correct(c, &first, &a.blue, shared("SAMPLE-1"), day)
    });
    assert_eq!(
        (error.code, error.field, error.style_id.as_ref()),
        ("product_code_conflict", Some("asin"), Some(&a.style))
    );
    for part in ["SAMPLE-1-FBM", "SAMPLE-A / SAMPLE-A-RED", "清空 ASIN"] {
        assert!(error.message.contains(part), "{}", error.message);
    }
    // 先清空另一条，改完这条，再把另一条改过来并补上。
    let cleared = sku(&a.store, "SAMPLE-1-FBM");
    let cleared = correct(&mut conn, &second, &a.red, cleared, day).unwrap();
    correct(&mut conn, &first, &a.blue, shared("SAMPLE-1"), day).unwrap();
    correct(&mut conn, &cleared, &a.blue, shared("SAMPLE-1-FBM"), day).unwrap();
    for text in ["SAMPLE-1", "SAMPLE-1-FBM"] {
        for (day, variant) in [("2026-04-30", &a.red), (day, &a.blue)] {
            let row = products::resolve_store_sku(&conn, &a.store, text, date(day)).unwrap();
            let row = row.unwrap();
            assert_eq!((&row.variant_id, row.code.code), (variant, shared(text)));
        }
    }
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

/// 规格与查询相同的依据都排在规格不同的前面，包括当天有效的其他规格。
#[test]
fn article_lookup_ranks_reasons() {
    let mut conn = db();
    let a = archive(&mut conn);
    let other = add_owner(&mut conn, OwnerKind::Factory, "示例厂乙");
    let style = add_style(&mut conn, "SAMPLE-B");
    // 编号顺序与依据强弱相反，确认按依据排序。
    let mut variants = Vec::new();
    for code in [
        "V-9", "V-8", "V-7", "V-6", "V-5", "V-4", "V-3", "V-2", "f-100",
    ] {
        variants.push(add_variant(&mut conn, &style, code, &[("款", code)]));
    }
    // 要查的「蓝」和另一种规格「绿」各有三个子款：停用、已更正、以后才关联。
    // 更正的日期比停用晚，仍排在停用后面。
    for (spec, places) in [("蓝", [0, 1, 2]), ("绿", [4, 5, 6])] {
        let code = article(&a.factory, "F-100", spec);
        let right = article(&a.factory, "F-300", spec);
        let [ended, corrected, later] = places.map(|place| &variants[place]);
        let old = bind(&mut conn, ended, code.clone(), "2026-01-01").unwrap();
        end_article(&mut conn, &old, "2026-02-01");
        let wrong = bind(&mut conn, corrected, code.clone(), "2026-03-01").unwrap();
        correct(&mut conn, &wrong, corrected, right, "2026-04-01").unwrap();
        bind(&mut conn, later, code, "2026-07-01").unwrap();
    }
    let red = article(&a.factory, "F-100", "红");
    bind(&mut conn, &variants[3], red, "2026-03-01").unwrap();
    let elsewhere = article(&other, "F-100", "蓝");
    bind(&mut conn, &variants[7], elsewhere, "2026-03-01").unwrap();

    let asked = article(&a.factory, "F-100", "蓝");
    let found = products::lookup(&conn, asked, date("2026-06-01")).unwrap();
    assert_eq!(found.resolved, None);
    let (past, corrected) = ("sameFactoryArticlePast", "sameFactoryArticleCorrected");
    assert_eq!(
        reasons(&found),
        [
            ("V-9", vec![past]),
            ("V-8", vec![corrected]),
            ("V-7", vec!["sameFactoryArticleLater"]),
            ("V-6", vec!["sameFactoryArticle"]),
            ("V-5", vec![past]),
            ("V-4", vec![corrected]),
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

/// 被更正掉的子款不写成停用，也不排在真正停用的前面。
#[test]
fn corrected_away_variants_rank_after_ended_ones() {
    let mut conn = db();
    let a = archive(&mut conn);
    let texts = |found: &Lookup| -> Vec<String> {
        let reasons = found.candidates.iter().flat_map(|c| &c.reasons);
        reasons.map(|reason| reason.text.clone()).collect()
    };
    let code = |asin| listed(&a.store, "SAMPLE-1", asin, None);
    let asin = Some("B0TEST0001");
    // 蓝先补录 ASIN，同一天发现关联错改成红，红用到 6 月停用。编号顺序是蓝在前。
    let first = bind(&mut conn, &a.blue, code(None), "2026-03-01").unwrap();
    let second = correct(&mut conn, &first, &a.blue, code(asin), "2026-04-01").unwrap();
    let third = correct(&mut conn, &second, &a.red, code(asin), "2026-04-01").unwrap();
    end(&mut conn, &third, "2026-06-01").unwrap();
    let found = products::lookup(&conn, code(None), date("2026-07-01")).unwrap();
    assert_eq!(
        reasons(&found),
        [
            ("SAMPLE-A-RED", vec!["sameStoreSkuPast"]),
            ("SAMPLE-A-BLUE", vec!["sameStoreSkuCorrected"]),
        ]
    );
    let shown = texts(&found);
    assert!(shown[0].contains("2026-06-01 起停用"), "{shown:?}");
    assert!(
        shown[1].contains("2026-04-01") && shown[1].contains("更正") && !shown[1].contains("停用"),
        "{shown:?}"
    );

    // 只补录 ASIN 再停用，仍是停用，不算被更正掉。
    let code = |asin| listed(&a.other_store, "SAMPLE-1", asin, None);
    let first = bind(&mut conn, &a.blue, code(None), "2026-03-01").unwrap();
    let second = correct(&mut conn, &first, &a.blue, code(asin), "2026-04-01").unwrap();
    end(&mut conn, &second, "2026-05-01").unwrap();
    let found = products::lookup(&conn, code(None), date("2026-07-01")).unwrap();
    assert_eq!(
        reasons(&found),
        [("SAMPLE-A-BLUE", vec!["sameStoreSkuPast"])]
    );
    assert!(texts(&found)[0].contains("2026-05-01 起停用"));

    // 厂家款号同理。
    let code = article(&a.factory, "F-100", "");
    let first = bind(&mut conn, &a.blue, code.clone(), "2026-03-01").unwrap();
    let second = correct(&mut conn, &first, &a.red, code.clone(), "2026-04-01").unwrap();
    let input = EndInput {
        kind: OwnerKind::Factory,
        ..ending(&second, "2026-06-01")
    };
    products::end_code(&mut conn, &human(), input, date(TODAY)).unwrap();
    let found = products::lookup(&conn, code, date("2026-07-01")).unwrap();
    assert_eq!(
        reasons(&found),
        [
            ("SAMPLE-A-RED", vec!["sameFactoryArticlePast"]),
            ("SAMPLE-A-BLUE", vec!["sameFactoryArticleCorrected"]),
        ]
    );
    assert!(!texts(&found)[1].contains("停用"));
}

/// 厂家规格不同就是不同的编码：日期和结束方式不能取自别的规格，规格相同的排在前面。
#[test]
fn article_history_is_told_apart_by_spec() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = |spec| article(&a.factory, "F-100", spec);
    // 「红」正常停用。「蓝」先误关联到红色子款，更正后也停用。
    let red = bind(&mut conn, &a.red, code("红"), "2026-03-01").unwrap();
    end_article(&mut conn, &red, "2026-05-01");
    let wrong = bind(&mut conn, &a.red, code("蓝"), "2026-03-01").unwrap();
    let blue = correct(&mut conn, &wrong, &a.blue, code("蓝"), "2026-06-01").unwrap();
    end_article(&mut conn, &blue, "2026-07-01");
    assert_eq!(
        article_reasons(&conn, &a, "红", "2026-08-01"),
        [
            "SAMPLE-A-RED 同厂家的款号曾关联此子款，2026-05-01 起停用",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「蓝」）曾关联此子款，2026-06-01 起已更正",
            "SAMPLE-A-BLUE 同厂家的款号（厂家规格「蓝」）曾关联此子款，2026-07-01 起停用",
        ]
    );
    assert_eq!(
        article_reasons(&conn, &a, "蓝", "2026-08-01"),
        [
            "SAMPLE-A-BLUE 同厂家的款号曾关联此子款，2026-07-01 起停用",
            "SAMPLE-A-RED 同厂家的款号曾关联此子款，2026-06-01 起已更正",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「红」）曾关联此子款，2026-05-01 起停用",
        ]
    );
}

/// 子款不变，只改厂家规格，也是更正。
#[test]
fn changing_only_the_spec_counts_as_a_correction() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = |spec| article(&a.factory, "F-100", spec);
    let old = bind(&mut conn, &a.red, code("红"), "2026-03-01").unwrap();
    let new = correct(&mut conn, &old, &a.red, code("红色"), "2026-04-01").unwrap();
    assert_eq!(
        article_reasons(&conn, &a, "红", "2026-05-01"),
        [
            "SAMPLE-A-RED 同厂家的款号曾关联此子款，2026-04-01 起已更正",
            "SAMPLE-A-RED 同厂家同款号，厂家规格是「红色」",
        ]
    );
    // 之后停用的是「红色」，「红」仍是被更正掉的。
    end_article(&mut conn, &new, "2026-06-01");
    assert_eq!(
        article_reasons(&conn, &a, "红", "2026-07-01"),
        [
            "SAMPLE-A-RED 同厂家的款号曾关联此子款，2026-04-01 起已更正",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「红色」）曾关联此子款，2026-06-01 起停用",
        ]
    );
    assert_eq!(
        article_reasons(&conn, &a, "红色", "2026-07-01"),
        [
            "SAMPLE-A-RED 同厂家的款号曾关联此子款，2026-06-01 起停用",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「红」）曾关联此子款，2026-04-01 起已更正",
        ]
    );
}

/// 更正链遇到规格变化就断开，不能把同一子款另一规格的更正算到自己头上。
#[test]
fn a_correction_of_another_spec_does_not_mark_this_one() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = |spec| article(&a.factory, "F-100", spec);
    // 「红色」正常停用。之后「红」误更正成「红色」，当天又把它改到蓝色子款。
    let old = bind(&mut conn, &a.red, code("红色"), "2026-01-01").unwrap();
    end_article(&mut conn, &old, "2026-02-01");
    let red = bind(&mut conn, &a.red, code("红"), "2026-03-01").unwrap();
    let wrong = correct(&mut conn, &red, &a.red, code("红色"), "2026-04-01").unwrap();
    let blue = correct(&mut conn, &wrong, &a.blue, code("红色"), "2026-04-01").unwrap();
    end_article(&mut conn, &blue, "2026-06-01");
    assert_eq!(
        article_reasons(&conn, &a, "红色", "2026-07-01"),
        [
            "SAMPLE-A-BLUE 同厂家的款号曾关联此子款，2026-06-01 起停用",
            "SAMPLE-A-RED 同厂家的款号曾关联此子款，2026-02-01 起停用",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「红」）曾关联此子款，2026-04-01 起已更正",
        ]
    );
}

#[test]
fn an_empty_spec_has_its_own_history() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = |spec| article(&a.factory, "F-100", spec);
    let bare = bind(&mut conn, &a.red, code(""), "2026-03-01").unwrap();
    end_article(&mut conn, &bare, "2026-05-01");
    let blue = bind(&mut conn, &a.blue, code("蓝"), "2026-03-01").unwrap();
    end_article(&mut conn, &blue, "2026-06-01");
    assert_eq!(
        article_reasons(&conn, &a, "", "2026-07-01"),
        [
            "SAMPLE-A-RED 同厂家的款号曾关联此子款，2026-05-01 起停用",
            "SAMPLE-A-BLUE 同厂家的款号（厂家规格「蓝」）曾关联此子款，2026-06-01 起停用",
        ]
    );
    assert_eq!(
        article_reasons(&conn, &a, "蓝", "2026-07-01"),
        [
            "SAMPLE-A-BLUE 同厂家的款号曾关联此子款，2026-06-01 起停用",
            "SAMPLE-A-RED 同厂家的款号（厂家规格是空）曾关联此子款，2026-05-01 起停用",
        ]
    );
}

/// 规格相同的依据即使是最弱的“以后才生效”，也排在规格不同的历史前面。
#[test]
fn a_matching_spec_ranks_above_other_specs() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = |spec| article(&a.factory, "F-100", spec);
    // 红色子款的「红」更正成「红色」后停用。蓝色子款以后才用「绿」。
    let old = bind(&mut conn, &a.red, code("红"), "2026-03-01").unwrap();
    let new = correct(&mut conn, &old, &a.red, code("红色"), "2026-04-01").unwrap();
    end_article(&mut conn, &new, "2026-06-01");
    bind(&mut conn, &a.blue, code("绿"), "2026-10-01").unwrap();
    assert_eq!(
        article_reasons(&conn, &a, "绿", "2026-07-01"),
        [
            "SAMPLE-A-BLUE 同厂家的款号从 2026-10-01 起才关联此子款",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「红色」）曾关联此子款，2026-06-01 起停用",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「红」）曾关联此子款，2026-04-01 起已更正",
        ]
    );
    // 没有相同规格时，仍按停用、已更正、以后才生效排列。
    assert_eq!(
        article_reasons(&conn, &a, "黑", "2026-07-01"),
        [
            "SAMPLE-A-RED 同厂家的款号（厂家规格「红色」）曾关联此子款，2026-06-01 起停用",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「红」）曾关联此子款，2026-04-01 起已更正",
            "SAMPLE-A-BLUE 同厂家的款号（厂家规格「绿」）从 2026-10-01 起才关联此子款",
        ]
    );
}

/// 候选最多 20 个。同款号的其他规格再多，也不能挤掉真正关联过这个规格的子款。
#[test]
fn many_other_specs_do_not_push_out_a_matching_one() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = |spec: &str| article(&a.factory, "F-100", spec);
    let red = bind(&mut conn, &a.red, code("红"), "2026-01-01").unwrap();
    end_article(&mut conn, &red, "2026-05-01");
    let style = add_style(&mut conn, "SAMPLE-0");
    for index in 10..30 {
        let spec = format!("规格 {index}");
        let variant = format!("V-{index}");
        let variant = add_variant(&mut conn, &style, &variant, &[("款", &spec)]);
        bind(&mut conn, &variant, code(&spec), "2026-03-01").unwrap();
    }
    let found = products::lookup(&conn, code("红"), date("2026-06-01")).unwrap();
    assert_eq!(found.candidates.len(), 20);
    assert_eq!(
        reasons(&found)[0],
        ("SAMPLE-A-RED", vec!["sameFactoryArticlePast"])
    );
}

/// 当天有效的规格逐条列出，不再写它以前的停用、更正和以后的重新关联。
#[test]
fn specs_in_use_are_listed_without_their_other_periods() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = |spec| article(&a.factory, "F-100", spec);
    // 「蓝」原来归蓝色子款。是否在用按子款分别判断，它在蓝色子款上的停用照旧列出。
    let blue = bind(&mut conn, &a.blue, code("蓝"), "2026-01-01").unwrap();
    end_article(&mut conn, &blue, "2026-03-01");
    // 红色子款用过三种规格，停用后又都重新关联。
    for (spec, to) in [
        ("", "2026-06-01"),
        ("蓝", "2026-06-01"),
        ("红", "2026-05-01"),
    ] {
        let row = bind(&mut conn, &a.red, code(spec), "2026-03-01").unwrap();
        end_article(&mut conn, &row, to);
        bind(&mut conn, &a.red, code(spec), "2026-08-01").unwrap();
    }
    // 蓝色子款的「绿」误更正到红色子款，当天改回，映射没有中断。
    let green = bind(&mut conn, &a.blue, code("绿"), "2026-01-01").unwrap();
    let wrong = correct(&mut conn, &green, &a.red, code("绿"), "2026-03-01").unwrap();
    correct(&mut conn, &wrong, &a.blue, code("绿"), "2026-03-01").unwrap();
    // 只看同一厂家的同一款号：其他厂家、其他款号的「红」一直在用，不影响下面的依据。
    let other = add_owner(&mut conn, OwnerKind::Factory, "示例厂乙");
    for (factory, no) in [(&other, "F-100"), (&a.factory, "F-200")] {
        bind(&mut conn, &a.red, article(factory, no, "红"), "2026-03-01").unwrap();
    }
    // 停用之前和重新关联之后，四种规格都在用。
    for day in ["2026-04-01", "2026-09-15"] {
        assert_eq!(
            article_reasons(&conn, &a, "白", day),
            [
                "SAMPLE-A-BLUE 同厂家同款号，厂家规格是「绿」",
                "SAMPLE-A-BLUE 同厂家的款号（厂家规格「蓝」）曾关联此子款，2026-03-01 起停用",
                "SAMPLE-A-RED 同厂家同款号，厂家规格是「红」",
                "SAMPLE-A-RED 同厂家同款号，厂家规格是「蓝」",
                "SAMPLE-A-RED 同厂家同款号，厂家规格是空",
                "SAMPLE-A-RED 其他厂家有相同款号，不代表同一商品",
            ],
            "{day}"
        );
    }
    // 「红」停用的那段时间，它的历史照旧列出，另外两种仍写成在用。
    assert_eq!(
        article_reasons(&conn, &a, "红", "2026-05-15"),
        [
            "SAMPLE-A-RED 同厂家的款号曾关联此子款，2026-05-01 起停用",
            "SAMPLE-A-RED 同厂家的款号从 2026-08-01 起才关联此子款",
            "SAMPLE-A-RED 同厂家同款号，厂家规格是「蓝」",
            "SAMPLE-A-RED 同厂家同款号，厂家规格是空",
            "SAMPLE-A-RED 其他厂家有相同款号，不代表同一商品",
            "SAMPLE-A-BLUE 同厂家同款号，厂家规格是「绿」",
            "SAMPLE-A-BLUE 同厂家的款号（厂家规格「蓝」）曾关联此子款，2026-03-01 起停用",
        ]
    );
}

/// 一个子款的几个规格都有历史时逐条列出。
#[test]
fn every_spec_of_a_variant_keeps_its_own_reasons() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = |spec| article(&a.factory, "F-100", spec);
    // 红色子款用过三个规格，停用后都又重新关联。「黑」和「蓝」的日期相同，按说明排序。
    for (spec, to, again) in [
        ("黑", "2026-06-01", "2026-08-01"),
        ("蓝", "2026-06-01", "2026-08-01"),
        ("红", "2026-05-01", "2026-09-01"),
    ] {
        let row = bind(&mut conn, &a.red, code(spec), "2026-03-01").unwrap();
        end_article(&mut conn, &row, to);
        bind(&mut conn, &a.red, code(spec), again).unwrap();
    }
    assert_eq!(
        article_reasons(&conn, &a, "红", "2026-07-01"),
        [
            "SAMPLE-A-RED 同厂家的款号曾关联此子款，2026-05-01 起停用",
            "SAMPLE-A-RED 同厂家的款号从 2026-09-01 起才关联此子款",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「蓝」）曾关联此子款，2026-06-01 起停用",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「黑」）曾关联此子款，2026-06-01 起停用",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「蓝」）从 2026-08-01 起才关联此子款",
            "SAMPLE-A-RED 同厂家的款号（厂家规格「黑」）从 2026-08-01 起才关联此子款",
        ]
    );
    let found = products::lookup(&conn, code("红"), date("2026-07-01")).unwrap();
    let (past, later) = ("sameFactoryArticlePast", "sameFactoryArticleLater");
    assert_eq!(
        reasons(&found),
        [("SAMPLE-A-RED", vec![past, later, past, past, later, later])]
    );
}

/// 依据相同时，刚结束的排在前面。
#[test]
fn recently_ended_mappings_rank_first() {
    let mut conn = db();
    let a = archive(&mut conn);
    let style = add_style(&mut conn, "SAMPLE-B");
    let code = sku(&a.store, "SAMPLE-1");
    for (variant, from, to) in [
        ("V-1", "2026-01-01", "2026-02-01"),
        ("V-3", "2026-02-01", "2026-03-01"),
        ("V-2", "2026-03-01", "2026-04-01"),
    ] {
        let variant = add_variant(&mut conn, &style, variant, &[("款", variant)]);
        let row = bind(&mut conn, &variant, code.clone(), from).unwrap();
        end(&mut conn, &row, to).unwrap();
    }
    let found = products::lookup(&conn, code, date("2026-07-01")).unwrap();
    let order: Vec<_> = reasons(&found).into_iter().map(|(code, _)| code).collect();
    assert_eq!(order, ["V-2", "V-3", "V-1"]);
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

/// 补录 ASIN 之后才发现一开始就关联错，仍能改到最早的日期。
#[test]
fn correction_reaches_back_over_earlier_corrections() {
    let mut conn = db();
    let a = archive(&mut conn);
    let other = add_style(&mut conn, "SAMPLE-B");
    let green = add_variant(&mut conn, &other, "SAMPLE-B-GREEN", &[]);
    let code = |asin| listed(&a.store, "SAMPLE-1", asin, None);
    let asin = Some("B0TEST0001");
    let first = bind(&mut conn, &a.red, code(None), "2026-03-01").unwrap();
    let second = correct(&mut conn, &first, &a.red, code(asin), "2026-05-01").unwrap();
    let third = correct(&mut conn, &second, &green, code(asin), "2026-07-01").unwrap();
    let before = [&first, &second, &third].map(|row| stored(&conn, &row.id));
    // 更正前的旧映射由近到远列在当前映射下，即使它们在别的款式里。
    let earlier = products::detail(&conn, &other).unwrap().earlier;
    assert_eq!(earlier.len(), 1);
    assert_eq!(earlier[&third.id], [before[1].clone(), before[0].clone()]);
    assert!(products::detail(&conn, &a.style)
        .unwrap()
        .earlier
        .is_empty());
    let audits = |conn: &Connection| audit::list(conn).unwrap().len();
    let written = audits(&conn);

    // 新的生效日落在第一段中间：第一段用到这一天，后面两段作废。
    let fourth = correct(&mut conn, &third, &a.blue, code(asin), "2026-04-01").unwrap();
    for (day, expected) in [
        ("2026-02-28", None),
        ("2026-03-31", Some(&a.red)),
        ("2026-04-01", Some(&a.blue)),
        ("2026-05-01", Some(&a.blue)),
        ("2026-07-01", Some(&a.blue)),
        (TODAY, Some(&a.blue)),
    ] {
        assert_eq!(
            on(&conn, &a.store, "SAMPLE-1", day).as_ref(),
            expected,
            "{day}"
        );
    }
    // 按编号仍读到原来的编码、子款和来源，只有结束日和原因变了。
    let ends = ["2026-04-01", "2026-05-01", "2026-07-01"];
    for (old, to) in before.iter().zip(ends) {
        let kept = stored(&conn, &old.id);
        let expected = CodeRow {
            version: old.version + 1,
            effective_to: Some(to.into()),
            ended_reason: Some("贴标时发现关联错误".into()),
            updated_at: kept.updated_at.clone(),
            ..old.clone()
        };
        assert_eq!(kept, expected);
    }
    assert_eq!(stored(&conn, &fourth.id).replaces_id, Some(third.id));
    // 三段旧映射和一条新映射各留一行审计，记下缩短前后的结束日。
    assert_eq!(audits(&conn), written + 4);
    let entries = audit::list(&conn).unwrap();
    let shortened = entries.iter().find(|e| e.entity_id == first.id).unwrap();
    let detail = shortened.detail.as_ref().unwrap();
    assert_eq!(
        (&shortened.action[..], shortened.entity_version),
        ("update", 3)
    );
    assert_eq!(detail["before"]["effectiveTo"], "2026-05-01");
    assert_eq!(detail["after"]["effectiveTo"], "2026-04-01");

    // 比最早一段还早：全部作废。
    correct(&mut conn, &fourth, &green, code(asin), "2026-02-01").unwrap();
    assert_eq!(on(&conn, &a.store, "SAMPLE-1", "2026-03-15"), Some(green));
    assert_eq!(
        stored(&conn, &first.id).effective_to.as_deref(),
        Some("2026-03-01")
    );
}

#[test]
fn factory_correction_reaches_back_over_earlier_corrections() {
    let mut conn = db();
    let a = archive(&mut conn);
    let code = |spec| article(&a.factory, "F-100", spec);
    let first = bind(&mut conn, &a.red, code("红"), "2026-03-01").unwrap();
    let second = correct(&mut conn, &first, &a.blue, code("红"), "2026-05-01").unwrap();
    // 换了规格的那一段不是同一编码，不动。
    let third = correct(&mut conn, &second, &a.blue, code("蓝"), "2026-06-01").unwrap();
    let fourth = correct(&mut conn, &third, &a.blue, code("蓝"), "2026-05-15").unwrap();
    let made = |conn: &Connection, spec: &str, day: &str| {
        let row = products::resolve_factory_code(conn, &a.factory, "F-100", spec, date(day));
        row.unwrap().map(|row| row.variant_id)
    };
    assert_eq!(made(&conn, "红", "2026-05-31"), Some(a.blue.clone()));
    assert_eq!(made(&conn, "蓝", "2026-05-15"), Some(a.blue.clone()));
    // 改回原来的规格时，隔着一段的同一编码也一起缩短。
    correct(&mut conn, &fourth, &a.red, code("红"), "2026-04-01").unwrap();
    for (spec, day, expected) in [
        ("红", "2026-03-31", Some(&a.red)),
        ("红", "2026-05-01", Some(&a.red)),
        ("红", TODAY, Some(&a.red)),
        ("蓝", "2026-05-15", None),
    ] {
        assert_eq!(made(&conn, spec, day).as_ref(), expected, "{spec} {day}");
    }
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
    let first = bind(&mut conn, &a.blue, code.clone(), "2026-03-01").unwrap();
    let old = correct(&mut conn, &first, &a.red, code.clone(), "2026-05-01").unwrap();
    // 两段旧行已关闭、新行写入失败。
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
    let new = correct(&mut conn, &old, &a.blue, code.clone(), "2026-04-01").unwrap();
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
    // 两条映射互相替换时，详情仍能读出来，每条只列一次。
    conn.execute(
        "UPDATE ops_store_skus SET replaces_id = ?1 WHERE uid = ?2",
        [&new.id, &old.id],
    )
    .unwrap();
    let earlier = products::detail(&conn, &a.style).unwrap().earlier;
    let ids: Vec<_> = earlier[&new.id].iter().map(|row| &row.id).collect();
    assert_eq!(ids, [&old.id, &new.id]);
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

/// 看起来一样、实际不同的空格和看不见的字符，会让同一个编码存成两条。
const LOOKALIKE_SPACES: [char; 8] = [
    '\u{a0}', '\u{1680}', '\u{2002}', '\u{2009}', '\u{202f}', '\u{205f}', '\u{3000}', '\t',
];
const INVISIBLE: [char; 24] = [
    '\u{ad}',
    '\u{34f}',
    '\u{61c}',
    '\u{115f}',
    '\u{1160}',
    '\u{17b4}',
    '\u{180b}',
    '\u{180e}',
    '\u{180f}',
    '\u{200b}',
    '\u{200c}',
    '\u{200e}',
    '\u{202e}',
    '\u{2060}',
    '\u{206f}',
    '\u{2800}',
    '\u{3164}',
    '\u{feff}',
    '\u{ffa0}',
    '\u{fff9}',
    '\u{1bca0}',
    '\u{1d173}',
    '\u{e0001}',
    '\u{e0fff}',
];
/// 组成表情时才有意义，名称里允许。
const EMOJI_PARTS: [char; 3] = ['\u{200d}', '\u{fe0e}', '\u{fe0f}'];

#[test]
fn codes_that_only_look_the_same_are_rejected() {
    let mut conn = db();
    let a = archive(&mut conn);
    bind(&mut conn, &a.red, sku(&a.store, "SAMPLE 1"), "2026-03-01").unwrap();
    let all = [&LOOKALIKE_SPACES[..], &INVISIBLE, &EMOJI_PARTS].concat();
    for c in all {
        let text = format!("SAMPLE{c}1");
        let check = |error: Error, field: &str| {
            assert_eq!(
                (error.code, error.field),
                ("product_invalid", Some(field)),
                "{:04x} {error:?}",
                c as u32
            );
            let space = c.is_whitespace() && c != '\t';
            assert_eq!(error.message.contains("普通空格"), space, "{error:?}");
        };
        for (field, code) in [
            ("sku", sku(&a.store, &text)),
            ("articleNo", article(&a.factory, &text, "")),
            ("spec", article(&a.factory, "F-1", &text)),
        ] {
            let error = rejected(&mut conn, |c| bind(c, &a.blue, code.clone(), "2026-03-01"));
            check(error, field);
            // 查询同样拒绝，不会查成“没有映射”。
            check(
                products::lookup(&conn, code, date(TODAY)).unwrap_err(),
                field,
            );
        }
        let error = rejected(&mut conn, |c| {
            products::save_style(c, &human(), new_style(&text))
        });
        check(error, "code");
        let error = rejected(&mut conn, |c| {
            products::save_variant(c, &human(), new_variant(&a.style, &text, &[]))
        });
        check(error, "code");
    }
    // 首尾的特殊空格照常去掉。
    let error = rejected(&mut conn, |c| {
        let code = sku(&a.store, "\u{3000}SAMPLE 1\u{a0}");
        bind(c, &a.blue, code, "2026-03-01")
    });
    assert_eq!(
        (error.code, error.field),
        ("product_code_conflict", Some("sku"))
    );
}

#[test]
fn names_keep_emoji_and_use_plain_spaces() {
    let mut conn = db();
    let a = archive(&mut conn);
    let family = "👩\u{200d}👧 ❤\u{fe0f} 三店";
    add_owner(&mut conn, OwnerKind::Store, family);
    for c in LOOKALIKE_SPACES.into_iter().filter(|c| *c != '\t') {
        // 换成普通空格后就是同一个名称。
        let error = rejected(&mut conn, |conn| {
            let name = family.replace(' ', &c.to_string());
            products::save_owner(conn, &human(), new_owner(OwnerKind::Store, &name))
        });
        assert_eq!(
            (error.code, error.field),
            ("product_duplicate", Some("name"))
        );
    }
    let input = StyleInput {
        name: "示例\u{3000}烘焙垫\u{a0}❤\u{fe0f}".into(),
        ..new_style("SAMPLE-B")
    };
    let style = products::save_style(&mut conn, &human(), input).unwrap().id;
    let detail = products::detail(&conn, &style).unwrap();
    assert_eq!(detail.style.name, "示例 烘焙垫 ❤\u{fe0f}");
    assert_eq!(detail.stores[2].name, family);
    assert_eq!(page(&conn, 1, "示例\u{3000}烘焙垫").total, 1);

    // 规格按看到的内容判重。
    let red = new_variant(&a.style, "SAMPLE-A-2", &[("颜色", "红\u{fe0f}")]);
    let error = rejected(&mut conn, |c| products::save_variant(c, &human(), red));
    assert_eq!(
        (error.code, error.field),
        ("product_duplicate", Some("attributes"))
    );
    // 其他看不见的字符，或只有看不见的字符，仍然拒绝。
    let mut names: Vec<_> = INVISIBLE.map(|c| format!("示例{c}店")).into();
    names.push("\u{200d}\u{fe0f}".into());
    for name in names {
        for kind in [OwnerKind::Store, OwnerKind::Factory] {
            let error = rejected(&mut conn, |c| {
                products::save_owner(c, &human(), new_owner(kind, &name))
            });
            assert_eq!(
                (error.code, error.field),
                ("product_invalid", Some("name")),
                "{name:?}"
            );
        }
        let input = StyleInput {
            name,
            ..new_style("SAMPLE-C")
        };
        let error = rejected(&mut conn, |c| products::save_style(c, &human(), input));
        assert_eq!((error.code, error.field), ("product_invalid", Some("name")));
    }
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
    let mut mapped = vec![old.id.clone(), old.id.to_uppercase()];
    for spec in ["红", "蓝"] {
        let code = article(&a.factory, "F_100", spec);
        let row = bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
        mapped.push(row.id);
    }
    // 作废的映射也能按编号找到所在款式。
    let wrong = bind(&mut conn, &a.blue, sku(&a.store, "SAMPLE-X"), TODAY).unwrap();
    end(&mut conn, &wrong, TODAY).unwrap();
    mapped.push(wrong.id);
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
    for id in &mapped {
        let found = page(&conn, 1, &format!(" {id} "));
        assert_eq!((found.total, &found.items[0].id), (1, &a.style), "{id}");
        // 编号要完整，开头几位在同一时段的映射里都一样。
        assert_eq!(page(&conn, 1, &id[..13]).total, 0);
    }
    assert!(page(&conn, 3, "").items.is_empty());
}

#[test]
fn list_time_follows_every_change_under_a_style() {
    let mut conn = db();
    let a = archive(&mut conn);
    let shown = |conn: &Connection| page(conn, 1, "").items.remove(0).updated_at;
    // 每次改动前都把时间退回这一刻，不依赖两次写入之间时钟有没有走动。
    const OLD: &str = "2026-01-01T00:00:00.000Z";
    let rewind = |conn: &Connection| {
        for table in [
            "ops_styles",
            "ops_variants",
            "ops_store_skus",
            "ops_factory_codes",
        ] {
            let sql = format!("UPDATE {table} SET updated_at = ?1");
            conn.execute(&sql, [OLD]).unwrap();
        }
        assert_eq!(shown(conn), OLD);
    };
    let moved = |conn: &Connection, step: &str| assert!(shown(conn).as_str() > OLD, "{step}");
    rewind(&conn);
    add_variant(&mut conn, &a.style, "SAMPLE-A-GREEN", &[("颜色", "绿")]);
    moved(&conn, "子款");
    rewind(&conn);
    let code = sku(&a.store, "SAMPLE-1");
    bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    moved(&conn, "店铺 SKU");
    rewind(&conn);
    let code = article(&a.factory, "F-100", "");
    bind(&mut conn, &a.red, code, "2026-03-01").unwrap();
    moved(&conn, "厂家款号");
    rewind(&conn);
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
    assert_eq!(
        detail_json["earlier"],
        json!({ new.id: [stored(&conn, &old.id)] })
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
