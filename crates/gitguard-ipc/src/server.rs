//! 服务端：监听生命周期、连接处理与 panic 隔离（桌面端使用）。

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gitguard_core::{GitGuardError, PushConfirmationRequest, PushConfirmationResponse, Result};

use crate::paths::SOCKET_DIR_MODE;
use crate::protocol::{MAX_MESSAGE_BYTES, REQUEST_READ_TIMEOUT, WRITE_TIMEOUT};

mod permissions;

use permissions::configure_listener;

/// panic 日志里保留的最大字符数，避免把整段 panic 内容写进 `stderr`。
const PANIC_MESSAGE_CHARS: usize = 200;

/// 监听线程在 `accept` 返回 `WouldBlock` 后的轮询间隔。
///
/// 监听 socket 被设为非阻塞，才能定期检查关闭标志；50 毫秒的延迟对人工确认
/// 场景完全无感，也不会空转占满 CPU。
const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// 监听出现其他错误后的退避时间，避免错误持续发生时忙等。
const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(100);

/// IPC 请求处理器。
///
/// 桌面端实现这个 trait，把 Hook 发来的请求变成用户在界面上的确认操作，并
/// 返回 [`PushConfirmationResponse`]。注意：这里返回的响应只是「传输结果」，
/// Hook 侧仍只认 [`gitguard_core::ConfirmationDecision::Confirmed`]，
/// 其余取值一律按拒绝处理。
pub trait IpcHandler: Send + Sync + 'static {
    /// 处理一次推送确认请求。
    ///
    /// 实现方不要 panic：panic 只会让处理该连接的线程退出，Hook 收不到响应，
    /// 最终仍会拒绝推送（fail-closed），但用户会看到「桌面端无响应」。
    fn handle_push_request(&self, request: PushConfirmationRequest) -> PushConfirmationResponse;
}

/// Unix Socket IPC 服务端（桌面端使用）。
///
/// 在后台线程监听连接，每个连接再交给独立线程处理，因此一个慢请求不会阻塞
/// 后续的连接。调用 [`IpcServer::stop`] 或直接 `drop` 都会关闭监听、等待监听
/// 线程退出并删除 socket 文件。
#[derive(Debug)]
pub struct IpcServer {
    /// 关闭标志；监听线程每轮循环都会检查它。
    shutdown: Arc<AtomicBool>,
    /// 监听线程句柄；`stop` 取出并 `join`，确保退出后不再有线程使用 socket。
    listener_thread: Option<std::thread::JoinHandle<()>>,
    /// 本服务绑定的 socket 路径，停止时用于清理。
    socket_path: PathBuf,
    /// 本实例创建的那个 socket 文件的 inode，用来避免误删后来者的 socket。
    socket_inode: Option<u64>,
}

impl IpcServer {
    /// 在 `socket_path` 上启动服务，并用 `handler` 处理收到的请求。
    ///
    /// 启动时会：
    /// 1. 创建 socket 所在目录并收紧到 `0700`（新建的目录直接以 `0700` 创建）；
    /// 2. 绑定监听 socket——路径已被占用时先用 `UnixStream::connect` 探测活性：
    ///    有实例在监听就返回明确错误，绝不像以前那样无条件删掉别人的 socket；
    ///    确认是上次崩溃残留（连不上）才删除并重试一次；
    /// 3. 把监听切到非阻塞，并把 socket 文件权限收紧为 `0600`；
    /// 4. 在后台线程里接受连接。
    ///
    /// 任一步失败都会返回错误，不会带着半初始化状态继续运行。
    pub fn start<H: IpcHandler>(socket_path: PathBuf, handler: Arc<H>) -> Result<Self> {
        // 先保证目录存在并只有属主可进入：这是 socket 真正的访问控制边界。
        // `parent()` 为空（例如只给了文件名）时跳过，交给 `bind` 报错。
        if let Some(parent) = socket_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(SOCKET_DIR_MODE)
                .create(parent)
                .map_err(|error| {
                    GitGuardError::Io(format!(
                        "failed to create the IPC socket directory: {error}"
                    ))
                })?;
        }

