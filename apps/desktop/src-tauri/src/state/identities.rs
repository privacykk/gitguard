//! 提交身份的登记、状态、默认身份、禁止清单与仓库绑定。
//!
//! 这里只维护「配置层的预期」；Git 里实际生效的 user.name / user.email
//! 由只读检测命令单独比对，本模块绝不写 Git 配置。

use super::*;

impl AppState {
    /// 新增或更新一个提交身份；按 `identity_id` 命中已有记录。
    ///
    /// 同一邮箱可以有多个身份（不再按邮箱去重）；`identity_id` 为 `None` 时新建。
    /// 字段形状由 config 层的写入边界校验，本层不自己解释邮箱规则。
    pub(crate) fn save_identity(
        &self,
        identity_id: Option<String>,
        label: String,
        name: String,
        email: String,
    ) -> std::result::Result<IdentityView, CommandError> {
        gitguard_config::validate_label(&label)
            .and_then(|()| gitguard_config::validate_identity(&name, &email))
            .map_err(|error| {
                warn_line(&format!("gitguard: rejected an invalid identity: {error}"));
                command_error(ERROR_IDENTITY_INVALID)
            })?;

        let mut configuration = lock(&self.configuration);
        let id = identity_id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let is_new = gitguard_config::find_identity(&configuration.config, &id).is_none();
        let identity_id = gitguard_config::add_or_update_identity(
            &mut configuration.config,
            id,
            label,
            name,
            email,
            now_epoch_secs(),
        )
        .identity_id
        .clone();
        let view = gitguard_config::find_identity(&configuration.config, &identity_id)
            .map(|identity| identity_view_of(&configuration.config, identity))
            .ok_or_else(|| command_error(ERROR_IDENTITY_NOT_FOUND))?;
        self.persist_command(&configuration, "could not save the identity")?;
        drop(configuration);

        self.record_identity_event(
            if is_new {
                IdentityAuditAction::IdentityCreated
            } else {
                IdentityAuditAction::IdentityUpdated
            },
            Some(&view.label),
            Some(&identity_id),
            None,
        );
        Ok(view)
    }

    /// 启用 / 停用一条提交身份。
    ///
    /// 停用默认身份会被拒（需先交接默认权），错误码 `identity_invalid`。
    pub(crate) fn set_identity_status(
        &self,
        identity_id: &str,
        status: IdentityStatus,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let Some(identity) = gitguard_config::find_identity(&configuration.config, identity_id)
        else {
            return Err(command_error(ERROR_IDENTITY_NOT_FOUND));
        };
        let label = identity_display_name(identity);
        gitguard_config::set_identity_status(&mut configuration.config, identity_id, status)
            .map_err(|error| {
                warn_line(&format!(
                    "gitguard: could not change the identity status: {error}"
                ));
                command_error(ERROR_IDENTITY_INVALID)
            })?;
        self.persist_command(&configuration, "could not save the identity status")?;
        drop(configuration);

        self.record_identity_event(
            if status == IdentityStatus::Active {
                IdentityAuditAction::IdentityEnabled
            } else {
                IdentityAuditAction::IdentityDisabled
            },
            Some(&label),
            Some(identity_id),
            None,
        );
        Ok(())
    }

    /// 设置（或取消）全局默认提交身份。
    ///
    /// 改默认值只影响继承模式的仓库，绝不回写任何仓库的显式绑定或 Git 配置。
    pub(crate) fn set_default_identity(
        &self,
        identity_id: Option<String>,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let label = match &identity_id {
            Some(id) => {
                let Some(identity) = gitguard_config::find_identity(&configuration.config, id)
                else {
                    return Err(command_error(ERROR_IDENTITY_NOT_FOUND));
                };
                Some(identity_display_name(identity))
            }
            None => None,
        };
        gitguard_config::set_default_identity(&mut configuration.config, identity_id.as_deref())
            .map_err(|error| {
                warn_line(&format!(
                    "gitguard: could not set the default identity: {error}"
                ));
                command_error(ERROR_IDENTITY_INVALID)
            })?;
        self.persist_command(&configuration, "could not save the default identity")?;
        drop(configuration);

        self.record_identity_event(
            IdentityAuditAction::IdentityDefaultChanged,
            label.as_deref(),
            identity_id.as_deref(),
            None,
        );
        Ok(())
    }

