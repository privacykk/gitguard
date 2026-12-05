//! 终端确认界面的渲染。
//!
//! 这里只做「预览 → 文本行」的转换，不写终端，方便单独测试；配色（[`Paint`]）
//! 同时负责过滤所有来自仓库的文本。

use gitguard_audit::{redact_url, sanitize_text};

use super::Preview;

/// 单行提交标题的最大显示宽度（按字符计），超出部分截断并加省略号。
const MAX_SUBJECT_CHARS: usize = 72;

/// 头部「标签 + 值」两列里标签列的宽度（按字符计），用来让值左对齐。
const LABEL_WIDTH: usize = 11;

/// 终端配色开关：负责给关键内容着色，同时过滤所有来自仓库的文本。
///
/// 安全约定：ref 名、作者、提交标题、remote URL 等外部文本一律先经过这里的方法，
/// 它们在包裹颜色码之前会统一做 [`sanitize_text`]，因此仓库内容无法夹带 ANSI 转义
/// 序列伪造界面；输出里的转义序列只由本模块自己写入。
///
/// 当 `NO_COLOR` 存在或 `TERM=dumb` 时退化为纯文本，保证重定向、录制与
/// 不支持颜色的终端里不会出现颜色码。
#[derive(Debug, Clone, Copy)]
pub(super) struct Paint {
    enabled: bool,
}

impl Paint {
    /// 按当前环境决定是否输出颜色。
    pub(super) fn for_terminal() -> Self {
        let disabled = std::env::var_os("NO_COLOR").is_some()
            || std::env::var_os("TERM").is_some_and(|term| term == "dumb");
        Self { enabled: !disabled }
    }

    /// 测试用：不带颜色的纯文本。
    #[cfg(test)]
    pub(super) fn plain() -> Self {
        Self { enabled: false }
    }

    /// 用 SGR 参数（如 `1;36`）包装文本；关闭颜色时只做过滤。
    fn style(&self, code: &str, text: &str) -> String {
        let text = sanitize_text(text);
        if self.enabled {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text
        }
    }

    /// 标题：加粗青色。
    fn title(&self, text: &str) -> String {
        self.style("1;36", text)
    }

    /// 需要用户重点看的内容（仓库路径、分支名、提交标题、键位）：加粗。
    pub(super) fn strong(&self, text: &str) -> String {
        self.style("1", text)
    }

    /// 次要信息（标签、时间、URL）：暗色。
    fn dim(&self, text: &str) -> String {
        self.style("2", text)
    }

    /// 作者等辅助信息：青色。
    fn accent(&self, text: &str) -> String {
        self.style("36", text)
    }

    /// 新建 ref：绿色。
    fn ok(&self, text: &str) -> String {
        self.style("32", text)
    }

    /// 更新 ref 与短 SHA：黄色。
    fn warn(&self, text: &str) -> String {
        self.style("33", text)
    }

    /// 删除 ref 与历史改写（非快进）：红色。
    fn danger(&self, text: &str) -> String {
        self.style("31", text)
    }
}

/// 分页提示行：页码只在多页时出现，键位提示始终可见。
pub(super) fn hint_line(paint: &Paint, page: usize, pages: usize) -> String {
    let mut hints = String::new();
    if pages > 1 {
        hints.push_str(&paint.dim(&format!("[page {}/{}]  ", page + 1, pages)));
    }
    hints.push_str(&format!(
        "{} {}  {} {}",
        paint.strong("[y]"),
        "confirm",
        paint.strong("[n]"),
        "cancel"
    ));
    if page + 1 < pages {
        hints.push_str(&format!("  {} {}", paint.strong("[m]"), "next"));
    }
    if page > 0 {
        hints.push_str(&format!("  {} {}", paint.strong("[b]"), "previous"));
    }
    hints
}

