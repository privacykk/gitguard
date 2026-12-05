//! 应用共享状态：配置缓存、待确认请求与「写盘即校验」的 persist 通道。
//!
//! 业务方法按领域拆到子模块（仓库登记、身份与绑定、分支规则与 remote、确认流程），
//! 它们共用这里的字段与 `AppState::persist_command`，因此无状态也不重复加锁。

use crate::error::*;
use crate::prelude::*;
use crate::views::*;

pub(crate) mod confirmation;
mod identities;
mod repositories;
mod rules;

/// 允许的最小确认超时；0 秒等于立刻失败，对用户没有意义。
pub(crate) const MIN_TIMEOUT_SECONDS: u64 = 1;

/// 允许的最大确认超时（1 小时），避免配置写错导致 Hook 长时间挂住。
pub(crate) const MAX_TIMEOUT_SECONDS: u64 = 3600;

/// 审计页一次读取的事件条数（取最新的一批）。
pub(crate) const AUDIT_PAGE_LIMIT: usize = 200;

/// 诊断摘要里附带的最近事件条数。
pub(crate) const DIAGNOSTIC_EVENT_LIMIT: usize = 10;

/// 内存中的配置状态。
pub(crate) struct Configuration {
    pub(crate) config: AppConfig,
    /// 配置文件无法读取时的错误码。此时**禁止写盘**，
    /// 否则会用默认值覆盖用户可能还能手工修复的文件。
    pub(crate) load_error: Option<&'static str>,
}

/// 应用共享状态：Tauri 命令与 IPC 线程都通过它读写配置与待确认请求。
pub(crate) struct AppState {
    pub(crate) config_path: PathBuf,
    /// 审计文件与配置文件同目录，由 CLI 写入、这里只读。
    pub(crate) audit_path: PathBuf,
    pub(crate) configuration: Mutex<Configuration>,
    pub(crate) pending: Mutex<Option<confirmation::PendingPush>>,
    pub(crate) app_handle: Mutex<Option<AppHandle>>,
    /// IPC 服务启动失败时的稳定错误码。
    pub(crate) ipc_error: Mutex<Option<&'static str>>,
}

/// 取互斥锁；锁中毒时继续使用内部数据。
///
/// 锁中毒意味着某个线程 panic 过，但配置与待确认请求都是普通数据，
/// 继续使用比让整个应用不可用更合理；安全判断不依赖这里的锁状态。
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 当前 Unix 时间戳（秒）；仅用于计算倒计时。
pub(crate) fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// 身份审计事件的结果稳定码：命令成功。
pub(crate) const IDENTITY_RESULT_OK: &str = "ok";

/// 配置变更审计事件的结果稳定码：命令成功。
pub(crate) const CONFIG_RESULT_OK: &str = "ok";

impl AppState {
    /// 从磁盘加载配置；读取失败时使用默认值并记录错误码，
    /// 之后所有写操作都会拒绝，避免覆盖用户文件。
    pub(crate) fn new(config_path: PathBuf) -> Self {
        let (config, load_error) = match gitguard_config::load_config_from(&config_path) {
            Ok(config) => (config, None),
            Err(error) => {
                warn_line(&format!(
                    "gitguard: could not load the configuration at {}: {error}",
                    config_path.display()
                ));
                (AppConfig::default(), Some(ERROR_CONFIGURATION_UNREADABLE))
            }
        };

        // 审计文件由 CLI 写在配置目录里；拿不到父目录时退化为当前目录下的文件名，
        // 读取会失败并映射成 `audit_unreadable`，不会影响任何推送判断。
        let config_dir = config_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let audit_path = gitguard_audit::audit_file_path(&config_dir);

        Self {
            config_path,
            audit_path,
            configuration: Mutex::new(Configuration { config, load_error }),
            pending: Mutex::new(None),
            app_handle: Mutex::new(None),
            ipc_error: Mutex::new(None),
        }
    }

    /// 记录 IPC 服务启动失败；设置页会据此提示「Hook 无法连接桌面端」。
    pub(crate) fn set_ipc_error(&self, code: &'static str) {
        *lock(&self.ipc_error) = Some(code);
    }

    /// 把内存中的配置写回磁盘；配置曾读取失败时拒绝写入。
    pub(crate) fn persist(&self, configuration: &Configuration) -> Result<()> {
        if let Some(code) = configuration.load_error {
            return Err(GitGuardError::InvalidInput(format!(
                "configuration is not writable because it could not be loaded ({code})"
            )));
        }
        gitguard_config::save_config_to(&configuration.config, &self.config_path)
    }

