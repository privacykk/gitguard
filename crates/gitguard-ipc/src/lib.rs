//! GitGuard 本地 IPC：Hook（CLI）与桌面端通过 Unix Domain Socket 交换推送确认请求。
//!
//! 协议非常简单：每条消息是一个 JSON 对象，以换行符 `\n` 结尾；一条连接只处理
//! 一次「请求 → 响应」，处理完就关闭。这样既不需要帧长度前缀，也方便用
//! `BufRead::read_line` 逐行读取。
//!
//! 依赖方向是 `gitguard-cli / gitguard-desktop → gitguard-ipc → gitguard-core`。
//! 本 crate 只负责「传输」，不做任何策略判断：策略与最终放行决定必须留在
//! `gitguard-policy` / `gitguard-cli` 里。任何通信失败都返回
//! [`GitGuardError::IpcError`](gitguard_core::GitGuardError::IpcError)，调用方必须把它当作
//! 拒绝处理（fail-closed）。
//!
//! 平台支持：仅 Unix（macOS、Linux）。Windows 需要另行实现命名管道。
//!
//! 权限边界：socket 放在只有属主可进入（`0700`）的目录里。这是「同机其它用户
//! 无法连接」的真正依据——macOS / BSD 不强制 Unix Domain Socket 文件的权限位，
//! 只靠 `0600` 挡不住别的用户；Linux 上还会额外把 socket 文件收紧为 `0600`。

mod client;
mod paths;
mod protocol;
mod server;

#[cfg(test)]
mod test_support;

pub use client::send_confirmation_request;
pub use paths::default_socket_path;
pub use server::{IpcHandler, IpcServer};
