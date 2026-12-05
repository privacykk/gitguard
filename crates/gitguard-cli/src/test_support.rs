//! 单元测试共用的夹具：构造 argv、跑 [`crate::run`]、建临时 Git 仓库。
//!
//! 只在 `cfg(test)` 下编译；测试本身仍跟着被测单元放在各模块的 `mod tests` 里。
//! 这里只放被多个模块复用的辅助函数，不放断言。

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

use gitguard_config::{AppConfig, RepoConfig};
use uuid::Uuid;

use crate::run;

/// 全零 OID：Git 用它表示「该位置没有对象」。
pub(crate) const ZERO: &str = "0000000000000000000000000000000000000000";
pub(crate) const OID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub(crate) const OID_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

pub(crate) fn args(policy: &str) -> Vec<String> {
    ["gitguard", "hook", "pre-push", "--policy", policy]
        .map(String::from)
        .into()
}

pub(crate) fn ordinary_update() -> String {
    format!("refs/heads/main {OID_A} refs/heads/main {OID_B}\n")
}

pub(crate) fn invoke(policy: &str, input: &str) -> (i32, String) {
    let mut input = Cursor::new(input.as_bytes());
    let mut stderr = Vec::new();
    let code = run(args(policy), &mut input, &mut stderr);
    (
        code,
        String::from_utf8(stderr).expect("stderr should be UTF-8"),
    )
}

/// 运行 Git 并返回原始输出；三个环境变量隔离用户配置与交互提示。
pub(crate) fn try_git(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("execute git")
}

pub(crate) fn git(cwd: &Path, args: &[&str]) {
    let output = try_git(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?} failed:\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// 在临时仓库里提交一次并返回完整 OID。
pub(crate) fn commit(root: &Path, subject: &str) -> String {
    fs::write(root.join("file.txt"), format!("{subject}\n")).expect("write test file");
    git(root, &["add", "file.txt"]);
    git(root, &["commit", "-m", subject]);
    let output = try_git(root, &["rev-parse", "HEAD"]);
    assert!(output.status.success(), "rev-parse HEAD failed");
    String::from_utf8(output.stdout)
        .expect("git stdout should be UTF-8")
        .trim()
        .to_owned()
}

/// 构造一份「仓库显式绑定到某个提交身份」的配置（只内存里，不落盘）。
pub(crate) fn config_bound_to(name: &str, email: &str) -> (AppConfig, RepoConfig) {
    let mut config = AppConfig::default();
    let identity_id = Uuid::new_v4().to_string();
    gitguard_config::add_or_update_identity(
        &mut config,
        identity_id.clone(),
        String::new(),
        name.to_string(),
        email.to_string(),
        1,
    );
    let repository_id = Uuid::new_v4().to_string();
    gitguard_config::add_or_update_repo(
        &mut config,
        "/repos/a".into(),
        repository_id.clone(),
        true,
    );
    gitguard_config::set_repo_binding(
        &mut config,
        &repository_id,
        gitguard_config::BindingMode::Explicit,
        Some(&identity_id),
    )
    .expect("bind");
    let repo = gitguard_config::find_repo(&config, "/repos/a")
        .expect("repo")
        .clone();
    (config, repo)
}

/// 建一个临时仓库，`user.email` 固定为 gitguard@example.invalid。
pub(crate) fn identity_repo(root: &Path) -> PathBuf {
    let work = root.join("repo");
    fs::create_dir(&work).expect("create repository directory");
    git(&work, &["init", "-b", "main"]);
    git(&work, &["config", "user.name", "GitGuard Test"]);
    git(&work, &["config", "user.email", "gitguard@example.invalid"]);
    work
}
