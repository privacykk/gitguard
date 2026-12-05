use gitguard_audit::redact_url;
use gitguard_core::{CommitInfo, RefUpdate};

use super::{format_timestamp, ref_kind, render, short_ref, Paint, MAX_SUBJECT_CHARS};
use crate::terminal::{Preview, PreviewRef};

const OID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const ZERO_OID: &str = "0000000000000000000000000000000000000000";

fn commit(subject: &str) -> CommitInfo {
    CommitInfo {
        sha: OID_A.to_string(),
        short_sha: "aaaaaaa".to_string(),
        author: "Ada".to_string(),
        timestamp: "2026-10-24T09:30:00+08:00".to_string(),
        subject: subject.to_string(),
    }
}

fn preview(refs: Vec<PreviewRef>) -> Preview {
    Preview {
        repository_path: "/tmp/repo".to_string(),
        remote_name: "origin".to_string(),
        remote_url: "https://example.com/team/repo.git".to_string(),
        refs,
    }
}

fn update(local_ref: &str, remote_oid: &str) -> RefUpdate {
    RefUpdate {
        local_ref: local_ref.to_string(),
        local_oid: OID_A.to_string(),
        remote_ref: local_ref.to_string(),
        remote_oid: remote_oid.to_string(),
    }
}

#[test]
fn render_lists_refs_commits_and_summary() {
    let lines = render(
        &preview(vec![PreviewRef {
            update: update("refs/heads/main", "b".repeat(40).as_str()),
            commits: vec![commit("feat: add confirmation")],
            rewrites_history: false,
        }]),
        &Paint::plain(),
    );
    let text = lines.join("\n");

    assert!(text.contains("push confirmation"));
    assert!(text.contains("/tmp/repo"));
    // 分支名用 `git branch` 里的简称，不再重复显示 `refs/heads/`。
    assert!(text.contains("branch: main (update)"));
    assert!(!text.contains("refs/heads/"));
    assert!(text.contains("changes"));
    assert!(text.contains("1 ref, 1 commit"));
    assert!(text.contains("aaaaaaa  feat: add confirmation"));
    // 作者与提交时间必须与 commit 在同一块里展示。
    assert!(text.contains("Ada · 2026-10-24 09:30"));
}

#[test]
fn render_marks_creations_and_deletions_without_showing_placeholders() {
    let lines = render(
        &preview(vec![
            PreviewRef {
                update: update("refs/heads/new", ZERO_OID),
                commits: Vec::new(),
                rewrites_history: false,
            },
            PreviewRef {
                update: RefUpdate {
                    local_ref: "(delete)".to_string(),
                    local_oid: ZERO_OID.to_string(),
                    remote_ref: "refs/heads/old".to_string(),
                    remote_oid: "b".repeat(40),
                },
                commits: Vec::new(),
                rewrites_history: false,
            },
        ]),
        &Paint::plain(),
    );
    let text = lines.join("\n");

    assert!(text.contains("branch: new (create)"));
    assert!(text.contains("branch: old (delete)"));
    // 删除时 Git 传入的 `(delete)` 占位符不能被当成分支名展示。
    assert!(!text.contains("(delete) ->"));
    assert!(text.contains("(no commits to list)"));
}

#[test]
fn render_flags_history_rewrites_separately_from_plain_updates() {
    // 强制更新（非快进）会丢弃远端提交，必须与普通 update 区分。
    let lines = render(
        &preview(vec![PreviewRef {
            update: update("refs/heads/main", "b".repeat(40).as_str()),
            commits: Vec::new(),
            rewrites_history: true,
        }]),
        &Paint::plain(),
    );

    assert!(lines.join("\n").contains("branch: main (rewrite)"));
}

#[test]
fn branch_names_use_the_same_short_form_as_git_branch() {
    assert_eq!(short_ref("refs/heads/feature/login"), "feature/login");
    assert_eq!(short_ref("refs/tags/v1.2.3"), "v1.2.3");
    // 非分支/标签的 ref 保持原样，避免被误认为分支。
    assert_eq!(short_ref("refs/for/main"), "refs/for/main");
    assert_eq!(ref_kind("refs/heads/main"), "branch");
    assert_eq!(ref_kind("refs/tags/v1.2.3"), "tag");
    assert_eq!(ref_kind("refs/for/main"), "ref");
}

