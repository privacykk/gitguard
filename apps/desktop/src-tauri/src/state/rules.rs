//! 分支规则、remote 快照同步与确认超时。

use super::*;

impl AppState {
    /// 整体替换某个仓库的分支规则；模式与决策在 config 写入边界校验。
    ///
    /// 写盘成功后记一行 `branch_rules_changed`（带仓库路径与 id）；只记「规则
    /// 被整体替换过」，不记具体模式与决策。校验或写盘失败都不写事件。
    pub(crate) fn save_branch_rules(
        &self,
        repository_id: &str,
        rules: Vec<BranchRuleConfig>,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        // 变更对象要写进审计：先取展示用路径，未知 id 仍由 config 层拒绝。
        let canonical_path = configuration
            .config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
            .map(|repo| repo.canonical_path.clone());
        gitguard_config::set_branch_rules(&mut configuration.config, repository_id, rules)
            .map_err(|error| {
                warn_line(&format!("gitguard: could not save branch rules: {error}"));
                command_error(ERROR_BRANCH_RULE_INVALID)
            })?;
        self.persist_command(&configuration, "could not save the branch rules")?;
        drop(configuration);

        if let Some(canonical_path) = canonical_path {
            self.record_config_event(
                ConfigAuditAction::BranchRulesChanged,
                Some(&canonical_path),
                Some(repository_id),
                Some(repository_id),
            );
        }
        Ok(())
    }

    /// 从仓库实际 remote 刷新登记快照；不执行 push、不判断策略。
    pub(crate) fn sync_remotes(
        &self,
        repository_id: &str,
    ) -> std::result::Result<(), CommandError> {
        let configuration = lock(&self.configuration);
        let canonical = configuration
            .config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
            .map(|repo| PathBuf::from(&repo.canonical_path))
            .ok_or_else(|| command_error(ERROR_REPOSITORY_NOT_FOUND))?;
        drop(configuration);

        let infos = gitguard_git::list_remotes(&canonical).map_err(|error| {
            warn_line(&format!(
                "gitguard: could not read the repository remotes: {error}"
            ));
            command_error(ERROR_REMOTE_SYNC_FAILED)
        })?;
        let remotes = infos
            .into_iter()
            .map(|info| RemoteRecord {
                name: info.name,
                url: info.url,
                fetch_url: info.fetch_url,
            })
            .collect();

        let mut configuration = lock(&self.configuration);
        gitguard_config::set_remote_snapshot(&mut configuration.config, repository_id, remotes)
            .map_err(|error| {
                warn_line(&format!(
                    "gitguard: could not record the remote snapshot: {error}"
                ));
                match error {
                    GitGuardError::InvalidInput(_) => command_error(ERROR_REPOSITORY_NOT_FOUND),
                    _ => command_error(ERROR_REMOTE_SYNC_FAILED),
                }
            })?;
        self.persist_command(&configuration, "could not save the remote snapshot")
    }

    /// 设置确认超时时间（秒）；超出允许范围一律拒绝，避免配置写错导致 Hook 挂住。
    ///
    /// 写盘成功后记一行 `confirmation_timeout_changed`（无 target，且不记录
    /// 具体秒数）；范围校验在写盘之前，非法值不写事件。
    pub(crate) fn set_timeout(&self, seconds: u64) -> std::result::Result<(), CommandError> {
        if !(MIN_TIMEOUT_SECONDS..=MAX_TIMEOUT_SECONDS).contains(&seconds) {
            return Err(command_error(ERROR_INVALID_TIMEOUT));
        }
        let mut configuration = lock(&self.configuration);
        configuration.config.global.confirmation_timeout_seconds = seconds;
        self.persist_command(&configuration, "could not save the confirmation timeout")?;
        drop(configuration);

        self.record_config_event(
            ConfigAuditAction::ConfirmationTimeoutChanged,
            None,
            None,
            None,
        );
        Ok(())
    }
}
