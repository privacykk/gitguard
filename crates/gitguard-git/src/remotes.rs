use std::path::Path;

use gitguard_core::{GitGuardError, Result};

use crate::run::{run_git, stderr_text};

/// 一个 remote 的名称、推送 URL 与拉取 URL（都是 Git 输出的原始值）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteInfo {
    /// remote 名称，如 `origin`。
    pub name: String,
    /// 推送 URL（`git remote get-url --push`）；与登记快照比较时由调用方做归一化。
    pub url: String,
    /// 拉取 URL（`git remote get-url`）；与推送 URL 相同时为 `None`。
    pub fetch_url: Option<String>,
}

/// 列出仓库配置的所有 remote 及其推送 / 拉取 URL，供桌面端刷新登记快照。
///
/// 不判断策略、不执行 push；`git remote` 失败或输出非 UTF-8 时返回错误。
pub fn list_remotes(repo_path: &Path) -> Result<Vec<RemoteInfo>> {
    let output = run_git(repo_path, &["remote"])
        .map_err(|error| GitGuardError::Internal(format!("could not list remotes: {error}")))?;
    if !output.status.success() {
        return Err(GitGuardError::Internal(format!(
            "could not list remotes: {}",
            stderr_text(&output)
        )));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("git remote output is not valid UTF-8".into()))?;
    let mut remotes = Vec::new();
    for line in stdout.lines() {
        let name = line.trim();
        if name.is_empty() {
            continue;
        }
        if let Some(url) = push_url(repo_path, name)? {
            let fetch = fetch_url(repo_path, name)?;
            remotes.push(RemoteInfo {
                name: name.to_owned(),
                url: url.clone(),
                // 同一地址不必重复记录。
                fetch_url: fetch.filter(|fetch| *fetch != url),
            });
        }
    }
    Ok(remotes)
}

/// 返回指定 remote 的推送 URL；名称不存在（Git 非零退出或输出为空）时返回 `Ok(None)`。
///
/// remote 名是外部输入：拒绝空值、以 `-` 开头、含空白或 NUL 的名称，避免被 Git
/// 当成命令行选项。
pub fn push_url(repo_path: &Path, name: &str) -> Result<Option<String>> {
    remote_url(repo_path, name, true)
}

/// 返回指定 remote 的拉取 URL；语义与 [`push_url`] 一致。
pub fn fetch_url(repo_path: &Path, name: &str) -> Result<Option<String>> {
    remote_url(repo_path, name, false)
}

/// 读取 remote 的 URL；`push` 为 `true` 时取推送地址（`--push`）。
fn remote_url(repo_path: &Path, name: &str, push: bool) -> Result<Option<String>> {
    if name.is_empty()
        || name.starts_with('-')
        || name.contains('\0')
        || name.chars().any(char::is_whitespace)
    {
        return Err(GitGuardError::InvalidInput("remote name is invalid".into()));
    }

    let mut args: Vec<&str> = vec!["remote", "get-url"];
    if push {
        args.push("--push");
    }
    args.push(name);

    let output = run_git(repo_path, &args)
        .map_err(|error| GitGuardError::Internal(format!("could not read remote url: {error}")))?;
    // 非零退出通常意味着这个 remote 名不存在。
    if !output.status.success() {
        return Ok(None);
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("git remote output is not valid UTF-8".into()))?;
    let url = stdout.trim();
    if url.is_empty() {
        Ok(None)
    } else {
        Ok(Some(url.to_owned()))
    }
}

#[cfg(test)]
mod tests;
