//! 仓库登记与保护开关：安装/刷新 Hook、记录 remote 快照、切换拦截开关。

use super::*;

impl AppState {
    /// 登记仓库并安装 Hook。
    ///
    /// 顺序是「先安装 Hook、后记录配置」：安装失败就不留下「已保护」的假象；
    /// 记录失败时 Hook 已就位，界面上的状态会在下次刷新时修正为真实值。
    ///
    /// 登记成功后会顺手同步一次 remote 快照（见 [`Self::sync_remotes`]）：
    /// 策略层的 `remote_invalid` 只在「确实记录了快照」时才比较名称与 URL，
    /// 不同步就等于让新登记的仓库空转这一层。读不到 remote 只往 `stderr` 记一行，
    /// 不影响登记结果、不阻断 Hook 安装。
    ///
    /// 写盘成功后往审计里记一行 `hook_installed`（同一路径重新添加也记，
    /// 因为它确实重写了 Hook 脚本）；审计写失败不改变登记结果。
    ///
    /// 已经登记过的路径只刷新 Hook 脚本（升级后用来清掉旧脚本的绕过判断），
    /// 沿用原来的 `repository_id` 与保护开关：重新添加不是「关闭保护」的捷径，
    /// 开关只能通过 [`Self::set_protection`] 显式修改。
    pub(crate) fn add_repository(
        &self,
        path: &Path,
        cli: &Path,
        enabled: bool,
    ) -> std::result::Result<RepositoryView, CommandError> {
        // 允许用户选择仓库内的子目录，统一解析成仓库根目录。
        let canonical = gitguard_git::repo_canonical_path(path).map_err(|error| {
            warn_line(&format!(
                "gitguard: could not resolve the repository root {}: {error}",
                path.display()
            ));
            match error {
                GitGuardError::Internal(_) => command_error(ERROR_NOT_A_REPOSITORY),
                _ => command_error(ERROR_HOOK_INSTALL_FAILED),
            }
        })?;
        let key = canonical.to_str().ok_or_else(|| {
            warn_line(&format!(
                "gitguard: the repository path {} is not valid UTF-8",
                canonical.display()
            ));
            command_error(ERROR_HOOK_INSTALL_FAILED)
        })?;

        let mut configuration = lock(&self.configuration);
        let (repository_id, enabled) = match gitguard_config::find_repo(&configuration.config, key)
        {
            Some(existing) => (
                existing.repository_id.clone(),
                existing.push_confirmation_enabled,
            ),
            None => (Uuid::new_v4().to_string(), enabled),
        };
        // 下面要把 id 交给记录写入，同步快照时还要用它，先留一份。
        let snapshot_repository_id = repository_id.clone();

        // Hook 里的仓库 id 必须与配置记录一致，CLI 才能判断记录是否丢失。
        gitguard_hook::install_hook(&canonical, cli, &repository_id).map_err(|error| {
            warn_line(&format!(
                "gitguard: could not install the hook in {}: {error}",
                canonical.display()
            ));
            command_error(ERROR_HOOK_INSTALL_FAILED)
        })?;
        let status = gitguard_hook::check_hook_health(&canonical);

        gitguard_config::add_or_update_repo(
            &mut configuration.config,
            key.to_string(),
            repository_id,
            enabled,
        )
        .hook_status = status;

        // 快照读不到不影响登记：没有 remote 的仓库、读失败的 `git remote` 调用
        // 都只留一行 `stderr`，界面按「还没有快照」如实展示。
        match gitguard_git::list_remotes(&canonical) {
            Ok(infos) => {
                let remotes = infos
                    .into_iter()
                    .map(|info| RemoteRecord {
                        name: info.name,
                        url: info.url,
                        fetch_url: info.fetch_url,
                    })
                    .collect();
                if let Err(error) = gitguard_config::set_remote_snapshot(
                    &mut configuration.config,
                    &snapshot_repository_id,
                    remotes,
                ) {
                    warn_line(&format!(
                        "gitguard: could not record the remote snapshot: {error}"
                    ));
                }
            }
            Err(error) => warn_line(&format!(
                "gitguard: could not read the repository remotes: {error}"
            )),
        }

        // 视图需要整份配置（绑定状态要参考全局默认），因此在可变借用结束后再构造。
        let view = gitguard_config::find_repo(&configuration.config, key)
            .map(|repo| RepositoryView::from_config(&configuration.config, repo))
            .ok_or_else(|| {
                warn_line(&format!(
                    "gitguard: the repository {key} disappeared after it was recorded"
                ));
                command_error(ERROR_HOOK_INSTALL_FAILED)
            })?;
        self.persist_command(&configuration, "could not save the repository entry")?;
        // 视图与审计都要规范路径；`view` 里的就是落盘后的那一份。
        let recorded_id = view.repository_id.clone();
        let recorded_path = view.canonical_path.clone();
        drop(configuration);

        self.record_config_event(
            ConfigAuditAction::HookInstalled,
            Some(&recorded_path),
            Some(&recorded_id),
            Some(&recorded_id),
        );

        Ok(view)
    }

