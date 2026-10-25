//! 策略层：原型调试策略 + 正式推送策略评估（M5）。
//!
//! 这是纯逻辑层：不弹窗、不访问 UI/数据库、不执行命令、不读时间或随机数，
//! 也不得在「无法判断」时返回 `Allow`。所有外部事实（配置、Git 读取结果）
//! 由调用方收集后装进 [`PolicyInput`]，本 crate 只按优先级给出结论与稳定原因码。
//!
//! 优先级链（docs/ARCHITECTURE.md）：
//! 紧急禁用 → 记录/输入不可信 → 显式禁止 → 高风险强制确认 → 分支规则 →
//! 仓库开关 → 全局默认；同一层内冲突按 `Deny > RequireConfirmation > Allow` 裁决。

use std::str::FromStr;

use gitguard_core::{Decision, GitGuardError, PolicyResult, RefUpdate, Result};

/// 原型阶段由 `--policy` 显式指定的策略。
///
/// Week 1 没有正式的策略配置与确认服务，因此不提供任何默认值：
/// 不传 `--policy` 就是参数错误，而不是默认放行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrototypePolicy {
    /// 直接放行；仅用于演示与测试。
    Allow,
    /// 直接拒绝。
    Deny,
    /// 需要确认；确认服务未实现，最终仍会被拒绝。
    RequireConfirmation,
    /// 模拟策略故障，用于验证 fail-closed 路径。
    Unavailable,
}

/// 从命令行字符串解析策略；未知取值返回参数错误，绝不回退到 `allow`。
impl FromStr for PrototypePolicy {
    type Err = GitGuardError;

    fn from_str(value: &str) -> Result<Self> {
        match value {
            "allow" => Ok(Self::Allow),
            "deny" => Ok(Self::Deny),
            "confirm" => Ok(Self::RequireConfirmation),
            "unavailable" => Ok(Self::Unavailable),
            _ => Err(GitGuardError::InvalidInput(format!(
                "unknown policy '{value}'; expected allow, deny, confirm, or unavailable"
            ))),
        }
    }
}

/// 根据策略与本次 push 的 ref 列表给出判断（仅 `--policy` 调试模式）。
///
/// - 没有任何 ref 视为调用方出错，返回 `InvalidInput`；
/// - `Unavailable` 走错误通道而不是 `Deny`，让 CLI 用不同的退出码区分
///   策略故障与明确拒绝（fail-closed 但不混淆原因）。
///
/// 返回值里的 `reason_code` 是稳定标识，供测试与后续 UI 使用。
pub fn evaluate(policy: PrototypePolicy, updates: &[RefUpdate]) -> Result<PolicyResult> {
    if updates.is_empty() {
        return Err(GitGuardError::InvalidInput(
            "at least one ref update is required".into(),
        ));
    }

    match policy {
        PrototypePolicy::Allow => Ok(PolicyResult::new(Decision::Allow, "explicit_allow")),
        PrototypePolicy::Deny => Ok(PolicyResult::new(Decision::Deny, "explicit_deny")),
        PrototypePolicy::RequireConfirmation => Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            "confirmation_required",
        )),
        PrototypePolicy::Unavailable => Err(GitGuardError::PolicyUnavailable(
            "the prototype policy was explicitly marked unavailable".into(),
        )),
    }
}

