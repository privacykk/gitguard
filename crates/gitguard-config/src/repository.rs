//! 仓库登记、分支规则与 remote 快照。

use gitguard_core::{GitGuardError, Result};

use crate::model::{AppConfig, BranchRuleConfig, RemoteRecord, RepoConfig};
use crate::validation::{validate_branch_pattern, validate_remote_record};

/// 按规范路径查找仓库配置（只读）。
pub fn find_repo<'a>(config: &'a AppConfig, canonical_path: &str) -> Option<&'a RepoConfig> {
    config
        .repositories
        .iter()
        .find(|repo| repo.canonical_path == canonical_path)
}

/// 按规范路径查找仓库配置（可修改），用于更新 Hook 状态等字段。
pub fn find_repo_mut<'a>(
    config: &'a mut AppConfig,
    canonical_path: &str,
) -> Option<&'a mut RepoConfig> {
    config
        .repositories
        .iter_mut()
        .find(|repo| repo.canonical_path == canonical_path)
}

/// 登记或更新一个仓库，并返回它的最新配置。
///
/// - 已登记：只更新 `push_confirmation_enabled`，保留原有 `repository_id`、规则与 Hook 状态；
/// - 未登记：按传入的 `repository_id` 新建一条记录，Hook 状态记为 [`crate::HookStatus::Unknown`]。
///
/// `repository_id` 会同时写进 Hook 脚本，CLI 靠它把 Hook 与这条记录对应起来。
/// 已登记的仓库必须由调用方传入原有 id，否则重写出来的 Hook 会带着一个配置里不存在的
/// id，CLI 会按「记录丢失」处理（仍要求确认，不会静默放行）。
///
/// 调用方修改完返回值后，需要再调用 [`crate::save_config`] 才会落到磁盘。
pub fn add_or_update_repo(
    config: &mut AppConfig,
    canonical_path: String,
    repository_id: String,
    enabled: bool,
) -> &mut RepoConfig {
    let existing = config
        .repositories
        .iter()
        .position(|repo| repo.canonical_path == canonical_path);

    let index = match existing {
        Some(index) => {
            // 已登记过：沿用原记录，避免同一路径出现重复条目。
            config.repositories[index].push_confirmation_enabled = enabled;
            index
        }
        None => {
            config.repositories.push(RepoConfig {
                repository_id,
                canonical_path,
                push_confirmation_enabled: enabled,
                ..RepoConfig::default()
            });
            // 刚 push 进去的元素一定在最后一位。
            config.repositories.len() - 1
        }
    };

    &mut config.repositories[index]
}

/// 按仓库 id 移除登记记录。
///
/// 返回是否真的删掉了一条记录：未知 id 返回 `false`，调用方据此区分
/// 「已移除」与「记录本来就不存在」，不会把两者混成同一个成功。
///
/// 只删除仓库自己的记录（含绑定模式、分支规则与 remote 快照），
/// 不动全局设置与身份登记表。是否已经卸载 Hook 由调用方负责——
/// 本层不执行 Git，也不碰仓库目录里的文件。
///
/// 调用方修改完配置后需要再调用 [`crate::save_config`] 才会落到磁盘。
pub fn remove_repo(config: &mut AppConfig, repository_id: &str) -> bool {
    let before = config.repositories.len();
    config
        .repositories
        .retain(|repo| repo.repository_id != repository_id);
    config.repositories.len() != before
}

/// 按 id / 规范路径解析仓库登记记录的结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RepositoryMatch<'a> {
    /// 命中登记记录（按 id 优先，其次按路径）。
    Found(&'a RepoConfig),
    /// Hook 带了仓库 id，但配置里找不到对应记录：开关不可知，调用方必须按
    /// 「需要确认」处理，不能静默放行。
    RecordMissing,
    /// 不带 id 的旧脚本 / 手动调用，且路径也未登记：回落到全局默认。
    Unregistered,
}

/// 解析当前仓库对应的登记记录。
///
/// 顺序：带 id 先按 id 查（目录改名 / 移动后仍能找到原记录）；
/// 不带 id 时按规范路径查；都查不到才是未登记。
pub fn resolve_repository<'a>(
    config: &'a AppConfig,
    canonical_path: &str,
    repository_id: Option<&str>,
) -> RepositoryMatch<'a> {
    if let Some(repository_id) = repository_id {
        return match config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
        {
            Some(repo) => RepositoryMatch::Found(repo),
            None => RepositoryMatch::RecordMissing,
        };
    }

    match find_repo(config, canonical_path) {
        Some(repo) => RepositoryMatch::Found(repo),
        None => RepositoryMatch::Unregistered,
    }
}

/// 整体替换某个仓库的分支规则。
///
/// 每条规则写入前先校验模式；决策只接受 allow / deny / confirm 三种显式取值（由
/// [`gitguard_core::Decision`] 保证）。本层不判断优先级，那由策略层在读取时结算。
pub fn set_branch_rules(
    config: &mut AppConfig,
    repository_id: &str,
    rules: Vec<BranchRuleConfig>,
) -> Result<()> {
    for rule in &rules {
        validate_branch_pattern(&rule.pattern)?;
    }
    let repo = config
        .repositories
        .iter_mut()
        .find(|repo| repo.repository_id == repository_id)
        .ok_or_else(|| {
            GitGuardError::InvalidInput(format!("unknown repository id {repository_id}"))
        })?;
    repo.branch_rules = rules;
    Ok(())
}

/// 用 `git remote` 的实际列表刷新仓库的 remote 快照。
///
/// 本层不执行 Git：名称与 URL 由调用方（桌面端 / CLI）提供，这里只负责
/// 写入前的基本形状校验（名称非空、无空白与控制字符）并整体替换旧快照。
pub fn set_remote_snapshot(
    config: &mut AppConfig,
    repository_id: &str,
    remotes: Vec<RemoteRecord>,
) -> Result<()> {
    for remote in &remotes {
        validate_remote_record(remote)?;
    }
    let repo = config
        .repositories
        .iter_mut()
        .find(|repo| repo.repository_id == repository_id)
        .ok_or_else(|| {
            GitGuardError::InvalidInput(format!("unknown repository id {repository_id}"))
        })?;
    repo.remotes = remotes;
    Ok(())
}

#[cfg(test)]
mod tests;
