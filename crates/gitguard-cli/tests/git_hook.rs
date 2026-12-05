//! `pre-push` Hook 的真实 Git 集成测试（仅 Unix）。
//!
//! 每个测试都在 `tempfile` 临时目录里创建「工作仓库 + 本地 bare remote」，
//! 安装只属于该临时仓库的 Hook，然后真实执行 `git push`。
//! 不访问网络、不读取用户全局/系统 Git 配置，也不碰日常仓库；
//! 断言「被拒绝」时同时确认远端 ref 未变化，而不只看退出码。
#![cfg(unix)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use gitguard_core::{ConfirmationDecision, PushConfirmationRequest, PushConfirmationResponse};
use gitguard_ipc::{IpcHandler, IpcServer};
use tempfile::TempDir;

/// 测试配置里固定的仓库 id。
///
/// 桌面端写出的 Hook 会把自己的仓库 id 传给 CLI，CLI 靠它把 Hook 与配置记录对上。
const REGISTERED_REPOSITORY_ID: &str = "00000000-0000-4000-8000-000000000000";

/// 测试配置里固定的提交身份 id（只用于身份配置警告的回归用例）。
const BOUND_IDENTITY_ID: &str = "00000000-0000-4000-8000-000000000001";

/// 一套隔离的 Git 测试环境：临时目录持有者 + 工作仓库 + 本地 bare remote。
///
/// `_temp` 只用于保持临时目录存活；字段名前缀下划线表示「不直接读取」。
struct GitFixture {
    _temp: TempDir,
    work: PathBuf,
    remote: PathBuf,
}