/// 正式策略的稳定原因码：与审计、前端文案一一对应，改动必须同步文档与测试。
pub mod policy_reason {
    /// 紧急禁用生效，所有推送被拒绝。
    pub const EMERGENCY_DISABLED: &str = "emergency_disabled";
    /// Hook 携带的仓库 id 在配置里没有对应登记记录。
    pub const REPOSITORY_RECORD_MISSING: &str = "repository_record_missing";
    /// 提交身份无法判断（读不到提交、邮箱形状非法或多 ref 身份不一致）。
    pub const IDENTITY_UNRESOLVED: &str = "identity_unresolved";
    /// 提交身份命中显式禁止清单。
    pub const IDENTITY_DENIED: &str = "identity_denied";
    /// 分支命中显式禁止规则。
    pub const BRANCH_DENIED: &str = "branch_denied";
    /// 本次 push 会改写（或无法判断是否改写）远端历史，强制确认；
    /// 删除远端 ref 不走这一码，它由分支规则与开关层裁决。
    pub const HIGH_RISK_REWRITE: &str = "high_risk_rewrite";
    /// 目标 remote 相对登记快照已失效或无法判断，不允许沿用旧记录放行。
    pub const REMOTE_INVALID: &str = "remote_invalid";
    /// 分支命中强制确认规则。
    pub const BRANCH_CONFIRMATION: &str = "branch_confirmation";
    /// 分支命中显式允许规则。
    pub const BRANCH_ALLOWED: &str = "branch_allowed";
    /// 仓库登记记录显式关闭了推送保护。
    pub const REPOSITORY_DISABLED: &str = "repository_disabled";
    /// 仓库保护开启，按开关需要确认。
    ///
    /// 故意不用 `confirmation_required`：那是审计命名空间（
    /// `gitguard_audit::reason::CONFIRMATION_REQUIRED`）的码，两者同值会在
    /// 阅读 stderr 与审计时混淆来源。
    pub const REPOSITORY_PROTECTED: &str = "repository_protected";
    /// 未登记仓库回落到全局默认。
    pub const GLOBAL_DEFAULT: &str = "global_default";
}

/// 本次 push 涉及的提交身份（committer email）判断结果。
///
/// 注意：这里只是提交元数据，与 SSH / HTTPS 的远端认证身份无关，
/// 也绝不能被描述成远端身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityState {
    /// 所有待推送提交的 committer email 一致，且能在配置里找到对应身份（携带身份 id）。
    Known(String),
    /// committer email 形状合法，但不属于任何已登记身份。
    Unbound,
    /// 读不到提交、邮箱形状非法，或多个待推送 ref 的提交身份不一致。
    Unresolved,
}

/// 单条 ref 更新的改写风险，由调用方用 `gitguard-git` 的祖先关系结论填写。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewriteState {
    /// 快进更新（或新建分支：不会丢弃远端提交）。
    FastForward,
    /// 删除远端 ref：不重写历史，但会让远端分支 / tag 消失。
    ///
    /// 它**不属于**第 5 层的「高风险改写」（那一层比的是丢弃已有提交），
    /// 但仍由第 3 层禁止规则、第 6~8 层的分支规则与开关裁决；保护开启时照旧要求确认。
    Deletion,
    /// 会丢弃目标远端已有的提交（非快进、tag 更新）。
    Rewrites,
    /// 无法判断：按「可能改写」处理。
    Unknown,
}

/// 目标 remote 相对登记快照的状态，由调用方比较配置与 `git remote` 后填写。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteState {
    /// 名称与 URL 都与登记快照一致，或者从未登记过快照（沿用现有契约）。
    Valid,
    /// 名称还在但 URL 与快照不一致：旧记录失效。
    UrlChanged,
    /// 快照里找不到这个名称（被删除或从未同步过）。
    NameMissing,
    /// 无法判断（`git remote` 读取失败等）。
    Unknown,
}

/// 一条分支规则：glob 模式 + 决策。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchRule {
    /// 匹配 `remote_ref` 的 glob 模式（支持 `*`、`?`、`**`，见 [`glob_matches`]）。
    pub pattern: String,
    /// 命中后的决策（只允许三种显式取值）。
    pub decision: Decision,
}

/// 正式策略评估的输入：全部是调用方收集好的事实，本层不做 IO。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyInput<'a> {
    /// 紧急禁用（全局一键停止所有推送）。
    pub emergency_disabled: bool,
    /// 本次 push 的 ref 更新列表（至少要有一条）。
    pub updates: &'a [RefUpdate],
    /// 与 `updates` 一一对应的改写风险结论。
    pub rewrites: &'a [RewriteState],
    /// Hook 的仓库 id 能否在配置里找到对应登记记录（不带 id 的旧脚本按路径匹配）。
    pub repository_record: Option<&'a str>,
    /// 登记记录里的保护开关：`None` 表示仓库未登记，`Some(false)` 表示显式关闭。
    pub repository_protection: Option<bool>,
    /// 未登记仓库的全局默认；`Allow` 也只会被解释成普通回落，不构成显式放行捷径。
    pub unregistered_default: Decision,
    /// 目标 remote 的登记快照状态。
    pub remote: RemoteState,
    /// 提交身份判断结果。
    pub identity: IdentityState,
    /// 显式禁止推送的身份 id 列表。
    pub denied_identity_ids: &'a [String],
    /// 分支规则（仓库级配置；优先级低于高风险与失效检查）。
    pub branch_rules: &'a [BranchRule],
}

