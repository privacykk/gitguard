//! 审计文件的有界读取与 JSONL 行解析。
//!
//! 读取只取尾部（超过上限时），坏行只计数跳过，截断出来的半行不计入坏行。
//! 这里不写文件，也不判断是否放行。

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use gitguard_core::{GitGuardError, Result};

use crate::event::{AuditEvent, ConfigAuditEvent, IdentityAuditEvent};

use super::MAX_READ_BYTES;

/// 读取审计文件的尾部。
#[derive(Debug, Default)]
pub struct AuditTail {
    /// 推送确认事件按「旧 → 新」排列，最多 `limit` 条。
    pub events: Vec<AuditEvent>,
    /// 身份 / 绑定变更事件，同样按「旧 → 新」排列。
    pub identity_events: Vec<IdentityAuditEvent>,
    /// 配置变更事件（仓库开关、分支规则、超时、紧急禁用），同样按「旧 → 新」排列。
    pub config_events: Vec<ConfigAuditEvent>,
    /// 无法解析的完整行数量（截断出来的半行不计入）。
    pub skipped_lines: usize,
    /// 文件超过读取上限，只读取了尾部。
    pub truncated: bool,
}

/// 读取审计文件尾部最多 `limit` 条事件。
///
/// - 文件不存在时返回空结果（首次运行属正常情况）；
/// - 超过 [`MAX_READ_BYTES`] 时只读尾部，并在结果里标记 `truncated`；
/// - 坏行只计数，不返回任何猜测出来的事件。
pub fn read_events_from(path: &Path, limit: usize) -> Result<AuditTail> {
    let (bytes, truncated) = match read_bounded(path, MAX_READ_BYTES) {
        Ok(Some(result)) => result,
        Ok(None) => return Ok(AuditTail::default()),
        Err(error) => return Err(error),
    };
    Ok(parse_tail(&bytes, limit, truncated))
}

/// 解析尾部内容；`truncated` 为真时丢弃第一段半行。
pub(super) fn parse_tail(bytes: &[u8], limit: usize, truncated: bool) -> AuditTail {
    let mut tail = AuditTail {
        truncated,
        ..AuditTail::default()
    };
    let mut events = Vec::new();
    let mut identity_events = Vec::new();
    let mut config_events = Vec::new();

    let mut lines = bytes.split(|byte| *byte == b'\n');
    if truncated {
        lines.next();
    }
    for line in lines {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        match parse_line(line) {
            Some(AuditLine::Push(event)) => events.push(event),
            Some(AuditLine::Identity(event)) => identity_events.push(event),
            Some(AuditLine::Config(event)) => config_events.push(event),
            None => tail.skipped_lines += 1,
        }
    }

    if events.len() > limit {
        events.drain(0..events.len() - limit);
    }
    if identity_events.len() > limit {
        identity_events.drain(0..identity_events.len() - limit);
    }
    if config_events.len() > limit {
        config_events.drain(0..config_events.len() - limit);
    }
    tail.events = events;
    tail.identity_events = identity_events;
    tail.config_events = config_events;
    tail
}

/// 一行 JSONL 解析出的记录类型。
pub(super) enum AuditLine {
    /// 推送确认事件（历史格式，没有 `line_kind` 标记）。
    Push(AuditEvent),
    /// 身份 / 绑定变更事件（带 `line_kind: "identity"`）。
    Identity(IdentityAuditEvent),
    /// 配置变更事件（带 `line_kind: "config"`）。
    Config(ConfigAuditEvent),
}

/// 解析一行 JSONL。
///
/// 先按推送事件解，再按身份事件、最后按配置事件解；都不匹配（或 `line_kind`
/// 不是已知标记）都返回 `None` 计入坏行——绝不猜内容。
pub(super) fn parse_line(line: &[u8]) -> Option<AuditLine> {
    let text = std::str::from_utf8(line).ok()?;
    if let Ok(event) = serde_json::from_str::<AuditEvent>(text) {
        return Some(AuditLine::Push(event));
    }
    if let Ok(event) = serde_json::from_str::<IdentityAuditEvent>(text) {
        if event.is_identity_line() {
            return Some(AuditLine::Identity(event));
        }
    }
    let event = serde_json::from_str::<ConfigAuditEvent>(text).ok()?;
    if event.is_config_line() {
        Some(AuditLine::Config(event))
    } else {
        None
    }
}

/// 读取文件（最多 `max_bytes` 字节）。
///
/// 返回 `None` 表示文件不存在；第二个元组项表示是否从中间截断。
pub(super) fn read_bounded(path: &Path, max_bytes: u64) -> Result<Option<(Vec<u8>, bool)>> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(GitGuardError::Io(format!(
                "could not open the audit log {}: {error}",
                path.display()
            )));
        }
    };

    let length = file
        .metadata()
        .map_err(|error| {
            GitGuardError::Io(format!(
                "could not stat the audit log {}: {error}",
                path.display()
            ))
        })?
        .len();
    if length == 0 {
        return Ok(Some((Vec::new(), false)));
    }

    let truncated = length > max_bytes;
    if truncated {
        file.seek(SeekFrom::Start(length - max_bytes))
            .map_err(|error| {
                GitGuardError::Io(format!(
                    "could not seek in the audit log {}: {error}",
                    path.display()
                ))
            })?;
    }

    // 用 `take` 把读取量钉死在 `max_bytes`：`metadata().len()` 与 `read_to_end`
    // 之间有窗口期，文件在这期间被追加大于上限时，直接 `read_to_end` 会读超上限。
    let mut bytes = Vec::new();
    file.take(max_bytes)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            GitGuardError::Io(format!(
                "could not read the audit log {}: {error}",
                path.display()
            ))
        })?;
    Ok(Some((bytes, truncated)))
}
