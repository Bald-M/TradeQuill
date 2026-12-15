//! 6.6 阶段门禁 G1–G9 与 100 分综合评分。

use rust_decimal::Decimal;

use super::{invalid, invalid_rule, line, rule_key, rule_limit, RuleStatus, SCORE_DIMENSIONS};
use crate::calc::{Breakdown, Calculation};
use crate::error::CoreError;
use crate::params::ParamSnapshot;

/// 阶段门禁，依次对应需求-01 第 6.6 节。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Gate {
    /// 市场与站点
    G1,
    /// 场景与类目
    G2,
    /// 需求与关键词
    G3,
    /// 竞品
    G4,
    /// 产品定义
    G5,
    /// 准入与实现
    G6,
    /// 经济性
    G7,
    /// 综合评分
    G8,
    /// 测品
    G9,
}

/// 一个评分维度的得分，`code` 对应参数 `score_dimensions` 里的维度。
#[derive(Debug, Clone, PartialEq)]
pub struct DimensionScore {
    pub code: String,
    pub score: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScoreBand {
    /// < 60：淘汰
    Eliminated,
    /// 60–74：补证或降级
    NeedsEvidence,
    /// 75–84：有条件通过
    Conditional,
    /// ≥ 85：强推荐
    Strong,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DimensionResult {
    pub code: String,
    pub score: Decimal,
    pub max: Decimal,
    pub min: Decimal,
    pub meets_min: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScoreResult {
    pub total: Decimal,
    pub dimensions: Vec<DimensionResult>,
    /// 按总分定的档位；维度最低分只影响 G8
    pub band: ScoreBand,
    /// G8 进入测品：总分达到有条件通过线且各维度不低于最低分
    pub g8_pass: bool,
}

fn json_decimal(value: &serde_json::Value, field: &str) -> Result<Decimal, CoreError> {
    let text = match value.get(field) {
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::String(s)) => s.clone(),
        _ => {
            return Err(invalid_rule(
                "score_dimensions",
                format!("每个维度需要数值字段 {field}"),
            ))
        }
    };
    text.parse()
        .map_err(|_| invalid_rule("score_dimensions", format!("{field} 不是合法小数：{text}")))
}

pub fn score(
    scores: &[DimensionScore],
    params: &ParamSnapshot,
) -> Result<Calculation<ScoreResult>, CoreError> {
    let (config, reference) = params.json(&rule_key("score_dimensions"))?;
    let config = config
        .as_array()
        .ok_or_else(|| invalid_rule("score_dimensions", "需要维度数组"))?;
    if config.len() != SCORE_DIMENSIONS.len() {
        return Err(invalid_rule("score_dimensions", "必须配置全部六个评分维度"));
    }

    let mut lines = Vec::new();
    let mut dimensions = Vec::new();
    for entry in config {
        let code = entry
            .get("code")
            .and_then(|c| c.as_str())
            .ok_or_else(|| invalid_rule("score_dimensions", "每个维度需要字符串字段 code"))?;
        if !SCORE_DIMENSIONS.iter().any(|(name, ..)| *name == code) {
            return Err(invalid_rule(
                "score_dimensions",
                format!("未知评分维度 {code}"),
            ));
        }
        if dimensions.iter().any(|d: &DimensionResult| d.code == code) {
            return Err(invalid_rule(
                "score_dimensions",
                format!("维度 {code} 重复配置"),
            ));
        }
        let max = json_decimal(entry, "max")?;
        let min = json_decimal(entry, "min")?;
        if max <= Decimal::ZERO || max > Decimal::ONE_HUNDRED || min < Decimal::ZERO || min > max {
            return Err(invalid_rule(
                "score_dimensions",
                format!("维度 {code} 满分须在 (0, 100] 内，最低分须在 0 到满分之间"),
            ));
        }
        let mut matching = scores.iter().filter(|s| s.code == code);
        let given = matching
            .next()
            .ok_or_else(|| invalid(&format!("score.{code}"), "缺少该维度的得分"))?;
        if matching.next().is_some() {
            return Err(invalid(&format!("score.{code}"), "同一维度给了多个得分"));
        }
        if given.score < Decimal::ZERO || given.score > max {
            return Err(invalid(
                &format!("score.{code}"),
                format!("得分须在 0–{max} 之间，实际为 {}", given.score),
            ));
        }
        lines.push(line(
            &format!("评分 {code}"),
            given.score,
            "分",
            vec![reference.clone()],
        ));
        dimensions.push(DimensionResult {
            code: code.into(),
            score: given.score,
            max,
            min,
            meets_min: given.score >= min,
        });
    }
    if dimensions.iter().map(|d| d.max).sum::<Decimal>() != Decimal::ONE_HUNDRED {
        return Err(invalid_rule(
            "score_dimensions",
            "六个维度的满分之和必须为 100",
        ));
    }
    if let Some(extra) = scores
        .iter()
        .find(|s| !dimensions.iter().any(|d| d.code == s.code))
    {
        return Err(invalid(
            &format!("score.{}", extra.code),
            "参数里没有该评分维度",
        ));
    }

    let total: Decimal = dimensions.iter().map(|d| d.score).sum();
    let limit = |key| rule_limit(params, key, Some(Decimal::ONE_HUNDRED));
    let (strong_min, strong_ref) = limit("score_strong_min")?;
    let (conditional_min, conditional_ref) = limit("score_conditional_min")?;
    let (evidence_min, evidence_ref) = limit("score_evidence_min")?;
    if evidence_min >= conditional_min || conditional_min >= strong_min {
        return Err(invalid_rule(
            "score_conditional_min",
            format!("档位须满足补证线 {evidence_min} < 有条件通过线 {conditional_min} < 强推荐线 {strong_min}"),
        ));
    }
    let band_refs = vec![reference, strong_ref, conditional_ref, evidence_ref];
    let all_meet_min = dimensions.iter().all(|d| d.meets_min);
    let band = if total >= strong_min {
        ScoreBand::Strong
    } else if total >= conditional_min {
        ScoreBand::Conditional
    } else if total >= evidence_min {
        ScoreBand::NeedsEvidence
    } else {
        ScoreBand::Eliminated
    };
    let g8_pass = total >= conditional_min && all_meet_min;
    lines.push(line("综合评分", total, "分", band_refs));

    Ok(Calculation {
        result: ScoreResult {
            total,
            dimensions,
            band,
            g8_pass,
        },
        breakdown: Breakdown {
            as_of: params.as_of(),
            lines,
        },
    })
}

/// 门禁与评分合成的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conclusion {
    /// 任一硬门槛失败即为淘汰，不被评分抵消
    pub band: ScoreBand,
    /// 结论为排除的门禁，含总分落入淘汰档的 G8
    pub failed_gates: Vec<Gate>,
    /// 待人判断或待处理的门禁，含未到淘汰档但未通过的 G8
    pub open_gates: Vec<Gate>,
}

pub fn conclude(gates: &[(Gate, RuleStatus)], score: &ScoreResult) -> Conclusion {
    let mut failed_gates = Vec::new();
    let mut open_gates = Vec::new();
    if score.band == ScoreBand::Eliminated {
        failed_gates.push(Gate::G8);
    } else if !score.g8_pass {
        // G8 未通过不能进测品，但 60–74 分按规格是补证或降级，不算淘汰。
        open_gates.push(Gate::G8);
    }
    for (gate, status) in gates {
        match status {
            RuleStatus::Exclude => failed_gates.push(*gate),
            RuleStatus::Review | RuleStatus::Pending => open_gates.push(*gate),
            RuleStatus::Pass => {}
        }
    }
    failed_gates.sort();
    failed_gates.dedup();
    open_gates.sort();
    open_gates.dedup();
    open_gates.retain(|gate| !failed_gates.contains(gate));
    let band = if failed_gates.is_empty() {
        score.band
    } else {
        ScoreBand::Eliminated
    };
    Conclusion {
        band,
        failed_gates,
        open_gates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::ParamValue;
    use crate::selection::tests::{d, snapshot, snapshot_with};

    const CODES: [&str; 6] = [
        "market_top5",
        "demand_keywords",
        "competition_entry",
        "product_differentiation",
        "economics_cash",
        "execution_compliance",
    ];

    fn scores(values: [&str; 6]) -> Vec<DimensionScore> {
        CODES
            .iter()
            .zip(values)
            .map(|(code, v)| DimensionScore {
                code: (*code).into(),
                score: d(v),
            })
            .collect()
    }

    fn run(values: [&str; 6]) -> ScoreResult {
        score(&scores(values), &snapshot()).unwrap().result
    }

    #[test]
    fn band_boundaries() {
        // 满分 20/15/15/20/20/10，最低分 12/10/10/12/12/7。
        let check = |values: [&str; 6], total: &str, band: ScoreBand, g8: bool| {
            let r = run(values);
            assert_eq!(
                (r.total, r.band, r.g8_pass),
                (d(total), band, g8),
                "{values:?}"
            );
        };
        check(
            ["20", "15", "15", "15", "12", "8"],
            "85",
            ScoreBand::Strong,
            true,
        );
        check(
            ["20", "15", "15", "15", "12", "7.9"],
            "84.9",
            ScoreBand::Conditional,
            true,
        );
        check(
            ["15", "12", "12", "12", "14", "10"],
            "75",
            ScoreBand::Conditional,
            true,
        );
        check(
            ["15", "12", "12", "12", "13.9", "10"],
            "74.9",
            ScoreBand::NeedsEvidence,
            false,
        );
        // 各维度都取最低分合计 63，60 和 59.9 必然有维度低于最低分。
        check(
            ["12", "10", "10", "12", "12", "4"],
            "60",
            ScoreBand::NeedsEvidence,
            false,
        );
        check(
            ["12", "10", "10", "12", "12", "3.9"],
            "59.9",
            ScoreBand::Eliminated,
            false,
        );
    }

    #[test]
    fn dimension_minimum_boundaries() {
        // 每次只改变一项，其余取满分。即使总分仍在强推荐档也必须满足每项最低分。
        let boundaries = [
            ("12", "11.9"),
            ("10", "9.9"),
            ("10", "9.9"),
            ("12", "11.9"),
            ("12", "11.9"),
            ("7", "6.9"),
        ];
        for (index, (minimum, just_below)) in boundaries.into_iter().enumerate() {
            for (value, passes) in [(minimum, true), (just_below, false)] {
                let mut values = ["20", "15", "15", "20", "20", "10"];
                values[index] = value;
                let rating = run(values);
                let code = CODES[index];
                let dimension = rating.dimensions.iter().find(|d| d.code == code).unwrap();
                assert_eq!(dimension.meets_min, passes, "{code}={value}");
                assert_eq!(rating.g8_pass, passes, "{code}={value}");
                assert_eq!(rating.band, ScoreBand::Strong);
                let result = conclude(&[], &rating);
                assert_eq!(
                    result.open_gates.contains(&Gate::G8),
                    !passes,
                    "{code}={value}"
                );
                assert!(result.failed_gates.is_empty());
            }
        }
    }

    #[test]
    fn missing_or_substituted_dimension_cannot_bypass_g8() {
        let key = rule_key("score_dimensions");
        let mut config = snapshot().json(&key).unwrap().0.clone();
        let mut given = scores(["20", "15", "15", "20", "20", "10"]);
        // 即使输入和配置一起漏掉执行与合规，另外五项合计 90 分也不能通过。
        let last = config.as_array_mut().unwrap().pop().unwrap();
        let mut omitted = given.pop().unwrap();
        let params = snapshot_with(&key.key, ParamValue::Json(config.clone()));
        assert!(
            matches!(score(&given, &params), Err(CoreError::InvalidParamValue { key: k, .. }) if k == key)
        );

        config.as_array_mut().unwrap().push(last);
        config[5]["code"] = "other".into();
        omitted.code = "other".into();
        given.push(omitted);
        let params = snapshot_with(&key.key, ParamValue::Json(config));
        assert!(
            matches!(score(&given, &params), Err(CoreError::InvalidParamValue { key: k, .. }) if k == key)
        );
    }

    #[test]
    fn weights_must_total_one_hundred_but_can_be_redistributed() {
        let key = rule_key("score_dimensions");
        let mut config = snapshot().json(&key).unwrap().0.clone();
        let given = scores(["21", "14", "15", "20", "20", "10"]);
        config[0]["max"] = 21.into();
        let params = snapshot_with(&key.key, ParamValue::Json(config.clone()));
        assert!(
            matches!(score(&given, &params), Err(CoreError::InvalidParamValue { key: k, .. }) if k == key)
        );

        config[1]["max"] = 14.into();
        let params = snapshot_with(&key.key, ParamValue::Json(config));
        let calc = score(&given, &params).unwrap();
        assert_eq!(calc.result.total, d("100"));
        assert!(calc.result.g8_pass);
        let total = calc
            .breakdown
            .lines
            .iter()
            .find(|l| l.item == "综合评分")
            .unwrap();
        assert!(total
            .params
            .contains(&params.get(&key).unwrap().reference()));
    }

    #[test]
    fn invalid_band_order_cannot_promote_a_failing_score() {
        let given = scores(["12", "10", "10", "12", "12", "7"]);
        for (key, value) in [
            ("score_strong_min", "60"),
            ("score_conditional_min", "59"),
            ("score_evidence_min", "75"),
        ] {
            let params = snapshot_with(key, ParamValue::Number(d(value)));
            assert!(
                matches!(
                    score(&given, &params),
                    Err(CoreError::InvalidParamValue { .. })
                ),
                "{key}={value}"
            );
        }
        for key in [
            "score_strong_min",
            "score_conditional_min",
            "score_evidence_min",
        ] {
            let params = snapshot_with(key, ParamValue::Number(d("101")));
            assert!(
                matches!(score(&given, &params),
                Err(CoreError::InvalidParamValue { key: k, .. }) if k.key == key),
                "{key}"
            );
        }
    }

    #[test]
    fn eliminated_score_fails_g8_instead_of_requesting_more_evidence() {
        let low = run(["12", "10", "10", "12", "12", "3.9"]);
        let result = conclude(&[(Gate::G8, RuleStatus::Review)], &low);
        assert_eq!(result.band, ScoreBand::Eliminated);
        assert_eq!(result.failed_gates, [Gate::G8]);
        assert!(result.open_gates.is_empty());
        let borderline = run(["12", "10", "10", "12", "12", "4"]);
        let result = conclude(&[], &borderline);
        assert_eq!(result.band, ScoreBand::NeedsEvidence);
        assert!(result.failed_gates.is_empty());
        assert_eq!(result.open_gates, [Gate::G8]);
    }

    #[test]
    fn rejects_missing_duplicate_unknown_or_out_of_range() {
        let snapshot = snapshot();
        let mut missing = scores(["20", "15", "15", "20", "20", "10"]);
        missing.pop();
        assert!(score(&missing, &snapshot).is_err());
        let mut duplicate = scores(["20", "15", "15", "20", "20", "10"]);
        duplicate.push(duplicate[0].clone());
        assert!(score(&duplicate, &snapshot).is_err());
        let mut unknown = scores(["20", "15", "15", "20", "20", "10"]);
        unknown.push(DimensionScore {
            code: "x".into(),
            score: d("1"),
        });
        assert!(score(&unknown, &snapshot).is_err());
        // 保持六项和 100 分不变，只重复一个维度以验证去重校验。
        let mut config = snapshot
            .json(&rule_key("score_dimensions"))
            .unwrap()
            .0
            .clone();
        config[2]["code"] = "demand_keywords".into();
        let duplicated = snapshot_with("score_dimensions", ParamValue::Json(config));
        assert!(matches!(
            score(&scores(["20", "15", "15", "20", "20", "10"]), &duplicated),
            Err(CoreError::InvalidParamValue { .. })
        ));
        assert!(score(&scores(["20.1", "15", "15", "20", "20", "10"]), &snapshot).is_err());
        assert!(score(&scores(["-1", "15", "15", "20", "20", "10"]), &snapshot).is_err());
    }

    #[test]
    fn hard_gate_failure_cannot_be_offset_by_score() {
        let strong = run(["20", "15", "15", "20", "20", "10"]);
        assert_eq!(strong.band, ScoreBand::Strong);
        let passed = conclude(
            &[(Gate::G1, RuleStatus::Pass), (Gate::G4, RuleStatus::Review)],
            &strong,
        );
        assert_eq!(passed.band, ScoreBand::Strong);
        assert_eq!(passed.open_gates, vec![Gate::G4]);
        // 总分强推荐但有维度低于最低分：G8 未通过会出现在结论里。
        let below_min = run(["11.9", "15", "15", "20", "20", "10"]);
        let blocked = conclude(&[(Gate::G1, RuleStatus::Pass)], &below_min);
        assert_eq!(blocked.open_gates, vec![Gate::G8]);
        assert!(blocked.failed_gates.is_empty());
        let failed = conclude(
            &[
                (Gate::G1, RuleStatus::Pass),
                (Gate::G4, RuleStatus::Exclude),
                (Gate::G4, RuleStatus::Review),
                (Gate::G6, RuleStatus::Pending),
            ],
            &strong,
        );
        assert_eq!(failed.band, ScoreBand::Eliminated);
        assert_eq!(failed.failed_gates, vec![Gate::G4]);
        assert_eq!(failed.open_gates, vec![Gate::G6]);
    }
}
