use super::*;
use crate::rates::{self, bind, Access, Detail, Draft, OwnerStore, Period, Revision, Source};

struct Device(&'static str);

impl OwnerStore for Device {
    fn register(&self, _: &str) -> Result<String, String> {
        Ok(self.0.to_string())
    }

    fn identity(&self, _: &str) -> Result<Option<String>, String> {
        Ok(Some(self.0.to_string()))
    }
}

const OWNER: Device = Device("owner");
const MEMBER: Device = Device("member");

fn setup() -> Connection {
    test_database(true)
}

fn date(s: &str) -> chrono::NaiveDate {
    s.parse().unwrap()
}

fn freight(from: &str, to: Option<&str>) -> Draft {
    serde_json::from_value(json!({
        "effectiveFrom":from,"effectiveTo":to,
        "detail":{
            "kind":"freight","forwarder":"示例货代","contact":"值班员",
            "channel":"快船","destination":"ONT8","period":"both",
            "quote":{
                "billing":{"kg":{"divisor_cm3":"6000"}},
                "minimum":"21","bands":[{"from":"21","rate":"12.08"},{"from":"45","rate":"11"}],
                "currency":"CNY","extra_flat":"0","extra_per_carton":"1.25","extra_rate":"0",
                "transit_days":16,"tax_included":true
            }
        }
    }))
    .unwrap()
}

fn original() -> Source {
    Source {
        name: "报价.txt".into(),
        tool: "text".into(),
        content: "示例货代 快船 21kg 起每公斤 12.08 元".as_bytes().to_vec(),
        mapping: None,
    }
}

fn submit(conn: &mut Connection, draft: Draft) -> Revision {
    rates::submit(conn, &agent(), original(), vec![draft])
        .unwrap()
        .remove(0)
}

#[test]
fn rate_pages_count_every_record_and_keep_history_and_filters_independent_of_page_boundaries() {
    use rates::{rate_page, PageQuery};
    let mut conn = setup();
    bind(&mut conn, &human(), &OWNER).unwrap();
    let active = submit(&mut conn, freight("2026-12-01", None));
    rates::confirm(&mut conn, &human(), &OWNER, &active).unwrap();
    let old = submit(&mut conn, freight("2026-11-01", None));
    rates::confirm(&mut conn, &human(), &OWNER, &old).unwrap();
    let mut drafts = vec![freight("2026-12-17", None); 32];
    if let Detail::Freight { channel, .. } = &mut drafts[0].detail {
        *channel = "独立渠道".into();
    }
    let items = rates::submit(&mut conn, &agent(), original(), drafts).unwrap();
    let today = date("2026-12-12");
    let library = rates::library(&conn, &OWNER, today).unwrap();
    assert_eq!(
        (library.total, library.pending_count, library.expiring_count),
        (34, 32, 1)
    );
    assert!(library.entries.len() <= 30);
    let query = |request| {
        let query: PageQuery = serde_json::from_value(request).unwrap();
        rate_page(&conn, today, query)
    };
    let first = query(json!({"scope":"pending","page":1})).unwrap();
    assert_eq!(first.entries.len(), 30);
    assert_eq!(first.total, 32);
    assert_eq!(first.entries[0].id, items[31].id);
    let last = query(json!({"scope":"pending","page":2})).unwrap();
    assert_eq!(last.entries.len(), 2);
    assert_eq!(last.entries[1].id, items[0].id);
    let search = query(json!({"scope":"pending","page":1,"filter":"独立"})).unwrap();
    assert_eq!(search.total, 1);
    assert_eq!(search.entries[0].id, items[0].id);
    assert_eq!(
        query(json!({"scope":"history","rateId":active.id,"page":1}))
            .unwrap()
            .total,
        2
    );
    assert_eq!(
        query(json!({"scope":"expiring","page":1})).unwrap().total,
        1
    );
    assert_eq!(
        query(json!({"scope":"freight","page":1,"filter":"已过期"}))
            .unwrap()
            .total,
        1
    );
    assert!(query(json!({"scope":"freight","page":0})).is_err());
}

#[test]
fn invalid_imported_rate_shapes_do_not_reach_the_desktop() {
    let mut conn = setup();
    submit(&mut conn, freight("2026-12-01", None));
    conn.execute_batch(
        "UPDATE ops_rate_entries SET detail=json_set(detail,'$.quote.bands',json('[]'))",
    )
    .unwrap();
    assert!(rates::library(&conn, &OWNER, date("2026-12-01")).is_err());
}

#[test]
fn only_bound_human_activates_checked_original_and_stale_actions_are_rejected() {
    let mut conn = setup();
    let draft = submit(&mut conn, freight("2026-12-01", None));
    let snapshot = |conn: &Connection| {
        ParamSnapshot::resolve(&params::records(conn).unwrap(), date("2026-12-12"))
    };
    let key = ParamKey::new("freight_quote", "示例货代|快船|ont8/off_peak");
    assert!(snapshot(&conn).json(&key).is_err());
    assert_eq!(
        rates::confirm(&mut conn, &human(), &OWNER, &draft)
            .unwrap_err()
            .code,
        "owner_required"
    );
    assert!(bind(&mut conn, &agent(), &OWNER).is_err());
    bind(&mut conn, &human(), &OWNER).unwrap();
    assert!(bind(&mut conn, &human(), &MEMBER).is_err());
    assert!(rates::confirm(&mut conn, &agent(), &OWNER, &draft).is_err());
    assert!(rates::confirm(&mut conn, &human(), &MEMBER, &draft).is_err());
    assert!(snapshot(&conn).json(&key).is_err());
    let pending = rates::library(&conn, &MEMBER, date("2026-12-12")).unwrap();
    assert_eq!(pending.access, Access::Member);
    let row = &pending.entries[0];
    assert_eq!(row.status, "pending");
    assert_eq!(row.draft.effective_to.as_deref(), Some("2026-12-15"));
    assert_eq!(row.source.entered_by, "agent:a1");
    let source_id = &row.source.id;
    let bytes = rates::original_bytes(&conn, source_id).unwrap();
    assert_eq!(bytes.content, original().content);
    rates::confirm(&mut conn, &human(), &OWNER, &draft).unwrap();
    assert!(rates::confirm(&mut conn, &human(), &OWNER, &draft).is_err());
    let snap = snapshot(&conn);
    let (value, reference) = snap.json(&key).unwrap();
    assert_eq!(value["bands"][0]["rate"], "12.08");
    let confirmed = rates::library(&conn, &OWNER, date("2026-12-12")).unwrap();
    assert_eq!(confirmed.access, Access::Owner);
    assert_eq!(confirmed.entries[0].status, "expiring");
    assert_eq!(confirmed.entries[0].params.len(), 2);
    assert!(confirmed.entries[0]
        .params
        .iter()
        .any(|p| p.id == reference.id && p.version == reference.version));
    let record = snap.get(&key).unwrap();
    assert_eq!(record.source.entered_by, "agent:a1");
    assert_eq!(record.source.confirmed_by.as_deref(), Some("human:local"));
    assert!(record.source.document.as_ref().unwrap().contains(source_id));
    assert_eq!(
        rates::library(&conn, &OWNER, date("2026-12-11"))
            .unwrap()
            .entries[0]
            .status,
        "active"
    );
    assert_eq!(
        rates::library(&conn, &OWNER, date("2026-12-15"))
            .unwrap()
            .entries[0]
            .status,
        "expired"
    );
    assert_eq!(
        rates::library(&conn, &OWNER, date("2026-11-30"))
            .unwrap()
            .entries[0]
            .status,
        "upcoming"
    );
    conn.execute("UPDATE ops_rate_sources SET content=x'01'", [])
        .unwrap();
    assert!(rates::original_bytes(&conn, source_id).is_err());
}

#[test]
fn a_conflicting_quote_stays_pending_and_adjacent_dates_do_not_hide_history() {
    let mut conn = setup();
    bind(&mut conn, &human(), &OWNER).unwrap();
    let first = submit(&mut conn, freight("2026-12-01", Some("2026-12-10")));
    let mut second = freight("2026-12-09", Some("2026-12-19"));
    if let Detail::Freight {
        destination,
        period,
        ..
    } = &mut second.detail
    {
        *destination = " ont8 ".into();
        *period = Period::Peak;
    }
    let overlap = submit(&mut conn, second);
    rates::confirm(&mut conn, &human(), &OWNER, &first).unwrap();
    let before = audit::list(&conn).unwrap().len();
    assert_eq!(
        rates::confirm(&mut conn, &human(), &OWNER, &overlap)
            .unwrap_err()
            .code,
        "rate_overlap"
    );
    assert_eq!(audit::list(&conn).unwrap().len(), before);
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM ops_rate_entries WHERE status='pending'"
        ),
        1
    );
    let corrected = rates::revise(
        &mut conn,
        &human(),
        &overlap,
        freight("2026-12-10", Some("2026-12-19")),
    )
    .unwrap();
    assert!(rates::confirm(&mut conn, &human(), &OWNER, &overlap).is_err());
    rates::confirm(&mut conn, &human(), &OWNER, &corrected).unwrap();
    assert!(rates::revise(&mut conn, &human(), &corrected, freight("2026-11-01", None)).is_err());
    let key = ParamKey::new("freight_quote", "示例货代|快船|ont8/peak");
    let records = params::records(&conn).unwrap();
    let id_at = |day| {
        ParamSnapshot::resolve(&records, date(day))
            .json(&key)
            .unwrap()
            .1
            .id
    };
    assert_ne!(id_at("2026-12-09"), id_at("2026-12-10"));
}

