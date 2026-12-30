//! 读取 04 模块（#61）保存的首批备货方案。定款只通过这里取方案，规则见 [`super::verdict`]。

use amazon_core::Money;
use rusqlite::Connection;
use serde_json::{json, Value};

use crate::shortlist::LineView;
use crate::tools::cost::money;

pub(super) const MISSING: &str = "尚未保存首批备货方案。";

/// 首批备货方案里定款要用的部分。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FirstBatch {
    pub(crate) calculation_id: String,
    /// 资金占用最高点。
    pub(crate) peak: Money,
    /// 首批资金上限。
    pub(crate) cap: Money,
    pub(crate) finalizable: bool,
    /// 方案保存后数据或参数有变化。
    pub(crate) stale: bool,
    pub(crate) reasons: Vec<String>,
    /// 按推荐分批方案算出的单件完整成本。
    pub(crate) complete_per_unit: Money,
    pub(crate) lines: Vec<LineView>,
}

impl FirstBatch {
    pub(super) fn view(&self) -> Value {
        json!({
            "calculationId": self.calculation_id,
            "peak": money(self.peak),
            "cap": money(self.cap),
            "finalizable": self.finalizable,
            "stale": self.stale,
            "reasons": self.reasons,
            "completePerUnit": money(self.complete_per_unit),
            "lines": self.lines,
        })
    }
}

/// 首批备货方案还没有接入，定款因此保持阻止状态。
pub(crate) fn first_batch(
    _conn: &Connection,
    _candidate_id: &str,
) -> Result<Option<FirstBatch>, String> {
    Ok(None)
}
