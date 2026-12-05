//! `pre-push` Hook 的安装、卸载与健康检查。
//!
//! 依赖方向是 `gitguard-hook → gitguard-git / gitguard-config → gitguard-core`：
//! 找 Hook 目录需要执行 Git，所以走 `gitguard-git`；Hook 状态类型来自
//! `gitguard-config`。本 crate 不判断「该不该推送」，也不启动任何常驻进程。
//!
//! 安全约定：
//! - 只改写 GitGuard 自己安装的 Hook；用户原本的 Hook 会先备份为
//!   `pre-push.gitguard-backup`，脚本里再链式调用它，绝不直接丢弃。
//! - 脚本里的路径一律用单引号包裹（内部单引号会被转义），不把外部输入拼进 shell；
//!   路径含换行或 NUL 时直接报错，避免截断脚本。
//! - 脚本里没有任何「跳过确认」的开关：每次 push 都会先调用 CLI，CLI 以 0 放行后
//!   才链式执行被备份的原 Hook。
//!
//! 模块划分：
//! - `paths`：Hook 目录解析与文件名常量；
//! - `script`：脚本正文、版本标记、路径转义与仓库 id 校验；
//! - `install`：安装 / 卸载、备份与原子写入；
//! - `health`：只读的结构化健康检查。
//!
//! 公开 API 只有 [`HookPaths`]、[`hook_paths`]、[`install_hook`]、
//! [`uninstall_hook`] 与 [`check_hook_health`]。

mod health;
mod install;
mod paths;
mod script;

#[cfg(test)]
mod test_support;

pub use health::check_hook_health;
pub use install::{install_hook, uninstall_hook};
pub use paths::{hook_paths, HookPaths};
