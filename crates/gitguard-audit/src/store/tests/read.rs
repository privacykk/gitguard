use std::fs::{self, OpenOptions};
use std::io::Write;

use super::*;

use crate::store::read::{parse_tail, read_bounded};
use crate::store::{
    append_config_event_to, append_event_to, append_identity_event_to, audit_file_path,
    read_events_from,
};

#[test]
fn appending_then_reading_round_trips_events() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    assert!(!path.exists(), "测试前提：文件不存在");

    let first = event_at(1_700_000_000, AuditEventKind::RequestCreated);
    let second = event_at(1_700_000_001, AuditEventKind::Confirmed);
    append_event_to(&path, &first).expect("append first");
    append_event_to(&path, &second).expect("append second");

    let tail = read_events_from(&path, 10).expect("read audit log");
    assert_eq!(tail.events, vec![first, second]);
    assert_eq!(tail.skipped_lines, 0);
    assert!(!tail.truncated);
}

#[test]
fn missing_file_reads_as_an_empty_tail() {
    let dir = tempdir();
    let tail = read_events_from(&audit_file_path(dir.path()), 10).expect("missing file is fine");
    assert!(tail.events.is_empty());
    assert!(!tail.truncated);
}

#[test]
fn limit_keeps_only_the_newest_events() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    for index in 0..5 {
        append_event_to(
            &path,
            &event_at(1_700_000_000 + index, AuditEventKind::Failure),
        )
        .expect("append");
    }

    let tail = read_events_from(&path, 2).expect("read tail");
    assert_eq!(tail.events.len(), 2);
    assert_eq!(tail.events[0].timestamp_epoch_secs, 1_700_000_003);
    assert_eq!(tail.events[1].timestamp_epoch_secs, 1_700_000_004);
}

#[test]
fn malformed_lines_are_counted_and_skipped() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    append_event_to(
        &path,
        &event_at(1_700_000_000, AuditEventKind::RequestCreated),
    )
    .expect("append");

    let mut file = OpenOptions::new()
        .append(true)
        .open(&path)
        .expect("open audit log");
    file.write_all(b"{ not json }\n\n")
        .expect("write malformed line");

    let tail = read_events_from(&path, 10).expect("read audit log");
    assert_eq!(tail.events.len(), 1);
    assert_eq!(tail.skipped_lines, 1);
}

#[test]
fn push_and_identity_lines_are_dispatched_by_shape() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    let push = event_at(1_700_000_000, AuditEventKind::Confirmed);
    let identity = identity_at(1_700_000_001, IdentityAuditAction::IdentityCreated);
    append_event_to(&path, &push).expect("append push line");
    append_identity_event_to(&path, &identity).expect("append identity line");

    let tail = read_events_from(&path, 10).expect("read audit log");
    assert_eq!(tail.events, vec![push]);
    assert_eq!(tail.identity_events, vec![identity]);
    assert_eq!(tail.skipped_lines, 0);
}

#[test]
fn a_line_with_an_unknown_marker_counts_as_malformed() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    let identity = identity_at(1_700_000_000, IdentityAuditAction::IdentityCreated);
    append_identity_event_to(&path, &identity).expect("append identity line");
    {
        let mut file = OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("open audit log");
        file.write_all(b"{\"line_kind\":\"other\",\"timestamp_epoch_secs\":1,\"action\":\"identity_created\",\"result_code\":\"ok\"}\n")
            .expect("write unknown marker");
    }

    let tail = read_events_from(&path, 10).expect("read audit log");
    assert!(tail.events.is_empty());
    assert_eq!(tail.identity_events, vec![identity]);
    assert_eq!(tail.skipped_lines, 1);
}