    /// 删除一个提交身份。
    ///
    /// 被仓库显式引用或它是默认身份时，必须给出已登记且启用的 `replacement`；
    /// 否则不删（错误码 `identity_in_use`），避免留下悬空绑定或静默清空默认身份。
    pub(crate) fn remove_identity(
        &self,
        identity_id: &str,
        replacement: Option<&str>,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let Some(identity) = gitguard_config::find_identity(&configuration.config, identity_id)
        else {
            return Err(command_error(ERROR_IDENTITY_NOT_FOUND));
        };
        let label = identity_display_name(identity);
        let is_default =
            configuration.config.global.default_identity_id.as_deref() == Some(identity_id);
        let referenced =
            !gitguard_config::referencing_repositories(&configuration.config, identity_id)
                .is_empty();
        if replacement.is_none() && (is_default || referenced) {
            return Err(command_error(ERROR_IDENTITY_IN_USE));
        }
        if let Some(replacement) = replacement {
            match gitguard_config::find_identity(&configuration.config, replacement) {
                None => return Err(command_error(ERROR_IDENTITY_NOT_FOUND)),
                Some(target) if target.status != IdentityStatus::Active => {
                    return Err(command_error(ERROR_IDENTITY_INVALID));
                }
                Some(_) => {}
            }
        }
        gitguard_config::remove_identity(&mut configuration.config, identity_id, replacement)
            .map_err(|error| {
                warn_line(&format!("gitguard: could not remove the identity: {error}"));
                command_error(ERROR_IDENTITY_IN_USE)
            })?;
        self.persist_command(&configuration, "could not remove the identity")?;
        drop(configuration);

        self.record_identity_event(
            IdentityAuditAction::IdentityRemoved,
            Some(&label),
            Some(identity_id),
            None,
        );
        Ok(())
    }

    /// 把身份加入/移出全局禁止清单；拒绝把不存在的身份加入清单。
    pub(crate) fn set_identity_denied(
        &self,
        identity_id: &str,
        denied: bool,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        // 禁止清单直接改变策略链「显式禁止身份」层，变更必须留痕；
        // 先取展示名，再改配置（借用检查也要求先算完再释放）。
        let label = gitguard_config::find_identity(&configuration.config, identity_id)
            .map(identity_display_name);
        if denied && label.is_none() {
            return Err(command_error(ERROR_IDENTITY_NOT_FOUND));
        }
        let ids = &mut configuration.config.global.denied_identity_ids;
        if denied {
            if !ids.contains(&identity_id.to_string()) {
                ids.push(identity_id.to_string());
            }
        } else {
            ids.retain(|existing| existing != identity_id);
        }
        self.persist_command(&configuration, "could not save the identity deny state")?;
        drop(configuration);

        self.record_identity_event(
            if denied {
                IdentityAuditAction::IdentityDenied
            } else {
                IdentityAuditAction::IdentityUndenied
            },
            label.as_deref(),
            Some(identity_id),
            None,
        );
        Ok(())
    }

    /// 为仓库设置身份绑定（模式 + 目标身份）。
    ///
    /// 只落配置层的逻辑绑定：不写 Git 配置（那属于 P1 的「应用配置」动作）。
    pub(crate) fn set_repo_binding(
        &self,
        repository_id: &str,
        mode: BindingMode,
        identity_id: Option<String>,
    ) -> std::result::Result<(), CommandError> {
        let mut configuration = lock(&self.configuration);
        let Some(repo) = configuration
            .config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
        else {
            return Err(command_error(ERROR_REPOSITORY_NOT_FOUND));
        };
        let repo_path = repo.canonical_path.clone();
        // 仓库与目标身份分开预检，才能给出可区分的稳定错误码。
        let identity_label = match mode {
            BindingMode::Explicit => {
                let Some(id) = identity_id.as_deref() else {
                    return Err(command_error(ERROR_IDENTITY_INVALID));
                };
                match gitguard_config::find_identity(&configuration.config, id) {
                    None => return Err(command_error(ERROR_IDENTITY_NOT_FOUND)),
                    Some(target) if target.status != IdentityStatus::Active => {
                        return Err(command_error(ERROR_IDENTITY_INVALID));
                    }
                    Some(target) => Some(identity_display_name(target)),
                }
            }
            BindingMode::Inherit => None,
        };
        gitguard_config::set_repo_binding(
            &mut configuration.config,
            repository_id,
            mode,
            identity_id.as_deref(),
        )
        .map_err(|error| {
            warn_line(&format!(
                "gitguard: could not change the repository binding: {error}"
            ));
            command_error(ERROR_IDENTITY_INVALID)
        })?;
        self.persist_command(&configuration, "could not save the repository binding")?;
        drop(configuration);

        self.record_identity_event(
            if mode == BindingMode::Explicit {
                IdentityAuditAction::RepositoryBound
            } else {
                IdentityAuditAction::RepositoryUnbound
            },
            identity_label.as_deref().or(Some(&repo_path)),
            identity_id.as_deref(),
            Some(repository_id),
        );
        Ok(())
    }