/// 正式策略评估：返回决策与稳定原因码。
///
/// - ref 列表为空、改写结论数量对不上属于调用方错误，走错误通道（退出码 3/4 由 CLI 映射）；
/// - 任何一层拿不准都会落到 `RequireConfirmation`，绝不返回 `Allow`；
/// - 同一层内先查禁止、再查强制确认、最后才是允许，
///   实现 `Deny > RequireConfirmation > Allow` 的冲突裁决。
pub fn evaluate_push(input: &PolicyInput<'_>) -> Result<PolicyResult> {
    if input.updates.is_empty() {
        return Err(GitGuardError::InvalidInput(
            "at least one ref update is required".into(),
        ));
    }
    if input.rewrites.len() != input.updates.len() {
        return Err(GitGuardError::PolicyUnavailable(
            "rewrite conclusions do not line up with the ref updates".into(),
        ));
    }

    // 1) 紧急禁用：最高优先级，只能显式解除。
    if input.emergency_disabled {
        return Ok(PolicyResult::new(
            Decision::Deny,
            policy_reason::EMERGENCY_DISABLED,
        ));
    }

    // 2) 记录丢失：Hook 带着 id 但配置里没有对应记录，用户原本的开关不可知。
    if input.repository_record.is_none() && input.repository_protection.is_some() {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::REPOSITORY_RECORD_MISSING,
        ));
    }

    // 3) 显式禁止：身份禁令只在身份可判断时生效；分支禁止规则无论如何都先结算。
    if let IdentityState::Known(identity_id) = &input.identity {
        if input
            .denied_identity_ids
            .iter()
            .any(|denied| denied == identity_id)
        {
            return Ok(PolicyResult::new(
                Decision::Deny,
                policy_reason::IDENTITY_DENIED,
            ));
        }
    }
    if first_matching_rule(input, Decision::Deny).is_some() {
        return Ok(PolicyResult::new(
            Decision::Deny,
            policy_reason::BRANCH_DENIED,
        ));
    }

    // 4) 身份无法判断：读不出提交就无法套用身份相关规则，按确认处理；
    //    它必须挡在任何显式放行路径之前。
    if input.identity == IdentityState::Unresolved {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::IDENTITY_UNRESOLVED,
        ));
    }

    // 5) 高风险强制确认：非快进改写、tag 移动、无法判断的 remote 记录。
    //    删除远端 ref（[`RewriteState::Deletion`]）不丢弃已有提交，不进这一层，
    //    由后面的分支规则与开关裁决；任何未被显式列出的状态都不会被当成放行理由。
    if input
        .updates
        .iter()
        .zip(input.rewrites)
        .any(|(_update, rewrite)| matches!(rewrite, RewriteState::Rewrites | RewriteState::Unknown))
    {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::HIGH_RISK_REWRITE,
        ));
    }
    if !matches!(input.remote, RemoteState::Valid) {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::REMOTE_INVALID,
        ));
    }

    // 6) 规则层：先强制确认，再允许。
    if first_matching_rule(input, Decision::RequireConfirmation).is_some() {
        return Ok(PolicyResult::new(
            Decision::RequireConfirmation,
            policy_reason::BRANCH_CONFIRMATION,
        ));
    }
    if first_matching_rule(input, Decision::Allow).is_some() {
        return Ok(PolicyResult::new(
            Decision::Allow,
            policy_reason::BRANCH_ALLOWED,
        ));
    }

    // 7) 仓库开关：登记记录显式关闭保护才允许；保护开启则确认。
    if input.repository_protection.is_some() {
        return Ok(PolicyResult::new(
            if input.repository_protection == Some(false) {
                Decision::Allow
            } else {
                Decision::RequireConfirmation
            },
            if input.repository_protection == Some(false) {
                policy_reason::REPOSITORY_DISABLED
            } else {
                policy_reason::REPOSITORY_PROTECTED
            },
        ));
    }

    // 8) 未登记仓库：回落到全局默认。这是一个显式的用户开关（未登记仓库是否拦截），
    //    不是「无法判断」，因此 Allow 可以据此放行；高风险检查（第 4~5 层）已在其之前拦下。
    Ok(PolicyResult::new(
        input.unregistered_default,
        policy_reason::GLOBAL_DEFAULT,
    ))
}