        let listener = bind_listener(&socket_path)?;

        // 从这里开始 socket 文件已经存在；任何失败都要顺手清理，避免留下死 socket。
        if let Err(error) = configure_listener(&listener, &socket_path) {
            let _ = std::fs::remove_file(&socket_path);
            return Err(error);
        }

        let socket_inode = socket_inode(&socket_path);
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_clone = Arc::clone(&shutdown);
        let path_clone = socket_path.clone();

        let listener_thread = std::thread::spawn(move || {
            Self::accept_loop(listener, handler, shutdown_clone);
            // 监听线程退出时清理自己创建的那个 socket 文件；inode 不一致说明
            // 路径已经被另一个实例接管，不能删。
            remove_socket_if_owned(&path_clone, socket_inode);
        });

        Ok(Self {
            shutdown,
            listener_thread: Some(listener_thread),
            socket_path,
            socket_inode,
        })
    }

    /// 监听循环：直到 `shutdown` 被置位为止，不断接受新连接。
    fn accept_loop<H: IpcHandler>(
        listener: UnixListener,
        handler: Arc<H>,
        shutdown: Arc<AtomicBool>,
    ) {
        while !shutdown.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _address)) => {
                    let handler = Arc::clone(&handler);
                    // 每个连接一个线程：确认弹窗可能很慢，绝不能阻塞其他连接。
                    std::thread::spawn(move || {
                        Self::handle_connection(stream, &*handler);
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    // 非阻塞监听在没有新连接时会立刻返回 WouldBlock，稍等再试。
                    std::thread::sleep(ACCEPT_POLL_INTERVAL);
                }
                Err(_) => {
                    // 其他错误不终止服务：可能是瞬时资源不足，退避后继续。
                    // 这里不打印日志，避免把 socket 路径等信息写进 Hook 的 stderr。
                    std::thread::sleep(ACCEPT_ERROR_BACKOFF);
                }
            }
        }
    }

    /// 处理单条连接：读取一行 JSON 请求，交给 handler，再把响应写回一行 JSON。
    ///
    /// 任何一步失败都只是关闭这条连接，不会影响监听线程与其他连接。
    /// handler panic 会被 [`catch_unwind`] 拦下并记一行日志：既不会悄悄带走
    /// 连接线程（桌面端看不到任何痕迹），也不会回包——Hook 侧因此按 IPC 错误
    /// 拒绝推送（fail-closed）。
    fn handle_connection<H: IpcHandler>(stream: UnixStream, handler: &H) {
        // 监听 socket 是非阻塞的，但 `accept` 返回的连接在部分平台会继承该标志，
        // 所以这里显式切回阻塞模式，并设置读写超时。
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(REQUEST_READ_TIMEOUT));
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));

        let mut request_line = String::new();
        // 限制单行长度，防止对端无限发送数据。
        let mut reader = BufReader::new(&stream).take(MAX_MESSAGE_BYTES);
        if reader.read_line(&mut request_line).is_err() || request_line.trim().is_empty() {
            return;
        }

        // 非法 JSON 直接断开，不回显解析错误，避免把内部细节暴露给调用方。
        let Ok(request) = serde_json::from_str::<PushConfirmationRequest>(&request_line) else {
            return;
        };

        // 处理器属于桌面端实现，panic 不应该只留下一个「没有响应」；
        // `AssertUnwindSafe` 只用于隔离这一次调用的状态，panic 之后本连接直接关闭。
        let response = match catch_unwind(AssertUnwindSafe(|| handler.handle_push_request(request)))
        {
            Ok(response) => response,
            Err(payload) => {
                report_handler_panic(payload.as_ref());
                return;
            }
        };
        let Ok(json) = serde_json::to_string(&response) else {
            return;
        };

        // `Write` 对 `&UnixStream` 有实现，因此读取用的不可变借用不会妨碍写回。
        let mut writer = &stream;
        let _ = writeln!(writer, "{json}");
        let _ = writer.flush();
    }

    /// 停止服务：置位关闭标志 → 等待监听线程退出 → 删除自己创建的 socket 文件。
    ///
    /// 可以重复调用；`Drop` 中也会调用一次，因此不需要手动 `stop` 也不会泄漏资源。
    /// 正在处理中的连接线程不会被强制中断，它们最多在读写超时后自行结束。
    /// 删除前会核对 inode：万一路径已被新实例接管，不能删掉它的 socket。
    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(thread) = self.listener_thread.take() {
            let _ = thread.join();
        }
        // 清理是尽力而为：文件可能已被监听线程或外部删除。
        remove_socket_if_owned(&self.socket_path, self.socket_inode.take());
    }

    /// 返回本服务实际绑定的 socket 路径。
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 绑定监听 socket，并在路径被占用时区分「活实例」与「崩溃残留」。
///
/// 旧实现无条件 `remove_file` 旧 socket：第二个实例启动会把第一个实例仍在使用的
/// socket 删掉，Hook 随后连到一个没人听的路径。现在先 `connect` 探测：
/// 连得上说明有实例在监听，返回明确错误；连不上才当作残留删除并重试一次。
fn bind_listener(socket_path: &Path) -> Result<UnixListener> {
    match UnixListener::bind(socket_path) {
        Ok(listener) => return Ok(listener),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::AddrInUse | std::io::ErrorKind::AlreadyExists
            ) => {}
        Err(error) => {
            return Err(GitGuardError::Io(format!(
                "failed to bind the IPC socket: {error}"
            )));
        }
    }

    if socket_is_live(socket_path) {
        return Err(GitGuardError::Io(format!(
            "another GitGuard desktop instance is already listening on {}; refusing to replace its IPC socket",
            socket_path.display()
        )));
    }

    match std::fs::remove_file(socket_path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(GitGuardError::Io(format!(
                "failed to remove the stale IPC socket: {error}"
            )));
        }
    }

    UnixListener::bind(socket_path)
        .map_err(|error| GitGuardError::Io(format!("failed to bind the IPC socket: {error}")))
}

