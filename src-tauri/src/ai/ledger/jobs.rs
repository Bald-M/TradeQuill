//! 后台任务的账本：开始前的核对和费用合计。

use super::*;
use crate::agents::JobKind;

impl Ledger {
    /// 每次请求都记在这个后台任务名下。
    pub(in crate::ai) fn for_job(dir: &Path, kind: JobKind, job: &str) -> Self {
        let purpose = match kind {
            JobKind::Task => Purpose::Task,
            JobKind::Quote => Purpose::Quote,
        };
        Self {
            reference: Some(job.into()),
            ..Self::new(dir, purpose)
        }
    }

    /// 按发送前的同一套规则核对这次请求，只查不登记。要读两个本机库，在阻塞线程里调用。
    pub(in crate::ai) fn ready(&self, provider: Provider, model: &str, body: &Value) -> Result<()> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        business(dir, |db| self.ready_in(db, provider, model, body))
    }

    /// 领取时复用业务事务，价格与任务内容取自同一份库。
    pub(in crate::ai) fn ready_in(
        &self,
        db: &Connection,
        provider: Provider,
        model: &str,
        body: &Value,
    ) -> Result<()> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        let request = self.request(provider, model, body)?;
        let today = local_date(Utc::now());
        let price = model_prices::resolve(db, (provider.account(), model), today)
            .map_err(|_| Error::unavailable())?;
        admit(&open(dir)?, &request, price.as_ref(), today)?;
        Ok(())
    }

    /// 请求没有获准发送时的错误码。发送函数只返回说明，后台任务靠它写结束原因。
    pub(in crate::ai) fn refused(&self) -> Option<&'static str> {
        self.refused.get().copied()
    }
}

/// 一次后台任务已结算的费用，没有发出的请求不算。任一次没有单价或用量待核实时为空。
/// 运行中正在等的那次还没有结果，先不算；`ended` 之后仍没有结果的，按待核实处理。
pub(in crate::ai) fn job_cost(db: &Connection, job: &str, ended: bool) -> Result<Option<String>> {
    let (requests, charged, total): (u32, u32, i64) = db.query_row(
        "SELECT count(*),count(charged_micros),coalesce(sum(charged_micros),0)
         FROM model_requests WHERE reference=?1 AND status!='released' AND (?2 OR status!='pending')",
        params![job, ended],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok((charged == requests).then(|| usd(total)))
}