/// 找到第一条命中指定决策的分支规则。
fn first_matching_rule<'a>(input: &PolicyInput<'a>, decision: Decision) -> Option<&'a BranchRule> {
    input
        .branch_rules
        .iter()
        .find(|rule| rule.decision == decision && refs_match(rule, input.updates))
}

/// 规则是否命中本次 push：任一更新的 `remote_ref` 匹配模式即命中
/// （删除远端 ref 也算，让「禁止删除 refs/heads/main」这类规则可以生效）。
fn refs_match(rule: &BranchRule, updates: &[RefUpdate]) -> bool {
    updates
        .iter()
        .any(|update| glob_matches(&rule.pattern, &update.remote_ref))
}

/// 校验分支规则模式：非空、长度受限、无空白 / 控制字符 / 花括号 / 反斜杠。
pub fn validate_branch_pattern(pattern: &str) -> Result<()> {
    if pattern.is_empty() || pattern.len() > 200 {
        return Err(GitGuardError::InvalidInput(
            "branch pattern must be non-empty and at most 200 bytes".into(),
        ));
    }
    if pattern
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '{' | '}' | '\\'))
    {
        return Err(GitGuardError::InvalidInput(
            "branch pattern contains forbidden characters".into(),
        ));
    }
    Ok(())
}

