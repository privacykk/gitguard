//! 提交身份的登记、默认身份、禁止清单与仓库绑定。

use gitguard_core::{GitGuardError, Result};

use crate::model::{AppConfig, BindingMode, IdentityConfig, IdentityStatus, RepoConfig};
use crate::validation::normalize_email;

/// 新增或更新一条提交身份；按 `identity_id` 命中已有记录。
///
/// 同一邮箱允许属于多个身份（不强绑唯一）；更新时保留原 `created_at`，
/// `updated_at` 由调用方传入（本层不读时间）。
/// 返回最终的记录；调用方修改完其它字段后需要再 [`crate::save_config`] 落盘。
pub fn add_or_update_identity(
    config: &mut AppConfig,
    identity_id: String,
    label: String,
    name: String,
    email: String,
    now_epoch_secs: u64,
) -> &mut IdentityConfig {
    let existing = config
        .identities
        .iter()
        .position(|identity| identity.identity_id == identity_id);

    let index = match existing {
        Some(index) => {
            let identity = &mut config.identities[index];
            identity.label = label;
            identity.name = name;
            identity.email = email;
            identity.updated_at_epoch_secs = now_epoch_secs;
            index
        }
        None => {
            config.identities.push(IdentityConfig {
                identity_id,
                label,
                name,
                email,
                status: IdentityStatus::Active,
                created_at_epoch_secs: now_epoch_secs,
                updated_at_epoch_secs: now_epoch_secs,
            });
            config.identities.len() - 1
        }
    };

    &mut config.identities[index]
}

/// 按 id 查找已登记身份。
pub fn find_identity<'a>(config: &'a AppConfig, identity_id: &str) -> Option<&'a IdentityConfig> {
    config
        .identities
        .iter()
        .find(|identity| identity.identity_id == identity_id)
}

/// 设置（或清空）全局默认提交身份。
///
/// 只接受已登记且处于 [`IdentityStatus::Active`] 的身份；`None` 表示取消默认。
/// 本操作不改写任何仓库的绑定与 Git 配置，只影响继承模式的仓库的生效身份。
pub fn set_default_identity(config: &mut AppConfig, identity_id: Option<&str>) -> Result<()> {
    if let Some(identity_id) = identity_id {
        let identity = find_identity(config, identity_id).ok_or_else(|| {
            GitGuardError::InvalidInput(format!("unknown identity id {identity_id}"))
        })?;
        if identity.status != IdentityStatus::Active {
            return Err(GitGuardError::InvalidInput(format!(
                "identity {identity_id} is disabled and cannot be the default"
            )));
        }
    }
    config.global.default_identity_id = identity_id.map(str::to_string);
    Ok(())
}

/// 启用 / 停用一条提交身份。
///
/// 停用默认身份时拒绝（需先指定新的默认身份或取消默认），
/// 避免继承模式的仓库静默落到一个停用身份上。
pub fn set_identity_status(
    config: &mut AppConfig,
    identity_id: &str,
    status: IdentityStatus,
) -> Result<()> {
    let is_default = config.global.default_identity_id.as_deref() == Some(identity_id);
    if status == IdentityStatus::Disabled && is_default {
        return Err(GitGuardError::InvalidInput(
            "the default identity cannot be disabled; choose a new default first".into(),
        ));
    }
    let identity = config
        .identities
        .iter_mut()
        .find(|identity| identity.identity_id == identity_id)
        .ok_or_else(|| GitGuardError::InvalidInput(format!("unknown identity id {identity_id}")))?;
    identity.status = status;
    Ok(())
}

/// 显式绑定（`BindingMode::Explicit`）引用了该身份的仓库列表。
///
/// 用于编辑 / 删除前展示影响范围；继承模式的仓库不算引用，
/// 因为它们只跟随全局默认身份，不指向具体身份记录。
pub fn referencing_repositories<'a>(
    config: &'a AppConfig,
    identity_id: &str,
) -> Vec<&'a RepoConfig> {
    config
        .repositories
        .iter()
        .filter(|repo| {
            repo.binding_mode == BindingMode::Explicit
                && repo.bound_identity_id.as_deref() == Some(identity_id)
        })
        .collect()
}

