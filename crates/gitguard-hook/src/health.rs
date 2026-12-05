//! Hook 健康检查：只读脚本、只看结构，绝不改写任何内容。

use std::fs;
use std::io;
use std::path::Path;

use gitguard_config::HookStatus;
use gitguard_core::{GitGuardError, Result};

use crate::paths::hook_paths;
use crate::script::{CLI_INVOCATION_FRAGMENT, HOOK_MARKER, HOOK_VERSION, HOOK_VERSION_PREFIX};

/// 检查 Hook 的安装状态。
///
/// 这里只读文件、不改动任何内容。无法解析 Hook 目录或读取失败时返回
/// [`HookStatus::Unknown`]，绝不猜测成「健康」。
///
/// 判定依据是脚本里的整行标记、版本行与调用行：
/// - 文件不存在 → [`HookStatus::Missing`]；
/// - 含标记但调用行被删改 → [`HookStatus::Modified`]（篡改）；
/// - 含标记与合法调用、但缺少版本行或版本落后 → [`HookStatus::Outdated`]（需升级）；
/// - 含标记、合法调用且版本不小于当前 → [`HookStatus::Healthy`]（用户手工追加的行不改变结论）；
/// - 不含标记且存在备份 → [`HookStatus::Modified`]；
/// - 不含标记且没有备份 → [`HookStatus::Conflict`]（用户的其它 Hook 占着位置）。
pub fn check_hook_health(repo_path: &Path) -> HookStatus {
    let Ok(paths) = hook_paths(repo_path) else {
        return HookStatus::Unknown;
    };

    match read_existing_hook(&paths.hook) {
        Ok(Some(content)) if is_gitguard_hook(&content) => {
            if !is_verifiable_gitguard_hook(&content) {
                // 有标记却没有合法的 GitGuard 调用行：内容级校验失败，视为被篡改。
                HookStatus::Modified
            } else {
                match gitguard_hook_version(&content) {
                    Some(version) if version >= HOOK_VERSION => HookStatus::Healthy,
                    // 旧版脚本（无版本行或版本落后）：保持归属识别，但提示需要升级。
                    _ => HookStatus::Outdated,
                }
            }
        }
        Ok(Some(_)) if paths.backup.exists() => HookStatus::Modified,
        Ok(Some(_)) => HookStatus::Conflict,
        Ok(None) => HookStatus::Missing,
        Err(_) => HookStatus::Unknown,
    }
}

/// 读取现有 Hook 的内容。
///
/// 文件不存在返回 `Ok(None)`；其它读取失败（权限、非法 UTF-8 等）返回错误，
/// 让调用方按「无法判断」处理，而不是当作没有 Hook。
pub(crate) fn read_existing_hook(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(GitGuardError::Io(format!(
            "could not read the hook {}: {error}",
            path.display()
        ))),
    }
}

/// 判断脚本是否归 GitGuard：只认整行标记，避免用户注释里恰好包含同样文字。
///
/// 这是「归属」判断（宽松）：用于安装时决定要不要把已有脚本当外来 Hook 备份——
/// 只要标记在，就是我们自己写的，不能当成用户的 Hook 再备份一份。
fn is_gitguard_hook(content: &str) -> bool {
    content.lines().any(|line| line.trim() == HOOK_MARKER)
}

/// 内容级校验：脚本既有整行标记，又真的调用了 GitGuard 的 `pre-push` 入口。
///
/// 用于健康检查、卸载与「安装时是否归我们所有」（严格）：若有人保留标记行却把
/// 调用行删改（篡改），不能继续当成「健康」，也不能当成「GitGuard 自己的文件」随意
/// 重写或删除——它会被当作外来 Hook 备份后链式调用，用户的内容一个字都不丢。
pub(crate) fn is_verifiable_gitguard_hook(content: &str) -> bool {
    is_gitguard_hook(content) && content.lines().any(is_cli_invocation_line)
}

/// 判断单行是否是 GitGuard 的调用行。
///
/// 只看结构、不看零散单词：注释行一律不算（否则 `# hook pre-push --repository-id x`
/// 这种说明文字就能伪造出「有调用」的假象），可执行行里必须出现
/// [`CLI_INVOCATION_FRAGMENT`]（引号路径 + 子命令 + 参数名 + 引号 id）。
pub(crate) fn is_cli_invocation_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.starts_with('#') {
        return false;
    }
    trimmed.contains(CLI_INVOCATION_FRAGMENT)
}

/// 读取脚本里的 GitGuard 版本标记；缺少标记行或数字非法时返回 `None`（视为旧版）。
///
/// 版本行必须紧跟在整行标记之后：前面另加一行「更高版本」的说明文字不会改变结论，
/// 避免被前置的伪造版本行抬成 `Healthy`。
fn gitguard_hook_version(content: &str) -> Option<u32> {
    let mut lines = content.lines();
    while let Some(line) = lines.next() {
        if line.trim() != HOOK_MARKER {
            continue;
        }
        let declared = lines.next()?.trim().strip_prefix(HOOK_VERSION_PREFIX)?;
        return declared.trim().parse::<u32>().ok();
    }
    None
}

#[cfg(test)]
mod tests;
