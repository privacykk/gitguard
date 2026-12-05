//! 分支模式的 glob 匹配与形状校验：纯字符串处理，规则匹配与策略结论共用同一套语义。

use gitguard_core::{GitGuardError, Result};

/// 分支模式里允许的最大通配符数量（`*` 与 `?` 各算一个）。
///
/// `glob_matches` 本身已是 O(模式长度 × 文本长度) 的动态规划，这里再加一道上限，
/// 防止手工编辑出的超长通配符模式拖慢 pre-push Hook；`gitguard-config` 的写入校验
/// 使用同名常量与同样的错误文案，两处必须保持一致。
pub const MAX_BRANCH_PATTERN_WILDCARDS: usize = 64;

/// 校验分支规则模式：非空、长度受限、通配符数量受限、无空白 / 控制字符 / 花括号 / 反斜杠。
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
    if pattern.chars().filter(|c| matches!(c, '*' | '?')).count() > MAX_BRANCH_PATTERN_WILDCARDS {
        return Err(GitGuardError::InvalidInput(format!(
            "branch pattern may contain at most {MAX_BRANCH_PATTERN_WILDCARDS} wildcard characters"
        )));
    }
    Ok(())
}

/// 极简 glob 匹配：`**` 匹配任意字符（含 `/`），`*` 匹配不含 `/` 的若干字符，
/// `?` 匹配单个任意字符；其余字符精确比较。
///
/// **按字符（Unicode 标量值）匹对，不按字节**：`?`、`*` 与 `**` 都消费完整字符，
/// 因此 `refs/heads/feature/?` 能匹配 `refs/heads/feature/中`，也只有一个汉字
/// 的宽度。这是本函数的固定语义，规则匹配、终端预览与策略结论共用它。
///
/// 实现是带备忘的动态规划（`O(模式长度 × 文本长度)`），不会出现 `*a` 重复
/// 多次时的指数级回溯；模式再经 [`validate_branch_pattern`] 收窄（≤ 200 字节、
/// 通配符数量受限），这里只用于规则匹配，不参与任何解析。
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (pattern_len, text_len) = (pattern.len(), text.len());

    // memo[i][j]：「模式从 i 开始的后缀」能否匹配「文本从 j 开始的后缀」。
    // 从后向前填表，每个单元格只依赖右侧与下方的单元格。
    let mut memo = vec![vec![false; text_len + 1]; pattern_len + 1];
    memo[pattern_len][text_len] = true;
    for i in (0..pattern_len).rev() {
        for j in (0..=text_len).rev() {
            memo[i][j] = match pattern[i] {
                // `**`：可以吃空，也可以吃掉任意一个字符（含 `/`）后继续。
                '*' if pattern.get(i + 1) == Some(&'*') => {
                    memo[i + 2][j] || (j < text_len && memo[i][j + 1])
                }
                // `*`：可以吃空，也可以吃掉一个非 `/` 字符后继续。
                '*' => memo[i + 1][j] || (j < text_len && text[j] != '/' && memo[i][j + 1]),
                // `?`：恰好一个字符，可以是 `/` 或任何多字节字符。
                '?' => j < text_len && memo[i + 1][j + 1],
                literal => j < text_len && text[j] == literal && memo[i + 1][j + 1],
            };
        }
    }
    memo[0][0]
}

#[cfg(test)]
mod tests;
