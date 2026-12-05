//! 单元测试共用的夹具：临时 Git 仓库与调用真实 Git 的小工具。
//!
//! 测试既覆盖纯函数，也会在 `tempfile` 临时仓库里执行真实 Git，
//! 不访问网络、不读取用户全局/系统 Git 配置。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use gitguard_core::RefUpdate;

pub(crate) const ZERO_OID: &str = "0000000000000000000000000000000000000000";
pub(crate) const OID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub(crate) const OID_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// 一套隔离的临时 Git 仓库夹具；`_temp` 只用于保持临时目录存活。
pub(crate) struct TestRepo {
    pub(crate) _temp: TempDir,
    pub(crate) root: PathBuf,
}

impl TestRepo {
    pub(crate) fn new() -> Self {
        let temp = tempfile::tempdir().expect("create temporary test directory");
        let root = temp.path().join("repo");
        fs::create_dir(&root).expect("create repository directory");
        git(&root, &["init", "-b", "main"]);
        git(&root, &["config", "user.name", "GitGuard Test"]);
        git(&root, &["config", "user.email", "gitguard@example.invalid"]);
        Self { _temp: temp, root }
    }

    /// 产生一次提交并返回它的完整 SHA，方便测试里构造 OID。
    pub(crate) fn commit(&self, subject: &str) -> String {
        fs::write(self.root.join("file.txt"), format!("{subject}\n")).expect("write test file");
        git(&self.root, &["add", "file.txt"]);
        git(&self.root, &["commit", "-m", subject]);
        git_stdout(&self.root, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    }

    /// 创建一个空的 bare remote，命名为 `name`，便于测试多个远端。
    pub(crate) fn add_bare_remote(&self, name: &str) -> PathBuf {
        let remote = self._temp.path().join(format!("{name}.git"));
        let remote_path = remote.to_str().expect("UTF-8 remote path");
        git(self._temp.path(), &["init", "--bare", remote_path]);
        git(&self.root, &["remote", "add", name, remote_path]);
        remote
    }

    /// 创建一个空的 bare remote，并命名为 `origin`。
    pub(crate) fn add_bare_origin(&self) -> PathBuf {
        self.add_bare_remote("origin")
    }
}

/// 运行 Git 并返回原始输出；三个环境变量把用户配置与交互提示隔离掉。
fn try_git(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        // 夹具显式清掉 `GIT_DIR`：既隔离用户环境，也让并行用例注入的诱饵值
        // 不影响夹具自己执行的 Git 命令。
        .env_remove("GIT_DIR")
        .output()
        .expect("execute git")
}

/// 运行 Git 并要求成功，失败时输出 stderr 便于定位。
pub(crate) fn git(cwd: &Path, args: &[&str]) {
    let output = try_git(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?} failed:\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// 运行 Git 并要求成功，返回 UTF-8 stdout。
pub(crate) fn git_stdout(cwd: &Path, args: &[&str]) -> String {
    let output = try_git(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?} failed:\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("git stdout should be UTF-8")
}

/// 构造一条指向 `local_ref` 的 ref 更新，远端 OID 用全零表示新建。
pub(crate) fn ref_update(local_ref: &str, local_oid: &str) -> RefUpdate {
    RefUpdate {
        local_ref: local_ref.into(),
        local_oid: local_oid.into(),
        remote_ref: local_ref.into(),
        remote_oid: ZERO_OID.into(),
    }
}
