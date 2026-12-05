//! `gitguard` CLI 的实现（协议层）。
//!
//! 只做协议层工作：校验参数、完整读取 Hook stdin、逐行解析 ref、按配置走确认流程、
//! 把结果映射为稳定退出码。这里不实现策略判断，也不把外部输入拼进 shell 命令。
//!
//! 两种调用方式：
//! - `gitguard hook pre-push <remote-name> <remote-url>`：真实 Hook 模式。
//!   有控制终端（在终端里执行 `git push`）时直接在终端确认；没有控制终端
//!   （SourceTree、VS Code、CI 等）时通过 IPC 请求桌面端确认。
//!   桌面端写出的 Hook 还会额外传 `--repository-id <uuid>`，用于把 Hook 与配置里
//!   的登记记录对应起来；配置记录丢失时据此拒绝静默放行。
//! - `gitguard hook pre-push --policy <allow|deny|confirm|unavailable>`：Week 1 的
//!   原型调试模式，不读配置、不发 IPC，仅用于测试与排查。
//!
//! 无论走哪条确认通道，确认完成后都会重新校验 ref 未被移动，然后返回退出码 0，
//! 让原本的 `git push` 自己把数据推上去——这样终端与图形客户端都能看到真实的
//! 推送进度和凭据交互，也不需要 GitGuard 再执行一次 push。
//!
//! 模块划分（只搬代码，不改行为）：
//! - `args`：`hook pre-push` 的参数解析；
//! - `input`：Hook stdin 的读取与 ref 行解析；
//! - `flow`：一次执行的流程与确认通道选择；
//! - `policy_input`：策略输入的收集与只读身份诊断；
//! - `preview`：终端确认预览的数据构建；
//! - `audit`：推送确认审计记录；
//! - `outcome`：执行结果与稳定退出码映射；
//! - `terminal`：`/dev/tty` 上的终端确认界面（`render` 过滤与脱敏、`input` 交互）。

mod args;
mod audit;
mod flow;
mod input;
mod outcome;
mod policy_input;
mod preview;
mod terminal;

#[cfg(test)]
mod test_support;

pub use outcome::run;
