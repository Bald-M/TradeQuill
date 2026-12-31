//! 后台任务的请求：必须有上限，费用按任务编号合计。

use super::*;
use crate::agents::JobKind;

const JOB: &str = "019401ab-19ef-7249-8223-0000000000aa";

fn job(device: &Device) -> Ledger {
    Ledger::for_job(device.path(), JobKind::Task, JOB)
}

fn body() -> Value {
    json!({ "model": MODEL, "max_tokens": 10, "messages": [] })
}

/// 预留并读出请求体，和真正发送时一样。没有读过的在结算时会退回。
fn send(ledger: &Ledger) -> Reservation {
    let reservation = block_on(ledger.reserve(Provider::Deepseek, MODEL, &body())).unwrap();
    block_on(reservation.body(&body()).collect()).unwrap();
    reservation
}

/// 开始前的检查和真正发送前的检查，错误码应当一致。
fn refused(device: &Device) -> &'static str {
    let ledger = job(device);
    let checked = ledger.ready(Provider::Deepseek, MODEL, &body());
    let checked = checked.unwrap_err();
    assert_eq!(ledger.refused(), None);
    let sent = block_on(ledger.reserve(Provider::Deepseek, MODEL, &body()));
    let sent = sent.err().unwrap();
    assert_eq!(checked.code, sent.code);
    assert_eq!(ledger.refused(), Some(sent.code));
    assert!(!checked.message.contains(NOTHING_SENT));
    assert!(device.rows().is_empty());
    sent.code
}

#[test]
fn a_job_needs_a_cap_a_price_and_enough_budget() {
    let device = Device::new();
    device.price("1", "1", "2026-12-01");
    // 对话可以不设上限，无人看守的后台任务不行。
    assert_eq!(refused(&device), "MODEL_CAP_REQUIRED");
    reserve(device.path(), &request(1, 1), Utc::now())
        .unwrap()
        .close("released", None, &Reported::default())
        .unwrap();
    open(device.path())
        .unwrap()
        .execute("DELETE FROM model_requests", [])
        .unwrap();

    device.cap("0.000001");
    assert_eq!(refused(&device), "MODEL_BUDGET_EXCEEDED");
    device.cap("1");
    let other = job(&device).ready(Provider::Deepseek, "unpriced", &body());
    assert_eq!(other.unwrap_err().code, "MODEL_PRICE_MISSING");

    // 只核对，不登记。
    let ledger = job(&device);
    ledger.ready(Provider::Deepseek, MODEL, &body()).unwrap();
    assert!(device.rows().is_empty() && ledger.refused().is_none());

    // 运行中取消上限，下一次请求就停。
    device.cap(None);
    assert_eq!(refused(&device), "MODEL_CAP_REQUIRED");
}

#[test]
fn a_quote_job_also_needs_a_cap_and_is_recorded_as_a_quote() {
    let device = Device::new();
    device.price("1", "1", "2026-12-01");
    let ledger = Ledger::for_job(device.path(), JobKind::Quote, JOB);
    let checked = ledger.ready(Provider::Deepseek, MODEL, &body());
    assert_eq!(checked.unwrap_err().code, "MODEL_CAP_REQUIRED");
    device.cap("1");
    block_on(send(&ledger).settle(reported(100, 25)));
    let rows = device.rows();
    assert!(rows.len() == 1 && rows[0].starts_with("quote "), "{rows:?}");
}

#[test]
fn an_unreadable_ledger_stops_the_job_before_anything_is_sent() {
    let device = Device::new();
    device.price("1", "1", "2026-12-01");
    device.cap("1");
    open(device.path())
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    let ledger = job(&device);
    let sent = block_on(ledger.reserve(Provider::Deepseek, MODEL, &body()));
    assert_eq!(sent.err().unwrap().code, "MODEL_USAGE_UNAVAILABLE");
    assert_eq!(ledger.refused(), Some("MODEL_USAGE_UNAVAILABLE"));
}

#[test]
fn the_cost_of_a_job_is_the_sum_of_its_own_settled_requests() {
    let device = Device::new();
    device.price("1", "2", "2026-12-01");
    device.cap("1");
    let ledger = job(&device);
    let cost = |ended| job_cost(&open(device.path()).unwrap(), JOB, ended).unwrap();
    // 还没有请求时是 0，不是未知。
    assert_eq!(cost(false).as_deref(), Some("0"));

    block_on(send(&ledger).settle(reported(100, 25)));
    block_on(send(&ledger).settle(reported(10, 5)));
    // 内容没有发出的退回，不算费用。
    let unsent = block_on(ledger.reserve(Provider::Deepseek, MODEL, &body())).unwrap();
    block_on(unsent.settle(Reported::default()));
    // 同一时间的对话不算在内。
    reserve(device.path(), &request(100, 10), Utc::now())
        .unwrap()
        .settle(&reported(1000, 1000))
        .unwrap();
    assert_eq!(cost(true).as_deref(), Some("0.00017"));
    let purposes: Vec<_> = device
        .rows()
        .iter()
        .map(|row| row.split(' ').next().unwrap().to_owned())
        .collect();
    assert_eq!(purposes, ["task", "task", "task", "chat"]);

    // 等待中的请求在运行时不影响已结算的合计；运行结束后仍没有结果，就是待核实。
    let waiting = send(&ledger);
    assert_eq!(cost(false).as_deref(), Some("0.00017"));
    assert_eq!(cost(true), None);
    block_on(waiting.settle(reported(None, None)));
    assert_eq!(cost(false), None);
}