/// 删除一条提交身份。
///
/// 规则（对应设计 5.3）：
/// - 被任何仓库显式引用时拒绝，除非给出已登记的 `replacement` 批量换绑；
/// - 是全局默认身份时拒绝，除非 `replacement` 接替默认；传 `None` 且调用方
///   已先行取消默认则正常删除；
/// - 删除时级联清掉指向它的继承模式参考绑定与禁止项，不留悬空引用；
/// - 保护开关、分支规则等其它字段不受影响。
pub fn remove_identity(
    config: &mut AppConfig,
    identity_id: &str,
    replacement: Option<&str>,
) -> Result<()> {
    if !config
        .identities
        .iter()
        .any(|identity| identity.identity_id == identity_id)
    {
        return Err(GitGuardError::InvalidInput(format!(
            "unknown identity id {identity_id}"
        )));
    }
    if let Some(replacement) = replacement {
        if replacement == identity_id {
            return Err(GitGuardError::InvalidInput(
                "replacement identity must differ from the identity being removed".into(),
            ));
        }
        match find_identity(config, replacement) {
            None => {
                return Err(GitGuardError::InvalidInput(format!(
                    "unknown replacement identity id {replacement}"
                )));
            }
            Some(identity) if identity.status != IdentityStatus::Active => {
                return Err(GitGuardError::InvalidInput(format!(
                    "replacement identity {replacement} is disabled and cannot take over bindings"
                )));
            }
            Some(_) => {}
        }
    }

    let referenced = config.repositories.iter().any(|repo| {
        repo.binding_mode == BindingMode::Explicit
            && repo.bound_identity_id.as_deref() == Some(identity_id)
    });
    if referenced && replacement.is_none() {
        return Err(GitGuardError::InvalidInput(format!(
            "identity {identity_id} is still bound by repositories"
        )));
    }
    if config.global.default_identity_id.as_deref() == Some(identity_id) && replacement.is_none() {
        return Err(GitGuardError::InvalidInput(
            "the default identity cannot be removed; choose a new default first".into(),
        ));
    }

    if let Some(replacement) = replacement {
        for repo in &mut config.repositories {
            if repo.bound_identity_id.as_deref() == Some(identity_id) {
                repo.bound_identity_id = Some(replacement.to_string());
            }
        }
        if config.global.default_identity_id.as_deref() == Some(identity_id) {
            config.global.default_identity_id = Some(replacement.to_string());
        }
        for denied in &mut config.global.denied_identity_ids {
            if denied == identity_id {
                *denied = replacement.to_string();
            }
        }
    }

    config
        .identities
        .retain(|identity| identity.identity_id != identity_id);
    for repo in &mut config.repositories {
        if repo.bound_identity_id.as_deref() == Some(identity_id) {
            repo.bound_identity_id = None;
        }
    }
    config
        .global
        .denied_identity_ids
        .retain(|denied| denied != identity_id);
    if config.global.default_identity_id.as_deref() == Some(identity_id) {
        config.global.default_identity_id = None;
    }
    Ok(())
}

/// 按 committer email 查找已登记身份（归一化后精确匹配）。
///
/// 这一条路径只看邮箱，不看 [`IdentityStatus`]：已停用身份仍然会被策略层当成
/// 「已登记」。本轮不改变策略语义，停用只影响展示与新的绑定；测试里固化了这个现状。
pub fn find_identity_by_email<'a>(
    config: &'a AppConfig,
    email: &str,
) -> Option<&'a IdentityConfig> {
    let normalized = normalize_email(email);
    if normalized.is_empty() {
        return None;
    }
    config
        .identities
        .iter()
        .find(|identity| normalize_email(&identity.email) == normalized)
}

/// 为仓库设置身份绑定（模式 + 目标身份）。
///
/// 绑定只影响策略匹配与展示，不构成远端认证，也不修改任何 Git 配置。
/// - [`BindingMode::Explicit`]：`identity_id` 必须是已登记且启用的身份，
///   否则拒绝（避免悬空或停用引用）；
/// - [`BindingMode::Inherit`]：清空显式绑定，回到跟随全局默认。
pub fn set_repo_binding(
    config: &mut AppConfig,
    repository_id: &str,
    mode: BindingMode,
    identity_id: Option<&str>,
) -> Result<()> {
    // 显式绑定的目标身份必须存在且启用；先完成只读校验再写入，避免读写借用冲突。
    let explicit_target: Option<&str> = match mode {
        BindingMode::Explicit => {
            let target = identity_id.ok_or_else(|| {
                GitGuardError::InvalidInput("explicit binding requires an identity id".into())
            })?;
            let identity = find_identity(config, target).ok_or_else(|| {
                GitGuardError::InvalidInput(format!("unknown identity id {target}"))
            })?;
            if identity.status != IdentityStatus::Active {
                return Err(GitGuardError::InvalidInput(format!(
                    "identity {target} is disabled and cannot be bound"
                )));
            }
            Some(target)
        }
        BindingMode::Inherit => None,
    };
    let repo = config
        .repositories
        .iter_mut()
        .find(|repo| repo.repository_id == repository_id)
        .ok_or_else(|| {
            GitGuardError::InvalidInput(format!("unknown repository id {repository_id}"))
        })?;
    match (mode, explicit_target) {
        (BindingMode::Explicit, Some(target)) => {
            repo.binding_mode = BindingMode::Explicit;
            repo.bound_identity_id = Some(target.to_string());
        }
        _ => {
            repo.binding_mode = BindingMode::Inherit;
            repo.bound_identity_id = None;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
