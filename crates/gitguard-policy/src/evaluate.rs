//! 正式推送策略：按 docs/ARCHITECTURE.md 的优先级链给出决策与稳定原因码。

use gitguard_core::{Decision, GitGuardError, PolicyResult, RefUpdate, Result};

use crate::glob::glob_matches;
use crate::types::{policy_reason, BranchRule, IdentityState, PolicyInput, RemoteState};

/// 正式策略评估：返回决策与稳定原因码。
///
/// - ref 列表为空、改写结论数量对不上属于调用方错误，走错误通道（退出码 3/4 由 CLI 映射）；
/// - 任何一层拿不准都会落到 `RequireConfirmation`，绝不返回 `Allow`；
/// - 同一层内先查禁止、再查强制确认、最后才是允许，
///   实现 `Deny > RequireConfirmation > Allow` 的冲突裁决。
pub fn evaluate_push(input: &PolicyInput<'_>) -> Result<PolicyResult> {
    if input.updates.is_empty() {
        return Err(GitGuardError::InvalidInput(
            "at least one ref update is required".into(),
        ));
    }
    if input.rewrites.len() != input.updates.len() {
        return Err(GitGuardError::PolicyUnavailable(
            "rewrite conclusions do not line up with the ref updates".into(),
        ));
    }

    // 1) 紧急禁用：最高优先级，只能显式解除。
    if input.emergency_disabled {
        return Ok(PolicyResult::new(
            Decision::Deny,
            policy_reason::EMERGENCY_DISABLED,
        ));
    }

    // 2) 记录丢失：Hook 带着 id 但配置里没有对应记录，用户原本的开关不可知。
    if input.repository_record.is_none() && input.repository_protection.is_some() {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::REPOSITORY_RECORD_MISSING,
        ));
    }

    // 3) 显式禁止：身份禁令只在身份可判断时生效；分支禁止规则无论如何都先结算。
    if let IdentityState::Known(identity_id) = &input.identity {
        if input
            .denied_identity_ids
            .iter()
            .any(|denied| denied == identity_id)
        {
            return Ok(PolicyResult::new(
                Decision::Deny,
                policy_reason::IDENTITY_DENIED,
            ));
        }
    }
    if first_matching_rule(input, Decision::Deny).is_some() {
        return Ok(PolicyResult::new(
            Decision::Deny,
            policy_reason::BRANCH_DENIED,
        ));
    }

    // 4) 身份无法判断：读不出提交就无法套用身份相关规则，按确认处理；
    //    它必须挡在任何显式放行路径之前。
    if input.identity == IdentityState::Unresolved {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::IDENTITY_UNRESOLVED,
        ));
    }

    // 5) 高风险强制确认：非快进改写、tag 移动、无法判断的 remote 记录。
    //    删除远端 ref（[`RewriteState::Deletion`](crate::rewrite::RewriteState::Deletion)）
    //    不丢弃已有提交，不进这一层，由后面的分支规则与开关裁决；
    //    任何未被显式列出的状态都不会被当成放行理由。
    if input
        .updates
        .iter()
        .zip(input.rewrites)
        .any(|(_update, rewrite)| rewrite.is_high_risk())
    {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::HIGH_RISK_REWRITE,
        ));
    }
    if !matches!(input.remote, RemoteState::Valid) {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::REMOTE_INVALID,
        ));
    }

    // 6) 规则层：先强制确认，再允许。
    if first_matching_rule(input, Decision::RequireConfirmation).is_some() {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::BRANCH_CONFIRMATION,
        ));
    }
    if first_matching_rule(input, Decision::Allow).is_some() {
        return Ok(PolicyResult::new(
            Decision::Allow,
            policy_reason::BRANCH_ALLOWED,
        ));
    }

    // 7) 仓库开关：登记记录显式关闭保护才允许；保护开启则确认。
    if input.repository_protection.is_some() {
        return Ok(PolicyResult::new(
            if input.repository_protection == Some(false) {
                Decision::Allow
            } else {
                Decision::RequireConfirmation
            },
            if input.repository_protection == Some(false) {
                policy_reason::REPOSITORY_DISABLED
            } else {
                policy_reason::REPOSITORY_PROTECTED
            },
        ));
    }

    // 8) 未登记仓库：回落到全局默认。这是一个显式的用户开关（未登记仓库是否拦截），
    //    不是「无法判断」，因此 Allow 可以据此放行；高风险检查（第 4~5 层）已在其之前拦下。
    Ok(PolicyResult::new(
        input.unregistered_default,
        policy_reason::GLOBAL_DEFAULT,
    ))
}

/// 找到第一条命中指定决策的分支规则。
fn first_matching_rule<'a>(input: &PolicyInput<'a>, decision: Decision) -> Option<&'a BranchRule> {
    input
        .branch_rules
        .iter()
        .find(|rule| rule.decision == decision && refs_match(rule, input.updates))
}

/// 规则是否命中本次 push：任一更新的 `remote_ref` 匹配模式即命中
/// （删除远端 ref 也算，让「禁止删除 refs/heads/main」这类规则可以生效）。
fn refs_match(rule: &BranchRule, updates: &[RefUpdate]) -> bool {
    updates
        .iter()
        .any(|update| glob_matches(&rule.pattern, &update.remote_ref))
}

#[cfg(test)]
mod tests;