#[test]
fn invalid_bands_dates_and_audit_failure_cannot_leave_partial_batches() {
    let mut conn = setup();
    let good = freight("2026-12-01", None);
    for bad in [
        json!([{"from":"0","rate":1.1}]),
        json!([{"from":"21","rate":"-1"}]),
        json!([{"from":"45","rate":"10"},{"from":"21","rate":"12"}]),
        json!([]),
    ] {
        let mut invalid = good.clone();
        if let Detail::Freight { quote, .. } = &mut invalid.detail {
            quote["bands"] = bad;
        }
        assert!(
            rates::submit(&mut conn, &human(), original(), vec![good.clone(), invalid]).is_err()
        );
    }
    assert!(rates::submit(
        &mut conn,
        &human(),
        original(),
        vec![freight("2026-02-29", None)]
    )
    .is_err());
    assert!(rates::submit(
        &mut conn,
        &human(),
        original(),
        vec![freight("2026-12-01", Some("2026-12-01"))]
    )
    .is_err());
    assert_eq!(count(&conn, "SELECT count(*) FROM ops_rate_sources"), 0);
    bind(&mut conn, &human(), &OWNER).unwrap();
    let draft = submit(&mut conn, good);
    conn.execute_batch("CREATE TRIGGER fail_change BEFORE INSERT ON ops_audit_log WHEN NEW.entity='ops_rate_entries' BEGIN SELECT RAISE(ABORT, 'simulated'); END;").unwrap();
    assert!(rates::confirm(&mut conn, &human(), &OWNER, &draft).is_err());
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM ops_params WHERE table_name='freight_quote'"
        ),
        0
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM ops_rate_entries WHERE status='pending'"
        ),
        1
    );
}

