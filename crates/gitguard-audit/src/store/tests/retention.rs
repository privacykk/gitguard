use std::fs::{self, OpenOptions};
use std::io::Write;

use super::*;

use crate::store::{
    append_config_event_to, append_event_to, append_identity_event_to, audit_file_path,
    enforce_retention_at, read_events_from, MAX_RETENTION_ENTRIES, RETENTION_DAYS, SECONDS_PER_DAY,
};

#[test]
fn retention_keeps_fresh_identity_lines() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    let now = 1_700_000_000;
    let expired = identity_at(
        now - RETENTION_DAYS * SECONDS_PER_DAY - 1,
        IdentityAuditAction::IdentityDisabled,
    );
    let fresh = identity_at(now, IdentityAuditAction::IdentityEnabled);
    append_identity_event_to(&path, &expired).expect("append expired");
    append_identity_event_to(&path, &fresh).expect("append fresh");

    enforce_retention_at(&path, now).expect("apply retention");

    let tail = read_events_from(&path, 10).expect("read after cleanup");
    assert_eq!(tail.identity_events, vec![fresh]);
}

#[test]
fn retention_keeps_fresh_config_lines() {
    // 配置行与推送行共用保留策略；清理时不得把没超期的配置行当坏行删掉。
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    let now = 1_700_000_000;
    let expired = config_at(
        now - RETENTION_DAYS * SECONDS_PER_DAY - 1,
        ConfigAuditAction::RepositoryProtectionChanged,
    );
    let fresh = config_at(now, ConfigAuditAction::BranchRulesChanged);
    append_config_event_to(&path, &expired).expect("append expired");
    append_config_event_to(&path, &fresh).expect("append fresh");

    enforce_retention_at(&path, now).expect("apply retention");

    let tail = read_events_from(&path, 10).expect("read after cleanup");
    assert_eq!(tail.config_events, vec![fresh]);
    assert_eq!(tail.skipped_lines, 0);
}

#[test]
fn retention_drops_expired_and_malformed_lines() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    let now = 1_700_000_000;
    let expired = event_at(
        now - RETENTION_DAYS * SECONDS_PER_DAY - 1,
        AuditEventKind::Timeout,
    );
    let fresh = event_at(now, AuditEventKind::Confirmed);
    append_event_to(&path, &expired).expect("append expired");
    append_event_to(&path, &fresh).expect("append fresh");
    {
        let mut file = OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("open audit log");
        file.write_all(b"broken line\n").expect("write broken line");
    }

    enforce_retention_at(&path, now).expect("apply retention");

    let tail = read_events_from(&path, 10).expect("read after cleanup");
    assert_eq!(tail.events, vec![fresh]);
    assert_eq!(tail.skipped_lines, 0, "损坏行应已被清理");
}

#[test]
fn retention_keeps_the_newest_entries_above_the_limit() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    let now = 1_700_000_000;
    for index in 0..(MAX_RETENTION_ENTRIES + 5) {
        append_event_to(
            &path,
            &event_at(now + index as u64, AuditEventKind::Failure),
        )
        .expect("append");
    }

    enforce_retention_at(&path, now + MAX_RETENTION_ENTRIES as u64).expect("apply retention");

    let tail = read_events_from(&path, MAX_RETENTION_ENTRIES + 10).expect("read after cleanup");
    assert_eq!(tail.events.len(), MAX_RETENTION_ENTRIES);
    // 保留的是最后写入的 2000 条。
    assert_eq!(
        tail.events.last().expect("last event").timestamp_epoch_secs,
        now + (MAX_RETENTION_ENTRIES + 4) as u64
    );
}

#[test]
fn retention_does_not_rewrite_an_unchanged_file() {
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    append_event_to(&path, &event_at(1_700_000_000, AuditEventKind::Confirmed)).expect("append");
    let before = fs::metadata(&path)
        .expect("stat audit log")
        .modified()
        .expect("mtime");

    enforce_retention_at(&path, 1_700_000_100).expect("apply retention");

    let after = fs::metadata(&path)
        .expect("stat audit log")
        .modified()
        .expect("mtime");
    assert_eq!(before, after, "没有需要清理的内容时不应重写文件");
}

#[test]
fn concurrent_appends_and_retention_keep_every_fresh_line() {
    // 回归：追加与「读全量 → rename」的清理并发时，清理期间追加的行会随旧
    // inode 消失。两者现在在同一把进程内锁下执行，因此新鲜行一条都不能少。
    let dir = tempdir();
    let path = audit_file_path(dir.path());
    let now = 1_700_000_000;
    let expired_at = now - RETENTION_DAYS * SECONDS_PER_DAY - 1;
    let appends: u64 = 60;

    let fresh_successes = std::sync::atomic::AtomicUsize::new(0);
    let expired_successes = std::sync::atomic::AtomicUsize::new(0);

    std::thread::scope(|scope| {
        scope.spawn(|| {
            for index in 0..appends {
                // 一部分是过期行，保证清理真的要重写文件（因此会 rename）；
                // 其余是新鲜行，它们一条都不能丢。
                if index % 3 == 0 {
                    append_event_to(&path, &event_at(expired_at, AuditEventKind::Failure))
                        .expect("append expired event");
                    expired_successes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                } else {
                    append_event_to(&path, &event_at(now + index, AuditEventKind::Confirmed))
                        .expect("append fresh event");
                    fresh_successes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
        });
        scope.spawn(|| {
            for _ in 0..appends {
                enforce_retention_at(&path, now).expect("apply retention");
            }
        });
    });

    let appended_fresh = fresh_successes.load(std::sync::atomic::Ordering::Relaxed);
    let appended_expired = expired_successes.load(std::sync::atomic::Ordering::Relaxed);
    assert!(
        appended_fresh > 0 && appended_expired > 0,
        "测试前提：两类行都写入过"
    );

    let tail = read_events_from(&path, appends as usize * 2).expect("read after concurrency");
    let surviving_fresh = tail
        .events
        .iter()
        .filter(|event| event.timestamp_epoch_secs >= now)
        .count();
    assert_eq!(
        surviving_fresh, appended_fresh,
        "清理期间追加的新鲜行不得丢失"
    );
    assert_eq!(tail.skipped_lines, 0, "并发写不得产生损坏行");

    // 最终行数 ≥ append 成功数 − 清理删除数：清理只允许删掉过期的行。
    let raw_lines = fs::read_to_string(&path)
        .expect("read raw audit log")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();
    assert_eq!(raw_lines, tail.events.len(), "文件里不得有无法解析的行");
    assert!(
        raw_lines >= appended_fresh,
        "最终行数 {raw_lines} 少于保留下来的新鲜行 {appended_fresh}"
    );
}