#[test]
fn push_identity_and_config_lines_are_dispatched_by_line_kind() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    let push = event_at(1_700_000_000, AuditEventKind::Confirmed);
    let identity = identity_at(1_700_000_001, IdentityAuditAction::IdentityCreated);
    let config = config_at(1_700_000_002, ConfigAuditAction::ConfirmationTimeoutChanged);
    append_event_to(&path, &push).expect("append push line");
    append_identity_event_to(&path, &identity).expect("append identity line");
    append_config_event_to(&path, &config).expect("append config line");

    let tail = read_events_from(&path, 10).expect("read audit log");
    assert_eq!(tail.events, vec![push], "配置行不得混进推送事件");
    assert_eq!(
        tail.identity_events,
        vec![identity],
        "配置行不得混进身份事件"
    );
    assert_eq!(tail.config_events, vec![config]);
    assert_eq!(tail.skipped_lines, 0);
}

#[test]
fn config_events_follow_their_own_read_limit() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    for index in 0..4 {
        append_config_event_to(
            &path,
            &config_at(
                1_700_000_000 + index,
                ConfigAuditAction::EmergencyPushChanged,
            ),
        )
        .expect("append");
    }

    let tail = read_events_from(&path, 1).expect("read tail");
    assert_eq!(tail.config_events.len(), 1);
    assert_eq!(tail.config_events[0].timestamp_epoch_secs, 1_700_000_003);
}

#[test]
fn a_config_marker_with_an_unknown_action_counts_as_malformed() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    {
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)
            .expect("open audit log");
        file.write_all(
            b"{\"line_kind\":\"config\",\"timestamp_epoch_secs\":1,\"action\":\"teleported\",\"result_code\":\"ok\"}\n",
        )
        .expect("write unknown config action");
    }

    let tail = read_events_from(&path, 10).expect("read audit log");
    assert!(tail.config_events.is_empty());
    assert_eq!(tail.skipped_lines, 1);
}

#[test]
fn identity_events_follow_their_own_read_limit() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    for index in 0..4 {
        append_identity_event_to(
            &path,
            &identity_at(1_700_000_000 + index, IdentityAuditAction::IdentityUpdated),
        )
        .expect("append");
    }

    let tail = read_events_from(&path, 1).expect("read tail");
    assert_eq!(tail.identity_events.len(), 1);
    assert_eq!(tail.identity_events[0].timestamp_epoch_secs, 1_700_000_003);
}

#[test]
fn oversized_files_are_read_from_the_tail_and_marked_truncated() {
    // 直接用私有函数验证截断语义，避免测试真的写 8 MiB。
    let line =
        serde_json::to_vec(&event_at(1_700_000_000, AuditEventKind::Failure)).expect("serialize");
    let mut bytes = b"{\"partial\":".to_vec();
    bytes.push(b'\n');
    bytes.extend_from_slice(&line);
    bytes.push(b'\n');

    let tail = parse_tail(&bytes, 10, true);
    assert!(tail.truncated);
    assert_eq!(tail.events.len(), 1);
    assert_eq!(tail.skipped_lines, 0, "截断出来的半行不应算作损坏行");
}

#[test]
fn read_bounded_never_reads_past_the_limit() {
    // 回归：先 stat 再 `read_to_end` 的旧写法在窗口期文件变大时会读超上限；
    // `take` 必须把读取量钉死在传入的上限内。
    let dir = tempdir();
    let path = dir.path().join("audit.jsonl");
    let line =
        serde_json::to_vec(&event_at(1_700_000_000, AuditEventKind::Failure)).expect("serialize");
    let mut content = Vec::new();
    for _ in 0..20 {
        content.extend_from_slice(&line);
        content.push(b'\n');
    }
    fs::write(&path, &content).expect("write audit log");
    assert!(content.len() as u64 > 16, "测试前提：内容大于上限");

    let (bytes, truncated) = read_bounded(&path, 16)
        .expect("read the audit log")
        .expect("file exists");
    assert!(truncated, "内容超过上限时应标记截断");
    assert!(
        bytes.len() as u64 <= 16,
        "读取量不得超过上限，实际 {} 字节",
        bytes.len()
    );

    // 未截断时读到的是完整内容。
    let (bytes, truncated) = read_bounded(&path, content.len() as u64 + 1)
        .expect("read the audit log")
        .expect("file exists");
    assert!(!truncated);
    assert_eq!(bytes, content);
}
