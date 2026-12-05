//! Tauri 桌面容器入口、IPC 服务与命令层。
//!
//! 一次推送确认的完整链路：
//! 1. Git 触发 `pre-push` Hook → `gitguard` CLI；
//! 2. 没有控制终端时（SourceTree、VS Code 等图形客户端），CLI 通过 Unix Socket
//!    把 `PushConfirmationRequest` 发到本进程；
//! 3. 本层用 `gitguard-git` 列出待推送提交，保存为「待确认请求」并通知前端；
//! 4. 用户在界面上输入 yes 确认（或取消/超时）；
//! 5. 确认时重新校验 ref 未变化后回 `Confirmed`，由 Hook 放行、原始 `git push`
//!    自己把数据推上去；本进程不执行任何推送。
//!
//! 依赖方向是 `桌面端 → {ipc, config, git, hook} → core`：这里不判断策略，
//! 也不把「隐藏按钮」当作安全控制——CLI 只认 IPC 返回的 `Confirmed`，
//! 其余情况（含本进程未运行）一律拒绝推送。
//!
//! # 模块划分
//!
//! - [`prelude`]：各模块共用的外部导入（集中一处，避免每个文件重复长 use）；
//! - [`error`]：稳定错误码与命令层错误类型；
//! - [`views`]：前端视图形状与展示前净化；
//! - [`state`]：配置缓存与业务方法（仓库 / 身份 / 规则 / 确认流程）；
//! - [`ipc`]：IPC 服务端与等待预算；
//! - [`commands`]：Tauri 命令包装（命令名与前端 `invoke` 一致）；
//! - [`menu`]：原生菜单。

mod commands;
mod error;
mod ipc;
mod menu;
mod prelude;
mod state;
#[cfg(test)]
mod tests;
mod views;

use crate::prelude::*;
use crate::state::AppState;

/// 写往 `stderr` 的每一行都先过审计/诊断同一套脱敏与控制字符过滤。
///
/// 桌面端的错误信息常带用户选的路径或 Git 的原始输出（可能含凭据 URL）；
/// CLI 侧的同一约定见 `gitguard-cli::report`，两边复用 `redact_field`，不各写一套规则。
pub(crate) fn warn_line(message: &str) {
    eprintln!("{}", gitguard_audit::redact_field(message));
}

/// 构建并启动 Tauri 应用；注册的命令名必须与前端 `invoke` 的名称一致。
#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// 构建并启动 Tauri 应用；注册的命令名必须与前端 `invoke` 的名称一致。
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 启动期不可恢复错误：拿不到配置目录时 panic，而不是猜测路径，
    // 否则桌面端与 Hook 会读写不同的配置文件。
    let config_path = gitguard_config::config_file_path()
        .expect("the platform configuration directory must be available at startup");

    let state = Arc::new(AppState::new(config_path));

    // 服务必须活到进程退出；`_ipc_server` 在 `run()` 返回后才会被丢弃。
    let ipc_server = crate::ipc::start_ipc_server(&state);
    if ipc_server.is_none() {
        state.set_ipc_error(crate::error::ERROR_IPC_UNAVAILABLE);
    }
    let _ipc_server = ipc_server;

    let setup_state = Arc::clone(&state);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // 菜单只通知前端打开设置页；菜单项本身不承载业务逻辑。
        .on_menu_event(|app, event| {
            if event.id() == menu::SETTINGS_MENU_ID {
                let _ = app.emit(menu::EVENT_OPEN_SETTINGS, ());
            }
        })
        .manage(state)
        .setup(move |app| {
            // 保存 AppHandle，IPC 线程才能向前端推送事件。
            *crate::state::lock(&setup_state.app_handle) = Some(app.handle().clone());
            // 先用默认语言建好菜单，前端挂载后会按实际界面语言重建一次。
            let menu = menu::build_menu(app.handle(), menu::MenuLanguage::ZhCn)?;
            app.set_menu(menu)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_pending_push_request,
            commands::confirm_push,
            commands::cancel_push,
            commands::get_audit_log,
            commands::build_diagnostics,
            commands::export_diagnostics,
            commands::get_settings,
            commands::set_app_menu,
            commands::add_repository,
            commands::remove_repository,
            commands::toggle_repo_protection,
            commands::set_unregistered_protection,
            commands::set_confirmation_timeout,
            commands::set_emergency_push_disabled,
            commands::save_identity,
            commands::remove_identity,
            commands::set_identity_status,
            commands::set_default_identity,
            commands::set_identity_denied,
            commands::set_repo_binding,
            commands::inspect_identity_config,
            commands::preview_identity_apply,
            commands::apply_identity_config,
            commands::set_branch_rules,
            commands::sync_remotes,
        ])
        .run(tauri::generate_context!())
        // 启动期不可恢复错误：此时还没有窗口与日志通道，只能 panic 并打印原因。
        .expect("error while running GitGuard");
}
