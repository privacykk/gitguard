//! 本地 JSON 配置层：保存应用级设置，以及「哪些仓库启用了推送确认」的登记表。
//!
//! 这一层只做一件事：把结构体安全地写到磁盘、再完整读回来。
//! 它不做策略判断、不弹窗、不执行 Git 命令，也不访问网络；
//! 依赖方向是 `gitguard-config → gitguard-core`。
//!
//! 配置文件位置由 [`config_dir`] 计算：
//! - macOS：`~/Library/Application Support/dev.gitguard.desktop/`
//! - Linux：`$XDG_CONFIG_HOME/gitguard/`（未设置 `XDG_CONFIG_HOME` 时是 `~/.config/gitguard/`）
//! - Windows：`%APPDATA%\gitguard\`
//!
//! 注意：配置缺失或损坏时本层只负责如实返回默认值或错误，
//! 真正的「是否放行 push」由 Rust 策略层决定，界面与本层都不是安全边界。
//!
//! ## 模块划分
//!
//! - `model`：数据模型与 serde 形状（结构体、枚举、默认值）。
//! - `validation`：写盘与加载共用的形状校验，以及邮箱、remote URL 的纯比较口径。
//! - `store`：配置文件路径、读取、原子写入与临时文件清理。
//! - `repository`：仓库登记、分支规则与 remote 快照。
//! - `identity`：提交身份的登记、默认身份与仓库绑定。
//! - `resolution`：生效身份解析与「配置层预期 ↔ Git 实际」的比较。
//!
//! 所有 `pub` 项都从本模块重新导出，crate 的公开路径保持不变。

mod identity;
mod model;
mod repository;
mod resolution;
mod store;
#[cfg(test)]
mod test_support;
mod validation;

/// 配置文件格式版本。只有在结构发生不兼容变化时才递增。
pub const SCHEMA_VERSION: u32 = 1;

pub use identity::{
    add_or_update_identity, find_identity, find_identity_by_email, referencing_repositories,
    remove_identity, set_default_identity, set_identity_status, set_repo_binding,
};
pub use model::{
    AppConfig, BindingMode, BranchRuleConfig, GlobalConfig, HookStatus, IdentityConfig,
    IdentityStatus, RemoteRecord, RepoConfig,
};
pub use repository::{
    add_or_update_repo, find_repo, find_repo_mut, remove_repo, resolve_repository,
    set_branch_rules, set_remote_snapshot, RepositoryMatch,
};
pub use resolution::{check_identity_config, effective_identity, IdentityConfigStatus};
pub use store::{
    config_dir, config_file_path, load_config, load_config_from, save_config, save_config_to,
};
pub use validation::{
    is_valid_email, normalize_email, remote_urls_match, validate_identity, validate_label,
};
