//! Hook 目录与文件名常量，以及与某个仓库相关的三个路径。

use std::path::{Path, PathBuf};

use gitguard_core::Result;

/// Hook 文件名（Git 固定叫 `pre-push`）。
pub(crate) const HOOK_FILE_NAME: &str = "pre-push";

/// 备份文件后缀：拼在 Hook 文件名后面，与被备份的 Hook 放在同一目录。
pub(crate) const BACKUP_SUFFIX: &str = ".gitguard-backup";

/// 与某个仓库相关的三个路径，避免调用方自己拼文件名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookPaths {
    /// Hook 目录，已考虑 `core.hooksPath`。
    pub hooks_dir: PathBuf,
    /// `pre-push` Hook 的完整路径。
    pub hook: PathBuf,
    /// 被备份的原始 Hook 路径；文件不存在说明没有需要链式调用的 Hook。
    pub backup: PathBuf,
}

/// 解析仓库的 Hook 路径（目录、Hook 文件、备份文件）。
///
/// 目录存在与否不影响结果；真正写文件时才创建目录。
pub fn hook_paths(repo_path: &Path) -> Result<HookPaths> {
    let hooks_dir = gitguard_git::hooks_path(repo_path)?;
    Ok(HookPaths {
        hook: hooks_dir.join(HOOK_FILE_NAME),
        backup: hooks_dir.join(format!("{HOOK_FILE_NAME}{BACKUP_SUFFIX}")),
        hooks_dir,
    })
}

#[cfg(test)]
mod tests;
