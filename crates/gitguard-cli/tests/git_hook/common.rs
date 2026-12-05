use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::AtomicUsize;

use gitguard_core::{ConfirmationDecision, PushConfirmationRequest, PushConfirmationResponse};
use gitguard_ipc::IpcHandler;
use tempfile::TempDir;

/// 测试配置里固定的仓库 id。
///
/// 桌面端写出的 Hook 会把自己的仓库 id 传给 CLI，CLI 靠它把 Hook 与配置记录对上。
pub(crate) const REGISTERED_REPOSITORY_ID: &str = "00000000-0000-4000-8000-000000000000";

/// 测试配置里固定的提交身份 id（只用于身份配置警告的回归用例）。
pub(crate) const BOUND_IDENTITY_ID: &str = "00000000-0000-4000-8000-000000000001";

/// 一套隔离的 Git 测试环境：临时目录持有者 + 工作仓库 + 本地 bare remote。
///
/// `_temp` 只用于保持临时目录存活；字段名前缀下划线表示「不直接读取」。
pub(crate) struct GitFixture {
    pub(crate) _temp: TempDir,
    pub(crate) work: PathBuf,
    pub(crate) remote: PathBuf,
}

impl GitFixture {
    /// 初始化工作仓库：创建 bare remote、首次提交，并把 remote 命名为 `origin`。
    pub(crate) fn new() -> Self {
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
    pub(crate) fn install_policy(&self, policy: &str) {
        // Hook 是 shell 脚本，路径必须先转义再拼进脚本。
        let binary = shell_quote(Path::new(env!("CARGO_BIN_EXE_gitguard")));
        self.install_hook(&format!(
            "#!/bin/sh\nexec {binary} hook pre-push --policy {policy} \"$@\"\n"
        ));
    }

    /// 写入 Hook 脚本并加可执行权限（0755），否则 Git 会忽略它。
    pub(crate) fn install_hook(&self, script: &str) {
        let hook = self.work.join(".git/hooks/pre-push");
        fs::write(&hook, script).expect("install hook in temporary repository");
        let mut permissions = fs::metadata(&hook)
            .expect("read hook metadata")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&hook, permissions).expect("make temporary hook executable");
    }

    /// 在工作仓库产生一次新提交，用来制造「有待推送内容」的场景。
    pub(crate) fn commit_change(&self, contents: &str) {
        fs::write(self.work.join("README.md"), contents).expect("change test file");
        git(&self.work, &["add", "README.md"]);
        git(&self.work, &["commit", "-m", "test change"]);
    }

