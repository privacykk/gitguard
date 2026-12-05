//! 审计文件的追加写、读取与保留清理。
//!
//! 文件是 JSONL：一行一个事件，追加写、不重排历史行。读取时坏行只计数跳过，
//! 不影响其它事件；保留策略在每次写入后执行，按「30 天 / 2000 条」裁剪。
//!
//! 安全约定：
//! - 文件权限在 Unix 上固定为 `0600`；
//! - 写入失败向上返回错误，由调用方只写 `stderr`，绝不改变放行判断；
//! - 清理使用「同目录临时文件 + rename」，避免留下半截文件；
//! - 读取大文件时只取尾部，并丢弃截断出来的半行；
//! - 同一进程内的追加与保留清理互斥（见 [`AUDIT_FILE_LOCK`]）。
//!
//! 并发语义：追加本身是 `O_APPEND` 的单次写入，多进程同时追加不会互相覆盖；
//! 但「读全量 → 写临时文件 → rename」的清理与别的进程的追加之间没有跨进程锁，
//! 清理期间其它进程追加的行可能随旧 inode 一起消失。审计不是信任边界（写入
//! 失败只影响可观测性，不改变任何放行判断），该残余窗口已记在
//! `docs/SECURITY.md` 的「已知削弱点」。
//!
//! ## 模块划分
//!
//! - `read`：有界读取、JSONL 行解析与坏行 / 截断标记。
//! - `write`：`0600` 权限打开、原子写（临时文件 + rename）与权限收紧。
//! - `tests`：本模块的测试，按 `read` / `write` / `retention` 分主题。
//!
//! 公开路径保持不变：本模块重新导出 `read` / `write` 里的公开项。

mod read;
mod write;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;

use gitguard_core::{GitGuardError, Result};

use crate::event::{AuditEvent, ConfigAuditEvent, IdentityAuditEvent};

use read::{parse_line, read_bounded, AuditLine};
use write::{open_private_append, write_atomic_private};

pub use read::{read_events_from, AuditTail};
pub(crate) use write::write_new_private;

/// 审计文件名，与 `config.json` 放在同一目录。
pub const AUDIT_FILE_NAME: &str = "audit.jsonl";

/// 保留天数；超期事件在清理时删除。
pub const RETENTION_DAYS: u64 = 30;

/// 保留条数上限；超过时只留最新的记录。
pub const MAX_RETENTION_ENTRIES: usize = 2000;

/// 单次读取上限：防止被篡改的超大文件拖垮界面。
pub const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;

/// 清理时最多读取的字节数；超出部分只保留尾部。
pub const MAX_COMPACT_BYTES: u64 = 32 * 1024 * 1024;

const SECONDS_PER_DAY: u64 = 24 * 60 * 60;

/// 进程内的审计文件锁：追加与保留清理必须互斥。
///
/// [`enforce_retention_at`] 的「读全量 → 临时文件 → rename」与 [`append_line`]
/// 无锁并发时，清理读到快照之后、rename 之前追加的行会随旧 inode 一起消失。
/// 这里用一把进程内互斥量把两者串起来，保证同一进程（CLI 一次 push、桌面端
/// 写身份事件）不会互相丢行。
///
/// 取舍：本 crate 没有文件锁依赖（`fs2` / `libc` 之类），为不引入新依赖，
/// 锁只覆盖当前进程；跨进程的「桌面端清理 vs 终端 push 追加」仍可能丢行，
/// 这是审计可观测性的残余缺口，不涉及任何放行判断，取舍需同步到
/// `docs/SECURITY.md` 的「已知削弱点」。
static AUDIT_FILE_LOCK: Mutex<()> = Mutex::new(());

/// 获取审计文件锁；持锁线程 panic 时复用内部值，绝不因为锁中毒而 panic 或跳过写入。
fn lock_audit_file() -> MutexGuard<'static, ()> {
    AUDIT_FILE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 返回审计文件路径（`<配置目录>/audit.jsonl`）。
pub fn audit_file_path(config_dir: &Path) -> PathBuf {
    config_dir.join(AUDIT_FILE_NAME)
}

