//! Hook 脚本的生成：版本标记、CLI 调用行结构、路径转义与仓库 id 校验。
//!
//! 脚本正文是安全边界的一部分：任何改动都要同步 [`HOOK_VERSION`]，并让健康检查
//! 能把旧版安装判成 `Outdated`。

use std::path::Path;

use gitguard_core::{GitGuardError, Result};

/// 写入脚本第二行的标识。健康检查靠它判断「这个 Hook 由 GitGuard 管理」。
pub(crate) const HOOK_MARKER: &str = "# GitGuard pre-push hook - do not edit manually";

/// 脚本版本标记的行首前缀；后面紧跟 [`HOOK_VERSION`] 数字。
///
/// 结构或安全语义每次变化都要 `+1`，让健康检查能识别「旧版 GitGuard 安装的 Hook」
/// 并提示升级；只改文案不改行为时不要动它，避免无谓地把 Healthy 判成 Outdated。
pub(crate) const HOOK_VERSION_PREFIX: &str = "# GitGuard hook-version:";

/// 当前 GitGuard 生成的 Hook 脚本版本。
///
/// v2：链式脚本先把 Hook stdin 存进变量再分发给 CLI 与用户 Hook（v1 会让用户 Hook
/// 读到已经耗尽的 stdin）。版本号变化让健康检查把 v1 安装判成 `Outdated` 并提示升级。
pub(crate) const HOOK_VERSION: u32 = 2;

/// 脚本传给 CLI 的仓库 id 参数。
///
/// CLI 靠它把「当前仓库的 Hook」与「配置里的登记记录」对应起来：即使仓库目录被
/// 移动、配置文件被误删，也能看出这条 Hook 原本属于哪次登记，从而拒绝静默放行。
pub(crate) const REPOSITORY_ID_ARG: &str = "--repository-id";

/// GitGuard 调用行的结构特征：单引号路径 + ` hook pre-push ` + 参数名 + 单引号 id。
///
/// 健康检查与卸载都要求脚本里存在这一整段（而不是零散子串），避免注释或说明文字
/// 恰好包含同样单词就被当成「GitGuard 的调用行」。单测保证它包含 [`REPOSITORY_ID_ARG`]。
pub(crate) const CLI_INVOCATION_FRAGMENT: &str = "' hook pre-push --repository-id '";

/// 生成 Hook 脚本。
///
/// `backup` 为 `Some` 时生成链式脚本：先问 GitGuard，GitGuard 以 0 放行后才执行
/// 用户原本的 Hook；GitGuard 拒绝时 `|| exit $?` 立即结束，不会绕到用户 Hook。
///
/// Hook stdin 是 Git 写进来的 ref 行，而 CLI 会把它整个读完；因此链式脚本必须先把
/// stdin 存进变量，再分别喂给 CLI 与用户 Hook，否则用户 Hook 只会读到 EOF。ref 行
/// 是纯 ASCII、不含 NUL，命令替换不会丢内容。
///
/// 脚本里不包含任何「跳过确认」的开关：放行只能来自 CLI 的确认流程。
/// 仓库 id 只用作「这条 Hook 属于哪次登记」的标记，不能改变 CLI 的判定结果。
///
/// 备份路径无法安全地写进 shell（非绝对路径、非 UTF-8、含换行等）时返回错误，
/// 而不是把可疑的字符串写进 Hook 脚本。
pub(crate) fn build_script(
    binary: &str,
    repository_id: &str,
    backup: Option<&Path>,
) -> Result<String> {
    match backup {
        None => Ok(format!(
            "#!/bin/sh\n{HOOK_MARKER}\n{HOOK_VERSION_PREFIX} {HOOK_VERSION}\nexec {binary} hook pre-push {REPOSITORY_ID_ARG} '{repository_id}' \"$@\"\n"
        )),
        Some(backup) => {
            let backup = shell_quote(backup)?;
            Ok(format!(
                "#!/bin/sh\n{HOOK_MARKER}\n{HOOK_VERSION_PREFIX} {HOOK_VERSION}\n\
                 input=$(cat)\n\
                 printf '%s\\n' \"$input\" | {binary} hook pre-push {REPOSITORY_ID_ARG} '{repository_id}' \"$@\" || exit $?\n\
                 printf '%s\\n' \"$input\" | exec {backup} \"$@\"\n"
            ))
        }
    }
}

/// 校验写进脚本的仓库 id。
///
/// 这个值是外部传入的（来自配置），必须是一个真正的 UUID：只放行字符集不够——
/// `----` 这类值能写进脚本，但 CLI 侧 `Uuid::parse_str` 会拒绝，于是「安装成功、
/// 每次推送却恒以退出码 3 失败」。这里用与 CLI 相同的解析器，两端判定保持一致。
pub(crate) fn validate_repository_id(repository_id: &str) -> Result<()> {
    if uuid::Uuid::parse_str(repository_id).is_ok() {
        return Ok(());
    }

    Err(GitGuardError::InvalidInput(
        "repository id must be a UUID before it can be written into a hook".into(),
    ))
}

/// 把路径转成 shell 单引号字面量。
///
/// 单引号字符串里没有转义序列，唯一需要处理的是 `'` 本身：
/// 写成 `'\''`（结束引号 → 转义的引号 → 重新开引号）。
/// 路径必须绝对、是合法 UTF-8，且不含换行或 NUL，否则直接报错而不是生成可疑脚本。
pub(crate) fn shell_quote(path: &Path) -> Result<String> {
    if !path.is_absolute() {
        return Err(GitGuardError::InvalidInput(format!(
            "path {} must be absolute before it can be written into a hook",
            path.display()
        )));
    }

    let text = path.to_str().ok_or_else(|| {
        GitGuardError::InvalidInput(format!("path {} is not valid UTF-8", path.display()))
    })?;

    if text.is_empty() || text.contains('\0') || text.contains('\n') || text.contains('\r') {
        return Err(GitGuardError::InvalidInput(format!(
            "path {} contains characters that cannot be used in a hook script",
            path.display()
        )));
    }

    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

#[cfg(test)]
mod tests;
