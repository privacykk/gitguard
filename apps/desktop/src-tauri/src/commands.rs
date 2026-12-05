//! Tauri 命令层：只做参数解包、调用 `AppState` 并映射稳定错误码。
//!
//! 命令名必须与前端 `invoke` 一致；这里不含策略判断，也不执行 Git 推送。

use crate::error::*;
use crate::prelude::*;
use crate::state::{lock, AppState};
use crate::views::*;

/// 指定 CLI 二进制路径的环境变量；用于开发与打包后 CLI 不在应用同级目录的场景。
pub(crate) const CLI_PATH_ENV: &str = "GITGUARD_CLI_PATH";

/// CLI 二进制名；Hook 脚本里调用的就是它。
pub(crate) const CLI_BINARY_NAME: &str = "gitguard";

/// 找到要写进 Hook 的 `gitguard` 二进制路径。
///
/// 优先使用 `GITGUARD_CLI_PATH`；否则取当前可执行文件同目录下的 `gitguard`
/// （开发时 `cargo build` 会把它放在 `target/debug/` 里）。
/// 找不到或不是可执行文件时返回 `cli_binary_not_found`，绝不写入一个猜测出来的路径。
pub(crate) fn resolve_cli_binary() -> std::result::Result<PathBuf, CommandError> {
    resolve_cli_binary_from(std::env::var_os(CLI_PATH_ENV).map(PathBuf::from))
}

/// [`resolve_cli_binary`] 的候选解析；`override_path` 来自 `GITGUARD_CLI_PATH`。
///
/// 拆出参数是为了能在测试里直接验证「普通文本文件不算 CLI」，
/// 不去改动进程级环境变量。
pub(crate) fn resolve_cli_binary_from(
    override_path: Option<PathBuf>,
) -> std::result::Result<PathBuf, CommandError> {
    if let Some(path) = override_path {
        if path.is_absolute() && is_runnable_cli(&path) {
            return Ok(path);
        }
        warn_line(&format!(
            "gitguard: {CLI_PATH_ENV} must point to an existing executable absolute path"
        ));
        return Err(command_error(ERROR_CLI_NOT_FOUND));
    }

    let exe = std::env::current_exe().map_err(|error| {
        warn_line(&format!(
            "gitguard: could not locate the current executable: {error}"
        ));
        command_error(ERROR_CLI_NOT_FOUND)
    })?;
    let dir = exe.parent().ok_or_else(|| {
        warn_line(&format!(
            "gitguard: the current executable {} has no parent directory",
            exe.display()
        ));
        command_error(ERROR_CLI_NOT_FOUND)
    })?;
    let candidate = dir.join(CLI_BINARY_NAME);
    if is_runnable_cli(&candidate) {
        Ok(candidate)
    } else {
        warn_line(&format!(
            "gitguard: could not find an executable gitguard CLI next to {}; set {CLI_PATH_ENV}",
            exe.display()
        ));
        Err(command_error(ERROR_CLI_NOT_FOUND))
    }
}

