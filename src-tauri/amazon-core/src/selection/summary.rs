//! 单一指标、同一单位的汇总。保留输入下标，让调用方可以把每个排名指回原始证据。

use super::invalid;
use crate::CoreError;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

#[derive(Debug, PartialEq)]
pub struct MetricSummary {
    pub mean: Option<Decimal>,
    pub distribution: BTreeMap<Decimal, usize>,
    /// (输入下标, 从 1 开始的降序排名)，同值并列。
    pub ranking: Vec<(usize, usize)>,
}

pub fn summarize(values: &[Decimal]) -> Result<MetricSummary, CoreError> {
    let mut total = Decimal::ZERO;
    let mut distribution = BTreeMap::new();
    for &value in values {
        total = total
            .checked_add(value)
            .ok_or_else(|| invalid("metric", "合计超出范围"))?;
        *distribution.entry(value).or_default() += 1;
    }
    let mean = if values.is_empty() {
        None
    } else {
        Some(
            total
                .checked_div(Decimal::from(values.len()))
                .ok_or_else(|| invalid("metric", "均值超出范围"))?,
        )
    };
    let mut indices: Vec<_> = (0..values.len()).collect();
    indices.sort_by_key(|&i| std::cmp::Reverse(values[i]));
    let mut rank = 0;
    let mut previous = None;
    let ranking = indices
        .into_iter()
        .enumerate()
        .map(|(offset, i)| {
            if previous != Some(values[i]) {
                previous = Some(values[i]);
                rank = offset + 1;
            }
            (i, rank)
        })
        .collect();
    Ok(MetricSummary {
        mean,
        distribution,
        ranking,
    })
}
