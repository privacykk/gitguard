use std::fs;

use super::*;

use crate::store::write::write_new_private;
use crate::store::{append_event_to, audit_file_path};

#[cfg(unix)]
#[test]
fn audit_file_is_private() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir();
    let path = audit_file_path(dir.path());
    append_event_to(&path, &event_at(1_700_000_000, AuditEventKind::Confirmed)).expect("append");

    let mode = fs::metadata(&path)
        .expect("stat audit log")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn writing_a_new_private_file_refuses_to_overwrite() {
    let dir = tempdir();
    let path = dir.path().join("diagnostics.txt");
    write_new_private(&path, b"first").expect("create export");
    assert!(
        write_new_private(&path, b"second").is_err(),
        "不得覆盖已有文件"
    );
}
