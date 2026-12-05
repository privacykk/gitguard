use std::fs;
use std::path::Path;
use std::process::Command;

use gitguard_config::HookStatus;
use gitguard_core::GitGuardError;

use super::*;

use crate::check_hook_health;
use crate::paths::{BACKUP_SUFFIX, HOOK_FILE_NAME};
use crate::script::{
    CLI_INVOCATION_FRAGMENT, HOOK_MARKER, HOOK_VERSION, HOOK_VERSION_PREFIX, REPOSITORY_ID_ARG,
};
use crate::test_support::{
    git, legacy_gitguard_hook, run_hook_without_stdin, sample_binary, sample_repository_id,
    sentinel_hook, stdin_capturing_hook, stub_binary, TestRepo,
};

#[test]
fn installs_a_hook_that_calls_the_cli_before_the_user_hook() {
    let repo = TestRepo::new();
    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("install hook");

    let paths = repo.paths();
    let script = fs::read_to_string(&paths.hook).expect("read installed hook");
    assert!(script.starts_with("#!/bin/sh\n"));
    assert!(script.contains(HOOK_MARKER));
    assert!(script.contains("'/opt/gitguard/bin/gitguard' hook pre-push"));
    assert!(
        script.contains(&format!("{REPOSITORY_ID_ARG} '{}'", sample_repository_id())),
        "脚本必须把仓库 id 传给 CLI，否则记录丢失时 CLI 无法判断这条 Hook 属于哪次登记"
    );
    // 回归：脚本里不得再出现任何「跳过确认」的环境变量判断。
    assert!(!script.contains("GITGUARD_CONTROLLED_PUSH"));
    assert!(!paths.backup.exists(), "没有旧 Hook 时不应创建备份");
    assert_eq!(check_hook_health(&repo.root), HookStatus::Healthy);

    // 脚本必须是合法的 shell 语法，否则 Git 执行时会静默失败。
    let output = Command::new("sh")
        .arg("-n")
        .arg(&paths.hook)
        .output()
        .expect("run sh -n");
    assert!(
        output.status.success(),
        "generated hook is not valid shell: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn reinstalling_keeps_a_single_copy_without_backup() {
    let repo = TestRepo::new();
    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("first install");
    let first = fs::read_to_string(repo.paths().hook).expect("read hook");
    install_hook(
        &repo.root,
        Path::new("/usr/local/bin/gitguard"),
        sample_repository_id(),
    )
    .expect("second install");

    let paths = repo.paths();
    let second = fs::read_to_string(&paths.hook).expect("read hook again");
    assert_ne!(first, second, "重新安装应刷新二进制路径");
    assert!(second.contains("'/usr/local/bin/gitguard'"));
    assert!(
        !paths.backup.exists(),
        "GitGuard 自己的 Hook 不能被当成旧 Hook 备份"
    );
    assert!(
        !paths.hooks_dir.join("pre-push.gitguard-tmp").exists(),
        "Hook 目录里不应残留临时文件"
    );
}

#[test]
fn reinstall_updates_the_repository_id_in_the_script() {
    let repo = TestRepo::new();
    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("first install");
    install_hook(
        &repo.root,
        &sample_binary(),
        "11111111-1111-4111-8111-111111111111",
    )
    .expect("second install");

    let script = fs::read_to_string(repo.paths().hook).expect("read hook");
    assert!(script.contains("'11111111-1111-4111-8111-111111111111'"));
    assert!(
        !script.contains(sample_repository_id()),
        "重写后不得残留旧 id，否则 CLI 会对着错误的记录判断"
    );
}

#[test]
fn existing_user_hook_is_backed_up_and_chained() {
    let repo = TestRepo::new();
    let marker = repo.root.join("user-hook-ran.txt");
    let original = sentinel_hook(&marker);
    repo.write_foreign_hook(&original);

    let cli = stub_binary(repo._temp.path(), 0);
    install_hook(&repo.root, &cli, sample_repository_id()).expect("install hook");

    let paths = repo.paths();
    assert_eq!(
        fs::read_to_string(&paths.backup).expect("read backup"),
        original,
        "备份必须与用户原本的 Hook 完全一致"
    );

    let script = fs::read_to_string(&paths.hook).expect("read hooked script");
    assert!(script.contains(HOOK_MARKER));
    assert!(script.contains(&format!("'{}' hook pre-push", cli.display())));
    assert!(script.contains("pre-push.gitguard-backup"));
    assert_eq!(check_hook_health(&repo.root), HookStatus::Healthy);

    // CLI 以 0 放行后才执行用户原本的 Hook。
    let status = run_hook_without_stdin(&paths.hook);
    assert!(status.success());
    assert!(marker.exists(), "CLI 放行后必须执行用户原本的 Hook");
}

#[test]
fn chained_hook_forwards_stdin_to_the_backed_up_hook() {
    // 回归：v1 的链式脚本先让 CLI 把 stdin 读完，用户 Hook 只拿到 EOF，
    // 按 Git 契约读 ref 行的用户 Hook 会静默失效。
    let repo = TestRepo::new();
    let marker = repo.root.join("user-hook-stdin.txt");
    repo.write_foreign_hook(&stdin_capturing_hook(&marker));
    let cli = stub_binary(repo._temp.path(), 0);
    install_hook(&repo.root, &cli, sample_repository_id()).expect("install hook");

    let paths = repo.paths();
    let output = Command::new("sh")
        .arg("-n")
        .arg(&paths.hook)
        .output()
        .expect("run sh -n");
    assert!(
        output.status.success(),
        "链式脚本必须是合法 shell: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let input = "refs/heads/main 1111111111111111111111111111111111111111 refs/heads/main 0000000000000000000000000000000000000000\n\
                 refs/heads/topic 2222222222222222222222222222222222222222 refs/heads/topic 0000000000000000000000000000000000000000\n";
    let stdin_path = repo.root.join("hook-stdin.txt");
    fs::write(&stdin_path, input).expect("write hook stdin");

    let status = Command::new("sh")
        .arg(&paths.hook)
        .stdin(fs::File::open(&stdin_path).expect("open hook stdin"))
        .status()
        .expect("run hook");

    assert!(status.success());
    assert_eq!(
        fs::read_to_string(&marker).expect("read the backup hook stdin"),
        input,
        "备份 Hook 必须收到与 Git 传入完全一致的 ref 行"
    );
}

#[test]
fn a_rejected_confirmation_does_not_run_the_backed_up_hook() {
    // 安全关键：`|| exit $?` 必须在确认失败时立即结束，不能绕到用户 Hook。
    let repo = TestRepo::new();
    let marker = repo.root.join("user-hook-ran.txt");
    repo.write_foreign_hook(&sentinel_hook(&marker));
    let cli = stub_binary(repo._temp.path(), 1);
    install_hook(&repo.root, &cli, sample_repository_id()).expect("install hook");

    let status = run_hook_without_stdin(&repo.paths().hook);

    assert_eq!(status.code(), Some(1));
    assert!(!marker.exists(), "确认失败时不得执行用户原本的 Hook");
}

#[test]
fn install_refuses_to_clobber_a_foreign_hook_when_a_backup_exists() {
    let repo = TestRepo::new();
    repo.write_foreign_hook(&sentinel_hook(&repo.root.join("first.txt")));
    install_hook(&repo.root, &sample_binary(), sample_repository_id())
        .expect("first install backs up");

    // 模拟外部工具覆盖了 GitGuard 的 Hook，但备份还在：不能再次备份覆盖旧备份。
    let paths = repo.paths();
    fs::write(&paths.hook, "#!/bin/sh\necho replaced\n").expect("replace hook");

    assert!(matches!(
        install_hook(&repo.root, &sample_binary(), sample_repository_id()),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert!(
        fs::read_to_string(&paths.backup)
            .expect("backup should still exist")
            .contains("user hook"),
        "旧备份不能被覆盖"
    );
}

#[test]
fn install_writes_the_current_version_marker() {
    let repo = TestRepo::new();
    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("install hook");

    let script = fs::read_to_string(repo.paths().hook).expect("read hook");
    assert!(
        script.contains(&format!("{HOOK_VERSION_PREFIX} {HOOK_VERSION}")),
        "新装的 Hook 必须带当前版本标记，否则日后无法判断是否需要升级"
    );
    assert_eq!(check_hook_health(&repo.root), HookStatus::Healthy);
}

#[test]
fn install_backs_up_a_foreign_hook_that_merely_contains_the_marker_line() {
    // 归属判断只看标记行时，这种脚本会被当成 GitGuard 自己的文件直接覆盖，
    // 用户的 Hook 就静默丢失了。
    let repo = TestRepo::new();
    let original = format!("#!/bin/sh\n{HOOK_MARKER}\necho user hook\n");
    repo.write_foreign_hook(&original);

    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("install hook");

    let paths = repo.paths();
    assert_eq!(
        fs::read_to_string(&paths.backup).expect("read backup"),
        original,
        "只含标记行的外来脚本必须被备份，不能被覆盖"
    );
    assert!(fs::read_to_string(&paths.hook)
        .expect("read hook")
        .contains(CLI_INVOCATION_FRAGMENT));
}

#[test]
fn a_failed_install_does_not_leave_an_orphan_backup() {
    // 备份建立之后失败（这里让 hooks 目录名带换行，备份路径无法写进脚本）：
    // 必须把自建备份删掉，否则下一次 install 会被误判成「Hook 被外部修改」。
    let repo = TestRepo::new();
    let odd_dir = repo._temp.path().join("hooks\nwith-newline");
    fs::create_dir_all(&odd_dir).expect("create the odd hooks directory");
    git(
        &repo.root,
        &[
            "config",
            "core.hooksPath",
            odd_dir.to_str().expect("odd path is UTF-8"),
        ],
    );
    let original = sentinel_hook(&repo.root.join("user-hook-ran.txt"));
    fs::write(odd_dir.join(HOOK_FILE_NAME), &original).expect("write foreign hook");
    let odd_backup = odd_dir.join(format!("{HOOK_FILE_NAME}{BACKUP_SUFFIX}"));

    let error = install_hook(&repo.root, &sample_binary(), sample_repository_id())
        .expect_err("a backup path with a newline cannot be quoted");
    assert!(matches!(error, GitGuardError::InvalidInput(_)));

    assert!(!odd_backup.exists(), "失败后不得留下孤儿备份");
    assert_eq!(
        fs::read_to_string(odd_dir.join(HOOK_FILE_NAME)).expect("read foreign hook"),
        original,
        "失败时用户的 Hook 必须原样保留"
    );

    // 换一个正常的 hooks 目录重试：应当成功，并且只建一份备份。
    let clean_dir = repo._temp.path().join("clean-hooks");
    fs::create_dir_all(&clean_dir).expect("create the clean hooks directory");
    fs::write(clean_dir.join(HOOK_FILE_NAME), &original).expect("write foreign hook");
    git(
        &repo.root,
        &[
            "config",
            "core.hooksPath",
            clean_dir.to_str().expect("clean path is UTF-8"),
        ],
    );

    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("retry install");
    assert_eq!(
        fs::read_to_string(clean_dir.join(format!("{HOOK_FILE_NAME}{BACKUP_SUFFIX}")))
            .expect("read backup"),
        original
    );
    assert_eq!(check_hook_health(&repo.root), HookStatus::Healthy);
}

#[test]
fn uninstall_restores_the_original_hook_permissions() {
    use std::os::unix::fs::PermissionsExt;

    // 回归：备份曾被强行改成 0755，卸载后用户原本 0700 的 Hook 被静默放宽。
    let repo = TestRepo::new();
    let original = sentinel_hook(&repo.root.join("user-hook-ran.txt"));
    let hook = repo.write_foreign_hook(&original);
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).expect("narrow the mode");

    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("install hook");
    uninstall_hook(&repo.root).expect("uninstall hook");

    let mode = fs::metadata(repo.paths().hook)
        .expect("stat the restored hook")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700, "卸载后必须恢复用户原本的权限位");
}

#[test]
fn reinstall_upgrades_a_legacy_hook_in_place_without_backup() {
    let repo = TestRepo::new();
    repo.write_foreign_hook(&legacy_gitguard_hook());
    assert_eq!(check_hook_health(&repo.root), HookStatus::Outdated);

    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("upgrade hook");

    let paths = repo.paths();
    let script = fs::read_to_string(&paths.hook).expect("read hook");
    assert!(script.contains(&format!("{HOOK_VERSION_PREFIX} {HOOK_VERSION}")));
    assert_eq!(check_hook_health(&repo.root), HookStatus::Healthy);
    assert!(
        !paths.backup.exists(),
        "GitGuard 自己的旧版脚本不能被当成外来 Hook 备份"
    );
}

#[test]
fn uninstall_refuses_a_marker_only_hook_whose_cli_call_was_removed() {
    // 内容级校验：只剩标记、调用被剔的脚本不得被当成 GitGuard 文件随意删除。
    let repo = TestRepo::new();
    let tampered = format!("#!/bin/sh\n{HOOK_MARKER}\nexit 0\n");
    repo.write_foreign_hook(&tampered);

    assert!(matches!(
        uninstall_hook(&repo.root),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert_eq!(
        fs::read_to_string(repo.paths().hook).expect("read hook"),
        tampered,
        "被篡改的脚本必须原样保留，交由用户处理"
    );
}

#[test]
fn uninstall_removes_a_plain_hook_and_is_idempotent() {
    let repo = TestRepo::new();
    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("install hook");

    uninstall_hook(&repo.root).expect("uninstall hook");
    let paths = repo.paths();
    assert!(!paths.hook.exists(), "没有备份时应删除 Hook 文件");
    assert!(!paths.backup.exists());

    uninstall_hook(&repo.root).expect("uninstall should be idempotent");
    assert_eq!(check_hook_health(&repo.root), HookStatus::Missing);
}

#[test]
fn uninstall_restores_the_original_hook() {
    let repo = TestRepo::new();
    let original = sentinel_hook(&repo.root.join("user-hook-ran.txt"));
    repo.write_foreign_hook(&original);
    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("install hook");

    uninstall_hook(&repo.root).expect("uninstall hook");

    let paths = repo.paths();
    assert_eq!(
        fs::read_to_string(&paths.hook).expect("read restored hook"),
        original,
        "卸载后必须还原用户原本的 Hook"
    );
    assert!(!paths.backup.exists(), "还原之后备份不应继续存在");
}

#[test]
fn uninstall_restores_the_backup_when_the_hook_was_deleted_manually() {
    let repo = TestRepo::new();
    let original = sentinel_hook(&repo.root.join("user-hook-ran.txt"));
    repo.write_foreign_hook(&original);
    install_hook(&repo.root, &sample_binary(), sample_repository_id()).expect("install hook");
    fs::remove_file(repo.paths().hook).expect("delete hook manually");

    uninstall_hook(&repo.root).expect("uninstall restores backup");
    assert_eq!(
        fs::read_to_string(repo.paths().hook).expect("read restored hook"),
        original
    );
}

#[test]
fn uninstall_never_removes_a_hook_gitguard_did_not_install() {
    let repo = TestRepo::new();
    let foreign = "#!/bin/sh\n# user hook\nexit 0\n";
    repo.write_foreign_hook(foreign);

    assert!(matches!(
        uninstall_hook(&repo.root),
        Err(GitGuardError::InvalidInput(_))
    ));
    assert_eq!(
        fs::read_to_string(repo.paths().hook).expect("read hook"),
        foreign,
        "用户的 Hook 必须原样保留"
    );
}
