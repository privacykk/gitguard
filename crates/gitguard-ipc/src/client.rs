//! 客户端：向桌面端发送推送确认请求并等待响应（CLI / Hook 使用）。

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use gitguard_core::{GitGuardError, PushConfirmationRequest, PushConfirmationResponse, Result};

use crate::protocol::{MAX_MESSAGE_BYTES, WRITE_TIMEOUT};

/// 向桌面端发送一次推送确认请求，并等待响应（CLI / Hook 使用）。
///
/// 超时语义（如实说明，别指望这里没做的保护）：
/// - `timeout` 只限制**等待响应**的读取时间；
/// - 写入有独立的 30 秒超时；
/// - **建立连接没有超时**：`UnixStream::connect` 是阻塞调用，对端没在监听时
///   内核立刻返回 `ECONNREFUSED`，只有在对端监听队列已满等极端情况下才可能
///   长时间阻塞（现实可达性低）。需要严格上限时应在调用方另起线程做看门狗，
///   本函数不做这种包装，也不会把「连接卡住」误当成确认。
///
/// 任何失败——桌面端没运行、超时、响应不是合法 JSON——都返回
/// [`GitGuardError::IpcError`]，调用方必须按拒绝处理。
pub fn send_confirmation_request(
    socket_path: &Path,
    request: &PushConfirmationRequest,
    timeout: Duration,
) -> Result<PushConfirmationResponse> {
    let stream = UnixStream::connect(socket_path).map_err(|error| {
        GitGuardError::IpcError(format!(
            "could not connect to the GitGuard desktop app: {error}"
        ))
    })?;

    stream.set_read_timeout(Some(timeout)).map_err(|error| {
        GitGuardError::IpcError(format!("failed to set the IPC read timeout: {error}"))
    })?;
    stream
        .set_write_timeout(Some(WRITE_TIMEOUT))
        .map_err(|error| {
            GitGuardError::IpcError(format!("failed to set the IPC write timeout: {error}"))
        })?;

    let json = serde_json::to_string(request).map_err(|error| {
        GitGuardError::Internal(format!(
            "failed to serialize the push confirmation request: {error}"
        ))
    })?;

    let mut writer = &stream;
    writeln!(writer, "{json}").map_err(|error| {
        GitGuardError::IpcError(format!(
            "failed to send the push confirmation request: {error}"
        ))
    })?;
    writer.flush().map_err(|error| {
        GitGuardError::IpcError(format!(
            "failed to flush the push confirmation request: {error}"
        ))
    })?;

    let mut response_line = String::new();
    let mut reader = BufReader::new(&stream).take(MAX_MESSAGE_BYTES);
    reader.read_line(&mut response_line).map_err(|error| {
        GitGuardError::IpcError(format!(
            "failed to read the push confirmation response: {error}"
        ))
    })?;

    // 对端在没回包的情况下关闭连接时，`read_line` 会成功但读到空串；
    // 这绝不能被当成「用户已确认」。
    if response_line.trim().is_empty() {
        return Err(GitGuardError::IpcError(
            "the desktop app closed the connection without a response".to_string(),
        ));
    }

    serde_json::from_str(&response_line).map_err(|error| {
        GitGuardError::IpcError(format!(
            "the desktop app returned an invalid response: {error}"
        ))
    })
}

#[cfg(test)]
mod tests;
