//! 形状校验与纯比较：写盘与加载共用的边界检查，以及邮箱、remote URL 的口径。

use gitguard_core::{GitGuardError, Result};

use crate::model::{AppConfig, RemoteRecord};

/// 确认超时的允许范围（秒），与桌面端 `MIN_TIMEOUT_SECONDS` / `MAX_TIMEOUT_SECONDS` 对齐。
///
/// 写配置时就拒绝越界值：超时为 0 会让 Hook 立刻放弃确认，过大的值会让推送一直等下去。
const MIN_CONFIRMATION_TIMEOUT_SECONDS: u64 = 1;
const MAX_CONFIRMATION_TIMEOUT_SECONDS: u64 = 3600;

/// 分支模式允许的最大通配符数量（`*` 与 `?` 各算一个）。
///
/// 与 `gitguard_policy::MAX_BRANCH_PATTERN_WILDCARDS` 使用同名常量与同样的错误文案，
/// 两处必须同步（gitguard-config 不依赖 gitguard-policy，只能各留一份）。
pub(crate) const MAX_BRANCH_PATTERN_WILDCARDS: usize = 64;

/// 邮箱归一化：去首尾空白并转小写；用于身份登记与 committer email 匹配。
pub fn normalize_email(email: &str) -> String {
    email.trim().to_ascii_lowercase()
}

/// 校验展示名：可空；非空时长度受限、无控制字符。
///
/// 长度按字符（Unicode 标量值）计算，与错误文案里的 "120 characters" 一致：
/// 按字节限长会让中文标签只能写 40 字。
pub fn validate_label(label: &str) -> Result<()> {
    if label.chars().count() > 120 || label.chars().any(char::is_control) {
        return Err(GitGuardError::InvalidInput(
            "identity label must be at most 120 characters without control characters".into(),
        ));
    }
    Ok(())
}

/// 判断邮箱形状是否合法；先归一化再做形状检查，不验证邮箱真实存在。
///
/// 这是 `user.email` 的**唯一**形状口径：登记侧的 [`validate_identity`] 与
/// CLI 侧的提交身份判定都复用它，避免「登记的邮箱很严、读到的邮箱很松」
/// 让一条形状非法的提交绕过 fail-closed 档位。
pub fn is_valid_email(email: &str) -> bool {
    let email = normalize_email(email);
    !email.is_empty()
        && email.len() <= 254
        && !email.chars().any(|c| c.is_control() || c.is_whitespace())
        && email.contains('@')
        && !email.starts_with('@')
        && !email.ends_with('@')
}

/// 校验提交身份字段；只做形状检查，不验证邮箱真实存在。
pub fn validate_identity(name: &str, email: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.len() > 120 || name.chars().any(char::is_control) {
        return Err(GitGuardError::InvalidInput(
            "identity name must be 1-120 characters without control characters".into(),
        ));
    }
    if !is_valid_email(email) {
        return Err(GitGuardError::InvalidInput(
            "identity email is not a plausible user.email value".into(),
        ));
    }
    Ok(())
}

/// 校验分支规则模式：非空、长度受限、通配符数量受限、无空白 / 控制字符 / 花括号 / 反斜杠。
///
/// 这是写入边界的形状校验，字符集与策略层 `gitguard_policy::validate_branch_pattern`
/// 保持一致（两处都有回归测试兜住漂移）。
pub(crate) fn validate_branch_pattern(pattern: &str) -> Result<()> {
    if pattern.is_empty() || pattern.len() > 200 {
        return Err(GitGuardError::InvalidInput(
            "branch pattern must be non-empty and at most 200 bytes".into(),
        ));
    }
    if pattern
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '{' | '}' | '\\'))
    {
        return Err(GitGuardError::InvalidInput(
            "branch pattern contains forbidden characters".into(),
        ));
    }
    if pattern.chars().filter(|c| matches!(c, '*' | '?')).count() > MAX_BRANCH_PATTERN_WILDCARDS {
        return Err(GitGuardError::InvalidInput(format!(
            "branch pattern may contain at most {MAX_BRANCH_PATTERN_WILDCARDS} wildcard characters"
        )));
    }
    Ok(())
}

/// 校验一条 remote 快照的形状：名称非空、无空白 / 控制字符，URL 长度受限。
pub(crate) fn validate_remote_record(remote: &RemoteRecord) -> Result<()> {
    if remote.name.is_empty()
        || remote.name.len() > 120
        || remote
            .name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(GitGuardError::InvalidInput(format!(
            "remote name '{}' is not usable",
            byte_length_hint(&remote.name)
        )));
    }
    if remote.url.len() > 2048 || remote.url.chars().any(char::is_control) {
        return Err(GitGuardError::InvalidInput(
            "remote url is too long or contains control characters".into(),
        ));
    }
    if let Some(fetch_url) = &remote.fetch_url {
        if fetch_url.len() > 2048 || fetch_url.chars().any(char::is_control) {
            return Err(GitGuardError::InvalidInput(
                "remote fetch url is too long or contains control characters".into(),
            ));
        }
    }
    Ok(())
}