impl GitFixture {
    /// 初始化工作仓库：创建 bare remote、首次提交，并把 remote 命名为 `origin`。
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("create temporary test directory");
        let work = temp.path().join("work");
        let remote = temp.path().join("remote.git");
        fs::create_dir(&work).expect("create work repository directory");
        git(
            &work,
            &[
                "init",
                "--bare",
                remote.to_str().expect("UTF-8 remote path"),
            ],
        );
        git(&work, &["init", "-b", "main"]);
        git(&work, &["config", "user.name", "GitGuard Test"]);
        git(&work, &["config", "user.email", "gitguard@example.invalid"]);
        git(
            &work,
            &[
                "remote",
                "add",
                "origin",
                remote.to_str().expect("UTF-8 path"),
            ],
        );
        fs::write(work.join("README.md"), "temporary test repository\n").expect("write test file");
        git(&work, &["add", "README.md"]);
        git(&work, &["commit", "-m", "initial commit"]);
        Self {
            _temp: temp,
            work,
            remote,
        }
    }

    /// 在临时仓库里安装 Hook，把 Git 传入的参数原样转交给被测 CLI。
    ///
    /// `env!("CARGO_BIN_EXE_gitguard")` 由 Cargo 在测试时注入，指向刚构建的二进制。
    fn install_policy(&self, policy: &str) {
        // Hook 是 shell 脚本，路径必须先转义再拼进脚本。
        let binary = shell_quote(Path::new(env!("CARGO_BIN_EXE_gitguard")));
        self.install_hook(&format!(
            "#!/bin/sh\nexec {binary} hook pre-push --policy {policy} \"$@\"\n"
        ));
    }

    /// 写入 Hook 脚本并加可执行权限（0755），否则 Git 会忽略它。
    fn install_hook(&self, script: &str) {
        let hook = self.work.join(".git/hooks/pre-push");
        fs::write(&hook, script).expect("install hook in temporary repository");
        let mut permissions = fs::metadata(&hook)
            .expect("read hook metadata")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&hook, permissions).expect("make temporary hook executable");
    }

    /// 在工作仓库产生一次新提交，用来制造「有待推送内容」的场景。
    fn commit_change(&self, contents: &str) {
        fs::write(self.work.join("README.md"), contents).expect("change test file");
        git(&self.work, &["add", "README.md"]);
        git(&self.work, &["commit", "-m", "test change"]);
    }

    /// 同 [`Self::commit_change`]，但只这一次提交指定 committer 邮箱。
    ///
    /// 走 `GIT_COMMITTER_EMAIL`，不改仓库配置，因此可以造出「形状非法的 committer
    /// 邮箱」这种 Git 本身接受、但 GitGuard 无法当成已登记身份的提交。
    fn commit_change_with_committer(&self, contents: &str, committer_email: &str) {
        fs::write(self.work.join("README.md"), contents).expect("change test file");
        git(&self.work, &["add", "README.md"]);
        let output = Command::new("git")
            .args(["commit", "-m", "test change"])
            .current_dir(&self.work)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_COMMITTER_EMAIL", committer_email)
            .output()
            .expect("commit with an explicit committer email");
        assert!(
            output.status.success(),
            "git commit failed:\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn push(&self, args: &[&str]) -> Output {
        try_git(&self.work, args)
    }

    /// 读取远端 ref 当前指向的 OID，用于断言推送是否真的生效。
    fn remote_oid(&self, reference: &str) -> Vec<u8> {
        git(&self.remote, &["rev-parse", reference]).stdout
    }

    /// 先放行推一次建立基线，再切换到指定策略重推并断言：
    /// push 失败，且远端 ref 与基线完全一致（证明不是「推送成功后再报错」）。
    fn assert_push_blocked_without_ref_change(&self, policy: &str) {
        // 基线：先用 allow 把远端推进到已知状态。
        self.install_policy("allow");
        assert!(self.push(&["push", "origin", "main"]).status.success());
        let before = self.remote_oid("refs/heads/main");
        self.commit_change(&format!("blocked by {policy}\n"));
        self.install_policy(policy);
        let output = self.push(&["push", "origin", "main"]);
        assert!(
            !output.status.success(),
            "{policy} push unexpectedly succeeded"
        );
        assert_eq!(self.remote_oid("refs/heads/main"), before);
    }

    /// 返回一个隔离的 HOME，让被测进程把配置写到临时目录而不是用户真实目录。
    fn isolated_home(&self) -> PathBuf {
        let home = self._temp.path().join("home");
        fs::create_dir_all(&home).expect("create isolated home directory");
        home
    }

    /// 与 `gitguard-config` 相同的目录规则：macOS 用 Application Support，
    /// 其余 Unix 用配置目录（受 XDG_CONFIG_HOME 控制）。
    fn config_dir(&self, home: &Path) -> PathBuf {
        if cfg!(target_os = "macos") {
            home.join("Library/Application Support/dev.gitguard.desktop")
        } else {
            home.join(".config/gitguard")
        }
    }

    /// 审计文件与被测进程使用同一目录。
    fn audit_path(&self, home: &Path) -> PathBuf {
        self.config_dir(home).join("audit.jsonl")
    }

    /// 读取隔离 HOME 下写出的审计事件；坏行直接跳过。
    fn audit_events(&self, home: &Path) -> Vec<serde_json::Value> {
        let text = fs::read_to_string(self.audit_path(home)).unwrap_or_default();
        text.lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// 在隔离的 HOME 下写入 GitGuard 配置，决定这个仓库是否启用推送确认。
    fn write_config(&self, home: &Path, enabled: bool) {
        self.write_config_with_id(home, REGISTERED_REPOSITORY_ID, enabled);
    }

    /// 同 [`Self::write_config`]，但允许指定登记记录里的仓库 id。
    fn write_config_with_id(&self, home: &Path, repository_id: &str, enabled: bool) {
        let canonical = self
            .work
            .canonicalize()
            .expect("canonicalize work repository");
        let config_dir = self.config_dir(home);
        fs::create_dir_all(&config_dir).expect("create config directory");

        let config = serde_json::json!({
            "schema_version": 1,
            "global": {
                "require_confirmation_for_unregistered_repositories": true,
                "confirmation_timeout_seconds": 180
            },
            "repositories": [{
                "repository_id": repository_id,
                "canonical_path": canonical.to_str().expect("UTF-8 canonical path"),
                "push_confirmation_enabled": enabled,
                "hook_status": "Unknown"
            }]
        });
        fs::write(
            config_dir.join("config.json"),
            serde_json::to_vec_pretty(&config).expect("serialize test config"),
        )
        .expect("write test config");
    }

    /// 写入一条带 remote 快照的记录（名称 + 登记的 push URL），用于验证
    /// `pushurl` / URL rewrite 这些 Git 边界；`enabled` 控制该仓库的推送保护开关。
    fn write_config_with_snapshot(
        &self,
        home: &Path,
        remote_name: &str,
        snapshot_url: &str,
        enabled: bool,
    ) {
        let canonical = self
            .work
            .canonicalize()
            .expect("canonicalize work repository");
        let config_dir = self.config_dir(home);
        fs::create_dir_all(&config_dir).expect("create config directory");

        let config = serde_json::json!({
            "schema_version": 1,
            "global": {
                "require_confirmation_for_unregistered_repositories": true,
                "confirmation_timeout_seconds": 180
            },
            "repositories": [{
                "repository_id": REGISTERED_REPOSITORY_ID,
                "canonical_path": canonical.to_str().expect("UTF-8 canonical path"),
                "push_confirmation_enabled": enabled,
                "hook_status": "Unknown",
                "remotes": [{ "name": remote_name, "url": snapshot_url }]
            }]
        });
        fs::write(
            config_dir.join("config.json"),
            serde_json::to_vec_pretty(&config).expect("serialize test config"),
        )
        .expect("write test config");
    }

    /// 写入一条「仓库显式绑定到某个提交身份」的配置。
    ///
    /// 绑定邮箱与仓库本地 `user.email`（gitguard@example.invalid）是否一致，
    /// 决定 CLI 是否输出身份配置警告行；`enabled` 是该仓库的推送保护开关。
    fn write_config_with_bound_identity(&self, home: &Path, enabled: bool, bound_email: &str) {
        let canonical = self
            .work
            .canonicalize()
            .expect("canonicalize work repository");
        let config_dir = self.config_dir(home);
        fs::create_dir_all(&config_dir).expect("create config directory");

        let config = serde_json::json!({
            "schema_version": 1,
            "global": {
                "require_confirmation_for_unregistered_repositories": true,
                "confirmation_timeout_seconds": 180
            },
            "identities": [{
                "identity_id": BOUND_IDENTITY_ID,
                "label": "",
                "name": "GitGuard Bound",
                "email": bound_email,
                "status": "Active"
            }],
            "repositories": [{
                "repository_id": REGISTERED_REPOSITORY_ID,
                "canonical_path": canonical.to_str().expect("UTF-8 canonical path"),
                "push_confirmation_enabled": enabled,
                "hook_status": "Unknown",
                "binding_mode": "Explicit",
                "bound_identity_id": BOUND_IDENTITY_ID
            }]
        });
        fs::write(
            config_dir.join("config.json"),
            serde_json::to_vec_pretty(&config).expect("serialize test config"),
        )
        .expect("write test config");
    }

    /// 返回隔离 HOME 下与被测进程一致的 IPC socket 路径。
    ///
    /// `dirs::config_dir()` 在 macOS 用 `~/Library/Application Support`，
    /// 其余 Unix 用 `$XDG_CONFIG_HOME`（`run_cli` 已把它指向临时目录）。
    fn socket_path(&self, home: &Path) -> PathBuf {
        let config_dir = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else {
            home.join(".config")
        };
        config_dir
            .join("dev.gitguard.desktop")
            .join("ipc")
            .join("gitguard.sock")
    }

    /// 安装不带 `--policy` 的真实模式 Hook（Git 会额外追加 remote 参数）。
    ///
    /// 与桌面端写出的脚本一致：带上仓库 id，CLI 因此能判断这条 Hook 属于哪次登记。
    fn install_real_hook(&self) {
        self.install_real_hook_with_id(REGISTERED_REPOSITORY_ID);
    }

    /// 同 [`Self::install_real_hook`]，但指定脚本携带的仓库 id。
    fn install_real_hook_with_id(&self, repository_id: &str) {
        let binary = shell_quote(Path::new(env!("CARGO_BIN_EXE_gitguard")));
        self.install_hook(&format!(
            "#!/bin/sh\nexec {binary} hook pre-push --repository-id {repository_id} \"$@\"\n"
        ));
    }

    /// 安装升级前写出的旧版 Hook：不带仓库 id，只能按路径匹配配置。
    fn install_legacy_real_hook(&self) {
        let binary = shell_quote(Path::new(env!("CARGO_BIN_EXE_gitguard")));
        self.install_hook(&format!("#!/bin/sh\nexec {binary} hook pre-push \"$@\"\n"));
    }

    /// 在隔离的 HOME 下执行 Git；Hook 及其子进程会继承这些变量。
    fn push_with_home(&self, home: &Path, args: &[&str]) -> Output {
        self.push_with_env(home, args, &[])
    }

    /// 同 [`Self::push_with_home`]，额外向 Git 及其 Hook 注入环境变量。
    fn push_with_env(&self, home: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
        let mut command = Command::new("git");
        command
            .args(args)
            .current_dir(&self.work)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0");
        for (key, value) in envs {
            command.env(key, value);
        }
        command.output().expect("execute git")
    }

    /// 直接运行 gitguard 二进制，并向它提供 Hook stdin。
    fn run_cli(&self, home: &Path, args: &[&str], stdin: &str, envs: &[(&str, &str)]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_gitguard"));
        command
            .args(args)
            .current_dir(&self.work)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            // CLI 会派生 git 子进程，隔离变量必须随它一起继承（AGENTS.md §7）。
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0");
        for (key, value) in envs {
            command.env(key, value);
        }

        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn gitguard binary");

        child
            .stdin
            .take()
            .expect("child stdin should be piped")
            .write_all(stdin.as_bytes())
            .expect("write hook stdin");
        child.wait_with_output().expect("wait for gitguard")
    }
}

/// 把路径包成单引号字符串，并转义内部单引号，避免拼出可被注入的脚本。
fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// 运行 Git 并要求成功；失败时把 stdout/stderr 一并输出，便于定位。
fn git(cwd: &Path, args: &[&str]) -> Output {
    let output = try_git(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// 运行 Git 并返回原始输出。
///
/// 三个环境变量把用户全局/系统配置与交互提示隔离掉，
/// 保证测试结果只依赖临时仓库本身。
fn try_git(cwd: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("execute git")
}

#[test]
fn allow_policy_completes_a_real_push() {
    // allow 时 push 应成功，且远端 ref 与本地指向同一个 OID。
    let fixture = GitFixture::new();
    fixture.install_policy("allow");
    let output = fixture.push(&["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "allow push failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );
}

#[test]
fn deny_policy_blocks_push_and_preserves_remote_ref() {
    // 明确拒绝：push 必须失败，且远端 ref 保持原样。
    GitFixture::new().assert_push_blocked_without_ref_change("deny");
}

#[test]
fn confirmation_without_a_service_blocks_push_and_preserves_remote_ref() {
    // 原型模式只输出策略判断，没有任何人可以回答确认，因此必然 fail-closed。
    GitFixture::new().assert_push_blocked_without_ref_change("confirm");
}

#[test]
fn unavailable_policy_blocks_push_and_preserves_remote_ref() {
    // 策略故障时必须 fail-closed，不能静默放行。
    GitFixture::new().assert_push_blocked_without_ref_change("unavailable");
}

#[test]
fn multiple_refs_are_all_pushed() {
    // 一次 push 多个 ref，每个远端 ref 都要与本地一致。
    let fixture = GitFixture::new();
    git(&fixture.work, &["branch", "feature"]);
    fixture.install_policy("allow");
    let output = fixture.push(&["push", "origin", "main", "feature"]);
    assert!(
        output.status.success(),
        "multi-ref push failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for reference in ["refs/heads/main", "refs/heads/feature"] {
        assert_eq!(
            fixture.remote_oid(reference),
            git(&fixture.work, &["rev-parse", reference]).stdout
        );
    }
}

#[test]
fn branch_creation_and_deletion_work_with_real_git() {
    // `:topic` 是 Git 删除远端分支的写法；新建与删除两种形态都要能通过 Hook。
    let fixture = GitFixture::new();
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    git(&fixture.work, &["branch", "topic"]);
    assert!(fixture.push(&["push", "origin", "topic"]).status.success());
    fixture.remote_oid("refs/heads/topic");
    assert!(fixture.push(&["push", "origin", ":topic"]).status.success());
    assert!(!try_git(
        &fixture.remote,
        &["show-ref", "--verify", "refs/heads/topic"]
    )
    .status
    .success());
}

#[test]
fn missing_cli_blocks_push_and_preserves_remote_ref() {
    // Hook 指向不存在的二进制时，Git 因 Hook 非零退出而阻断 push。
    let fixture = GitFixture::new();
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let before = fixture.remote_oid("refs/heads/main");
    fixture.commit_change("missing CLI must fail closed\n");
    let missing = shell_quote(&fixture.work.join("does-not-exist/gitguard"));
    fixture.install_hook(&format!(
        "#!/bin/sh\nexec {missing} hook pre-push --policy allow \"$@\"\n"
    ));
    assert!(!fixture.push(&["push", "origin", "main"]).status.success());
    assert_eq!(fixture.remote_oid("refs/heads/main"), before);
}

#[test]
fn hook_execution_failure_blocks_push_and_preserves_remote_ref() {
    // Hook 自身退出 42（未明确放行）也必须阻断 push。
    let fixture = GitFixture::new();
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let before = fixture.remote_oid("refs/heads/main");
    fixture.commit_change("failed hook must fail closed\n");
    fixture.install_hook("#!/bin/sh\nexit 42\n");
    assert!(!fixture.push(&["push", "origin", "main"]).status.success());
    assert_eq!(fixture.remote_oid("refs/heads/main"), before);
}

#[test]
fn real_mode_exits_with_ipc_error_when_no_desktop_app_is_running() {
    // 配置要求确认，但隔离的 HOME 里没有 socket：必须以 IPC 错误（7）退出。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    // 保护是逐仓库显式开启的；这里显式写入一条启用保护的记录。
    fixture.write_config(&home, true);
    let local = git(&fixture.work, &["rev-parse", "HEAD"]).stdout;
    let local = String::from_utf8(local)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    let stdin = format!(
        "refs/heads/main {local} refs/heads/main {}\n",
        "0".repeat(40)
    );

    let output = fixture.run_cli(
        &home,
        &["hook", "pre-push", "origin", "file:///tmp/remote.git"],
        &stdin,
        &[],
    );

    assert_eq!(
        output.status.code(),
        Some(7),
        "桌面端未运行时应固定退出码 7，实际: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("IPC error"));
}

#[test]
fn real_mode_writes_redacted_audit_events_when_ipc_fails() {
    // 请求创建与最终失败都要落盘；remote URL 里的凭据不得进入审计文件。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    let local = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    let stdin = format!(
        "refs/heads/main {local} refs/heads/main {}\n",
        "0".repeat(40)
    );

    let output = fixture.run_cli(
        &home,
        &[
            "hook",
            "pre-push",
            "--repository-id",
            REGISTERED_REPOSITORY_ID,
            "origin",
            "https://user:super-secret@example.com/team/repo.git",
        ],
        &stdin,
        &[],
    );
    assert_eq!(
        output.status.code(),
        Some(7),
        "IPC 失败仍应固定退出码 7: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let events = fixture.audit_events(&home);
    assert_eq!(events.len(), 2, "应记录请求创建与失败两条事件: {events:?}");
    assert_eq!(events[0]["event"], "request_created");
    assert_eq!(events[0]["result"], "pending");
    assert_eq!(events[0]["channel"], "desktop");
    assert_eq!(events[0]["reason_code"], "confirmation_required");
    assert_eq!(events[0]["repository_id"], REGISTERED_REPOSITORY_ID);
    assert_eq!(events[1]["event"], "failure");
    assert_eq!(events[1]["result"], "rejected");
    assert_eq!(events[1]["reason_code"], "ipc_unavailable");
    assert_eq!(
        events[0]["remote_url"],
        "https://***@example.com/team/repo.git"
    );

    let raw = fs::read_to_string(fixture.audit_path(&home)).expect("read audit log");
    assert!(!raw.contains("super-secret"), "审计文件不得包含密码: {raw}");
}

#[test]
fn audit_write_failure_does_not_change_the_exit_code() {
    // 审计写入失败只能记录错误，不能把「拒绝」改成「放行」，也不能改写退出码。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    // 用同名目录占住审计文件，追加一定失败。
    fs::create_dir_all(fixture.audit_path(&home)).expect("create blocking directory");

    let local = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    let stdin = format!(
        "refs/heads/main {local} refs/heads/main {}\n",
        "0".repeat(40)
    );
    let output = fixture.run_cli(
        &home,
        &["hook", "pre-push", "origin", "file:///tmp/remote.git"],
        &stdin,
        &[],
    );

    assert_eq!(
        output.status.code(),
        Some(7),
        "审计失败不得改变推送结果: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("could not write the audit record"),
        "应只写一行审计错误提示: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn real_mode_blocks_push_when_the_desktop_app_is_not_running() {
    // 端到端：Hook 拦截 → IPC 失败 → Git 终止 push，且远端 ref 从未被创建。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    fixture.install_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "没有确认服务时 push 不得成功: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn real_mode_blocks_push_when_the_hook_record_is_missing() {
    // 回归：配置文件被删除或回滚后，仓库里的 Hook 仍在。脚本带着仓库 id，
    // 但配置里找不到对应记录 —— 无法判断用户原本的开关，所以必须拒绝静默放行：
    // 没有确认服务时 push 直接失败，远端不会留下 ref。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.install_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "记录丢失时不得静默放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn real_mode_blocks_push_when_the_hook_id_does_not_match_the_record() {
    // 记录还在、但 id 对不上（配置回滚、仓库被复制）：同样按记录丢失处理，
    // 不能因为「路径还在配置里」就沿用那条记录的开关。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, false);
    fixture.install_real_hook_with_id("11111111-1111-4111-8111-111111111111");

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "id 不匹配时不得静默放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn real_mode_allows_a_legacy_hook_without_a_record_to_fall_back_to_the_global_default() {
    // 已知残余路径：升级前写出的脚本不带仓库 id，又恰好丢了配置记录时，
    // 只能回落到全局开关（默认关闭），这是 docs/SECURITY.md 记录的削弱点。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.install_legacy_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "旧版脚本只能回落到全局默认: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );
}

#[test]
fn real_mode_allows_push_when_protection_is_disabled_for_the_repository() {
    // 仓库级关闭保护后，Hook 直接放行，不依赖桌面端是否运行。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, false);
    fixture.install_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "关闭保护后 push 应成功: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );
}

#[test]
fn identity_config_mismatch_is_a_warning_line_and_not_a_decision() {
    // 回归：身份配置诊断只多一行警告。该确认的仍然只因为「没有确认服务」而失败，
    // 不能把警告当成拒绝理由，也不能反过来把拒绝变成放行。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    // 仓库本地 `user.email` 是 gitguard@example.invalid，绑定的身份是另一个邮箱。
    fixture.write_config_with_bound_identity(&home, true, "someone-else@example.invalid");
    fixture.install_real_hook();

    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "没有确认服务时 push 不得成功: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("[identity_config_mismatch]"),
        "应多一行身份配置警告: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );

    // 同一个仓库、同一个不一致的绑定，只把保护关掉：结果必须还是放行。
    fixture.write_config_with_bound_identity(&home, false, "someone-else@example.invalid");
    let output = fixture.push_with_home(&home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "警告不得把放行改成拒绝: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn legacy_controlled_push_marker_no_longer_bypasses_confirmation() {
    // 回归：该标记曾是 CLI 里的静默放行开关，与 Hook 脚本里的同类判断构成两处绕过。
    // 现在放行只来自确认流程本身：设置它不得改变结果，也不能在远端留下 ref。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    fixture.install_real_hook();

    let output = fixture.push_with_env(
        &home,
        &["push", "origin", "main"],
        &[("GITGUARD_CONTROLLED_PUSH", "1")],
    );

    assert!(
        !output.status.success(),
        "设置旧版标记不得让 push 通过: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

/// 记录调用次数与 URL 的确认处理器：多 pushurl 场景下要能分辨「为哪个目的地确认」。
#[derive(Default)]
struct CountingConfirmingHandler {
    calls: AtomicUsize,
    urls: std::sync::Mutex<Vec<String>>,
}

impl IpcHandler for CountingConfirmingHandler {
    fn handle_push_request(&self, request: PushConfirmationRequest) -> PushConfirmationResponse {
        self.calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.urls
            .lock()
            .expect("lock confirmed urls")
            .push(request.remote_url.clone());
        PushConfirmationResponse {
            request_id: request.request_id,
            decision: ConfirmationDecision::Confirmed,
            message: "approved in test".to_string(),
        }
    }
}

/// 测试用 IPC 处理器：总是返回 `Confirmed`，用来验证确认路径本身。
struct ConfirmingHandler;

impl IpcHandler for ConfirmingHandler {
    fn handle_push_request(&self, request: PushConfirmationRequest) -> PushConfirmationResponse {
        PushConfirmationResponse {
            request_id: request.request_id,
            decision: ConfirmationDecision::Confirmed,
            message: "approved in test".to_string(),
        }
    }
}

/// 创建短路径的隔离 HOME。
///
/// Unix socket 的 `sun_path` 有长度上限（macOS 必须 < 104 字节），系统默认
/// 临时目录太深，因此只在 /tmp 下为 HOME 建临时目录；仓库仍在 fixture 里。
fn short_isolated_home() -> TempDir {
    tempfile::Builder::new()
        .prefix("gitguard-home-")
        .tempdir_in("/tmp")
        .expect("create a short isolated home")
}

#[test]
fn confirmed_non_fast_forward_update_exits_zero_without_pushing() {
    // 回归：风险标记只用于展示，不得改变结论。非快进更新在用户确认后仍
    // 必须返回 0，由原来的 git push 完成推送；CLI 自己不得执行 push。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);

    // 先建立远端基线，再让远端多出一个本地没有的提交。
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let base = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    fixture.commit_change("remote only change\n");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let remote = String::from_utf8(git(&fixture.remote, &["rev-parse", "refs/heads/main"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    git(&fixture.work, &["reset", "--hard", &base]);

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let stdin = format!("refs/heads/main {base} refs/heads/main {remote}\n");
    let output = fixture.run_cli(
        home,
        &["hook", "pre-push", "origin", "file:///tmp/remote.git"],
        &stdin,
        &[],
    );

    assert_eq!(
        output.status.code(),
        Some(0),
        "确认后应固定退出码 0，实际: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("confirmed"));
    // CLI 只返回 0，不自己 push：远端必须仍停在确认时的 OID。
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        format!("{remote}\n").as_bytes()
    );

    // 确认路径同样要落盘：请求创建 + 用户确认（allowed）。
    let events = fixture.audit_events(home);
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "request_created"),
        "应记录请求创建: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event["event"] == "confirmed" && event["result"] == "allowed"),
        "应记录确认与放行结果: {events:?}"
    );

    drop(server);
}

#[test]
fn confirmed_force_push_updates_the_remote() {
    // 端到端：真实 `git push --force` → Hook 请求确认 → 桩服务返回 Confirmed
    // → CLI 返回 0 → 原 git push 完成唯一一次推送。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);

    // 先用调试模式建立远端基线，再让远端领先于本地。
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let base = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    fixture.commit_change("remote only change\n");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    git(&fixture.work, &["reset", "--hard", &base]);

    fixture.install_real_hook();
    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let output = fixture.push_with_home(home, &["push", "--force", "origin", "main"]);

    assert!(
        output.status.success(),
        "确认后的强制推送应成功: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // 推送由原 git push 完成：远端 ref 变为确认时的本地 OID。
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        format!("{base}\n").as_bytes()
    );

    drop(server);
}

/// 慢速确认处理器：每次请求先等 1 秒再回 `Confirmed`，用于验证并发推送。
struct SlowConfirmingHandler {
    calls: AtomicUsize,
}

/// 总是返回 `Error` 的处理器：模仿真实桌面端列不出提交时的回答。
struct FailingHandler;

impl IpcHandler for FailingHandler {
    fn handle_push_request(&self, request: PushConfirmationRequest) -> PushConfirmationResponse {
        PushConfirmationResponse {
            request_id: request.request_id,
            decision: ConfirmationDecision::Error,
            message: "commit list unavailable".to_string(),
        }
    }
}

impl IpcHandler for SlowConfirmingHandler {
    fn handle_push_request(&self, request: PushConfirmationRequest) -> PushConfirmationResponse {
        std::thread::sleep(std::time::Duration::from_millis(1_000));
        self.calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        PushConfirmationResponse {
            request_id: request.request_id,
            decision: ConfirmationDecision::Confirmed,
            message: "approved in test".to_string(),
        }
    }
}

#[test]
fn separate_pushurl_is_what_gets_compared_against_the_snapshot() {
    // M7 边界：remote 的 fetch 与 push 地址分离时，Hook 收到的是 push URL，
    // 快照比较也必须以 push URL 为准；真实 push 落在推送目的地。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    // fetch 与 push 地址分离：push 保持为原 remote（推送目的地），
    // fetch 换到一个独立的空 bare，验证两边都不会被错当成对方。
    let fetch_only = fixture._temp.path().join("fetch-only.git");
    git(
        &fixture.work,
        &[
            "init",
            "--bare",
            fetch_only.to_str().expect("UTF-8 fetch-only path"),
        ],
    );
    git(
        &fixture.work,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            fixture.remote.to_str().expect("UTF-8 remote path"),
        ],
    );
    git(
        &fixture.work,
        &[
            "remote",
            "set-url",
            "origin",
            fetch_only.to_str().expect("UTF-8 fetch-only path"),
        ],
    );
    fixture.write_config_with_snapshot(
        home,
        "origin",
        fixture.remote.to_str().expect("UTF-8 remote path"),
        true,
    );
    fixture.install_real_hook();

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "快照与 push URL 一致时确认后应放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // 数据落在 push URL 目的地，而非 fetch URL 仓库。
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );
    assert!(
        !try_git(&fetch_only, &["show-ref", "--verify", "refs/heads/main"])
            .status
            .success()
    );

    drop(server);
}

/// 同一个 remote 配两个 `pushurl` 时，Git 会为每个地址各跑一次 `pre-push`，
/// 且 Hook 收到的 URL 才是本次真实目的地；快照只记录 `get-url --push` 回读的
/// 第一个地址。因此第二个地址必须按「地址已变化」要求确认，不能被静默放行。
#[test]
fn multiple_pushurls_confirm_every_destination() {
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    let second = fixture._temp.path().join("second.git");
    git(
        &fixture.work,
        &[
            "init",
            "--bare",
            second.to_str().expect("UTF-8 second path"),
        ],
    );
    let first_url = fixture.remote.to_str().expect("UTF-8 remote path");
    let second_url = second.to_str().expect("UTF-8 second path");
    // 两个 pushurl：第一个与登记快照一致，第二个不在快照里。
    git(
        &fixture.work,
        &["remote", "set-url", "--add", "--push", "origin", first_url],
    );
    git(
        &fixture.work,
        &["remote", "set-url", "--add", "--push", "origin", second_url],
    );

    // 保护开关关闭：如果只比较配置侧回读的第一个地址，第二个目的地会被直接放行。
    fixture.write_config_with_snapshot(home, "origin", first_url, false);
    fixture.install_real_hook();

    let handler = Arc::new(CountingConfirmingHandler::default());
    let server = IpcServer::start(fixture.socket_path(home), handler.clone())
        .expect("start the stub IPC server");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "两个目的地都确认后应放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 推送确实落在两个目的地：原 remote 与第二个 pushurl 都拿到同一个 OID。
    let expected = git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout;
    assert_eq!(fixture.remote_oid("refs/heads/main"), expected);
    assert_eq!(
        git(&second, &["rev-parse", "refs/heads/main"]).stdout,
        expected
    );
    // 每个目的地各确认一次：不在快照里的地址没有被跳过。
    assert_eq!(
        handler.calls.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "只有不在快照里的目的地需要确认（第一个目的地按仓库开关放行）"
    );
    assert_eq!(
        handler.urls.lock().expect("lock confirmed urls").as_slice(),
        [second_url.to_string()],
        "确认请求必须指向本次真实目的地"
    );

    drop(server);
}

/// 不在快照里的 pushurl 排在最前、且桌面端不可用时：直接拒绝，两个远端都没有 ref。
///
/// 该用例固定「多 pushurl 不会因为第一个地址匹配快照就先推一部分」这一 fail-closed 行为。
#[test]
fn a_pushurl_outside_the_snapshot_is_rejected_without_touching_any_remote() {
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    let second = fixture._temp.path().join("second.git");
    git(
        &fixture.work,
        &[
            "init",
            "--bare",
            second.to_str().expect("UTF-8 second path"),
        ],
    );
    let first_url = fixture.remote.to_str().expect("UTF-8 remote path");
    let second_url = second.to_str().expect("UTF-8 second path");
    // 顺序反过来说：不在快照里的第二个地址排在第一位。
    git(
        &fixture.work,
        &["remote", "set-url", "--add", "--push", "origin", second_url],
    );
    git(
        &fixture.work,
        &["remote", "set-url", "--add", "--push", "origin", first_url],
    );

    fixture.write_config_with_snapshot(home, "origin", first_url, false);
    fixture.install_real_hook();

    // 没有 IPC 服务，测试进程也没有控制终端：需要确认就等于拒绝。
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "不在快照里的 pushurl 不能被静默放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for remote in [&fixture.remote, &second] {
        assert!(
            !try_git(remote, &["show-ref", "--verify", "refs/heads/main"])
                .status
                .success(),
            "被拒绝的 push 不得在远端留下 ref"
        );
    }
}

#[test]
fn insteadof_url_rewrite_pushes_the_resolved_destination() {
    // M7 边界：`url.<base>.insteadOf` 改写后，Hook 参数与 `remote get-url --push`
    // 都是解析后的真实地址；登记快照与之一致时确认后正常放行。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    let real = fixture
        .remote
        .to_str()
        .expect("UTF-8 remote path")
        .to_owned();
    git(&fixture.work, &["config", "remote.origin.url", "alias:"]);
    git(
        &fixture.work,
        &["config", &format!("url.{real}.insteadOf"), "alias:"],
    );
    fixture.write_config_with_snapshot(home, "origin", &real, true);
    fixture.install_real_hook();

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "URL rewrite 解析后的地址与快照一致时应放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        git(&fixture.work, &["rev-parse", "refs/heads/main"]).stdout
    );

    drop(server);
}

#[test]
fn worktree_push_hits_the_shared_hook_and_fails_closed() {
    // M7 边界：linked worktree 共用主仓库的 hooks 目录，Hook 照常触发；
    // worktree 自身的根不是登记路径，落回「未登记默认要确认」，
    // 没有确认服务时拒绝，且远端 ref 未变化。
    let fixture = GitFixture::new();
    let home = fixture.isolated_home();
    fixture.write_config(&home, true);
    fixture.install_real_hook();
    let worktree = fixture._temp.path().join("wt-push");
    git(
        &fixture.work,
        &["worktree", "add", "../wt-push", "-b", "wt-branch"],
    );

    let output = Command::new("git")
        .args(["push", "origin", "wt-branch"])
        .current_dir(&worktree)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("push from worktree");

    assert!(
        !output.status.success(),
        "worktree 未登记时不得静默放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/wt-branch"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn detached_head_push_is_rejected_when_the_local_ref_cannot_be_reverified() {
    // M7 边界：确认后重新校验时，本地 ref 必须还能解析到同一 OID；
    // detached HEAD（或 ref 已被移走）时重新校验失败，按拒绝处理，远端不留下 ref。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);
    let head = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    // 未登记的 ref：本地没有 refs/heads/feature-detached，确认后的重新校验必然失败。
    git(&fixture.work, &["checkout", "--detach", &head]);

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let stdin = format!(
        "refs/heads/feature-detached {head} refs/heads/feature-detached {}\n",
        "0".repeat(40)
    );
    let output = fixture.run_cli(
        home,
        &[
            "hook",
            "pre-push",
            "--repository-id",
            REGISTERED_REPOSITORY_ID,
            "origin",
            fixture.remote.to_str().expect("UTF-8 remote path"),
        ],
        &stdin,
        &[],
    );

    assert_eq!(
        output.status.code(),
        Some(3),
        "本地 ref 无法重新校验时必须拒绝: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/feature-detached"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );

    drop(server);
}

#[test]
fn shallow_clone_fast_forward_push_is_previewable_and_confirmable() {
    // M7 边界：浅克隆只截断更早的历史；远端基线正好在 graft 提交时，
    // 待推送列表与重新校验都可用，确认后正常放行（退出 0）。
    let fixture = GitFixture::new();
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    let shallow = fixture._temp.path().join("shallow");
    git(
        fixture._temp.path(),
        &[
            "clone",
            "--depth",
            "1",
            format!(
                "file://{}",
                fixture.remote.to_str().expect("UTF-8 remote path")
            )
            .as_str(),
            "shallow",
        ],
    );
    fs::write(shallow.join("README.md"), "shallow change\n").expect("write shallow change");
    git(&shallow, &["add", "README.md"]);
    git(&shallow, &["commit", "-m", "shallow change"]);
    let head = String::from_utf8(git(&shallow, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();
    let graft = String::from_utf8(git(&shallow, &["rev-parse", "HEAD~1"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();

    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);
    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let stdin = format!("refs/heads/main {head} refs/heads/main {graft}\n");
    let output = run_cli_in(
        &shallow,
        home,
        fixture.remote.to_str().expect("UTF-8 remote path"),
        &stdin,
    );

    assert_eq!(
        output.status.code(),
        Some(0),
        "浅克隆快进推送确认可放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    drop(server);
}

#[test]
fn desktop_error_decision_blocks_push_and_preserves_remote_ref() {
    // BUG-26 时序：预览列不出提交（例如浅克隆缺历史、对象丢失）时，真实桌面端回 `Error`；
    // CLI 必须按拒绝处理，远端 ref 保持原样。退出码固定为 6——与终端通道
    // 「列不出提交」的映射一致（终端侧由 lib.rs 的
    // `commit_list_failure_maps_to_the_documented_internal_exit_code` 覆盖），
    // 见 `docs/ARCHITECTURE.md` 的「错误边界」。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);
    let head = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(FailingHandler))
        .expect("start the failing stub IPC server");
    let stdin = format!(
        "refs/heads/main {head} refs/heads/main {}\n",
        "0".repeat(40)
    );
    let output = fixture.run_cli(
        home,
        &[
            "hook",
            "pre-push",
            "--repository-id",
            REGISTERED_REPOSITORY_ID,
            "origin",
            fixture.remote.to_str().expect("UTF-8 remote path"),
        ],
        &stdin,
        &[],
    );

    assert_eq!(
        output.status.code(),
        Some(6),
        "桌面端回答 Error（列不出提交）时必须按内部错误拒绝: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );

    drop(server);
}

/// 在指定仓库目录里直接跑 CLI（隔离 HOME，stdin 由参数提供，另两个仓库也用同一套 socket）。
fn run_cli_in(repo_dir: &Path, home: &Path, remote_url: &str, stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_gitguard"))
        .args([
            "hook",
            "pre-push",
            "--repository-id",
            REGISTERED_REPOSITORY_ID,
            "origin",
            remote_url,
        ])
        .current_dir(repo_dir)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        // CLI 派生的 git 子进程也要拿到同一套隔离（AGENTS.md §7）。
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn gitguard");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("wait for gitguard")
}

#[test]
fn concurrent_pushes_from_two_repositories_are_isolated() {
    // M7 时序：两个仓库同时请求确认，传输层按连接隔离处理：两个都拿到
    // 自己的响应、都退出 0，而不是串会话或互相阻塞。
    let first = GitFixture::new();
    let second = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    first.write_config(home, true);
    second.write_config(home, true);

    let handler = Arc::new(SlowConfirmingHandler {
        calls: AtomicUsize::new(0),
    });
    let server = IpcServer::start(first.socket_path(home), Arc::clone(&handler))
        .expect("start the slow stub IPC server");

    let head_of = |fixture: &GitFixture| {
        String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
            .expect("UTF-8 oid")
            .trim()
            .to_owned()
    };
    let spawn_cli = |fixture: &GitFixture| {
        let head = head_of(fixture);
        let stdin = format!(
            "refs/heads/main {head} refs/heads/main {}\n",
            "0".repeat(40)
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_gitguard"))
            .args([
                "hook",
                "pre-push",
                "--repository-id",
                REGISTERED_REPOSITORY_ID,
                "origin",
                fixture.remote.to_str().expect("UTF-8 remote path"),
            ])
            .current_dir(&fixture.work)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            // CLI 派生的 git 子进程也要拿到同一套隔离（AGENTS.md §7）。
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn gitguard");
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(stdin.as_bytes())
            .expect("write stdin");
        child
    };

    let child_a = spawn_cli(&first);
    let child_b = spawn_cli(&second);
    let a = child_a.wait_with_output().expect("wait first");
    let b = child_b.wait_with_output().expect("wait second");

    assert_eq!(
        a.status.code(),
        Some(0),
        "第一个仓库应确认放行: {}",
        String::from_utf8_lossy(&a.stderr)
    );
    assert_eq!(
        b.status.code(),
        Some(0),
        "第二个仓库应确认放行: {}",
        String::from_utf8_lossy(&b.stderr)
    );
    assert_eq!(handler.calls.load(std::sync::atomic::Ordering::Relaxed), 2);

    drop(server);
}

#[test]
fn desktop_crash_mid_request_exits_with_an_ipc_error() {
    // M7 时序：请求在等待确认时服务进程消失（崩溃/被停）：连接关闭不是确认，
    // CLI 必须以 IPC 错误（7）退出，远端 ref 保持未创建。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, true);
    let head = String::from_utf8(git(&fixture.work, &["rev-parse", "HEAD"]).stdout)
        .expect("UTF-8 oid")
        .trim()
        .to_owned();

    let server = IpcServer::start(fixture.socket_path(home), Arc::new(ConfirmingHandler))
        .expect("start the stub IPC server");
    let stdin = format!(
        "refs/heads/main {head} refs/heads/main {}\n",
        "0".repeat(40)
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_gitguard"))
        .args([
            "hook",
            "pre-push",
            "--repository-id",
            REGISTERED_REPOSITORY_ID,
            "origin",
            fixture.remote.to_str().expect("UTF-8 remote path"),
        ])
        .current_dir(&fixture.work)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        // CLI 派生的 git 子进程也要拿到同一套隔离（AGENTS.md §7）。
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn gitguard");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");

    drop(server);
    let output = child
        .wait_with_output()
        .expect("wait for the crashed service");
    assert_eq!(
        output.status.code(),
        Some(7),
        "服务消失必须按 IPC 错误退出: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn direct_url_push_is_not_backed_by_the_registered_snapshot() {
    // M7 边界：`git push <URL>` 不经 remote 名，Git 把 URL 原样当成 remote 名传给 Hook；
    // 同步过快照的记录无法为这个「解析不出来的 remote 名」背书，按输入不可信要求确认——
    // 即使该仓库开关是关的也不能跳过确认，拿不到确认服务即拒绝，远端 ref 不变。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config_with_snapshot(
        home,
        "origin",
        fixture.remote.to_str().expect("UTF-8 remote path"),
        false,
    );
    fixture.install_real_hook();

    let output = fixture.push_with_home(
        home,
        &[
            "push",
            fixture.remote.to_str().expect("UTF-8 remote path"),
            "refs/heads/main:refs/heads/main",
        ],
    );
    assert!(
        !output.status.success(),
        "直接 URL 推送不得因开关关闭而跳过确认: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("gitguard:"),
        "拒绝必须来自 GitGuard Hook 而不是 git 提前失败: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(
            &fixture.remote,
            &["show-ref", "--verify", "refs/heads/main"]
        )
        .status
        .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn shared_hooks_path_hit_by_another_repository_still_requires_confirmation() {
    // M7 边界：`core.hooksPath` 指向仓库外的共享目录，目录里的 Hook 携带仓库 A 的
    // 登记 id；仓库 B 的 push 触发同一条 Hook 时，CLI 按 id 命中 A 的记录，保护开着
    // 就照样要求确认，拿不到确认服务即拒绝，B 的远端 ref 不变。
    let registered = GitFixture::new();
    let other = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    registered.write_config(home, true);

    let shared = other._temp.path().join("shared-hooks");
    fs::create_dir_all(&shared).expect("create shared hooks directory");
    let hook = shared.join("pre-push");
    let binary = shell_quote(Path::new(env!("CARGO_BIN_EXE_gitguard")));
    fs::write(
        &hook,
        format!(
            "#!/bin/sh\nexec {binary} hook pre-push --repository-id {REGISTERED_REPOSITORY_ID} \"$@\"\n"
        ),
    )
    .expect("write shared hook");
    let mut permissions = fs::metadata(&hook)
        .expect("read shared hook metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&hook, permissions).expect("make shared hook executable");
    git(
        &other.work,
        &[
            "config",
            "core.hooksPath",
            shared.to_str().expect("UTF-8 hooks path"),
        ],
    );

    let output = other.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "共享目录 Hook 命中受保护的登记记录时必须要求确认: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("gitguard:"),
        "拒绝必须来自共享目录里的 GitGuard Hook: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !try_git(&other.remote, &["show-ref", "--verify", "refs/heads/main"])
            .status
            .success(),
        "被拒绝的 push 不得在远端留下 ref"
    );
}

#[test]
fn committer_email_with_an_illegal_shape_cannot_be_allowed_by_a_disabled_switch() {
    // 回归：形状非法的 committer 邮箱（不含 `@`）不能当成「合法但未登记」落到开关档，
    // 否则关闭保护的仓库会把一条无法判断身份的提交直接放行。
    // 同一个仓库、同一个开关，形状合法的邮箱应当照常放行——差异只来自邮箱形状。
    let fixture = GitFixture::new();
    let home_dir = short_isolated_home();
    let home = home_dir.path();
    fixture.write_config(home, false);

    // 基线：先用 allow 把远端推进到首次提交，之后待推送的只有新造的那一条。
    fixture.install_policy("allow");
    assert!(fixture.push(&["push", "origin", "main"]).status.success());
    fixture.install_real_hook();

    // 对照：合法但未登记的邮箱 + 保护关闭 = 放行（既有契约）。
    fixture.commit_change_with_committer("valid committer\n", "stranger@example.invalid");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        output.status.success(),
        "合法但未登记的邮箱在保护关闭时应放行: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let after_valid = fixture.remote_oid("refs/heads/main");

    // 现在只把 committer 邮箱换成非法形状：身份无法判断 → 强制确认 →
    // 拿不到确认服务即拒绝，远端 ref 停在上一轮的位置。
    fixture.commit_change_with_committer("illegal committer\n", "not-an-email");
    let output = fixture.push_with_home(home, &["push", "origin", "main"]);
    assert!(
        !output.status.success(),
        "非法邮箱不得被保护开关放过去: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("gitguard:"),
        "拒绝必须来自 GitGuard Hook: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fixture.remote_oid("refs/heads/main"),
        after_valid,
        "被拒绝的 push 不得移动远端 ref"
    );
}