#[test]
fn direct_desktop_parameter_writes_cannot_bypass_rate_review() {
    let mut conn = db();
    for name in [
        "freight_quote",
        "fba_fulfillment_fee",
        "storage_monthly",
        "logistics_policy",
    ] {
        let mut p = param(None, 1, "1", Status::Active);
        p.table = format!(" {name} ");
        assert_eq!(
            params::save_from_desktop(&mut conn, p).unwrap_err().code,
            "rate_review_required"
        );
    }
    assert!(params::save_from_desktop(&mut conn, param(None, 1, "1", Status::Active)).is_ok());
}

#[test]
fn delivery_and_monthly_rates_publish_engine_compatible_versions_only_after_review() {
    let mut conn = setup();
    bind(&mut conn, &human(), &OWNER).unwrap();
    let bands = json!([{"max_lb":"1","low_usd":"2","regular_usd":"3","high_usd":"5"}]);
    let schedule = json!({
        "per_ft3_usd":{"2026-12":"1.2"},
        "utilization":{"after_seller_days":2,"min_ft3":"3","after_stock_days":4,"bands":[]},
        "assessment_day":15,"aged":[]
    });
    for (detail, table, key, raw) in [
        (
            json!({"kind":"fulfillment","group":"general","tier":"small","period":"peak","bands":bands}),
            "fba_fulfillment_fee",
            "general/small/peak_usd",
            bands,
        ),
        (
            json!({"kind":"storage","storageClass":"standard","schedule":schedule}),
            "storage_monthly",
            "standard",
            schedule,
        ),
    ] {
        let draft = |detail: serde_json::Value| {
            serde_json::from_value(json!({
                "detail":detail,"effectiveFrom":"2026-12-01","effectiveTo":"2027-01-01"
            }))
            .unwrap()
        };
        let mut invalid = detail.clone();
        if table == "storage_monthly" {
            invalid["schedule"]["assessment_day"] = json!(32);
        } else {
            invalid["bands"][0]["max_lb"] = json!("0");
        }
        assert!(rates::submit(&mut conn, &human(), original(), vec![draft(invalid)]).is_err());
        let r = submit(&mut conn, draft(detail));
        let k = ParamKey::new(table, key);
        let get = |conn: &Connection| {
            ParamSnapshot::resolve(&params::records(conn).unwrap(), date("2026-12-12"))
        };
        assert!(get(&conn).get(&k).is_err());
        rates::confirm(&mut conn, &human(), &OWNER, &r).unwrap();
        assert_eq!(get(&conn).json(&k).unwrap().0, &raw);
    }
}

