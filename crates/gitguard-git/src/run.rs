use std::path::Path;
use std::process::{Command, Output};

use gitguard_core::{GitGuardError, Result};

/// 调用 Git 前一律移除的环境变量。
///
/// 这些变量要么把 Git 的仓库解析定向到别处（`GIT_DIR`、`GIT_WORK_TREE`、
/// `GIT_INDEX_FILE`、`GIT_OBJECT_DIRECTORY`、`GIT_ALTERNATE_OBJECT_DIRECTORIES`、
/// `GIT_COMMON_DIR`、`GIT_NAMESPACE`、`GIT_PREFIX`），要么可以注入任意配置
/// （`GIT_CONFIG_PARAMETERS`，以及由 `GIT_CONFIG_COUNT` 索引的
/// `GIT_CONFIG_KEY_<n>` / `GIT_CONFIG_VALUE_<n>`）。GitGuard 只对调用方显式
/// 传入的 `repo_path` 工作，结果不应取决于调用方的环境。
///
/// 注意：`GIT_CONFIG_KEY_<n>` 无法按名字穷举，清掉 `GIT_CONFIG_COUNT` 就足以
/// 让 Git 不再读取它们，因此不再枚举编号变量。
const GIT_ENV_TO_REMOVE: [&str; 10] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
];

/// 构造一个调用 Git 的命令。
///
/// 工作目录由调用方给出的仓库路径决定，环境里与仓库定位 / 配置注入相关的变量
/// 一律移除（见 [`GIT_ENV_TO_REMOVE`]），只保留 `GIT_TERMINAL_PROMPT=0`。
/// 不使用 shell，参数始终以数组传入。
fn git_command(repo_path: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(repo_path)
        .env("GIT_TERMINAL_PROMPT", "0");
    for name in GIT_ENV_TO_REMOVE {
        command.env_remove(name);
    }
    command
}

/// 在 `repo_path` 中执行 git 并返回原始输出。
///
/// 参数以数组形式传入，Git 不经过 shell，因此 ref、路径里的特殊字符不会被解释。
/// `GIT_TERMINAL_PROMPT=0` 让 Git 在需要凭据时立即失败，而不是等待交互输入；
/// 仓库定位相关的环境变量一律清空，避免 Hook / 桌面端的环境把 Git 定向到别的仓库。
pub(crate) fn run_git(repo_path: &Path, args: &[&str]) -> Result<Output> {
    git_command(repo_path)
        .args(args)
        .output()
        .map_err(|error| GitGuardError::Io(format!("failed to execute git: {error}")))
}

/// 取出 Git 的 stderr 作为可读错误信息；stderr 为空时退化为退出状态。
pub(crate) fn stderr_text(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        format!("git exited with {}", output.status)
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests;