    /// 组装设置页数据；同时刷新每个仓库的 Hook 健康状态。
    pub(crate) fn settings(&self) -> SettingsView {
        let mut configuration = lock(&self.configuration);

        let mut changed = false;
        for repo in &mut configuration.config.repositories {
            let status = gitguard_hook::check_hook_health(Path::new(&repo.canonical_path));
            if repo.hook_status != status {
                repo.hook_status = status;
                changed = true;
            }
        }
        if changed {
            // 写盘失败不影响展示：内存里的状态仍然是最新的。错误码没有命令边界可返回，
            // 统一经 `persist_command` 记一行 stderr。
            let _ =
                self.persist_command(&configuration, "could not save the refreshed hook status");
        }

        let repositories = configuration
            .config
            .repositories
            .iter()
            .map(|repo| RepositoryView::from_config(&configuration.config, repo))
            .collect();

        SettingsView {
            global: GlobalSettingsView {
                require_confirmation_for_unregistered_repositories: configuration
                    .config
                    .global
                    .require_confirmation_for_unregistered_repositories,
                confirmation_timeout_seconds: configuration
                    .config
                    .global
                    .confirmation_timeout_seconds,
                emergency_push_disabled: configuration.config.global.emergency_push_disabled,
                denied_identity_ids: configuration.config.global.denied_identity_ids.clone(),
                default_identity_id: configuration.config.global.default_identity_id.clone(),
            },
            repositories,
            identities: identities_view(&configuration.config),
            config_error: configuration.load_error,
            ipc_error: *lock(&self.ipc_error),
            config_path: self.config_path.to_string_lossy().into_owned(),
        }
    }

    /// 读取审计文件并整理成审计页数据。
    ///
    /// 推送事件只读不写：它们由 CLI 在推送时写入，这里再写会造成同一次推送出现
    /// 两条互相矛盾的记录（身份变更与配置变更事件则只由这里写入）。读取失败只返回
    /// 错误码，界面提示「暂不可用」，不影响任何推送判断，也绝不把「读不到」当成
    /// 「没有发生过推送」。
    pub(crate) fn audit_log(&self) -> AuditLogView {
        let (config_error, ipc_error) = {
            let configuration = lock(&self.configuration);
            (configuration.load_error, *lock(&self.ipc_error))
        };

        let mut events = Vec::new();
        let mut identity_events = Vec::new();
        let mut config_events = Vec::new();
        let mut skipped_lines = 0;
        let mut truncated = false;
        let mut load_error = None;

        match gitguard_audit::read_events_from(&self.audit_path, AUDIT_PAGE_LIMIT) {
            Ok(tail) => {
                // 文件按写入顺序追加（旧 → 新），界面要最新的在上面。
                events = tail
                    .events
                    .iter()
                    .rev()
                    .map(AuditEventView::from_event)
                    .collect();
                identity_events = tail
                    .identity_events
                    .iter()
                    .rev()
                    .map(IdentityAuditEventView::from_event)
                    .collect();
                config_events = tail
                    .config_events
                    .iter()
                    .rev()
                    .map(ConfigAuditEventView::from_event)
                    .collect();
                skipped_lines = tail.skipped_lines;
                truncated = tail.truncated;
            }
            Err(error) => {
                warn_line(&format!(
                    "gitguard: could not read the audit log at {}: {error}",
                    self.audit_path.display()
                ));
                load_error = Some(ERROR_AUDIT_UNREADABLE);
            }
        }

        AuditLogView {
            path: self.audit_path.to_string_lossy().into_owned(),
            retention_days: gitguard_audit::RETENTION_DAYS,
            max_entries: gitguard_audit::MAX_RETENTION_ENTRIES,
            events,
            skipped_lines,
            truncated,
            load_error,
            config_error,
            ipc_error,
            identity_events,
            config_events,
        }
    }

