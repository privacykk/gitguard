use std::path::{Path, PathBuf};

use crate::test_support::{git, TestRepo};

use super::*;

#[test]
fn effective_identity_reads_local_layer_and_reports_its_scope() {
    let repo = TestRepo::new();
    let identity = effective_identity(&repo.root).expect("read identity config");

    // 仓库本地层必须被读到，且归类为 Local（不依赖开发者自己的全局配置）。
    let local_email = identity
        .layers
        .iter()
        .find(|entry| entry.key == "user.email" && entry.scope == ConfigScope::Local);
    assert_eq!(
        local_email.map(|entry| entry.value.as_str()),
        Some("gitguard@example.invalid"),
        "本地配置应被读到并归类为 local"
    );
    let local_name = identity
        .layers
        .iter()
        .find(|entry| entry.key == "user.name" && entry.scope == ConfigScope::Local);
    assert_eq!(
        local_name.map(|entry| entry.value.as_str()),
        Some("GitGuard Test")
    );

    // 生效值等于该键优先级最高（最后出现）的那一层，这是本层的不变量。
    let last_email = identity
        .layers
        .iter()
        .rfind(|entry| entry.key == "user.email")
        .expect("email layer");
    assert_eq!(identity.email.as_deref(), Some(last_email.value.as_str()));
}

#[test]
fn effective_identity_reports_no_local_layer_after_unset() {
    // 本地配置被 unset 后不能再报出 Local 层；这防止「拿旧缓存或拿全局值
    // 当成仓库级配置」这类误判。
    let repo = TestRepo::new();
    git(
        &repo.root,
        &["config", "--local", "--unset-all", "user.name"],
    );
    git(
        &repo.root,
        &["config", "--local", "--unset-all", "user.email"],
    );

    let identity = effective_identity(&repo.root).expect("read identity config");
    assert!(identity
        .layers
        .iter()
        .all(|entry| entry.scope != ConfigScope::Local));
}

#[test]
fn parses_identity_lines_and_classifies_origins() {
    let repo = Path::new("/repos/a");
    let local = Some(PathBuf::from("/repos/a/.git/config"));
    let worktree = Some(PathBuf::from("/repos/a/.git/worktrees/w/config.worktree"));
    let home = Path::new("/Users/dev");

    // Git 对仓库内配置给的是相对路径，必须按仓库根目录解析后才能识别为 local。
    let entry = parse_identity_line(
        "file:.git/config\tuser.name Ada Lovelace",
        repo,
        &local,
        &worktree,
        Some(home),
    )
    .expect("local entry should parse");
    assert_eq!(entry.key, "user.name");
    assert_eq!(entry.value, "Ada Lovelace", "值里的空格必须保留");
    assert_eq!(entry.scope, ConfigScope::Local);

    let entry = parse_identity_line(
        "file:/Users/dev/.gitconfig\tuser.email ada@example.com",
        repo,
        &local,
        &worktree,
        Some(home),
    )
    .expect("global entry should parse");
    assert_eq!(entry.scope, ConfigScope::Global);

    let entry = parse_identity_line(
        "file:/etc/gitconfig\tuser.name ci",
        repo,
        &local,
        &worktree,
        Some(home),
    )
    .expect("system entry should parse");
    assert_eq!(entry.scope, ConfigScope::System);
    // 用户目录未知时不猜全局还是系统。
    assert_eq!(
        parse_identity_line(
            "file:/etc/gitconfig\tuser.name ci",
            repo,
            &local,
            &worktree,
            None,
        )
        .expect("entry")
        .scope,
        ConfigScope::Unknown
    );

    assert_eq!(
        parse_identity_line(
            "command line:\tuser.name x",
            repo,
            &local,
            &worktree,
            Some(home),
        )
        .expect("entry")
        .scope,
        ConfigScope::CommandLine
    );
    assert_eq!(
        parse_identity_line(
            "blob:abc123\tuser.email a@b.c",
            repo,
            &local,
            &worktree,
            Some(home)
        )
        .expect("entry")
        .scope,
        ConfigScope::Unknown
    );

    // 非身份键、缺 TAB 分隔、缺值的行都直接丢弃。
    assert!(parse_identity_line(
        "file:.git/config\tcore.editor vim",
        repo,
        &local,
        &worktree,
        Some(home)
    )
    .is_none());
    assert!(parse_identity_line("no tab here", repo, &local, &worktree, Some(home)).is_none());
    assert!(parse_identity_line(
        "file:.git/config\tuser.name",
        repo,
        &local,
        &worktree,
        Some(home)
    )
    .is_none());
}

#[test]
fn classifies_worktree_config_as_worktree_scope() {
    let repo = Path::new("/repos/a");
    let local = Some(PathBuf::from("/repos/a/.git/config"));
    let worktree = Some(PathBuf::from("/repos/a/.git/worktrees/w/config.worktree"));
    assert_eq!(
        classify_scope(
            "file:/repos/a/.git/worktrees/w/config.worktree",
            repo,
            &local,
            &worktree,
            Some(Path::new("/Users/dev")),
        ),
        ConfigScope::Worktree
    );
    // 写法不同但指向同一个文件（带 `.` 段）也应识别为 local。
    assert_eq!(
        classify_scope(
            "file:/repos/a/./.git/config",
            repo,
            &local,
            &worktree,
            Some(Path::new("/Users/dev")),
        ),
        ConfigScope::Local
    );
}