    /// 同 [`Self::commit_change`]，但只这一次提交指定 committer 邮箱。
    ///
    /// 走 `GIT_COMMITTER_EMAIL`，不改仓库配置，因此可以造出「形状非法的 committer
    /// 邮箱」这种 Git 本身接受、但 GitGuard 无法当成已登记身份的提交。
    pub(crate) fn commit_change_with_committer(&self, contents: &str, committer_email: &str) {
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

    pub(crate) fn push(&self, args: &[&str]) -> Output {
        try_git(&self.work, args)
    }

    /// 读取远端 ref 当前指向的 OID，用于断言推送是否真的生效。
    pub(crate) fn remote_oid(&self, reference: &str) -> Vec<u8> {
        git(&self.remote, &["rev-parse", reference]).stdout
    }

    /// 先放行推一次建立基线，再切换到指定策略重推并断言：
    /// push 失败，且远端 ref 与基线完全一致（证明不是「推送成功后再报错」）。
    pub(crate) fn assert_push_blocked_without_ref_change(&self, policy: &str) {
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
    pub(crate) fn isolated_home(&self) -> PathBuf {
        let home = self._temp.path().join("home");
        fs::create_dir_all(&home).expect("create isolated home directory");
        home
    }

    /// 与 `gitguard-config` 相同的目录规则：macOS 用 Application Support，
    /// 其余 Unix 用配置目录（受 XDG_CONFIG_HOME 控制）。
    pub(crate) fn config_dir(&self, home: &Path) -> PathBuf {
        if cfg!(target_os = "macos") {
            home.join("Library/Application Support/dev.gitguard.desktop")
        } else {
            home.join(".config/gitguard")
        }
    }

    /// 审计文件与被测进程使用同一目录。
    pub(crate) fn audit_path(&self, home: &Path) -> PathBuf {
        self.config_dir(home).join("audit.jsonl")
    }

    /// 读取隔离 HOME 下写出的审计事件；坏行直接跳过。
    pub(crate) fn audit_events(&self, home: &Path) -> Vec<serde_json::Value> {
        let text = fs::read_to_string(self.audit_path(home)).unwrap_or_default();
        text.lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// 在隔离的 HOME 下写入 GitGuard 配置，决定这个仓库是否启用推送确认。
    pub(crate) fn write_config(&self, home: &Path, enabled: bool) {
        self.write_config_with_id(home, REGISTERED_REPOSITORY_ID, enabled);
    }

    /// 同 [`Self::write_config`]，但允许指定登记记录里的仓库 id。
    pub(crate) fn write_config_with_id(&self, home: &Path, repository_id: &str, enabled: bool) {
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
    pub(crate) fn write_config_with_snapshot(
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
    pub(crate) fn write_config_with_bound_identity(
        &self,
        home: &Path,
        enabled: bool,
        bound_email: &str,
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
    pub(crate) fn socket_path(&self, home: &Path) -> PathBuf {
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
    pub(crate) fn install_real_hook(&self) {
        self.install_real_hook_with_id(REGISTERED_REPOSITORY_ID);
    }

    /// 同 [`Self::install_real_hook`]，但指定脚本携带的仓库 id。
    pub(crate) fn install_real_hook_with_id(&self, repository_id: &str) {
        let binary = shell_quote(Path::new(env!("CARGO_BIN_EXE_gitguard")));
        self.install_hook(&format!(
            "#!/bin/sh\nexec {binary} hook pre-push --repository-id {repository_id} \"$@\"\n"
        ));
    }

    /// 安装升级前写出的旧版 Hook：不带仓库 id，只能按路径匹配配置。
    pub(crate) fn install_legacy_real_hook(&self) {
        let binary = shell_quote(Path::new(env!("CARGO_BIN_EXE_gitguard")));
        self.install_hook(&format!("#!/bin/sh\nexec {binary} hook pre-push \"$@\"\n"));
    }

    /// 在隔离的 HOME 下执行 Git；Hook 及其子进程会继承这些变量。
    pub(crate) fn push_with_home(&self, home: &Path, args: &[&str]) -> Output {
        self.push_with_env(home, args, &[])
    }

    /// 同 [`Self::push_with_home`]，额外向 Git 及其 Hook 注入环境变量。
    pub(crate) fn push_with_env(
        &self,
        home: &Path,
        args: &[&str],
        envs: &[(&str, &str)],
    ) -> Output {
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
    pub(crate) fn run_cli(
        &self,
        home: &Path,
        args: &[&str],
        stdin: &str,
        envs: &[(&str, &str)],
    ) -> Output {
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
pub(crate) fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// 运行 Git 并要求成功；失败时把 stdout/stderr 一并输出，便于定位。
pub(crate) fn git(cwd: &Path, args: &[&str]) -> Output {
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
pub(crate) fn try_git(cwd: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("execute git")
}

/// 记录调用次数与 URL 的确认处理器：多 pushurl 场景下要能分辨「为哪个目的地确认」。
#[derive(Default)]
pub(crate) struct CountingConfirmingHandler {
    pub(crate) calls: AtomicUsize,
    pub(crate) urls: std::sync::Mutex<Vec<String>>,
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
pub(crate) struct ConfirmingHandler;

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
pub(crate) fn short_isolated_home() -> TempDir {
    tempfile::Builder::new()
        .prefix("gitguard-home-")
        .tempdir_in("/tmp")
        .expect("create a short isolated home")
}

/// 慢速确认处理器：每次请求先等 1 秒再回 `Confirmed`，用于验证并发推送。
pub(crate) struct SlowConfirmingHandler {
    pub(crate) calls: AtomicUsize,
}

/// 总是返回 `Error` 的处理器：模仿真实桌面端列不出提交时的回答。
pub(crate) struct FailingHandler;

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

/// 在指定仓库目录里直接跑 CLI（隔离 HOME，stdin 由参数提供，另两个仓库也用同一套 socket）。
pub(crate) fn run_cli_in(repo_dir: &Path, home: &Path, remote_url: &str, stdin: &str) -> Output {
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
