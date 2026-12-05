//! 传输协议约束：一条消息的最大字节数，以及两端读请求 / 写响应的超时。
//!
//! 消息体本身是 `gitguard-core` 的请求 / 响应类型，按「一行 JSON + `\n`」编解码；
//! 这里只放分帧上限与等待上限，供 `server` 与 `client` 共用。

use std::time::Duration;

/// 单条消息允许的最大字节数（64 KiB）。
///
/// 确认请求只包含 ref 列表等短文本，正常远小于这个上限。设置上限是为了防止
/// 对端（或本机上的恶意进程）发送无限长的数据把内存撑爆；超过上限的消息会
/// 解析失败，连接被直接关闭，属于 fail-closed。
pub(crate) const MAX_MESSAGE_BYTES: u64 = 64 * 1024;

/// 服务端等待一个连接发来请求的最长时间（5 分钟）。
///
/// 用户可能在确认弹窗上停留很久，但无限等待会永久占用线程，因此必须有上限。
pub(crate) const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(300);

/// 写响应的超时时间；响应很小，30 秒足够，写不出去说明对端已经异常。
pub(crate) const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
