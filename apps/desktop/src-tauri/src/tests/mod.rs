//! 桌面端单元测试。
//!
//! 按主题拆到子模块；共用的临时仓库与状态夹具放在本文件，子模块 `use super::*;`
//! 即可取用。所有测试只用临时目录里的真实 Git 仓库，不碰用户配置与日常仓库。

use std::fs;
use std::process::Command;

use tempfile::TempDir;

use crate::commands::*;
use crate::error::*;
use crate::ipc::*;
use crate::prelude::*;
use crate::state::confirmation::*;
use crate::state::*;
use crate::views::*;

mod audit;
mod confirmation;
mod identities;
mod preview;
mod repositories;
mod rules;
mod settings;

/// 临时 Git 仓库，用于验证「添加仓库 → 安装 Hook → 记录配置」。
pub(crate) struct TestRepo {
    _temp: TempDir,
    root: PathBuf,
}

impl TestRepo {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("create temporary test directory");
        let root = temp.path().join("repo");
        fs::create_dir(&root).expect("create repository directory");
        git(&root, &["init", "-b", "main"]);
        Self { _temp: temp, root }
    }
}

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

/// 在临时仓库里提交一次并返回完整 OID，用于构造快进/非快进的 ref 更新。
pub(crate) fn commit(repo: &TestRepo, subject: &str) -> String {
    fs::write(repo.root.join("file.txt"), format!("{subject}\n")).expect("write test file");
    git(&repo.root, &["add", "file.txt"]);
    git(&repo.root, &["commit", "-m", subject]);
    git_stdout(&repo.root, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

/// 建立一个使用临时配置文件的状态，绝不读写用户真实配置。
pub(crate) fn temp_state(temp: &TempDir) -> AppState {
    AppState::new(temp.path().join("config.json"))
}

/// 构造一条待确认请求；`ref_updates` 为空时 `build_view` 不会起 Git 进程。
pub(crate) fn preview_request(
    repository_path: &Path,
    remote_name: &str,
    remote_url: &str,
    ref_updates: Vec<gitguard_core::RefUpdate>,
) -> PushConfirmationRequest {
    PushConfirmationRequest {
        request_id: "request-1".into(),
        repository_path: repository_path.to_string_lossy().into_owned(),
        remote_name: remote_name.into(),
        remote_url: remote_url.into(),
        ref_updates,
        timestamp_epoch_secs: 0,
    }
}

/// 往状态里放一条待确认请求，返回等待决定的一端；`deadline` 用于模拟超时。
pub(crate) fn insert_pending(
    state: &AppState,
    deadline: SystemTime,
) -> mpsc::Receiver<ConfirmationDecision> {
    let request = preview_request(
        Path::new("/tmp/example-repository"),
        "origin",
        "git@example.com:team/project.git",
        Vec::new(),
    );
    insert_pending_request(state, request, deadline)
}

/// 往状态里放一条指定的待确认请求，返回等待决定的一端。
pub(crate) fn insert_pending_request(
    state: &AppState,
    request: PushConfirmationRequest,
    deadline: SystemTime,
) -> mpsc::Receiver<ConfirmationDecision> {
    let (decision_tx, decision_rx) = mpsc::channel();
    let view = PushConfirmationView {
        request_id: request.request_id.clone(),
        repository_path: request.repository_path.clone(),
        remote_name: request.remote_name.clone(),
        remote_url: request.remote_url.clone(),
        refs: Vec::new(),
        timeout_seconds: MIN_TIMEOUT_SECONDS,
        received_at_epoch_secs: 0,
    };
    *lock(&state.pending) = Some(PendingPush {
        request,
        view,
        decision_tx,
        deadline,
    });
    decision_rx
}

/// 往临时状态的审计文件里追加一条事件，模拟 CLI 在推送时写出的记录。
pub(crate) fn append_audit_event(
    state: &AppState,
    subject: &gitguard_audit::AuditSubject,
    created: u64,
    event: gitguard_audit::AuditEventKind,
    result: gitguard_audit::AuditResult,
) {
    let record = subject.event(
        created,
        event,
        result,
        gitguard_audit::reason::CONFIRMATION_REQUIRED,
        None,
        gitguard_audit::AuditChannel::Desktop,
    );
    gitguard_audit::append_event_to(&state.audit_path, &record).expect("append audit event");
}
