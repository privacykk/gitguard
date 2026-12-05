use std::time::SystemTime;

use super::*;
use crate::model::GlobalConfig;
use crate::repository::add_or_update_repo;
use crate::test_support::{new_id, temp_config_path, tempdir};

#[test]
fn config_file_path_lives_in_config_dir() {
    let dir = config_dir().expect("platform config dir should be resolvable");
    let file = config_file_path().expect("config file path should be resolvable");

    assert!(file.is_absolute());
    assert_eq!(Some(dir.as_path()), file.parent());
    assert_eq!(
        file.file_name().and_then(|name| name.to_str()),
        Some(CONFIG_FILE_NAME)
    );

    let expected_dir_name = if cfg!(target_os = "macos") {
        "dev.gitguard.desktop"
    } else {
        "gitguard"
    };
    assert_eq!(
        dir.file_name().and_then(|name| name.to_str()),
        Some(expected_dir_name)
    );
}

#[test]
fn load_config_returns_default_when_file_is_missing() {
    let dir = tempdir();
    let path = temp_config_path(dir.path());
    assert!(!path.exists(), "测试前提：文件不存在");

    let config = load_config_from(&path).expect("缺失文件应回落到默认配置");
    assert_eq!(config, AppConfig::default());
    assert!(!path.exists(), "加载缺失文件不得创建文件");
}

#[test]
fn save_config_then_load_config_round_trips() {
    let dir = tempdir();
    let path = temp_config_path(dir.path());

    let mut config = AppConfig {
        global: GlobalConfig {
            confirmation_timeout_seconds: 42,
            ..GlobalConfig::default()
        },
        ..AppConfig::default()
    };
    add_or_update_repo(&mut config, "/repos/a".into(), new_id(), true);

    save_config_to(&config, &path).expect("保存应成功");
    assert!(path.exists(), "正式文件应已写入");

    let loaded = load_config_from(&path).expect("刚保存的配置应能加载");
    assert_eq!(loaded, config);
}

#[test]
fn save_config_is_atomic_and_leaves_no_temporary_file() {
    let dir = tempdir();
    let path = temp_config_path(dir.path());

    save_config_to(&AppConfig::default(), &path).expect("第一次保存应成功");
    // 第二次保存会覆盖已存在的文件，同样不能留下临时文件。
    save_config_to(&AppConfig::default(), &path).expect("覆盖保存应成功");

    let mut names: Vec<String> = fs::read_dir(dir.path())
        .expect("应能列出临时目录")
        .map(|entry| {
            entry
                .expect("目录项应可读取")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(names, vec![CONFIG_FILE_NAME.to_string()]);
}

#[test]
fn concurrent_writers_never_tear_the_config_file() {
    // 回归：固定临时文件名曾让两个写者交错写同一个 inode，rename 之后可能是撕裂 JSON，
    // 之后每次 load 都报错、所有推送卡在 fail-closed。
    let dir = tempdir();
    let path = temp_config_path(dir.path());

    let mut first = AppConfig::default();
    first.global.confirmation_timeout_seconds = 30;
    let mut second = AppConfig::default();
    second.global.confirmation_timeout_seconds = 60;

    let handles: Vec<_> = [first.clone(), second.clone()]
        .into_iter()
        .map(|config| {
            let path = path.clone();
            std::thread::spawn(move || {
                for _ in 0..100 {
                    save_config_to(&config, &path).expect("并发保存应成功");
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("写线程不应 panic");
    }

    let loaded = load_config_from(&path).expect("并发写入之后配置仍必须能加载");
    assert!(
        loaded == first || loaded == second,
        "最终内容必须是某一次完整写入，而不是两个写者拼出来的"
    );

    let leftovers: Vec<String> = fs::read_dir(dir.path())
        .expect("应能列出临时目录")
        .map(|entry| {
            entry
                .expect("目录项应可读取")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| is_temp_file_name(name))
        .collect();
    assert!(
        leftovers.is_empty(),
        "正常结束后不应留下临时文件：{leftovers:?}"
    );
}

#[test]
fn save_cleans_up_stale_temporary_files_but_keeps_fresh_ones() {
    let dir = tempdir();
    let path = temp_config_path(dir.path());

    let stale = dir
        .path()
        .join(format!("{TEMP_FILE_PREFIX}999999.0{TEMP_FILE_SUFFIX}"));
    fs::write(&stale, b"half written").expect("写入残留临时文件");
    let stale_file = fs::OpenOptions::new()
        .write(true)
        .open(&stale)
        .expect("以写方式打开残留临时文件");
    stale_file
        .set_modified(SystemTime::now() - Duration::from_secs(600))
        .expect("把残留临时文件的修改时间推到过去");

    // 刚创建、可能还有写者在用的临时文件必须保留。
    let fresh = dir
        .path()
        .join(format!("{TEMP_FILE_PREFIX}999998.0{TEMP_FILE_SUFFIX}"));
    fs::write(&fresh, b"in flight").expect("写入新鲜临时文件");

    save_config_to(&AppConfig::default(), &path).expect("保存应成功");

    assert!(!stale.exists(), "崩溃残留的临时文件应被清理");
    assert!(fresh.exists(), "刚写入的临时文件不能当成残留删掉");
}

#[cfg(unix)]
#[test]
fn saved_config_is_private_to_the_current_user() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir();
    let path = temp_config_path(dir.path());

    save_config_to(&AppConfig::default(), &path).expect("保存应成功");
    // 第二次保存会覆盖已存在的文件（rename 不继承旧权限），同样必须是 0600。
    save_config_to(&AppConfig::default(), &path).expect("覆盖保存应成功");

    let mode = fs::metadata(&path)
        .expect("stat config")
        .permissions()
        .mode();
    assert_eq!(
        mode & 0o777,
        0o600,
        "配置里的 remote 快照可能内嵌凭据，必须只对当前用户可读写"
    );
}

#[test]
fn save_config_creates_missing_directory() {
    let dir = tempdir();
    // 使用两层尚不存在的子目录，验证 create_dir_all 的行为。
    let path = dir
        .path()
        .join("nested")
        .join("config")
        .join(CONFIG_FILE_NAME);

    save_config_to(&AppConfig::default(), &path).expect("应自动创建目录并保存");
    assert!(path.exists());
}

#[test]
fn malformed_config_file_is_rejected() {
    let dir = tempdir();
    let path = temp_config_path(dir.path());
    fs::write(&path, b"{ this is not json }").expect("应能写入测试文件");

    assert!(
        matches!(load_config_from(&path), Err(GitGuardError::InvalidInput(_))),
        "损坏的 JSON 必须报 InvalidInput，不能用默认值静默覆盖"
    );
}

#[test]
fn unsupported_schema_version_is_rejected() {
    let dir = tempdir();
    let path = temp_config_path(dir.path());

    let config = AppConfig {
        schema_version: SCHEMA_VERSION + 1,
        ..AppConfig::default()
    };
    save_config_to(&config, &path).expect("保存应成功");

    assert!(
        matches!(load_config_from(&path), Err(GitGuardError::InvalidInput(_))),
        "版本不认识时应报 InvalidInput"
    );
}
