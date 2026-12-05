//! 终端内的推送确认界面。
//!
//! `pre-push` Hook 的 stdin 已经被 Git 用来传 ref 列表，读完就没有了，
//! 因此这里不能从 stdin 读用户输入，而是单独打开控制终端（`/dev/tty`）。
//! 也正因为如此，「能不能打开控制终端」天然区分了两类调用方：
//!
//! - 终端里执行 `git push`：可以交互，直接在这里展示并确认；
//! - SourceTree / VS Code / CI 等图形客户端：没有控制终端，只能降级到桌面端确认。
//!
//! 安全约定：
//! - 展示内容来自仓库（ref 名、提交标题），写进终端前必须过滤控制字符，
//!   否则仓库内容可以借助终端转义序列干扰界面；
//! - remote URL 可能带用户名和密码，展示前做脱敏；
//! - 超时、EOF、读失败一律按「取消」处理，绝不默认放行。
//!
//! 模块划分（只搬代码，不改行为）：
//! - `render`：把预览渲染成待展示的文本行（脱敏、过滤控制字符、配色、分页提示）；
//! - `input`：分页展示并解释用户输入（`y`/`yes`、翻页、未知输入）。

mod input;
mod render;

use std::fs::{File, OpenOptions};
use std::io::BufReader;
use std::sync::mpsc;
use std::time::Duration;

use gitguard_core::{CommitInfo, GitGuardError, RefUpdate, Result};

use input::interact;
use render::{render, Paint};

/// 一个待推送 ref 及其提交列表，用于终端展示。
pub(crate) struct PreviewRef {
    pub update: RefUpdate,
    pub commits: Vec<CommitInfo>,
    /// 本次更新会丢弃远端已有的提交（非快进），仅用于风险提示。
    pub rewrites_history: bool,
}

/// 终端确认所需的全部展示数据。
pub(crate) struct Preview {
    pub repository_path: String,
    pub remote_name: String,
    pub remote_url: String,
    pub refs: Vec<PreviewRef>,
}

/// 用户在终端里的决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    /// 用户输入了 `yes`。
    Confirmed,
    /// 用户输入了 `no`、读到 EOF，或终端读写出错。
    Declined,
    /// 在配置的超时时间内没有任何决定。
    TimedOut,
}

/// 在控制终端上展示请求并等待用户决定。
///
/// - 没有控制终端时返回 `Ok(None)`（图形客户端、CI、被重定向等），
///   调用方应当降级到桌面端确认；
/// - 有终端时先调用 `build_preview` 取展示数据：收集失败直接返回错误，
///   不会出现「列不出要推什么却让用户盲签」的情况；
/// - 返回 `Some` 时三种决定都必须被当成本次 push 的最终结果，
///   不能因为超时或取消而放行。
pub(crate) fn confirm_with<F>(build_preview: F, timeout: Duration) -> Result<Option<Decision>>
where
    F: FnOnce() -> Result<Preview>,
{
    // 先看 Git 的输出去向：只有 stdout/stderr 里至少一个是终端，才说明
    // 有人真的看着这个终端。图形客户端、CI 与后台脚本会把两者都重定向成
    // 管道，即使它们碰巧继承了控制终端，也不应该弹出一个没人看的确认界面。
    if !has_interactive_output() {
        return Ok(None);
    }
    let Some(tty) = open_control_terminal() else {
        return Ok(None);
    };
    // 只有在确实存在控制终端时才去执行 git log，无终端场景不做无用功。
    let preview = build_preview()?;
    // 克隆一个句柄用于读取，原句柄留给写入。
    let reader = tty.try_clone().map_err(|error| {
        GitGuardError::Io(format!("could not duplicate the terminal handle: {error}"))
    })?;
    let paint = Paint::for_terminal();
    let lines = render(&preview, &paint);

    // 读取用户输入是阻塞的，放到单独线程里，主线程用超时等待。
    // 超时后进程很快就会退出，阻塞中的线程会随进程一起结束。
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let decision = interact(BufReader::new(reader), tty, &lines, &paint);
        let _ = sender.send(decision);
    });

    match receiver.recv_timeout(timeout) {
        Ok(decision) => Ok(Some(decision)),
        Err(_) => Ok(Some(Decision::TimedOut)),
    }
}

/// 当前进程是否有可交互的控制终端。
///
/// CLI 在记录 `request_created` 审计事件之前调用：只有确定能在终端里确认时，
/// 才把本次请求记为终端通道；否则记为桌面端通道。判断条件与 [`confirm_with`]
/// 完全一致（stdout/stderr 至少一个是终端，且能打开 `/dev/tty`）。
pub(crate) fn is_available() -> bool {
    has_interactive_output() && open_control_terminal().is_some()
}

/// stdout 或 stderr 是否至少有一个连着终端。
///
/// 在终端里执行 `git push` 时两者通常都是终端；SourceTree、VS Code、CI
/// 会把它们重定向成管道。stdin 不能参与判断：Hook 的 stdin 始终是 Git
/// 写入 ref 列表的管道。
fn has_interactive_output() -> bool {
    use std::io::IsTerminal;

    std::io::stdout().is_terminal() || std::io::stderr().is_terminal()
}

/// 打开当前进程的控制终端。
///
/// Unix 下是 `/dev/tty`：它指向进程所属的控制终端，与 stdin/stdout 是否被
/// 重定向无关。图形客户端启动的 Git 通常没有控制终端，这里会失败，从而
/// 自动降级到桌面端确认。
#[cfg(unix)]
fn open_control_terminal() -> Option<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()
}

/// Windows 需要另外实现（`CONIN$` / `CONOUT$`），当前版本一律返回 `None`，
/// 调用方因此降级到桌面端确认，仍然保持 fail-closed。
#[cfg(not(unix))]
fn open_control_terminal() -> Option<File> {
    None
}
