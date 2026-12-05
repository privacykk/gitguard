use std::io::Cursor;

use super::{interact, PAGE_LINES};
use crate::terminal::render::Paint;
use crate::terminal::Decision;

fn run_interaction(input: &str, lines: Vec<String>) -> (Decision, String) {
    let mut output = Vec::new();
    let decision = interact(
        Cursor::new(input.as_bytes()),
        &mut output,
        &lines,
        &Paint::plain(),
    );
    (
        decision,
        String::from_utf8(output).expect("terminal output should be UTF-8"),
    )
}

#[test]
fn yes_confirms_and_no_declines() {
    let lines = vec!["summary".to_string()];
    assert_eq!(
        run_interaction("yes\n", lines.clone()).0,
        Decision::Confirmed
    );
    assert_eq!(run_interaction("Y\n", lines.clone()).0, Decision::Confirmed);
    assert_eq!(run_interaction("no\n", lines).0, Decision::Declined);
}

#[test]
fn unrecognized_input_never_confirms() {
    // 空输入、无关文字都必须重新询问，不能因为「没看懂」就放行。
    let lines = vec!["summary".to_string()];
    let (decision, _) = run_interaction("\nwhatever\n", lines);
    // 输入耗尽触发 EOF，最终按取消处理。
    assert_eq!(decision, Decision::Declined);
}

#[test]
fn eof_is_a_cancellation() {
    let (decision, _) = run_interaction("", vec!["summary".to_string()]);
    assert_eq!(decision, Decision::Declined);
}

#[test]
fn single_page_output_has_no_page_marker() {
    // 只有一页时不显示 `[page 1/1]`，减少无意义的前缀。
    let (_, output) = run_interaction("n\n", vec!["summary".to_string()]);
    assert!(!output.contains("[page"));
    assert!(output.contains("[y] confirm"));
    assert!(output.contains("[n] cancel"));
}

#[test]
fn pagination_moves_between_pages_and_keeps_the_prompt() {
    let lines: Vec<String> = (0..PAGE_LINES * 2 + 1)
        .map(|i| format!("line {i}"))
        .collect();
    let (decision, output) = run_interaction("m\nm\ny\n", lines);

    assert_eq!(decision, Decision::Confirmed);
    assert!(output.contains("[page 1/3]"));
    assert!(output.contains("[page 2/3]"));
    assert!(output.contains("[page 3/3]"));
    assert!(output.contains("[b] previous"));
}
