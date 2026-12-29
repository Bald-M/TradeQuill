//! schema 16 的参数没有费率库原件。只允许负责人缩短原期间或作废，
//! 不能借旧入口增加价格、延长期限或绕开新报价的核对。
use super::*;
use serde::Deserialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyRate {
    #[serde(flatten)]
    pub param: params::ParamView,
    pub window_status: Option<&'static str>,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum LegacyAction {
    End { effective_to: String },
    Void,
}

pub fn retire_legacy(
    db: &mut Connection,
    actor: &Actor,
    store: &impl OwnerStore,
    r: &Revision,
    action: LegacyAction,
) -> Result<()> {
    transact(db, |tx| {
        if !matches!(actor, Actor::Human(_)) || access(tx, store)? != Access::Owner {
            return Err(denied());
        }
        let history = records(tx)?;
        let mut next = params::legacy_rates(tx)
            .map_err(|_| storage_error())?
            .into_iter()
            .find(|p| p.id == r.id && p.version == r.version)
            .ok_or_else(stale)?;
        match action {
            LegacyAction::Void => next.status = ParamStatus::Voided,
            LegacyAction::End { effective_to } => {
                let end = date(&effective_to)?;
                if next.status != ParamStatus::Active
                    || end <= next.effective_from
                    || next.effective_to.is_some_and(|old| end >= old)
                {
                    return Err(invalid("只能缩短旧生效期，结束日须晚于开始日。"));
                }
                next.effective_to = Some(end);
            }
        }
        next.version = next.version.checked_add(1).ok_or_else(stale)?;
        next.source.confirmed_by = Some(actor.to_string());
        next.source.confirmed_at = Some(Utc::now().naive_utc());
        validate_save(&history, &next)
            .map_err(|_| invalid("旧参数与其他生效期冲突，请重新核对。"))?;
        params::insert(tx, actor, &next).map_err(|_| storage_error())
    })
}
