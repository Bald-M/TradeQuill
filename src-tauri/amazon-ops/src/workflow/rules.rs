//! 流程规则表：哪类事件生成哪些步骤，哪些步骤完成后汇总。
//!
//! 每个版本带生效时间，按事件的触发时间取，不看应用版本：升级后重投的旧消息仍按原版本去重，
//! 新规则只作用于生效之后的事件。已发布的版本不再修改，规则变化时在 [`BOOK`] 末尾追加。

use chrono::{DateTime, Utc};

/// 任务链中的一步。`code` 存库，`label` 用于任务标题和阻塞原因。
#[derive(Clone, Copy)]
pub(crate) struct Step {
    pub code: &'static str,
    pub label: &'static str,
}

/// 收到该类事件时生成的步骤。
pub(crate) struct Route {
    pub event_type: &'static str,
    pub steps: &'static [Step],
}

/// `needs` 全部完成后生成一次 `step`。
pub(crate) struct Join {
    pub needs: &'static [Step],
    pub step: Step,
}

pub(crate) struct RuleSet {
    pub version: i64,
    /// UTC 时刻，含该时刻。
    pub effective_from: &'static str,
    pub routes: &'static [Route],
    pub joins: &'static [Join],
}

impl RuleSet {
    pub fn steps(&self, event_type: &str) -> Option<&'static [Step]> {
        self.routes
            .iter()
            .find(|route| route.event_type == event_type)
            .map(|route| route.steps)
    }

    pub fn label(&self, code: &str) -> Option<&'static str> {
        self.routes
            .iter()
            .flat_map(|route| route.steps)
            .chain(self.joins.iter().map(|join| &join.step))
            .find(|step| step.code == code)
            .map(|step| step.label)
    }
}

const BATCH_REVIEW: Step = Step {
    code: "sourcing.batchReview",
    label: "核对厂家批次",
};
const IMAGES: Step = Step {
    code: "listing.images",
    label: "图片准备",
};
const COPY: Step = Step {
    code: "listing.copy",
    label: "文案准备",
};
const SUMMARY: Step = Step {
    code: "listing.summary",
    label: "刊登资料汇总",
};

pub(crate) const BOOK: &[RuleSet] = &[RuleSet {
    version: 1,
    effective_from: "2026-01-01T00:00:00Z",
    routes: &[
        Route {
            event_type: "supplier.checkDue",
            steps: &[BATCH_REVIEW],
        },
        Route {
            event_type: "supplier.batchReceived",
            steps: &[BATCH_REVIEW],
        },
        Route {
            event_type: "product.finalized",
            steps: &[IMAGES, COPY],
        },
    ],
    joins: &[Join {
        needs: &[IMAGES, COPY],
        step: SUMMARY,
    }],
}];

/// 触发时刻生效的最新版本。
pub(crate) fn effective(book: &[RuleSet], at: DateTime<Utc>) -> Option<&RuleSet> {
    book.iter()
        .filter(|rules| {
            rules
                .effective_from
                .parse::<DateTime<Utc>>()
                .is_ok_and(|from| from <= at)
        })
        .max_by_key(|rules| rules.version)
}

pub(crate) fn find(book: &[RuleSet], version: i64) -> Option<&RuleSet> {
    book.iter().find(|rules| rules.version == version)
}
