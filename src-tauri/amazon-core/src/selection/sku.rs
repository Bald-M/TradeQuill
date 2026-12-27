//! 6.5 同一产品首次上线的可售子 SKU 与公司总量。

use std::collections::BTreeSet;

use rust_decimal::Decimal;

use super::{count_limit, invalid, line, RuleStatus};
use crate::{Breakdown, Calculation, CoreError, ParamSnapshot};

/// 计划中的子 SKU。尚未分配 ASIN 时可用内部编号标识同一个父项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSku {
    pub parent: String,
    pub code: String,
    /// 需求或竞品证据引用，证据内容由调用方核验。
    pub evidence_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkuResult {
    pub status: RuleStatus,
    pub needs_confirmation: bool,
    pub exceeds_company_limit: bool,
    pub missing_evidence: Vec<String>,
}

/// 其他可售子 SKU 是公司同时维护、测试和待售的去重数量，不含本组。
pub fn sku_screen(
    launch: &[LaunchSku],
    other_sellable_skus: u32,
    params: &ParamSnapshot,
) -> Result<Calculation<SkuResult>, CoreError> {
    let Some(first) = launch.first() else {
        return Err(invalid("launch", "首次上线至少需要一个可售子 SKU"));
    };
    let parent = first.parent.trim();
    let mut codes = BTreeSet::new();
    let mut missing_evidence = Vec::new();
    for sku in launch {
        if parent.is_empty() || sku.parent.trim() != parent {
            return Err(invalid("launch.parent", "所有子 SKU 须属于同一个父项"));
        }
        let code = sku.code.trim();
        if code.is_empty() || !codes.insert(code) {
            return Err(invalid("launch.code", "子 SKU 编号不能为空或重复"));
        }
        if sku
            .evidence_id
            .as_deref()
            .is_none_or(|id| id.trim().is_empty())
        {
            missing_evidence.push(code.to_owned());
        }
    }
    let (review_above, launch_ref) = count_limit(params, "launch_sku_review_above")?;
    let (company_max, company_ref) = count_limit(params, "company_sellable_sku_max")?;
    let count = Decimal::from(launch.len());
    let total = count + Decimal::from(other_sellable_skus);
    let needs_confirmation = count > review_above;
    let exceeds_company_limit = total > company_max;
    let status = if exceeds_company_limit {
        RuleStatus::Exclude
    } else if !missing_evidence.is_empty() {
        RuleStatus::Pending
    } else if needs_confirmation {
        RuleStatus::Review
    } else {
        RuleStatus::Pass
    };
    Ok(Calculation {
        result: SkuResult {
            status,
            needs_confirmation,
            exceeds_company_limit,
            missing_evidence,
        },
        breakdown: Breakdown {
            as_of: params.as_of(),
            lines: vec![
                line("首次上线可售子 SKU", count, "个", vec![launch_ref]),
                line("公司可售子 SKU 合计", total, "个", vec![company_ref]),
            ],
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::tests::{d, snapshot, snapshot_with};
    use crate::ParamValue;

    fn launch(count: u32) -> Vec<LaunchSku> {
        (1..=count)
            .map(|n| LaunchSku {
                parent: "test-parent".into(),
                code: format!("sku-{n}"),
                evidence_id: Some(format!("evidence-{n}")),
            })
            .collect()
    }

    #[test]
    fn fourth_launch_needs_confirmation_but_company_total_is_a_hard_limit() {
        let check = |new, other| sku_screen(&launch(new), other, &snapshot()).unwrap().result;
        assert_eq!(check(1, 3).status, RuleStatus::Pass);
        assert_eq!(check(3, 1).status, RuleStatus::Pass);
        let fourth = check(4, 0);
        assert_eq!(fourth.status, RuleStatus::Review);
        assert!(fourth.needs_confirmation && !fourth.exceeds_company_limit);
        assert_eq!(check(3, 2).status, RuleStatus::Exclude);
        assert_eq!(check(4, 1).status, RuleStatus::Exclude);
        assert_eq!(check(5, 0).status, RuleStatus::Exclude);
    }

    #[test]
    fn each_sku_needs_evidence_and_exclusion_takes_precedence() {
        let mut skus = launch(4);
        skus[0].evidence_id = None;
        skus[2].evidence_id = Some("  ".into());
        let result = sku_screen(&skus, 0, &snapshot()).unwrap().result;
        assert_eq!(result.status, RuleStatus::Pending);
        assert_eq!(result.missing_evidence, ["sku-1", "sku-3"]);
        assert!(result.needs_confirmation);
        assert_eq!(
            sku_screen(&skus, 1, &snapshot()).unwrap().result.status,
            RuleStatus::Exclude
        );
    }

    #[test]
    fn launch_requires_distinct_skus_under_one_parent() {
        let bad = |v: &[LaunchSku]| {
            assert!(matches!(
                sku_screen(v, 0, &snapshot()),
                Err(CoreError::InvalidInput { .. })
            ))
        };
        bad(&[]);
        let mut skus = launch(2);
        skus[1].parent = "another".into();
        bad(&skus);
        let mut skus = launch(2);
        skus[1].code = " sku-1 ".into();
        bad(&skus);
        skus[1].code = " ".into();
        bad(&skus);
    }

    #[test]
    fn both_sku_limits_come_from_the_snapshot() {
        for (key, new, other, expected) in [
            ("launch_sku_review_above", 3, 0, RuleStatus::Review),
            ("company_sellable_sku_max", 2, 1, RuleStatus::Exclude),
        ] {
            let params = snapshot_with(key, ParamValue::Number(d("2")));
            let calc = sku_screen(&launch(new), other, &params).unwrap();
            assert_eq!(calc.result.status, expected);
            assert!(calc
                .breakdown
                .lines
                .iter()
                .flat_map(|l| &l.params)
                .any(|p| p.id == format!("{key}.new")));
            let bad = snapshot_with(key, ParamValue::Number(d("1.5")));
            assert!(matches!(
                sku_screen(&launch(new), other, &bad),
                Err(CoreError::InvalidParamValue { .. })
            ));
        }
    }
}
