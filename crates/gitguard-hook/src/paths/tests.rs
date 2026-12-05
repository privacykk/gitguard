use super::*;

use crate::test_support::TestRepo;

#[test]
fn hook_paths_use_the_repository_hooks_directory() {
    let repo = TestRepo::new();
    let paths = repo.paths();

    assert!(paths.hooks_dir.is_absolute());
    assert_eq!(paths.hook, paths.hooks_dir.join(HOOK_FILE_NAME));
    assert_eq!(
        paths.backup,
        paths
            .hooks_dir
            .join(format!("{HOOK_FILE_NAME}{BACKUP_SUFFIX}"))
    );
}
