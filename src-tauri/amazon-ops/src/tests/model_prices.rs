use super::*;
use crate::model_prices::{list, resolve, save, NewPrice, PriceView};
use chrono::NaiveDate;

const MODEL: (&str, &str) = ("deepseek", "sample/chat");

fn date(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

fn set(conn: &mut Connection, input: &str, output: &str, from: &str) -> Vec<PriceView> {
    let price = NewPrice::parse(MODEL, input, output, from).unwrap();
    save(conn, price, date("2026-12-15")).unwrap()
}

/// 某一天生效的输入单价、输出单价、参数编号和版本。
fn on(conn: &Connection, day: &str) -> Option<(String, String, String, u32)> {
    resolve(conn, MODEL, date(day))
        .unwrap()
        .map(|p| (p.input.to_string(), p.output.to_string(), p.id, p.version))
}

fn rows(list: &[PriceView]) -> Vec<(&str, &str, Option<&str>, &str)> {
    list.iter()
        .map(|p| {
            (
                p.input.as_str(),
                p.effective_from.as_str(),
                p.effective_to.as_deref(),
                p.status,
            )
        })
        .collect()
}

#[test]
fn price_follows_the_effective_date_and_a_new_price_never_rewrites_the_old_one() {
    let mut conn = db();
    assert!(on(&conn, "2026-12-15").is_none());
    let first = set(&mut conn, " 3 ", "15.50", "2026-12-01");
    assert_eq!(rows(&first), [("3", "2026-12-01", None, "active")]);
    assert_eq!((first[0].provider.as_str(), first[0].model.as_str()), MODEL);
    let id = first[0].id.clone();
    let price = |input: &str, output: &str, id: &str, version| {
        Some((
            input.to_string(),
            output.to_string(),
            id.to_string(),
            version,
        ))
    };
    assert_eq!(on(&conn, "2026-12-15"), price("3", "15.5", &id, 1));
    assert_eq!(on(&conn, "2026-11-30"), None);

    // 涨价从 20 日起：之前的一段在当天结束，20 日前仍按原单价。
    let second = set(&mut conn, "4", "16", "2026-12-20");
    assert_eq!(
        rows(&second),
        [
            ("4", "2026-12-20", None, "upcoming"),
            ("3", "2026-12-01", Some("2026-12-20"), "active"),
        ]
    );
    assert_eq!(on(&conn, "2026-12-19"), price("3", "15.5", &id, 2));
    assert_eq!(on(&conn, "2026-12-20"), price("4", "16", &second[0].id, 1));

    // 补填中间和更早的一段，都不与相邻的重叠，也不留空档。
    set(&mut conn, "3.5", "15", "2026-12-10");
    let all = set(&mut conn, "2", "9", "2026-11-01");
    assert_eq!(
        rows(&all),
        [
            ("4", "2026-12-20", None, "upcoming"),
            ("3.5", "2026-12-10", Some("2026-12-20"), "active"),
            ("3", "2026-12-01", Some("2026-12-10"), "expired"),
            ("2", "2026-11-01", Some("2026-12-01"), "expired"),
        ]
    );

    // 同一天重填是同一条的新版本，各版本都保留，且都有审计。
    let fixed = set(&mut conn, "3.6", "15", "2026-12-10");
    assert_eq!(fixed.len(), 4);
    assert_eq!(
        (fixed[1].id.as_str(), fixed[1].version),
        (all[1].id.as_str(), 2)
    );
    assert_eq!(on(&conn, "2026-12-15").unwrap().0, "3.6");
    let versions: i64 = conn
        .query_row("SELECT count(*) FROM ops_params", [], |r| r.get(0))
        .unwrap();
    let audited: i64 = conn
        .query_row(
            "SELECT count(*) FROM ops_audit_log WHERE entity='ops_params' AND updated_by='human:local'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!((versions, audited), (7, 7));

    // 其他模型和其他厂商的同名模型互不影响。
    assert!(resolve(&conn, ("openai", MODEL.1), date("2026-12-15"))
        .unwrap()
        .is_none());
    assert!(resolve(&conn, (MODEL.0, "sample"), date("2026-12-15"))
        .unwrap()
        .is_none());
}

#[test]
fn cost_is_exact_and_rounds_up_to_one_micro_dollar() {
    let mut conn = db();
    set(&mut conn, "0.27", "1.1", "2026-12-01");
    let price = resolve(&conn, MODEL, date("2026-12-15")).unwrap().unwrap();
    // 美元 / 百万 tokens 等于微美元 / token。
    assert_eq!(price.cost(1_000_000, 1_000_000), Some(1_370_000));
    assert_eq!(price.cost(1000, 500), Some(820));
    assert_eq!(price.cost(1, 0), Some(1));
    assert_eq!(price.cost(3, 1), Some(2));
    assert_eq!(price.cost(0, 0), Some(0));
    assert_eq!(price.cost(u64::MAX, u64::MAX), None);
}

#[test]
fn invalid_prices_are_refused_and_a_failed_save_changes_nothing() {
    for bad in [
        "",
        "0",
        "0.0",
        "-1",
        "+1",
        "1e3",
        "1,5",
        "1_0",
        "NaN",
        "1.1234567",
        "10000.1",
        "0000000000000000000000001",
    ] {
        for (input, output, field) in [(bad, "1", "输入单价"), ("1", bad, "输出单价")] {
            let error = NewPrice::parse(MODEL, input, output, "2026-12-01").err();
            assert!(error.unwrap().starts_with(field), "{bad}");
        }
    }
    for bad in [
        "",
        "2026-1-5",
        "2026-02-30",
        "2026-12-01 ",
        "20261201",
        "+12026-12-01",
    ] {
        let error = NewPrice::parse(MODEL, "1", "1", bad).err();
        assert!(error.unwrap().contains("生效日期"), "{bad}");
    }
    assert!(NewPrice::parse(MODEL, "10000", "0.000001", "2026-12-01").is_ok());

    let mut conn = db();
    let before = set(&mut conn, "3", "15", "2026-12-01");
    // 前一段已经结束、新的一段写入失败时，两步一起回滚。
    conn.execute_batch(
        "CREATE TEMP TRIGGER blocked BEFORE INSERT ON ops_params WHEN NEW.version=1
         BEGIN SELECT RAISE(ABORT, 'simulated'); END;",
    )
    .unwrap();
    let price = NewPrice::parse(MODEL, "4", "16", "2026-12-20").unwrap();
    let error = save(&mut conn, price, date("2026-12-15")).unwrap_err();
    assert!(
        !error.contains("simulated") && !error.contains("ops_"),
        "{error}"
    );
    assert_eq!(list(&conn, date("2026-12-15")).unwrap(), before);
}

#[test]
fn the_generic_param_command_cannot_write_model_prices() {
    let mut conn = db();
    let mut input = param(None, 1, "1", Status::Active);
    input.table = " model.price ".into();
    let error = params::save_from_desktop(&mut conn, input).unwrap_err();
    assert_eq!(error.code, "model_price_form_required");
    assert!(params::list(&conn).unwrap().is_empty());
}