/// 文件存在并且可执行才算是 CLI。
///
/// Unix 上要求至少一个可执行位：`GITGUARD_CLI_PATH` 指向普通文本文件时，Hook 虽会
/// fail-closed 拒绝推送，但健康检查只校验脚本结构，用户很难看出问题出在这里。
#[cfg(unix)]
pub(crate) fn is_runnable_cli(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    path.metadata()
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Windows 上没有可执行位，保持原有的「存在且是文件」判断。
#[cfg(not(unix))]
pub(crate) fn is_runnable_cli(path: &Path) -> bool {
    path.is_file()
}

/// 前端通过 `invoke("get_pending_push_request")` 获取当前待确认请求。
#[tauri::command]
pub(crate) fn get_pending_push_request(
    state: State<'_, Arc<AppState>>,
) -> Option<PushConfirmationView> {
    lock(&state.pending)
        .as_ref()
        .map(|pending| pending.view.clone())
}

/// 用户点击「确认并推送」。校验放到阻塞线程池，避免卡住界面。
///
/// `confirmation_text` 是用户在确认框里手输的原始文本；Rust 侧再校验一次
/// （`trim` 后等于 `yes`），不把「前端按钮可用」当成确认。
#[tauri::command]
pub(crate) async fn confirm_push(
    request_id: String,
    confirmation_text: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    let app_state = Arc::clone(state.inner());

    let outcome = tauri::async_runtime::spawn_blocking(move || {
        app_state.confirm_push(&request_id, &confirmation_text)
    })
    .await
    .map_err(|error| {
        warn_line(&format!("gitguard: the confirmation task failed: {error}"));
        command_error(ERROR_INTERNAL)
    })?;

    outcome.map_err(|error| {
        warn_line(&format!("gitguard: could not confirm the push: {error}"));
        command_error(confirmation_error_code(error))
    })
}

/// 用户点击「取消」。
#[tauri::command]
pub(crate) fn cancel_push(
    request_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    if state.cancel_push(&request_id) {
        Ok(())
    } else {
        Err(command_error(ERROR_NO_PENDING_REQUEST))
    }
}

/// 审计页数据；只读取 CLI 已写入的事件，不产生新记录。
#[tauri::command]
pub(crate) fn get_audit_log(state: State<'_, Arc<AppState>>) -> AuditLogView {
    state.audit_log()
}

/// 生成诊断摘要文本（已脱敏），供前端复制到剪贴板。
///
/// 返回文本而不是路径：前端不需要碰文件系统，也少一条写出凭据的可能路径。
#[tauri::command]
pub(crate) fn build_diagnostics(
    last_error_code: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> String {
    state.diagnostics(last_error_code.as_deref()).render()
}

/// 把诊断摘要写进配置目录，返回实际路径。
#[tauri::command]
pub(crate) fn export_diagnostics(
    last_error_code: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<String, CommandError> {
    let report = state.diagnostics(last_error_code.as_deref());
    let config_dir = state
        .audit_path
        .parent()
        .ok_or_else(|| command_error(ERROR_DIAGNOSTICS_WRITE_FAILED))?;

    gitguard_audit::export_report(&report, config_dir)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|error| {
            warn_line(&format!(
                "gitguard: could not export the diagnostics: {error}"
            ));
            command_error(ERROR_DIAGNOSTICS_WRITE_FAILED)
        })
}

/// 设置页数据（全局设置 + 仓库列表 + 配置/IPC 错误）。
#[tauri::command]
pub(crate) fn get_settings(state: State<'_, Arc<AppState>>) -> SettingsView {
    state.settings()
}

/// 按界面语言重建原生菜单。
///
/// 菜单只是展示层：未知 locale 回落到默认语言，重建失败也只写 stderr，
/// 不影响界面与任何确认或放行判断。
#[tauri::command]
pub(crate) fn set_app_menu(
    locale: String,
    app: tauri::AppHandle,
) -> std::result::Result<(), CommandError> {
    let menu = crate::menu::build_menu(&app, crate::menu::MenuLanguage::from_locale(&locale))
        .map_err(|error| {
            warn_line(&format!(
                "gitguard: could not build the application menu: {error}"
            ));
            command_error(ERROR_INTERNAL)
        })?;

    app.set_menu(menu).map_err(|error| {
        warn_line(&format!(
            "gitguard: could not apply the application menu: {error}"
        ));
        command_error(ERROR_INTERNAL)
    })?;

    Ok(())
}

/// 校验并归一化用户填写的仓库路径。
///
/// 只接受绝对路径：相对路径会按桌面端进程的当前目录解析（从 Finder 启动时通常是 `/`），
/// 结果不可预期。目录是否存在也要先确认，否则 `git rev-parse` 的错误会更难理解。
pub(crate) fn resolve_repository_path(path: &str) -> std::result::Result<PathBuf, CommandError> {
    let target = PathBuf::from(path);
    if !target.is_absolute() {
        return Err(command_error(ERROR_PATH_NOT_ABSOLUTE));
    }
    if !target.is_dir() {
        return Err(command_error(ERROR_NOT_A_REPOSITORY));
    }
    Ok(target)
}

/// 添加仓库并安装 Hook；`enabled` 决定该仓库的推送保护开关。
#[tauri::command]
pub(crate) fn add_repository(
    path: String,
    enabled: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<RepositoryView, CommandError> {
    let target = resolve_repository_path(&path)?;
    // 解析失败时 `resolve_cli_binary` 已经记过 stderr，并按稳定码返回。
    let cli = resolve_cli_binary()?;

    state.add_repository(&target, &cli, enabled)
}

/// 移除仓库登记并卸载它的 Hook。
///
/// 卸载失败时返回 `hook_uninstall_failed` 并保留配置记录：界面只提示原因，
/// 不自行删记录，也不直接删 Hook 文件。
#[tauri::command]
pub(crate) fn remove_repository(
    repository_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.remove_repository(&repository_id)
}

/// 切换仓库的推送保护开关。
#[tauri::command]
pub(crate) fn toggle_repo_protection(
    repository_id: String,
    enabled: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_protection(&repository_id, enabled)
}

/// 修改未登记仓库的推送确认开关。
#[tauri::command]
pub(crate) fn set_unregistered_protection(
    enabled: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_unregistered_protection(enabled)
}

/// 设置确认超时时间（秒）。
#[tauri::command]
pub(crate) fn set_confirmation_timeout(
    seconds: u64,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_timeout(seconds)
}

/// 前端编辑分支规则时传来的稳定形状；决策用可翻译的稳定码表示，
/// 由 [`parse_decision`] 收窄为 `Decision`，避免直接依赖 `Decision` 的序列化格式。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BranchRuleInput {
    pub(crate) pattern: String,
    pub(crate) decision: String,
}

/// 开关紧急禁用：开启后策略层拒绝所有 push。
#[tauri::command]
pub(crate) fn set_emergency_push_disabled(
    enabled: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_emergency(enabled)
}

/// 新增或更新一个提交身份（按 id 命中已有记录）。
#[tauri::command]
pub(crate) fn save_identity(
    identity_id: Option<String>,
    label: String,
    name: String,
    email: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<IdentityView, CommandError> {
    state.save_identity(identity_id, label, name, email)
}

/// 删除一个提交身份；被引用或是默认身份时必须给出接替者。
#[tauri::command]
pub(crate) fn remove_identity(
    identity_id: String,
    replacement_id: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.remove_identity(&identity_id, replacement_id.as_deref())
}

/// 启用 / 停用一个提交身份（`status` 取 `active` / `disabled`）。
#[tauri::command]
pub(crate) fn set_identity_status(
    identity_id: String,
    status: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    let parsed = parse_identity_status(&status)?;
    state.set_identity_status(&identity_id, parsed)
}

/// 设置（或取消）全局默认提交身份；`identity_id` 为 `None` 表示取消。
#[tauri::command]
pub(crate) fn set_default_identity(
    identity_id: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_default_identity(identity_id)
}

/// 把身份加入/移出全局禁止清单。
#[tauri::command]
pub(crate) fn set_identity_denied(
    identity_id: String,
    denied: bool,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.set_identity_denied(&identity_id, denied)
}

/// 为仓库设置身份绑定模式（`inherit` / `explicit`）与目标身份。
#[tauri::command]
pub(crate) fn set_repo_binding(
    repository_id: String,
    mode: String,
    identity_id: Option<String>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    let parsed = parse_binding_mode(&mode)?;
    state.set_repo_binding(&repository_id, parsed, identity_id)
}

/// 只读诊断一个仓库的身份配置（预期 vs Git 实际生效）。
#[tauri::command]
pub(crate) fn inspect_identity_config(
    repository_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<IdentityConfigView, CommandError> {
    state.inspect_identity_config(&repository_id)
}

/// 只读预览「应用配置」：要改哪个仓库、目标层 `local`、改前 / 改后值。
#[tauri::command]
pub(crate) fn preview_identity_apply(
    repository_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<IdentityApplyPreviewView, CommandError> {
    state.preview_identity_apply(&repository_id)
}

/// 用户确认后把配置层绑定的身份写入仓库本地 Git 配置，并回读校验。
#[tauri::command]
pub(crate) fn apply_identity_config(
    repository_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<IdentityApplyPreviewView, CommandError> {
    state.apply_identity_config(&repository_id)
}

/// 整体替换某个仓库的分支规则。
#[tauri::command]
pub(crate) fn set_branch_rules(
    repository_id: String,
    rules: Vec<BranchRuleInput>,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    let mut parsed = Vec::with_capacity(rules.len());
    for rule in rules {
        parsed.push(BranchRuleConfig {
            pattern: rule.pattern,
            decision: parse_decision(&rule.decision)?,
        });
    }
    state.save_branch_rules(&repository_id, parsed)
}

/// 从仓库实际 remote 刷新登记快照。
#[tauri::command]
pub(crate) fn sync_remotes(
    repository_id: String,
    state: State<'_, Arc<AppState>>,
) -> std::result::Result<(), CommandError> {
    state.sync_remotes(&repository_id)
}
