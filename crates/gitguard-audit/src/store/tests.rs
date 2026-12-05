//! `store` 的测试：共用夹具放在这里，用例按主题分到 `read` / `write` / `retention`。

mod read;
mod retention;
mod write;

use crate::event::{
    reason, AuditChannel, AuditEvent, AuditEventKind, AuditResult, AuditSubject, ConfigAuditAction,
    ConfigAuditEvent, IdentityAuditAction, IdentityAuditEvent,
};

fn tempdir() -> tempfile::TempDir {
    tempfile::tempdir().expect("temporary directory should be created")
}

fn event_at(timestamp_epoch_secs: u64, kind: AuditEventKind) -> AuditEvent {
    AuditSubject::new("/tmp/repo", None, "origin", "git@example.com:a/b.git", 1).event(
        timestamp_epoch_secs,
        kind,
        AuditResult::Pending,
        reason::CONFIRMATION_REQUIRED,
        None,
        AuditChannel::Desktop,
    )
}

fn identity_at(timestamp_epoch_secs: u64, action: IdentityAuditAction) -> IdentityAuditEvent {
    IdentityAuditEvent::new(
        timestamp_epoch_secs,
        action,
        "ok",
        Some("工作邮箱"),
        Some("identity-1"),
        Some("repository-1"),
    )
}

fn config_at(timestamp_epoch_secs: u64, action: ConfigAuditAction) -> ConfigAuditEvent {
    ConfigAuditEvent::new(
        timestamp_epoch_secs,
        action,
        "ok",
        Some("/tmp/repo"),
        Some("repository-1"),
        Some("repository-1"),
    )
}