/// 把一次推送请求渲染成待展示的文本行。
///
/// 这里只做「文本 → 行」的转换，不写终端，方便单独测试；
/// `paint` 同时负责给关键内容着色，并过滤所有来自仓库的文本。
pub(super) fn render(preview: &Preview, paint: &Paint) -> Vec<String> {
    let total_commits: usize = preview.refs.iter().map(|entry| entry.commits.len()).sum();
    let mut lines = vec![
        paint.title("GitGuard · push confirmation"),
        String::new(),
        label_row(paint, "repository", &paint.strong(&preview.repository_path)),
        label_row(
            paint,
            "remote",
            &format!(
                "{}  {}",
                paint.strong(&preview.remote_name),
                paint.dim(&format!("({})", redact_url(&preview.remote_url)))
            ),
        ),
        label_row(
            paint,
            "changes",
            &format!(
                "{}, {}",
                count_label(preview.refs.len(), "ref", "refs"),
                count_label(total_commits, "commit", "commits")
            ),
        ),
        String::new(),
    ];

    for (index, entry) in preview.refs.iter().enumerate() {
        let update = &entry.update;
        // 目标以远端 ref 为准：删除分支时 local_ref 是 Git 的 `(delete)` 占位符。
        let target = short_ref(&update.remote_ref);
        let source = short_ref(&update.local_ref);
        let name = if update.is_deletion() || source == target {
            target.to_string()
        } else {
            // `git push origin local:remote` 这类改名推送，两边都要让用户看清。
            format!("{source} -> {target}")
        };

        let status = if update.is_deletion() {
            paint.danger("(delete)")
        } else if update.is_creation() {
            paint.ok("(create)")
        } else if entry.rewrites_history {
            // 非快进更新（--force / --force-with-lease / +refspec）会丢弃远端提交。
            paint.danger("(rewrite)")
        } else {
            paint.warn("(update)")
        };

        let mut header = String::new();
        // 只有一个 ref 时省掉序号，避免最常见的场景里多读一段无信息量的前缀。
        if preview.refs.len() > 1 {
            header.push_str(&paint.dim(&format!("[{}/{}] ", index + 1, preview.refs.len())));
        }
        header.push_str(&format!(
            "{} {} {}",
            paint.dim(&format!("{}:", ref_kind(&update.remote_ref))),
            paint.strong(&name),
            status
        ));
        lines.push(header);

        // 短 SHA 先补齐再拼接，作者与提交时间才能在所有 commit 之间对齐。
        let sha_width = entry
            .commits
            .iter()
            .map(|commit| commit.short_sha.chars().count())
            .max()
            .unwrap_or(0)
            .max(7);
        let indent = " ".repeat(4 + sha_width + 2);

        for commit in &entry.commits {
            lines.push(format!(
                "    {}  {}",
                paint.warn(&format!("{:<width$}", commit.short_sha, width = sha_width)),
                paint.strong(&truncate(&commit.subject)),
            ));
            lines.push(format!(
                "{indent}{} {} {}",
                paint.accent(&commit.author),
                paint.dim("·"),
                paint.dim(&format_timestamp(&commit.timestamp)),
            ));
        }
        if entry.commits.is_empty() {
            lines.push(format!("    {}", paint.dim("(no commits to list)")));
        }
        lines.push(String::new());
    }

    lines
}

/// 头部一行「标签 + 值」；标签按固定宽度补齐后再着色，颜色码才不会让对齐错位。
fn label_row(paint: &Paint, label: &str, value: &str) -> String {
    let padding = " ".repeat(LABEL_WIDTH.saturating_sub(label.chars().count()));
    format!("  {}{}  {}", paint.dim(label), padding, value)
}

/// 拼出「数量 + 名词」，避免 `1 refs` 这种读起来别扭的文案。
fn count_label(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural}")
    }
}

/// 把完整 ref 名缩短成 `git branch` 里看到的名字。
///
/// `refs/heads/main` → `main`，`refs/tags/v1.0` → `v1.0`；
/// 其它形式的 ref（如 `refs/for/main`）原样返回，避免看起来像分支但实际不是。
fn short_ref(ref_name: &str) -> &str {
    ["refs/heads/", "refs/tags/"]
        .iter()
        .find_map(|prefix| ref_name.strip_prefix(*prefix))
        .filter(|name| !name.is_empty())
        .unwrap_or(ref_name)
}

/// ref 类型标签，让用户一眼看出这是分支、标签还是其它引用。
fn ref_kind(ref_name: &str) -> &'static str {
    if ref_name.starts_with("refs/heads/") {
        "branch"
    } else if ref_name.starts_with("refs/tags/") {
        "tag"
    } else {
        "ref"
    }
}

/// 把 Git 的 ISO 8601 时间截短成 `2026-10-24 09:30`（保留提交自身的时区）。
///
/// 只做字符串处理，不做时区换算；格式不认识时原样返回，不猜测。
fn format_timestamp(timestamp: &str) -> String {
    let Some((date, rest)) = timestamp.split_once('T') else {
        return timestamp.to_string();
    };
    let Some(clock) = rest.get(..5) else {
        return timestamp.to_string();
    };
    let shaped = date.len() == 10
        && clock.bytes().enumerate().all(|(index, byte)| match index {
            2 => byte == b':',
            _ => byte.is_ascii_digit(),
        });
    if shaped {
        format!("{date} {clock}")
    } else {
        timestamp.to_string()
    }
}

/// 按字符数截断过长文本，避免一条超长标题撑满终端。
fn truncate(text: &str) -> String {
    if text.chars().count() <= MAX_SUBJECT_CHARS {
        return text.to_string();
    }
    let mut shortened: String = text.chars().take(MAX_SUBJECT_CHARS).collect();
    shortened.push_str("...");
    shortened
}

#[cfg(test)]
mod tests;