/// 路径上的 socket 是否有进程在监听。
///
/// 只有连接成功才算活：`ECONNREFUSED`（残留文件）与 `ENOENT` 都返回 `false`。
fn socket_is_live(socket_path: &Path) -> bool {
    UnixStream::connect(socket_path).is_ok()
}

/// 取文件 inode；取不到时返回 `None`，此时不做删除（宁可留下文件也不误删）。
fn socket_inode(socket_path: &Path) -> Option<u64> {
    std::fs::metadata(socket_path)
        .map(|metadata| metadata.ino())
        .ok()
}

/// 只删除「本实例创建的那个」socket 文件。
fn remove_socket_if_owned(socket_path: &Path, inode: Option<u64>) {
    let Some(expected) = inode else {
        return;
    };
    let owned = std::fs::metadata(socket_path)
        .map(|metadata| metadata.ino() == expected)
        .unwrap_or(false);
    if owned {
        let _ = std::fs::remove_file(socket_path);
    }
}

/// 记录一行 handler panic 日志。
///
/// panic 内容可能夹带仓库路径之类的用户数据，也可能夹带终端转义序列，因此
/// 只取换行前的单行文本：控制字符替换为空格、按字符截断，不打印 socket 路径
/// 与请求正文。桌面端据此能看到「处理请求时 panic 了」，Hook 侧仍按 IPC 错误拒绝。
fn report_handler_panic(payload: &(dyn std::any::Any + Send)) {
    let message = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".to_string());
    let sanitized: String = message
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(PANIC_MESSAGE_CHARS)
        .collect();
    eprintln!(
        "gitguard: the IPC request handler panicked ({sanitized}); the connection was closed and the request cannot be confirmed"
    );
}

#[cfg(test)]
mod tests;
