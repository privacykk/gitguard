//! 策略层：原型调试策略 + 正式推送策略评估（M5）。
//!
//! 这是纯逻辑层：不弹窗、不访问 UI/数据库、不执行命令、不读时间或随机数，
//! 也不得在「无法判断」时返回 `Allow`。所有外部事实（配置、Git 读取结果）
//! 由调用方收集后装进 [`PolicyInput`]，本 crate 只按优先级给出结论与稳定原因码。
//!
//! 优先级链（docs/ARCHITECTURE.md）：
//! 紧急禁用 → 记录/输入不可信 → 显式禁止 → 高风险强制确认 → 分支规则 →
//! 仓库开关 → 全局默认；同一层内冲突按 `Deny > RequireConfirmation > Allow` 裁决。

mod evaluate;
mod glob;
mod prototype;
mod rewrite;
mod types;

pub use evaluate::evaluate_push;
pub use glob::{glob_matches, validate_branch_pattern, MAX_BRANCH_PATTERN_WILDCARDS};
pub use prototype::{evaluate, PrototypePolicy};
pub use rewrite::RewriteState;
pub use types::policy_reason;
pub use types::{BranchRule, IdentityState, PolicyInput, RemoteState};