    /// 组装诊断摘要所需的字段；渲染与脱敏由 `gitguard-audit` 完成。
    ///
    /// `last_error_code` 是前端刚看到的命令错误码，用于把「用户遇到的报错」
    /// 与「审计里的事件」对上；它只做字符集校验，不会原样拼接。
    pub(crate) fn diagnostics(
        &self,
        last_error_code: Option<&str>,
    ) -> gitguard_audit::DiagnosticReport {
        let (repositories, protected_repositories, config_error, ipc_error) = {
            let configuration = lock(&self.configuration);
            (
                configuration.config.repositories.len(),
                configuration
                    .config
                    .repositories
                    .iter()
                    .filter(|repo| repo.push_confirmation_enabled)
                    .count(),
                configuration.load_error,
                *lock(&self.ipc_error),
            )
        };

        // 诊断要的是「总量 + 最近几条」，因此先按保留上限读完再截取尾部。
        let (audit_entries, audit_skipped_lines, audit_error, recent_events) =
            match gitguard_audit::read_events_from(
                &self.audit_path,
                gitguard_audit::MAX_RETENTION_ENTRIES,
            ) {
                Ok(tail) => {
                    let entries = tail.events.len();
                    let start = entries.saturating_sub(DIAGNOSTIC_EVENT_LIMIT);
                    (
                        entries,
                        tail.skipped_lines,
                        None,
                        tail.events[start..].to_vec(),
                    )
                }
                Err(error) => {
                    warn_line(&format!(
                        "gitguard: could not read the audit log at {}: {error}",
                        self.audit_path.display()
                    ));
                    (0, 0, Some(ERROR_AUDIT_UNREADABLE.to_string()), Vec::new())
                }
            };

        gitguard_audit::DiagnosticReport {
            generated_at_epoch_secs: now_epoch_secs(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            platform: std::env::consts::OS.to_string(),
            config_path: self.config_path.to_string_lossy().into_owned(),
            config_error: config_error.map(str::to_string),
            ipc_error: ipc_error.map(str::to_string),
            repositories,
            protected_repositories,
            audit_path: self.audit_path.to_string_lossy().into_owned(),
            audit_entries,
            audit_skipped_lines,
            audit_error,
            last_error_code: last_error_code.map(str::to_string),
            recent_events,
        }
    }

    /// 把写盘错误统一映射成稳定错误码；命令层只往下传码，不传句子。
    pub(crate) fn persist_command(
        &self,
        configuration: &Configuration,
        context: &str,
    ) -> std::result::Result<(), CommandError> {
        self.persist(configuration).map_err(|error| {
            warn_line(&format!("gitguard: {context}: {error}"));
            command_error(ERROR_CONFIGURATION_WRITE_FAILED)
        })
    }

    /// 记录一条身份 / 绑定变更事件。
    ///
    /// 写失败只打印一行 stderr，绝不改变已经成功的命令结果——与 CLI 的审计约定一致；
    /// 审计不是安全边界，也不能被用来推断一次推送能不能放行。
    pub(crate) fn record_identity_event(
        &self,
        action: IdentityAuditAction,
        target_label: Option<&str>,
        target_id: Option<&str>,
        repository_id: Option<&str>,
    ) {
        let now = now_epoch_secs();
        let event = IdentityAuditEvent::new(
            now,
            action,
            IDENTITY_RESULT_OK,
            target_label,
            target_id,
            repository_id,
        );
        if let Err(error) = gitguard_audit::append_identity_event_to(&self.audit_path, &event) {
            warn_line(&format!(
                "gitguard: could not record an identity audit event: {error}"
            ));
            return;
        }
        if let Err(error) = gitguard_audit::enforce_retention_at(&self.audit_path, now) {
            warn_line(&format!(
                "gitguard: could not apply the audit retention policy: {error}"
            ));
        }
    }

    /// 记录一条配置变更事件（仓库开关、分支规则、超时、紧急禁用）。
    ///
    /// 与身份事件同一约定：只在 persist 成功之后调用，写失败只打印一行 stderr，
    /// 绝不改变已经成功的命令结果。事件只记录「哪个配置变了」，不记录具体取值。
    pub(crate) fn record_config_event(
        &self,
        action: ConfigAuditAction,
        target_label: Option<&str>,
        target_id: Option<&str>,
        repository_id: Option<&str>,
    ) {
        let now = now_epoch_secs();
        let event = gitguard_audit::ConfigAuditEvent::new(
            now,
            action,
            CONFIG_RESULT_OK,
            target_label,
            target_id,
            repository_id,
        );
        if let Err(error) = gitguard_audit::append_config_event_to(&self.audit_path, &event) {
            warn_line(&format!(
                "gitguard: could not record a configuration audit event: {error}"
            ));
            return;
        }
        if let Err(error) = gitguard_audit::enforce_retention_at(&self.audit_path, now) {
            warn_line(&format!(
                "gitguard: could not apply the audit retention policy: {error}"
            ));
        }
    }

    /// 当前配置下的确认超时时间（秒）。
    pub(crate) fn timeout_seconds(&self) -> u64 {
        lock(&self.configuration)
            .config
            .global
            .confirmation_timeout_seconds
            .clamp(MIN_TIMEOUT_SECONDS, MAX_TIMEOUT_SECONDS)
    }
}
