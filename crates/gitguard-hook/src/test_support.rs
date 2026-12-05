//! 测试共用的临时仓库、哨兵 Hook 与假 CLI。
//!
//! 几个模块的 `tests.rs` 共用这些帮手，所以集中在这里；每个条目都只用于测试。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use crate::paths::{hook_paths, HookPaths};
use crate::script::{HOOK_MARKER, REPOSITORY_ID_ARG};

/// 一个临时 Git 仓库；`_temp` 只用于保持临时目录存活。
pub(super) struct TestRepo {
    pub(super) _temp: TempDir,
    pub(super) root: PathBuf,
}

impl TestRepo {
    pub(super) fn new() -> Self {
        let temp = tempfile::tempdir().expect("create temporary test directory");
        let root = temp.path().join("repo");
        fs::create_dir(&root).expect("create repository directory");
        git(&root, &["init", "-b", "main"]);
        Self { _temp: temp, root }
    }

    pub(super) fn paths(&self) -> HookPaths {
        hook_paths(&self.root).expect("resolve hook paths")
    }

    /// 写入一个不属于 GitGuard 的 Hook，模拟用户已有的钩子。
    pub(super) fn write_foreign_hook(&self, body: &str) -> PathBuf {
        let paths = self.paths();
        fs::create_dir_all(&paths.hooks_dir).expect("create hooks directory");
        fs::write(&paths.hook, body).expect("write foreign hook");
        paths.hook
    }
}

/// 运行 Git 并返回输出；隔离用户全局配置与交互提示。
fn try_git(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("execute git")
}

pub(super) fn git(cwd: &Path, args: &[&str]) {
    let output = try_git(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?} failed:\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// 用来验证「用户的 Hook 被链式调用」的哨兵：执行后写一个标记文件。
pub(super) fn sentinel_hook(marker: &Path) -> String {
    format!(
        "#!/bin/sh\n# user hook\necho ran >> '{}'\n",
        marker.display()
    )
}

/// 记录 stdin 的哨兵：真实用户的 Hook 常按 Git 的契约读 stdin 里的 ref 行。
pub(super) fn stdin_capturing_hook(marker: &Path) -> String {
    format!("#!/bin/sh\ncat > '{}'\n", marker.display())
}

pub(super) fn sample_binary() -> PathBuf {
    PathBuf::from("/opt/gitguard/bin/gitguard")
}

/// 写进脚本的仓库 id；形状与配置里的 UUID 一致。
pub(super) fn sample_repository_id() -> &'static str {
    "00000000-0000-4000-8000-000000000000"
}

/// 一个总是以指定退出码结束的假 CLI，用来观察脚本的链式行为。
///
/// 真实 CLI 会把 Hook stdin 整个读完，这里也照做：否则脚本「先读 stdin 再分发」
/// 的问题在测试里根本不会暴露。
pub(super) fn stub_binary(dir: &Path, exit_code: i32) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = dir.join(format!("stub-gitguard-{exit_code}"));
    fs::write(
        &path,
        format!("#!/bin/sh\ncat > /dev/null\nexit {exit_code}\n"),
    )
    .expect("write stub cli");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
        .expect("make stub cli executable");
    path
}

/// 以 `stdin` 为空的方式运行 Hook 脚本，避免本地终端把 `cat` 卡住。
pub(super) fn run_hook_without_stdin(hook: &Path) -> std::process::ExitStatus {
    Command::new("sh")
        .arg(hook)
        .stdin(std::process::Stdio::null())
        .status()
        .expect("run hook")
}

/// 旧版（无版本行）但合法的 GitGuard 脚本：含标记与 CLI 调用行。
pub(super) fn legacy_gitguard_hook() -> String {
    format!(
        "#!/bin/sh\n{HOOK_MARKER}\nexec '{}' hook pre-push {REPOSITORY_ID_ARG} '{}' \"$@\"\n",
        sample_binary().display(),
        sample_repository_id()
    )
}
