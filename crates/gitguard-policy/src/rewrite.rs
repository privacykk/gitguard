//! 改写风险档位：由调用方用 `gitguard-git` 的祖先关系结论填写，本模块只做判定。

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

impl RewriteState {
    /// 是否属于第 5 层的「高风险改写」：会丢弃远端已有提交，或无法判断。
    ///
    /// 这里刻意用穷尽的 `match` 而不是 `matches!`：将来给 [`RewriteState`]
    /// 新增变体时，编译器会强制在此表态，避免新状态静默落入「不强制确认」的
    /// 分支（fail-open 方向）。
    pub(crate) fn is_high_risk(self) -> bool {
        match self {
            Self::Rewrites | Self::Unknown => true,
            Self::FastForward | Self::Deletion => false,
        }
    }
}
