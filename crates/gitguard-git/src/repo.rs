use std::path::{Path, PathBuf};

use gitguard_core::{GitGuardError, Result};

use crate::run::{run_git, stderr_text};

/// 返回 `working_dir` 所在 Git 仓库的根目录（绝对路径）。
///
/// 通过 `git rev-parse --show-toplevel` 解析；`working_dir` 可以是仓库里的任意子目录。
/// 不是 Git 仓库、输出为空或输出不是 UTF-8 时返回 [`GitGuardError::Internal`]，
/// 调用方必须按失败处理，不能猜测一个默认目录继续执行。
pub fn repo_canonical_path(working_dir: &Path) -> Result<PathBuf> {
    let output = run_git(working_dir, &["rev-parse", "--show-toplevel"]).map_err(|error| {
        GitGuardError::Internal(format!("could not resolve repository root: {error}"))
    })?;
    if !output.status.success() {
        return Err(GitGuardError::Internal(format!(
            "could not resolve repository root: {}",
            stderr_text(&output)
        )));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("repository root path is not valid UTF-8".into()))?;
    let path = stdout.trim();
    if path.is_empty() {
        return Err(GitGuardError::Internal(
            "git rev-parse --show-toplevel returned an empty path".into(),
        ));
    }

    Ok(PathBuf::from(path))
}

/// 返回仓库实际使用的 Hook 目录（绝对路径）。
///
/// 通过 `git rev-parse --git-path hooks` 解析，因此会尊重用户设置的 `core.hooksPath`；
/// 拿到相对路径时以 `repo_path` 为基准拼成绝对路径，避免调用方在错误的目录下找 Hook。
/// 命令失败、输出为空或不是 UTF-8 时返回 [`GitGuardError::Internal`]。
pub fn hooks_path(repo_path: &Path) -> Result<PathBuf> {
    let output = run_git(repo_path, &["rev-parse", "--git-path", "hooks"]).map_err(|error| {
        GitGuardError::Internal(format!("could not resolve hooks path: {error}"))
    })?;
    if !output.status.success() {
        return Err(GitGuardError::Internal(format!(
            "could not resolve hooks path: {}",
            stderr_text(&output)
        )));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("hooks path is not valid UTF-8".into()))?;
    let path = stdout.trim();
    if path.is_empty() {
        return Err(GitGuardError::Internal(
            "git rev-parse --git-path hooks returned an empty path".into(),
        ));
    }

    let resolved = PathBuf::from(path);
    // `--git-path` 在部分场景下返回相对路径，必须相对仓库根目录解析。
    if resolved.is_absolute() {
        Ok(resolved)
    } else {
        Ok(repo_path.join(resolved))
    }
}

#[cfg(test)]
mod tests;