    /// 只读诊断：比对配置层的预期身份与 Git 实际生效值。
    ///
    /// 不写 Git 配置、不做网络探测（不跑 `ssh -T` / `git ls-remote`）；结果只用于展示，
    /// 不参与任何放行判定。Git 读取失败时按 `indeterminate` 报，绝不猜成「正常」。
    pub(crate) fn inspect_identity_config(
        &self,
        repository_id: &str,
    ) -> std::result::Result<IdentityConfigView, CommandError> {
        // 诊断要起 Git 进程，先拷一份配置再释放锁，不拿着 Mutex 跨进程调用。
        let config = lock(&self.configuration).config.clone();
        let Some(repo) = config
            .repositories
            .iter()
            .find(|repo| repo.repository_id == repository_id)
        else {
            return Err(command_error(ERROR_REPOSITORY_NOT_FOUND));
        };

        let expected = gitguard_config::effective_identity(&config, repo)
            .0
            .map(|identity| IdentityFieldView {
                name: Some(identity.name.clone()),
                email: Some(identity.email.clone()),
            });

        let effective = match gitguard_git::effective_identity(Path::new(&repo.canonical_path)) {
            Ok(effective) => Some(effective),
            Err(error) => {
                warn_line(&format!(
                    "gitguard: could not read the effective git identity: {error}"
                ));
                None
            }
        };
        let actual = effective.as_ref().map(|effective| IdentityFieldView {
            name: effective.name.clone(),
            email: effective.email.clone(),
        });
        // 读成功但没配 `user.name` / `user.email`：按空值参与比较（预期与实际不符），
        // 只有「读不到」才是不确定。
        let actual_pair = effective.as_ref().map(|effective| {
            (
                effective.name.as_deref().unwrap_or(""),
                effective.email.as_deref().unwrap_or(""),
            )
        });
        let status = gitguard_config::check_identity_config(&config, repo, actual_pair).as_str();
        let layers = effective
            .as_ref()
            .map(|effective| {
                effective
                    .layers
                    .iter()
                    .map(|entry| IdentityLayerView {
                        key: entry.key.clone(),
                        value: entry.value.clone(),
                        scope: entry.scope.as_str(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let env_override = effective
            .as_ref()
            .is_some_and(|effective| effective.env_override);

        Ok(IdentityConfigView {
            status,
            expected,
            actual,
            layers,
            env_override,
            mismatch: status == "git_config_mismatch",
        })
    }

    /// 预览「应用配置」：说明要改哪个仓库、目标层是 `local`、改前 / 改后值与环境变量提醒。
    ///
    /// 只读：不写任何 Git 配置。没有生效身份、绑定失效或 Git 配置读不到时返回
    /// `identity_apply_unavailable`，让界面给出明确原因，而不是展示一份猜出来的差异。
    pub(crate) fn preview_identity_apply(
        &self,
        repository_id: &str,
    ) -> std::result::Result<IdentityApplyPreviewView, CommandError> {
        let context = self.identity_apply_context(repository_id)?;
        self.build_identity_apply_preview(&context)
    }

    /// 把配置层绑定的身份写入仓库本地 Git 配置。
    ///
    /// 顺序固定为「取上下文（重新读配置）→ 写本地配置（失败回滚）→ 回读生效身份 →
    /// 与预期比对（不一致回滚并报错）→ 记审计事件」。只写 `--local`，不碰
    /// global / system / worktree 配置，也不碰 remote 与凭据。
    pub(crate) fn apply_identity_config(
        &self,
        repository_id: &str,
    ) -> std::result::Result<IdentityApplyPreviewView, CommandError> {
        let context = self.identity_apply_context(repository_id)?;
        let path = Path::new(&context.path);

        let before = gitguard_git::write_local_identity(path, &context.name, &context.email)
            .map_err(|error| {
                warn_line(&format!(
                    "gitguard: could not apply the identity config in {}: {error}",
                    context.path
                ));
                command_error(ERROR_IDENTITY_APPLY_FAILED)
            })?;

        // 回读生效身份：worktree 配置、命令行注入等仍可能盖过 local，必须验证。
        let effective = gitguard_git::effective_identity(path).map_err(|error| {
            warn_line(&format!(
                "gitguard: could not verify the identity config in {}: {error}",
                context.path
            ));
            let _ = gitguard_git::restore_local_identity(path, &before);
            command_error(ERROR_IDENTITY_APPLY_VERIFICATION_FAILED)
        })?;
        let matches = effective
            .name
            .as_deref()
            .map(str::trim)
            .is_some_and(|value| value == context.name)
            && effective
                .email
                .as_deref()
                .map(gitguard_config::normalize_email)
                .is_some_and(|value| value == gitguard_config::normalize_email(&context.email));

        if !matches {
            if let Err(error) = gitguard_git::restore_local_identity(path, &before) {
                warn_line(&format!(
                    "gitguard: could not roll back the identity config in {}: {error}",
                    context.path
                ));
            }
            return Err(command_error(ERROR_IDENTITY_APPLY_VERIFICATION_FAILED));
        }

        self.record_identity_event(
            IdentityAuditAction::IdentityConfigApplied,
            Some(&context.path),
            Some(repository_id),
            None,
        );
        self.build_identity_apply_preview(&context)
    }

    /// 「应用配置」需要的上下文：仓库路径与配置层预期的名 / 邮箱。
    fn identity_apply_context(
        &self,
        repository_id: &str,
    ) -> std::result::Result<IdentityApplyContext, CommandError> {
        let config = lock(&self.configuration).config.clone();
        let Some(index) = config
            .repositories
            .iter()
            .position(|repo| repo.repository_id == repository_id)
        else {
            return Err(command_error(ERROR_REPOSITORY_NOT_FOUND));
        };
        let repo = &config.repositories[index];
        let (identity, _broken) = gitguard_config::effective_identity(&config, repo);
        let Some(identity) = identity else {
            return Err(command_error(ERROR_IDENTITY_APPLY_UNAVAILABLE));
        };
        let name = identity.name.trim().to_owned();
        let email = identity.email.trim().to_owned();
        if name.is_empty() || email.is_empty() {
            // 旧数据或被手工改坏的登记记录：不猜，按不可应用处理。
            return Err(command_error(ERROR_IDENTITY_APPLY_UNAVAILABLE));
        }
        let path = repo.canonical_path.clone();
        Ok(IdentityApplyContext {
            repository_id: repository_id.to_owned(),
            path,
            name,
            email,
            config,
            repo_index: Some(index),
        })
    }

    /// 用已取到的上下文构造预览；读 Git 失败时把无法判断的原因交给稳定状态码。
    fn build_identity_apply_preview(
        &self,
        context: &IdentityApplyContext,
    ) -> std::result::Result<IdentityApplyPreviewView, CommandError> {
        let path = Path::new(&context.path);
        let local = gitguard_git::local_identity(path).map_err(|error| {
            warn_line(&format!(
                "gitguard: could not read the local identity in {}: {error}",
                context.path
            ));
            command_error(ERROR_IDENTITY_APPLY_UNAVAILABLE)
        })?;
        let effective = gitguard_git::effective_identity(path).ok();
        let actual_pair = effective.as_ref().map(|effective| {
            (
                effective.name.as_deref().unwrap_or(""),
                effective.email.as_deref().unwrap_or(""),
            )
        });
        let repo = context
            .repo_index
            .map(|index| &context.config.repositories[index]);
        let status = match repo {
            Some(repo) => {
                gitguard_config::check_identity_config(&context.config, repo, actual_pair).as_str()
            }
            None => "indeterminate",
        };
        Ok(IdentityApplyPreviewView {
            repository_id: context.repository_id.clone(),
            repository_path: context.path.clone(),
            expected_name: context.name.clone(),
            expected_email: context.email.clone(),
            current_name: effective.as_ref().and_then(|value| value.name.clone()),
            current_email: effective.as_ref().and_then(|value| value.email.clone()),
            local_name: local.name,
            local_email: local.email,
            env_override: effective
                .as_ref()
                .is_some_and(|effective| effective.env_override),
            status,
        })
    }
}

/// 「应用配置」要用的上下文；配置在预览期间保持不变。
struct IdentityApplyContext {
    repository_id: String,
    path: String,
    name: String,
    email: String,
    config: AppConfig,
    repo_index: Option<usize>,
}
