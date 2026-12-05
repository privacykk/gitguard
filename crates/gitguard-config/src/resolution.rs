//! 生效身份解析与「配置层预期 ↔ Git 实际」的纯比较。

use crate::identity::find_identity;
use crate::model::{AppConfig, BindingMode, IdentityConfig, IdentityStatus, RepoConfig};
use crate::validation::normalize_email;

/// 解析仓库当前「生效身份」的预期定义。
///
/// 返回 `(身份, 是否因绑定/默认指向而失效)`：
/// - 显式绑定：指向被删除或停用的身份时 `BindingBroken` 方向（第二个返回值为 `true`）；
///   指向正常身份时返回该身份；
/// - 继承模式：有默认身份且启用时返回它；有默认但已停用/悬空时
///   同样按失效报（`true`）；没有默认身份时返回 `None, false`（即「未绑定」）。
pub fn effective_identity<'a>(
    config: &'a AppConfig,
    repo: &'a RepoConfig,
) -> (Option<&'a IdentityConfig>, bool) {
    let target_id = match repo.binding_mode {
        BindingMode::Explicit => repo.bound_identity_id.as_deref(),
        BindingMode::Inherit => config.global.default_identity_id.as_deref(),
    };
    let Some(target_id) = target_id else {
        return (None, false);
    };
    match find_identity(config, target_id) {
        Some(identity) if identity.status == IdentityStatus::Active => (Some(identity), false),
        Some(_) => (None, true),
        None => (None, true),
    }
}

/// 身份配置的形状化状态：只描述「配置层预期与 Git 实际是否对得上」。
///
/// 这是诊断用的派生状态，不进入策略链，也不能被用来推断一次推送能不能放行。
/// 绑定模式（继承 / 显式）由 [`RepoConfig::binding_mode`] 单独展示，
/// 不在这个状态里重复表达。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityConfigStatus {
    /// 没有任何生效身份（继承模式下未设全局默认，或显式绑定被清空）。
    Unbound,
    /// 绑定指向的身份已被删除或停用：禁止静默回落，必须让用户看到。
    BindingBroken,
    /// Git 实际生效的 `user.name` / `user.email` 与配置层预期不一致。
    GitConfigMismatch,
    /// 无法判断（Git 配置读取失败或预期身份缺少可比对的字段）。fail-closed 方向，绝不返回「正常」。
    Indeterminate,
    /// 配置层预期与 Git 实际一致。
    Aligned,
}

impl IdentityConfigStatus {
    /// 稳定的字符串形式：界面与命令只依赖这些字符串，文案可变。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unbound => "unbound",
            Self::BindingBroken => "binding_broken",
            Self::GitConfigMismatch => "git_config_mismatch",
            Self::Indeterminate => "indeterminate",
            Self::Aligned => "aligned",
        }
    }
}

/// 比较配置层的预期身份与 Git 实际生效的 `user.name` / `user.email`。
///
/// `actual` 为 `None` 表示 Git 配置读取失败，归入 [`IdentityConfigStatus::Indeterminate`]；
/// 读成功但 Git 里没有配齐（空字符串）属于「预期与实际不符」，要提醒用户去修，
/// 而不是当成「无法判断」。本函数不执行 Git，读取由调用方（`gitguard-git`）完成。
/// 比较按首尾空白剔除、邮箱大小写不敏感。
pub fn check_identity_config(
    config: &AppConfig,
    repo: &RepoConfig,
    actual: Option<(&str, &str)>,
) -> IdentityConfigStatus {
    let (identity, broken) = effective_identity(config, repo);
    if broken {
        return IdentityConfigStatus::BindingBroken;
    }
    let Some(identity) = identity else {
        return IdentityConfigStatus::Unbound;
    };
    if identity.name.trim().is_empty() || identity.email.trim().is_empty() {
        // 登记记录形状异常（旧数据或被改过的配置）：不猜，按无法判断报。
        return IdentityConfigStatus::Indeterminate;
    }
    let Some((actual_name, actual_email)) = actual else {
        return IdentityConfigStatus::Indeterminate;
    };
    if identity.name.trim() == actual_name.trim()
        && normalize_email(&identity.email) == normalize_email(actual_email)
    {
        IdentityConfigStatus::Aligned
    } else {
        IdentityConfigStatus::GitConfigMismatch
    }
}

#[cfg(test)]
mod tests;
