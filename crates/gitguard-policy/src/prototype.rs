//! 原型调试策略：只由 `--policy` 显式指定，不读配置、不发 IPC，不提供任何默认值。

use std::str::FromStr;

use gitguard_core::{Decision, GitGuardError, PolicyResult, RefUpdate, Result};

/// 原型阶段由 `--policy` 显式指定的策略。
///
/// Week 1 没有正式的策略配置与确认服务，因此不提供任何默认值：
/// 不传 `--policy` 就是参数错误，而不是默认放行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrototypePolicy {
    /// 直接放行；仅用于演示与测试。
    Allow,
    /// 直接拒绝。
    Deny,
    /// 需要确认；确认服务未实现，最终仍会被拒绝。
    RequireConfirmation,
    /// 模拟策略故障，用于验证 fail-closed 路径。
    Unavailable,
}

/// 从命令行字符串解析策略；未知取值返回参数错误，绝不回退到 `allow`。
impl FromStr for PrototypePolicy {
    type Err = GitGuardError;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "allow" => Ok(Self::Allow),
            "deny" => Ok(Self::Deny),
            "confirm" => Ok(Self::RequireConfirmation),
            "unavailable" => Ok(Self::Unavailable),
            _ => Err(GitGuardError::InvalidInput(format!(
                "unknown policy '{value}'; expected allow, deny, confirm, or unavailable"
            ))),
        }
    }
}

/// 根据策略与本次 push 的 ref 列表给出判断（仅 `--policy` 调试模式）。
///
/// - 没有任何 ref 视为调用方出错，返回 `InvalidInput`；
/// - `Unavailable` 走错误通道而不是 `Deny`，让 CLI 用不同的退出码区分
///   策略故障与明确拒绝（fail-closed 但不混淆原因）。
///
/// 返回值里的 `reason_code` 是稳定标识，供测试与后续 UI 使用。
pub fn evaluate(policy: PrototypePolicy, updates: &[RefUpdate]) -> Result<PolicyResult> {
    if updates.is_empty() {
        return Err(GitGuardError::InvalidInput(
            "at least one ref update is required".into(),
        ));
    }

    match policy {
        PrototypePolicy::Allow => Ok(PolicyResult::new(Decision::Allow, "explicit_allow")),
        PrototypePolicy::Deny => Ok(PolicyResult::new(Decision::Deny, "explicit_deny")),
        PrototypePolicy::RequireConfirmation => Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            "confirmation_required",
        )),
        PrototypePolicy::Unavailable => Err(GitGuardError::PolicyUnavailable(
            "the prototype policy was explicitly marked unavailable".into(),
        )),
    }
}

#[cfg(test)]
mod tests;
