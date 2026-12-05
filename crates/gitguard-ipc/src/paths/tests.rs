use std::path::Path;

use super::*;

#[test]
fn default_socket_path_points_into_the_app_directory() {
    let path = default_socket_path().expect("the config directory should be available");

    assert!(path.is_absolute());
    assert!(path.ends_with(
        Path::new(APP_DIR_NAME)
            .join(IPC_DIR_NAME)
            .join(SOCKET_FILE_NAME)
    ));
    assert_eq!(
        path.file_name().and_then(|name| name.to_str()),
        Some(SOCKET_FILE_NAME)
    );
}