#[test]
fn case_sensitive_amazon_class_codes_are_not_normalized_like_freight_routes() {
    let mut db = setup();
    bind(&mut db, &human(), &OWNER).unwrap();
    let raw = json!([{"max_lb":"1","low_usd":"2","regular_usd":"3","high_usd":"5"}]);
    let draft: Draft = serde_json::from_value(json!({
        "effectiveFrom":"2026-06-01","effectiveTo":"2026-07-01",
        "detail":{"kind":"fulfillment","group":" US ","tier":"StdA","period":"offPeak","bands":raw}
    }))
    .unwrap();
    let r = submit(&mut db, draft);
    rates::confirm(&mut db, &human(), &OWNER, &r).unwrap();
    let snapshot = ParamSnapshot::resolve(&params::records(&db).unwrap(), date("2026-06-30"));
    assert_eq!(
        snapshot
            .json(&ParamKey::new(
                "fba_fulfillment_fee",
                "US/StdA/off_peak_usd"
            ))
            .unwrap()
            .0,
        &raw
    );
}

#[test]
fn local_quotes_reject_accidental_credentials_in_text_or_import_fields() {
    let mut db = setup();
    let mut source = original();
    source.content = b"Authorization: Bearer synthetic-fixture".to_vec();
    assert!(rates::submit(&mut db, &human(), source, vec![freight("2026-12-01", None)]).is_err());
    let mut draft = freight("2026-12-01", None);
    if let Detail::Freight {
        ref mut contact, ..
    } = draft.detail
    {
        *contact = "api_key: example".into();
    }
    assert!(rates::submit(&mut db, &human(), original(), vec![draft]).is_err());
    assert_eq!(count(&db, "SELECT count(*) FROM ops_rate_sources"), 0);
}

#[test]
fn the_default_quote_window_is_a_versioned_audited_parameter() {
    let mut db = setup();
    assert_eq!(count(&db,"SELECT count(*) FROM ops_params p JOIN ops_audit_log a ON p.uid=a.entity_id AND p.version=a.entity_version WHERE p.table_name='logistics_policy' AND a.entity='ops_params' AND a.updated_by='platform' AND a.action='create'"),1);
    db.execute("UPDATE ops_params SET value='{ \"validDays\":7, \"remindDays\":2 }' WHERE table_name='logistics_policy'",[]).unwrap();
    submit(&mut db, freight("2026-06-01", None));
    let lib = rates::library(&db, &OWNER, date("2026-06-06")).unwrap();
    assert_eq!(lib.policy.remind_days, 2);
    assert_eq!(
        lib.entries[0].draft.effective_to.as_deref(),
        Some("2026-06-08")
    );
}

// Legacy rates predate the source library. Insert them using schema 16's text key,
// then take the same migration path as a real workspace.
fn upgrade_schema16<const N: usize>(rows: [(&str, &str, &str); N]) -> (Connection, [Revision; N]) {
    let mut db = Connection::open_in_memory().unwrap();
    let tx = db.transaction().unwrap();
    migrate(&tx).unwrap();
    migrate_board(&tx).unwrap();
    let revisions = rows.map(|(table, key, status)| {
        let id = new_id();
        tx.execute(
            "INSERT INTO ops_params(id,version,table_name,param_key,value_kind,value,effective_from,
                status,entered_by,confirmed_by,confirmed_at,updated_by,updated_at)
             VALUES (?1,1,?2,?3,'number','1','2026-01-01',?4,'human:local',
                CASE WHEN ?4='active' THEN 'human:local' END,
                CASE WHEN ?4='active' THEN '2026-01-01T00:00:00' END,
                'human:local','2026-01-01T00:00:00Z')",
            [&id, table, key, status],
        ).unwrap();
        Revision { id, version: 1 }
    });
    migrate_rates(&tx).unwrap();
    migrate_shortlist(&tx).unwrap();
    migrate_uids(&tx).unwrap();
    migrate_usage_runs(&tx).unwrap();
    migrate_workflow(&tx).unwrap();
    migrate_products(&tx).unwrap();
    migrate_conversations(&tx).unwrap();
    migrate_reports(&tx).unwrap();
    tx.commit().unwrap();
    (db, revisions)
}

