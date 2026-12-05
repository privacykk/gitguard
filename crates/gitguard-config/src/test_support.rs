//! 各模块测试共用的构造辅助；只在测试构建里编译。

use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::store::CONFIG_FILE_NAME;

/// 生成一个新的仓库 id；真实调用方由桌面端生成，测试里同样只关心形状。
pub(crate) fn new_id() -> String {
    Uuid::new_v4().to_string()
}

/// 在临时目录里拼出与真实配置同名的文件路径。
/// 测试绝不触碰用户真实的配置目录。
pub(crate) fn temp_config_path(dir: &Path) -> PathBuf {
    dir.join(CONFIG_FILE_NAME)
}

pub(crate) fn tempdir() -> tempfile::TempDir {
    tempfile::tempdir().expect("temporary directory should be created")
}
