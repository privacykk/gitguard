use crate::repo::repo_canonical_path;
use crate::test_support::TestRepo;

use super::*;

/// 临时设置一个进程级环境变量，离开作用域时恢复原值。
///
/// 环境变量是进程级的，测试并行执行时其它线程也会看到；这里用 `Drop`
/// 保证即使断言 panic 也会恢复，且夹具里直接调用 Git 的地方同样清掉该变量。
struct EnvGuard {
    name: &'static str,
    previous: Option<std::ffi::OsString>,
}

impl EnvGuard {
    fn set(name: &'static str, value: &std::ffi::OsStr) -> Self {
        let previous = std::env::var_os(name);
        std::env::set_var(name, value);
        Self { name, previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(value) => std::env::set_var(self.name, value),
            None => std::env::remove_var(self.name),
        }
    }
}

#[test]
fn git_commands_drop_repository_redirecting_environment() {
    // 完整继承调用方环境时，`GIT_DIR` / `GIT_CONFIG_PARAMETERS` 之类可以把
    // Git 的仓库解析和配置读取定向到别处；这些变量必须被显式移除。
    let repo = TestRepo::new();
    let command = git_command(&repo.root);
    let removed: Vec<&std::ffi::OsStr> = command
        .get_envs()
        .filter(|(_name, value)| value.is_none())
        .map(|(name, _value)| name)
        .collect();

    for name in GIT_ENV_TO_REMOVE {
        assert!(
            removed.contains(&std::ffi::OsStr::new(name)),
            "{name} 应从 Git 的环境里移除"
        );
    }
}

#[test]
fn run_git_ignores_git_dir_from_the_callers_environment() {
    let target = TestRepo::new();
    let decoy = TestRepo::new();
    // 环境变量是进程级的：用 guard 保证测试结束（含 panic）时一定恢复。
    let _guard = EnvGuard::set("GIT_DIR", decoy.root.join(".git").as_os_str());

    let resolved = repo_canonical_path(&target.root).expect("resolve the repository root");
    assert_eq!(
        resolved,
        target
            .root
            .canonicalize()
            .expect("canonicalize target root"),
        "调用方的 GIT_DIR 不得把仓库解析定向到诱饵仓库"
    );
}