#[test]
fn overlapping_legacy_freight_blocks_the_other_season_until_ended() {
    let (mut db, [saved]) =
        upgrade_schema16([("freight_quote", "示例货代|快船|ont8/off_peak", "active")]);
    bind(&mut db, &human(), &OWNER).unwrap();
    let mut draft = freight("2026-03-01", None);
    if let Detail::Freight { period, .. } = &mut draft.detail {
        *period = Period::Peak;
    }
    let next = submit(&mut db, draft);
    assert_eq!(
        rates::confirm(&mut db, &human(), &OWNER, &next)
            .unwrap_err()
            .code,
        "rate_overlap"
    );
    rates::retire_legacy(
        &mut db,
        &human(),
        &OWNER,
        &saved,
        rates::LegacyAction::End {
            effective_to: "2026-03-01".into(),
        },
    )
    .unwrap();
    rates::confirm(&mut db, &human(), &OWNER, &next).unwrap();
}

#[test]
fn schema16_rates_can_be_retired_only_by_owner_without_losing_published_history() {
    use rates::LegacyAction;
    let (mut db, [active, pending, other]) = upgrade_schema16([
        (
            "fba_fulfillment_fee",
            "general/small/off_peak_usd",
            "active",
        ),
        ("fba_fulfillment_fee", "general/small/peak_usd", "pending"),
        ("exchange_rate", "USD_CNY", "active"),
    ]);
    bind(&mut db, &human(), &OWNER).unwrap();
    let lib = |db: &Connection| rates::library(db, &OWNER, date("2026-03-01")).unwrap();
    assert_eq!(lib(&db).legacy.len(), 2);
    let new=submit(&mut db,serde_json::from_value(json!({
        "effectiveFrom":"2026-03-01","effectiveTo":"2026-06-01","detail":{"kind":"fulfillment","period":"both","group":"general","tier":"small",
            "bands":[{"max_lb":"2","low_usd":"1","regular_usd":"2","high_usd":"3"}]}
    })).unwrap());
    assert_eq!(
        rates::confirm(&mut db, &human(), &OWNER, &new)
            .unwrap_err()
            .code,
        "rate_overlap"
    );
    let end = || LegacyAction::End {
        effective_to: "2026-03-01".into(),
    };
    for (actor, key) in [(agent(), &OWNER), (human(), &MEMBER)] {
        assert!(rates::retire_legacy(&mut db, &actor, key, &active, end()).is_err());
    }
    let retire =
        |db: &mut Connection, r: &Revision, act| rates::retire_legacy(db, &human(), &OWNER, r, act);
    assert!(retire(&mut db, &other, end()).is_err());
    assert!(retire(&mut db, &pending, end()).is_err());
    assert!(retire(
        &mut db,
        &active,
        LegacyAction::End {
            effective_to: "2026-01-01".into()
        }
    )
    .is_err());
    retire(&mut db, &active, end()).unwrap();
    assert!(retire(&mut db, &active, end()).is_err());
    assert!(rates::confirm(&mut db, &human(), &OWNER, &new).is_err());
    retire(&mut db, &pending, LegacyAction::Void).unwrap();
    rates::confirm(&mut db, &human(), &OWNER, &new).unwrap();
    let library = lib(&db);
    assert_eq!(library.legacy.len(), 1);
    let recent = rates::library(&db, &OWNER, date("2026-02-27")).unwrap();
    let json = serde_json::to_value(&recent.legacy[0]).unwrap();
    assert_eq!(json["windowStatus"], "expiring");
    assert_eq!(
        serde_json::to_value(&library.legacy[0]).unwrap()["windowStatus"],
        "expired"
    );
    assert_eq!(
        library.legacy[0].param.effective_to.as_deref(),
        Some("2026-03-01")
    );
    assert_eq!(library.legacy[0].param.version, 2);
    let linked = &library.entries[0].params[0];
    assert!(retire(&mut db, linked, LegacyAction::Void).is_err());
    let history = params::records(&db).unwrap();
    assert!(history
        .iter()
        .any(|p| p.id == active.id && p.version == 1 && p.effective_to.is_none()));
    let before = ParamSnapshot::resolve(&history, date("2026-02-28"));
    let after = ParamSnapshot::resolve(&history, date("2026-03-01"));
    let k = ParamKey::new("fba_fulfillment_fee", "general/small/off_peak_usd");
    assert_eq!(before.get(&k).unwrap().id, active.id);
    assert_eq!(after.get(&k).unwrap().id, linked.id);
}
