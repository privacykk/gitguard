//! 终端确认界面的输入读取与解释。
//!
//! 读取与渲染是同一个循环：每次重新渲染当前页、写提示行，再读一行输入。

use std::io::{BufRead, Write};

use super::render::{hint_line, Paint};
use super::Decision;

/// 每页展示的行数。提交很多时用户可以翻页查看，不会一次刷满终端。
const PAGE_LINES: usize = 30;

/// 分页展示内容并逐行读取用户输入。
///
/// 支持的命令：`y`/`yes` 确认，`n`/`no` 取消，`m` 下一页，`b` 上一页。
/// 无法识别的输入只会重新渲染当前页，不会给出任何默认决定。
pub(super) fn interact<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    lines: &[String],
    paint: &Paint,
) -> Decision {
    let pages = lines.len().div_ceil(PAGE_LINES).max(1);
    let mut page = 0;

    loop {
        let start = page * PAGE_LINES;
        let end = (start + PAGE_LINES).min(lines.len());
        let mut output = String::new();
        for line in &lines[start..end] {
            output.push_str(line);
            output.push('\n');
        }

        output.push_str(&hint_line(paint, page, pages));
        output.push_str(&format!("\n{} ", paint.strong(">")));

        if writer.write_all(output.as_bytes()).is_err() || writer.flush().is_err() {
            return Decision::Declined;
        }

        let mut answer = String::new();
        match reader.read_line(&mut answer) {
            // EOF 表示对话结束（例如终端被关闭）：按取消处理。
            Ok(0) | Err(_) => return Decision::Declined,
            Ok(_) => {}
        }

        match answer.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Decision::Confirmed,
            "n" | "no" => return Decision::Declined,
            "m" | "next" if page + 1 < pages => page += 1,
            "b" | "back" if page > 0 => page -= 1,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