/// 追加一条推送确认事件并立即刷盘。
///
/// 目录不存在时自动创建；Unix 上文件权限固定为 `0600`。
pub fn append_event_to(path: &Path, event: &AuditEvent) -> Result<()> {
    append_line(path, event)
}

/// 追加一条身份 / 绑定变更事件。
///
/// 与推送事件共用一个 JSONL 文件，靠行上的 `line_kind` 标记区分；
/// 写入失败同样只向上返回错误，调用方不得因此改变配置结果或退出码。
pub fn append_identity_event_to(path: &Path, event: &IdentityAuditEvent) -> Result<()> {
    append_line(path, event)
}

/// 追加一条配置变更事件（仓库开关、分支规则、超时、紧急禁用）。
///
/// 与推送事件、身份事件共用一个 JSONL 文件，靠行上的 `line_kind` 标记区分；
/// 写入失败同样只向上返回错误，调用方不得因此改变配置结果或退出码。
pub fn append_config_event_to(path: &Path, event: &ConfigAuditEvent) -> Result<()> {
    append_line(path, event)
}

/// 把一条记录序列化成单行 JSON 后追加到审计文件。
fn append_line(path: &Path, event: &impl Serialize) -> Result<()> {
    // 与保留清理互斥：清理的 rename 之后不能有行落在旧 inode 上。
    let _guard = lock_audit_file();

    let parent = path.parent().ok_or_else(|| {
        GitGuardError::Internal(format!(
            "audit path {} has no parent directory",
            path.display()
        ))
    })?;
    fs::create_dir_all(parent).map_err(|error| {
        GitGuardError::Io(format!(
            "could not create the audit directory {}: {error}",
            parent.display()
        ))
    })?;

    let mut line = serde_json::to_string(event).map_err(|error| {
        GitGuardError::Internal(format!("could not serialize an audit event: {error}"))
    })?;
    line.push('\n');

    let mut file = open_private_append(path)?;
    file.write_all(line.as_bytes()).map_err(|error| {
        GitGuardError::Io(format!(
            "could not write the audit log {}: {error}",
            path.display()
        ))
    })?;
    // 不调用 sync_all：审计不是安全边界，避免每次推送都等待磁盘。
    file.flush().map_err(|error| {
        GitGuardError::Io(format!(
            "could not flush the audit log {}: {error}",
            path.display()
        ))
    })
}

/// 按保留策略裁剪审计文件；没有需要删除的内容时不重写文件。
///
/// 清理失败只应记录错误，不应影响推送结果。整个「读全量 → rename」区间持有
/// 进程内的审计文件锁，因此同进程的追加不会在清理期间丢行。
pub fn enforce_retention_at(path: &Path, now_epoch_secs: u64) -> Result<()> {
    let _guard = lock_audit_file();

    let (bytes, truncated) = match read_bounded(path, MAX_COMPACT_BYTES) {
        Ok(Some(result)) => result,
        Ok(None) => return Ok(()),
        Err(error) => return Err(error),
    };

    let cutoff = now_epoch_secs.saturating_sub(RETENTION_DAYS * SECONDS_PER_DAY);
    let mut kept: Vec<&[u8]> = Vec::new();
    let mut removed_any = truncated;

    let mut lines = bytes.split(|byte| *byte == b'\n');
    if truncated {
        // 从文件中部截出来的第一段不是完整行，直接丢弃。
        lines.next();
    }
    for line in lines {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        match parse_line(line) {
            Some(AuditLine::Push(event)) if event.timestamp_epoch_secs >= cutoff => kept.push(line),
            Some(AuditLine::Identity(event)) if event.timestamp_epoch_secs >= cutoff => {
                kept.push(line)
            }
            Some(AuditLine::Config(event)) if event.timestamp_epoch_secs >= cutoff => {
                kept.push(line)
            }
            _ => removed_any = true,
        }
    }

    if kept.len() > MAX_RETENTION_ENTRIES {
        let excess = kept.len() - MAX_RETENTION_ENTRIES;
        kept.drain(0..excess);
        removed_any = true;
    }

    if !removed_any {
        return Ok(());
    }

    let mut content = Vec::new();
    for line in kept {
        content.extend_from_slice(line);
        content.push(b'\n');
    }
    write_atomic_private(path, &content)
}

#[cfg(test)]
mod tests;
