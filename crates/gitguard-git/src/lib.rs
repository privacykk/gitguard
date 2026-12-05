//! Git 操作层：把 GitGuard 需要的 Git 调用集中在一个 crate 里。
//!
//! 依赖方向是 `gitguard-git → gitguard-core`：本 crate 只负责读取仓库信息、
//! 列出待推送的提交、校验 ref 是否变化、判断对象祖先关系（仅用于风险提示），
//! 不做任何策略判断，不执行 push，也不依赖 Tauri、Vue 或数据库。
//!
//! 所有命令都通过 [`std::process::Command`] 的参数数组执行，不经过 shell；
//! 每个命令都设置 `GIT_TERMINAL_PROMPT=0`，避免在无人值守时卡在凭据输入上。

mod history;
mod identity;
mod refs;
mod remotes;
mod repo;
mod run;

#[cfg(test)]
mod test_support;

pub use history::{collect_committer_emails, is_ancestor, list_commits, rewrites_remote_history};
pub use identity::{
    effective_identity, local_identity, restore_local_identity, write_local_identity, ConfigScope,
    EffectiveIdentity, IdentityConfigEntry, LocalIdentity,
};
pub use refs::verify_push_preconditions;
pub use remotes::{fetch_url, list_remotes, push_url, RemoteInfo};
pub use repo::{hooks_path, repo_canonical_path};