#[test]
fn renamed_refs_show_the_local_and_remote_names() {
    // `git push origin test:team-test` 这类推送两边名字不同，必须都展示。
    let lines = render(
        &preview(vec![PreviewRef {
            update: RefUpdate {
                local_ref: "refs/heads/test".to_string(),
                local_oid: OID_A.to_string(),
                remote_ref: "refs/heads/team-test".to_string(),
                remote_oid: "b".repeat(40),
            },
            commits: Vec::new(),
            rewrites_history: false,
        }]),
        &Paint::plain(),
    );

    assert!(lines
        .join("\n")
        .contains("branch: test -> team-test (update)"));
}

#[test]
fn commit_times_are_shortened_to_minutes() {
    assert_eq!(
        format_timestamp("2026-10-24T09:30:00+08:00"),
        "2026-10-24 09:30"
    );
    assert_eq!(format_timestamp("2026-10-24T09:30:00Z"), "2026-10-24 09:30");
    // 不认识的格式原样返回，不凭空猜测。
    assert_eq!(
        format_timestamp("2026-10-24 09:30:00 +0800"),
        "2026-10-24 09:30:00 +0800"
    );
    assert_eq!(format_timestamp("not-a-time"), "not-a-time");
}

#[test]
fn colors_come_only_from_gitguard() {
    let painted = Paint { enabled: true };
    let lines = render(
        &preview(vec![PreviewRef {
            update: update("refs/heads/main", ZERO_OID),
            commits: vec![commit("\u{1b}[31mred \u{1b}[2Jclear")],
            rewrites_history: false,
        }]),
        &painted,
    );
    let text = lines.join("\n");

    // GitGuard 自己的颜色码存在……
    assert!(text.contains("\u{1b}[1;36m"));
    // ……但仓库内容里的转义序列已被过滤，拼不出可执行的控制序列。
    assert!(!text.contains("\u{1b}[31mred"));
    assert!(!text.contains("\u{1b}[2J"));
}

#[test]
fn render_strips_terminal_escape_sequences() {
    // 提交标题里带 ESC 序列时，终端不能把它当作控制指令执行。
    let lines = render(
        &preview(vec![PreviewRef {
            update: update("refs/heads/main", ZERO_OID),
            commits: vec![commit("\u{1b}[31mred\u{1b}[0m \u{202e}reversed")],
            rewrites_history: false,
        }]),
        &Paint::plain(),
    );
    let text = lines.join("\n");

    assert!(!text.contains('\u{1b}'));
    assert!(!text.contains('\u{202e}'));
    // ESC 被替换成空格，剩下的 `[31m` 只是普通字符，不会被终端解释。
    assert!(text.contains("[31mred"));
}

#[test]
fn long_subjects_are_truncated() {
    let lines = render(
        &preview(vec![PreviewRef {
            update: update("refs/heads/main", ZERO_OID),
            commits: vec![commit(&"a".repeat(MAX_SUBJECT_CHARS + 10))],
            rewrites_history: false,
        }]),
        &Paint::plain(),
    );
    let subject_line = lines
        .iter()
        .find(|line| line.trim_start().starts_with("aaaaaaa"))
        .expect("commit line should be rendered");

    assert!(subject_line.ends_with("..."));
    assert_eq!(
        subject_line.chars().count(),
        4 + 7 + 2 + MAX_SUBJECT_CHARS + 3
    );
}

#[test]
fn urls_hide_embedded_credentials() {
    assert_eq!(
        redact_url("https://user:token@example.com/team/repo.git"),
        "https://***@example.com/team/repo.git"
    );
    assert_eq!(
        redact_url("https://example.com/team/repo.git"),
        "https://example.com/team/repo.git"
    );
    // scp 形式的地址没有 userinfo，保持原样（其中的 git 只是用户名，不是密码）。
    assert_eq!(
        redact_url("git@example.com:team/repo.git"),
        "git@example.com:team/repo.git"
    );
    // 路径里的 `@` 不是凭据，不能被误当成用户名。
    assert_eq!(
        redact_url("https://example.com/team/repo@v1.git"),
        "https://example.com/team/repo@v1.git"
    );
}