    /// 移除仓库登记并卸载它的 Hook。
    ///
    /// 顺序是「先卸载 Hook、后删配置记录」：
    /// - 未知 id 直接返回 `repository_not_found`，不碰仓库目录；
    /// - 卸载失败（Hook 已被其它工具替换、内容被删改等）只记一行 `stderr`，
    ///   返回 `hook_uninstall_failed`，**保留配置记录**——否则用户会失去这条仓库
    ///   的登记，却仍然留着一个不是我们写的 Hook；
    /// - 卸载成功后从配置里删掉记录并写盘，写盘成功后才记 `hook_removed`：
    ///   失败的命令不写审计，与其它配置变更保持同一约定。
    ///
    /// 成功路径只调用 [`gitguard_hook::uninstall_hook`]：它会还原备份或删掉自己的
    /// 脚本，绝不直接删除一个不属于 GitGuard 的 Hook。
    pub(crate) fn remove_repository(
        &self,
        repository_id: &str,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let canonical_path = configuration
            .config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
            .map(|repo| repo.canonical_path.clone())
            .ok_or_else(|| command_error(ERROR_REPOSITORY_NOT_FOUND))?;

        gitguard_hook::uninstall_hook(Path::new(&canonical_path)).map_err(|error| {
            warn_line(&format!(
                "gitguard: could not uninstall the hook in {}: {error}",
                canonical_path
            ));
            command_error(ERROR_HOOK_UNINSTALL_FAILED)
        })?;

        if !gitguard_config::remove_repo(&mut configuration.config, repository_id) {
            // 上面刚按 id 找到过，这里只可能是同一把锁内的不一致；不写盘、不写审计。
            warn_line(&format!(
                "gitguard: the repository {repository_id} disappeared before it could be removed"
            ));
            return Err(command_error(ERROR_REPOSITORY_NOT_FOUND));
        }
        self.persist_command(&configuration, "could not save the repository removal")?;
        drop(configuration);

        self.record_config_event(
            ConfigAuditAction::HookRemoved,
            Some(&canonical_path),
            Some(repository_id),
            Some(repository_id),
        );
        Ok(())
    }

    /// 切换某个仓库的推送保护开关。
    ///
    /// 写盘成功后往审计里记一行 `repository_protection_changed`（只记哪个
    /// 仓库变了，不记开关的新取值）；未知 id 在写盘前就失败，不写事件。
    pub(crate) fn set_protection(
        &self,
        repository_id: &str,
        enabled: bool,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let (canonical_path, repo) = configuration
            .config
            .repositories
            .iter_mut()
            .find(|repo| repo.repository_id == repository_id)
            .map(|repo| (repo.canonical_path.clone(), repo))
            .ok_or_else(|| command_error(ERROR_REPOSITORY_NOT_FOUND))?;
        repo.push_confirmation_enabled = enabled;
        self.persist_command(
            &configuration,
            "could not save the repository protection switch",
        )?;
        drop(configuration);

        self.record_config_event(
            ConfigAuditAction::RepositoryProtectionChanged,
            Some(&canonical_path),
            Some(repository_id),
            Some(repository_id),
        );
        Ok(())
    }

    /// 修改「未登记的仓库是否需要推送确认」。
    ///
    /// 只影响未登记仓库；已登记仓库的开关不会被批量改写。
    /// 写盘成功后记一行 `unregistered_protection_changed`（无 target）。
    pub(crate) fn set_unregistered_protection(
        &self,
        enabled: bool,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        configuration
            .config
            .global
            .require_confirmation_for_unregistered_repositories = enabled;
        self.persist_command(
            &configuration,
            "could not save the unregistered repository setting",
        )?;
        drop(configuration);

        self.record_config_event(
            ConfigAuditAction::UnregisteredProtectionChanged,
            None,
            None,
            None,
        );
        Ok(())
    }

    /// 开关紧急禁用：开启后策略层会拒绝所有 push。
    ///
    /// 这个开关直接改变放行判定，写盘成功后记一行 `emergency_push_changed`；
    /// 事件只记「被改过」，具体取值不落审计。
    pub(crate) fn set_emergency(&self, enabled: bool) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        configuration.config.global.emergency_push_disabled = enabled;
        self.persist_command(&configuration, "could not save the emergency switch")?;
        drop(configuration);

        self.record_config_event(ConfigAuditAction::EmergencyPushChanged, None, None, None);
        Ok(())
    }
}
