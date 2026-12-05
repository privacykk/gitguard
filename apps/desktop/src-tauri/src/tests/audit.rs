//! 审计日志读取与诊断摘要。

use super::*;

#[test]
fn audit_log_is_empty_before_any_push() {
    // 首次运行没有审计文件是正常情况，不应被渲染成错误。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let log = state.audit_log();

    assert!(log.events.is_empty());
    assert_eq!(log.skipped_lines, 0);
    assert!(!log.truncated);
    assert!(log.load_error.is_none());
    assert!(log.path.ends_with("audit.jsonl"));
    assert_eq!(log.retention_days, gitguard_audit::RETENTION_DAYS);
    assert_eq!(log.max_entries, gitguard_audit::MAX_RETENTION_ENTRIES);
}

#[test]
fn audit_log_lists_newest_first_and_counts_broken_lines() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let subject = gitguard_audit::AuditSubject::new(
        "/tmp/example-repository",
        Some("00000000-0000-4000-8000-000000000000"),
        "origin",
        "https://example.com/team/repo.git",
        1,
    );
    append_audit_event(
        &state,
        &subject,
        1_700_000_000,
        gitguard_audit::AuditEventKind::RequestCreated,
        gitguard_audit::AuditResult::Pending,
    );
    append_audit_event(
        &state,
        &subject,
        1_700_000_010,
        gitguard_audit::AuditEventKind::Confirmed,
        gitguard_audit::AuditResult::Allowed,
    );

    // 被改写或截断的行只计数跳过，不能被猜成一条事件。
    let existing = fs::read_to_string(&state.audit_path).expect("read audit log");
    fs::write(&state.audit_path, format!("{existing}not-json\n")).expect("append broken line");

    let log = state.audit_log();
    assert_eq!(log.events.len(), 2);
    assert_eq!(log.skipped_lines, 1);
    assert_eq!(log.events[0].event, "confirmed");
    assert_eq!(log.events[0].result, "allowed");
    assert_eq!(log.events[1].event, "request_created");
    assert!(log.events[0].timestamp.starts_with("2023-11-14T22:13:30"));
    assert!(log.load_error.is_none());

    // 前端按 camelCase 校验字段。
    let json = serde_json::to_value(&log).expect("audit log should serialize");
    assert!(json["events"][0].get("reasonCode").is_some());
    assert!(json["events"][0].get("reason_code").is_none());
    assert!(json.get("skippedLines").is_some());
}

#[test]
fn audit_log_reports_an_unreadable_file() {
    // 审计文件被目录占位：只能报「不可读」，不能假装「没有事件」。
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    fs::create_dir_all(&state.audit_path).expect("occupy the audit path with a directory");

    let log = state.audit_log();
    assert_eq!(log.load_error, Some(ERROR_AUDIT_UNREADABLE));
    assert!(log.events.is_empty());
}

#[test]
fn diagnostics_summary_hides_credentials_and_keeps_the_error_code() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let subject = gitguard_audit::AuditSubject::new(
        "/tmp/example-repository",
        Some("00000000-0000-4000-8000-000000000000"),
        "origin",
        "https://user:super-secret@example.com/team/repo.git",
        1,
    );
    append_audit_event(
        &state,
        &subject,
        1_700_000_000,
        gitguard_audit::AuditEventKind::RequestCreated,
        gitguard_audit::AuditResult::Pending,
    );

    let report = state.diagnostics(Some("request_invalid"));
    let text = report.render();

    assert!(text.contains("last_error_code: request_invalid"));
    assert!(text.contains("audit_entries: 1"));
    assert!(text.contains("https://***@example.com/team/repo.git"));
    assert!(!text.contains("super-secret"));
}

#[test]
fn export_diagnostics_writes_into_the_config_directory() {
    let temp = tempfile::tempdir().expect("create temporary directory");
    let state = temp_state(&temp);
    let report = state.diagnostics(None);
    let config_dir = state.audit_path.parent().expect("audit path has a parent");

    let path = gitguard_audit::export_report(&report, config_dir).expect("export diagnostics");

    assert_eq!(path.parent(), Some(temp.path()));
    let text = fs::read_to_string(&path).expect("read exported report");
    assert!(text.starts_with("gitguard diagnostics\n"));
}