/// 错误信息里不直接回显外部输入，只给长度提示。
fn byte_length_hint(value: &str) -> String {
    format!("<{} bytes>", value.len())
}

/// 比较两个 remote URL 是否指向同一地址：忽略首尾空白、末尾 `/` 与 `.git` 后缀，
/// 并对 **scheme 与 host** 做大小写归一（DNS 名与 scheme 本身不区分大小写）。
///
/// path（含仓库名）与 userinfo（凭据里的用户名）**保持大小写敏感**：
/// 区分大小写的服务端能把 `Team/Repo` 与 `team/repo` 判成「改了地址」，
/// 这是 fail-closed 方向；反过来把它们小写归一会让真实变更被当成一致。
pub fn remote_urls_match(left: &str, right: &str) -> bool {
    fn normalize(url: &str) -> String {
        let value = url.trim().trim_end_matches('/');
        let mut out = match value.find("://") {
            Some(index) => {
                let (scheme, rest) = value.split_at(index);
                let rest = &rest[3..];
                let authority_end = rest.find('/').unwrap_or(rest.len());
                let (authority, tail) = rest.split_at(authority_end);
                let host_start = authority.rfind('@').map(|at| at + 1).unwrap_or(0);
                let (userinfo, host) = authority.split_at(host_start);
                let mut built = scheme.to_ascii_lowercase();
                built.push_str("://");
                built.push_str(userinfo);
                built.push_str(&host.to_ascii_lowercase());
                built.push_str(tail);
                built
            }
            // 没有 `://`：scp 形式 `user@host:path` 只归一 host；其余（本地路径）原样比较。
            None => match scp_like_host_end(value) {
                Some((host_start, host_end)) => {
                    let (head, rest) = value.split_at(host_start);
                    let (host, tail) = rest.split_at(host_end - host_start);
                    let mut built = head.to_string();
                    built.push_str(&host.to_ascii_lowercase());
                    built.push_str(tail);
                    built
                }
                None => value.to_string(),
            },
        };
        if out.ends_with(".git") {
            out.truncate(out.len() - 4);
        }
        out
    }

    /// 找出 scp 形式里 host 的范围（`user@` 之后、`:` 之前）；不是这种形式时返回 `None`。
    fn scp_like_host_end(url: &str) -> Option<(usize, usize)> {
        let at = url.find('@')?;
        let colon = url[at..].find(':')?;
        let host_start = at + 1;
        let host_end = at + colon;
        // host 里不能带 `/`（否则是本地路径里的 `@`），也不能为空。
        if host_start >= host_end || url[host_start..host_end].contains('/') {
            return None;
        }
        Some((host_start, host_end))
    }

    !left.trim().is_empty() && !right.trim().is_empty() && normalize(left) == normalize(right)
}

/// 整体校验配置的形状：写入与加载共用，错误信息定位到具体字段。
///
/// 加载时也走这一份校验，手工编辑出的非法配置（例如超限的通配符模式）在读入时
/// 就如实报错，而不是直达策略层；合法配置的加载结果不受影响。
pub(crate) fn validate_config(config: &AppConfig) -> Result<()> {
    validate_confirmation_timeout(config.global.confirmation_timeout_seconds)
        .map_err(|error| config_field_error("global.confirmation_timeout_seconds", error))?;

    for (repo_index, repo) in config.repositories.iter().enumerate() {
        for (rule_index, rule) in repo.branch_rules.iter().enumerate() {
            validate_branch_pattern(&rule.pattern).map_err(|error| {
                config_field_error(
                    &format!("repositories[{repo_index}].branch_rules[{rule_index}].pattern"),
                    error,
                )
            })?;
        }
        for (remote_index, remote) in repo.remotes.iter().enumerate() {
            validate_remote_record(remote).map_err(|error| {
                config_field_error(
                    &format!("repositories[{repo_index}].remotes[{remote_index}]"),
                    error,
                )
            })?;
        }
    }

    for (identity_index, identity) in config.identities.iter().enumerate() {
        validate_label(&identity.label).map_err(|error| {
            config_field_error(&format!("identities[{identity_index}].label"), error)
        })?;
        validate_identity(&identity.name, &identity.email)
            .map_err(|error| config_field_error(&format!("identities[{identity_index}]"), error))?;
    }

    Ok(())
}

/// 给形状校验错误补上字段路径，方便用户与诊断直接定位到具体配置项。
fn config_field_error(field: &str, error: GitGuardError) -> GitGuardError {
    match error {
        GitGuardError::InvalidInput(message) => {
            GitGuardError::InvalidInput(format!("config field {field}: {message}"))
        }
        other => other,
    }
}

/// 确认超时必须落在允许范围内，否则 Hook 会立刻放弃确认或一直等待。
fn validate_confirmation_timeout(seconds: u64) -> Result<()> {
    if !(MIN_CONFIRMATION_TIMEOUT_SECONDS..=MAX_CONFIRMATION_TIMEOUT_SECONDS).contains(&seconds) {
        return Err(GitGuardError::InvalidInput(format!(
            "confirmation timeout must be between {MIN_CONFIRMATION_TIMEOUT_SECONDS} and {MAX_CONFIRMATION_TIMEOUT_SECONDS} seconds"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