/// 极简 glob 匹配：`**` 匹配任意字符（含 `/`），`*` 匹配不含 `/` 的若干字符，
/// `?` 匹配单个任意字符；其余字符精确比较。
///
/// 模式先经 [`validate_branch_pattern`] 收窄（≤ 200 字节），ref 名长度也有限，
/// 这里的递归回溯不会造成实际问题；只用于规则匹配，不参与任何解析。
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    fn go(pattern: &[u8], text: &[u8]) -> bool {
        if pattern.is_empty() {
            return text.is_empty();
        }
        match pattern[0] {
            b'*' if pattern.get(1) == Some(&b'*') => {
                // `**`：从最短到最长逐位尝试吃掉前缀。
                (0..=text.len()).any(|skip| go(&pattern[2..], &text[skip..]))
            }
            b'*' => {
                // `*`：可以吃空，也可以吃一段不含 `/` 的字符。
                go(&pattern[1..], text)
                    || (!text.is_empty() && text[0] != b'/' && go(pattern, &text[1..]))
            }
            b'?' if !text.is_empty() => go(&pattern[1..], &text[1..]),
            c if !text.is_empty() && text[0] == c => go(&pattern[1..], &text[1..]),
            _ => false,
        }
    }
    go(pattern.as_bytes(), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn updates() -> Vec<RefUpdate> {
        vec![RefUpdate {
            local_ref: "refs/heads/main".into(),
            local_oid: "a".repeat(40),
            remote_ref: "refs/heads/main".into(),
            remote_oid: "b".repeat(40),
        }]
    }

    #[test]
    fn returns_explicit_decisions_and_reason_codes() {
        let cases = [
            (PrototypePolicy::Allow, Decision::Allow, "explicit_allow"),
            (PrototypePolicy::Deny, Decision::Deny, "explicit_deny"),
            (
                PrototypePolicy::RequireConfirmation,
                Decision::RequireConfirmation,
                "confirmation_required",
            ),
        ];

        for (policy, decision, reason) in cases {
            let result = evaluate(policy, &updates()).expect("policy should evaluate");
            assert_eq!(result.decision, decision);
            assert_eq!(result.reason_code, reason);
        }
    }

    #[test]
    fn unavailable_and_empty_input_fail_closed() {
        assert!(matches!(
            evaluate(PrototypePolicy::Unavailable, &updates()),
            Err(GitGuardError::PolicyUnavailable(_))
        ));
        assert!(matches!(
            evaluate(PrototypePolicy::Allow, &[]),
            Err(GitGuardError::InvalidInput(_))
        ));
    }

    #[test]
    fn rejects_unknown_policy() {
        assert!("implicit-allow".parse::<PrototypePolicy>().is_err());
    }

    // ---- 正式策略评估（M5）----

    fn ref_update(remote_ref: &str) -> RefUpdate {
        RefUpdate {
            local_ref: "refs/heads/topic".into(),
            local_oid: "a".repeat(40),
            remote_ref: remote_ref.into(),
            remote_oid: "b".repeat(40),
        }
    }

    fn input<'a>(updates: &'a [RefUpdate]) -> PolicyInput<'a> {
        PolicyInput {
            emergency_disabled: false,
            updates,
            rewrites: &[RewriteState::FastForward],
            repository_record: Some("repo-1"),
            repository_protection: Some(true),
            unregistered_default: Decision::RequireConfirmation,
            remote: RemoteState::Valid,
            identity: IdentityState::Known("id-1".into()),
            denied_identity_ids: &[],
            branch_rules: &[],
        }
    }

    fn decision(input: &PolicyInput<'_>) -> (Decision, String) {
        let result = evaluate_push(input).expect("policy should evaluate");
        (result.decision, result.reason_code)
    }

    #[test]
    fn emergency_disable_denies_everything() {
        let updates = [ref_update("refs/heads/main")];
        let rules = [BranchRule {
            pattern: "refs/heads/main".into(),
            decision: Decision::Allow,
        }];
        let mut policy_input = input(&updates);
        policy_input.emergency_disabled = true;
        // 即使仓库关闭保护、规则显式允许，紧急禁用仍是最高优先级。
        policy_input.repository_protection = Some(false);
        policy_input.branch_rules = &rules;
        assert_eq!(
            decision(&policy_input),
            (
                Decision::Deny,
                policy_reason::EMERGENCY_DISABLED.to_string()
            )
        );
    }

    #[test]
    fn missing_repository_record_requires_confirmation() {
        let updates = [ref_update("refs/heads/main")];
        let rules = [BranchRule {
            pattern: "refs/heads/main".into(),
            decision: Decision::Allow,
        }];
        let mut policy_input = input(&updates);
        policy_input.repository_record = None;
        policy_input.repository_protection = Some(false);
        policy_input.branch_rules = &rules;
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::REPOSITORY_RECORD_MISSING.to_string()
            )
        );
    }

    #[test]
    fn invalid_or_unknown_remote_cannot_be_allowed_by_rules() {
        let updates = [ref_update("refs/heads/main")];
        let rules = [BranchRule {
            pattern: "refs/heads/main".into(),
            decision: Decision::Allow,
        }];
        for remote in [
            RemoteState::UrlChanged,
            RemoteState::NameMissing,
            RemoteState::Unknown,
        ] {
            let mut policy_input = input(&updates);
            policy_input.repository_protection = Some(false);
            policy_input.remote = remote;
            policy_input.branch_rules = &rules;
            assert_eq!(
                decision(&policy_input),
                (
                    Decision::RequireConfirmation,
                    policy_reason::REMOTE_INVALID.to_string()
                ),
                "remote {remote:?} 失效时不得静默沿用旧记录放行"
            );
        }
    }

    #[test]
    fn unresolved_identity_blocks_allow_paths() {
        let updates = [ref_update("refs/heads/main")];
        let allow_rules = [BranchRule {
            pattern: "refs/heads/main".into(),
            decision: Decision::Allow,
        }];
        let deny_rules = [BranchRule {
            pattern: "refs/heads/main".into(),
            decision: Decision::Deny,
        }];
        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(false);
        policy_input.identity = IdentityState::Unresolved;
        policy_input.branch_rules = &allow_rules;
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::IDENTITY_UNRESOLVED.to_string()
            )
        );

        // 显式禁止规则在身份不明时仍然生效（拒绝优先于确认）。
        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(false);
        policy_input.identity = IdentityState::Unresolved;
        policy_input.branch_rules = &deny_rules;
        assert_eq!(
            decision(&policy_input),
            (Decision::Deny, policy_reason::BRANCH_DENIED.to_string())
        );

        // 未绑定到任何登记身份（Unbound）不阻断：沿用仓库开关的结论。
        let mut policy_input = input(&updates);
        policy_input.identity = IdentityState::Unbound;
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::REPOSITORY_PROTECTED.to_string()
            )
        );
    }

    #[test]
    fn denied_identity_beats_disabled_protection() {
        let updates = [ref_update("refs/heads/main")];
        let denied = ["id-1".to_string()];
        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(false);
        policy_input.denied_identity_ids = &denied;
        assert_eq!(
            decision(&policy_input),
            (Decision::Deny, policy_reason::IDENTITY_DENIED.to_string())
        );
    }

    #[test]
    fn rewrite_risk_forces_confirmation_over_rules_and_switches() {
        let updates = [ref_update("refs/heads/main")];
        let rules = [BranchRule {
            pattern: "refs/heads/main".into(),
            decision: Decision::Allow,
        }];
        for rewrite in [RewriteState::Rewrites, RewriteState::Unknown] {
            let rewrites = &[rewrite];
            let mut policy_input = input(&updates);
            policy_input.repository_protection = Some(false);
            policy_input.rewrites = rewrites;
            policy_input.branch_rules = &rules;
            assert_eq!(
                decision(&policy_input),
                (
                    Decision::RequireConfirmation,
                    policy_reason::HIGH_RISK_REWRITE.to_string()
                ),
                "改写风险 {rewrite:?} 必须强制确认"
            );
        }

        // 删除远端 ref 不丢弃已有提交：不进第 5 层，按其它层结论走。
        let mut deletion = ref_update("refs/heads/main");
        deletion.local_ref = "(delete)".into();
        deletion.local_oid = "0".repeat(40);
        let updates = [deletion];
        let mut policy_input = input(&updates);
        policy_input.rewrites = &[RewriteState::Deletion];
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::REPOSITORY_PROTECTED.to_string()
            )
        );
    }

    #[test]
    fn deletion_still_follows_deny_rules_and_disabled_protection() {
        let mut deletion = ref_update("refs/heads/main");
        deletion.local_ref = "(delete)".into();
        deletion.local_oid = "0".repeat(40);
        let updates = [deletion];

        // 保护显式关闭时，删除与其它更新一样回落到开关结论；
        // 但命中禁止规则或身份禁令时仍然被挡。
        let mut policy_input = input(&updates);
        policy_input.rewrites = &[RewriteState::Deletion];
        policy_input.repository_protection = Some(false);
        assert_eq!(
            decision(&policy_input),
            (
                Decision::Allow,
                policy_reason::REPOSITORY_DISABLED.to_string()
            )
        );

        let deny_rules = [BranchRule {
            pattern: "refs/heads/main".into(),
            decision: Decision::Deny,
        }];
        let mut policy_input = input(&updates);
        policy_input.rewrites = &[RewriteState::Deletion];
        policy_input.branch_rules = &deny_rules;
        assert_eq!(
            decision(&policy_input),
            (Decision::Deny, policy_reason::BRANCH_DENIED.to_string())
        );

        // 未知状态（包括未来新增的档位）绝不会被当成放行理由。
        let mut policy_input = input(&updates);
        policy_input.rewrites = &[RewriteState::Unknown];
        policy_input.repository_protection = Some(false);
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::HIGH_RISK_REWRITE.to_string()
            )
        );
    }

    #[test]
    fn branch_rules_follow_deny_confirm_allow_order() {
        let updates = [ref_update("refs/heads/main")];
        let allow_rule = BranchRule {
            pattern: "refs/heads/*".into(),
            decision: Decision::Allow,
        };
        let confirm_rule = BranchRule {
            pattern: "refs/heads/main".into(),
            decision: Decision::RequireConfirmation,
        };
        let deny_rule = BranchRule {
            pattern: "refs/heads/main".into(),
            decision: Decision::Deny,
        };

        // Deny 压过一切规则；其次 RequireConfirmation 压过 Allow；最后才是显式允许。
        let confirm_then_allow = [confirm_rule.clone(), allow_rule.clone()];
        let deny_then_others = [deny_rule.clone(), confirm_rule, allow_rule.clone()];
        let only_allow = [allow_rule];
        let unrelated_deny = [BranchRule {
            pattern: "refs/heads/release-*".into(),
            decision: Decision::Deny,
        }];

        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(false);
        policy_input.branch_rules = &deny_then_others;
        assert_eq!(
            decision(&policy_input),
            (Decision::Deny, policy_reason::BRANCH_DENIED.to_string())
        );

        // 没有更高的命中时，显式允许生效。
        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(true);
        policy_input.branch_rules = &confirm_then_allow;
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::BRANCH_CONFIRMATION.to_string()
            )
        );

        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(true);
        policy_input.branch_rules = &only_allow;
        assert_eq!(
            decision(&policy_input),
            (Decision::Allow, policy_reason::BRANCH_ALLOWED.to_string())
        );

        // 规则按 remote_ref 匹配，无关分支不受影响。
        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(true);
        policy_input.branch_rules = &unrelated_deny;
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::REPOSITORY_PROTECTED.to_string()
            )
        );
    }

    #[test]
    fn repository_switch_and_global_default_follow_existing_contract() {
        let updates = [ref_update("refs/heads/main")];
        // 保护开启：需要确认（策略命名空间的 `repository_protected`）。
        assert_eq!(
            decision(&input(&updates)),
            (
                Decision::RequireConfirmation,
                policy_reason::REPOSITORY_PROTECTED.to_string()
            )
        );
        // 保护关闭：显式允许。
        let mut policy_input = input(&updates);
        policy_input.repository_protection = Some(false);
        assert_eq!(
            decision(&policy_input),
            (
                Decision::Allow,
                policy_reason::REPOSITORY_DISABLED.to_string()
            )
        );
        // 未登记仓库：回落全局默认。默认要求确认时确认，显式关闭保护时直接放行
        // （docs/SECURITY.md 记录的已知削弱点；高风险改写仍会在更高层被拦下）。
        let mut policy_input = input(&updates);
        policy_input.repository_record = None;
        policy_input.repository_protection = None;
        policy_input.unregistered_default = Decision::RequireConfirmation;
        assert_eq!(
            decision(&policy_input),
            (
                Decision::RequireConfirmation,
                policy_reason::GLOBAL_DEFAULT.to_string()
            )
        );
        let mut policy_input = policy_input.clone();
        policy_input.unregistered_default = Decision::Allow;
        assert_eq!(
            decision(&policy_input),
            (Decision::Allow, policy_reason::GLOBAL_DEFAULT.to_string()),
            "全局默认关闭保护时未登记仓库应直接放行"
        );
    }

    #[test]
    fn evaluate_push_rejects_broken_inputs() {
        let updates = [ref_update("refs/heads/main")];
        let policy_input = input(&[]);
        assert!(matches!(
            evaluate_push(&policy_input),
            Err(GitGuardError::InvalidInput(_))
        ));

        // 改写结论数量对不上：调用方接线错误，按策略不可用处理（fail-closed）。
        let mut policy_input = input(&updates);
        policy_input.rewrites = &[];
        assert!(matches!(
            evaluate_push(&policy_input),
            Err(GitGuardError::PolicyUnavailable(_))
        ));
    }

    #[test]
    fn glob_matches_common_ref_patterns() {
        assert!(glob_matches("refs/heads/main", "refs/heads/main"));
        assert!(glob_matches("refs/heads/*", "refs/heads/topic"));
        assert!(!glob_matches("refs/heads/*", "refs/heads/nested/topic"));
        assert!(glob_matches("refs/heads/**", "refs/heads/nested/topic"));
        assert!(glob_matches("refs/tags/v*", "refs/tags/v1.2"));
        assert!(glob_matches("refs/heads/feature/?", "refs/heads/feature/a"));
        assert!(!glob_matches(
            "refs/heads/feature/?",
            "refs/heads/feature/ab"
        ));
        assert!(!glob_matches("refs/heads/main", "refs/heads/feature/main"));
        assert!(glob_matches("**", "anything/at/all"));
        assert!(!glob_matches("*", "anything/at/all"));
        assert!(glob_matches(
            "refs/heads/release-*",
            "refs/heads/release-2026"
        ));
        assert!(!glob_matches("refs/heads/release-*", "refs/heads/main"));
    }

    #[test]
    fn branch_pattern_validation_rejects_unsafe_shapes() {
        assert!(validate_branch_pattern("refs/heads/main").is_ok());
        assert!(validate_branch_pattern("refs/heads/feature/*").is_ok());
        for pattern in [
            "",
            "refs/heads/ main",
            "refs/heads/\nmain",
            "refs/heads/{,-}",
            "refs/heads\\main",
            &"a".repeat(201),
        ] {
            assert!(
                validate_branch_pattern(pattern).is_err(),
                "模式 {pattern:?} 应被拒绝"
            );
        }
    }
}
