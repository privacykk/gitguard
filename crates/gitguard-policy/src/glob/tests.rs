use super::*;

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
fn glob_question_mark_matches_one_unicode_character() {
    // OPT-09：`?` 按字符（Unicode 标量值）消费，多字节字符同样只占一个位置。
    assert!(glob_matches(
        "refs/heads/feature/?",
        "refs/heads/feature/中"
    ));
    assert!(glob_matches("refs/heads/中文/?", "refs/heads/中文/文"));
    // 一个汉字不能被当成三个字节或三个字符。
    assert!(!glob_matches(
        "refs/heads/feature/?",
        "refs/heads/feature/中文"
    ));
    // `*` 与 `**` 同样按字符消费：`*` 不吃 `/`，`**` 可以跨段。
    assert!(glob_matches("refs/heads/*", "refs/heads/中文分支"));
    assert!(glob_matches("refs/heads/**", "refs/heads/中文/分支"));
    assert!(!glob_matches("refs/heads/*", "refs/heads/中文/分支"));
}

#[test]
fn glob_matches_returns_quickly_for_pathological_patterns() {
    // BUG-10：旧实现是递归回溯，`*a` 重复十几次就会对 40 字符文本跑上几分钟；
    // 改成动态规划后必须在 100ms 内返回。这里用 30 组 `*a` 对 200 字符文本。
    let pattern = "*a".repeat(30);
    let text = "a".repeat(200);
    let started = std::time::Instant::now();
    let matched = glob_matches(&pattern, &text);
    let elapsed = started.elapsed();
    assert!(matched);
    assert!(
        elapsed < std::time::Duration::from_millis(100),
        "glob 匹配不应出现指数级回溯，实际耗时 {elapsed:?}"
    );

    // 不匹配的路径同样必须快速返回（旧实现在这里也会穷举所有回溯分支）。
    let started = std::time::Instant::now();
    let matched = glob_matches(&pattern, &"b".repeat(200));
    let elapsed = started.elapsed();
    assert!(!matched);
    assert!(
        elapsed < std::time::Duration::from_millis(100),
        "glob 匹配不应出现指数级回溯，实际耗时 {elapsed:?}"
    );
}

#[test]
fn branch_pattern_validation_limits_wildcard_count() {
    // BUG-10 防护：通配符数量上限，常量与文案和 gitguard-config 写入侧一致。
    assert!(validate_branch_pattern(&"*".repeat(MAX_BRANCH_PATTERN_WILDCARDS)).is_ok());
    assert!(validate_branch_pattern(&"?".repeat(MAX_BRANCH_PATTERN_WILDCARDS)).is_ok());
    for pattern in [
        "*".repeat(MAX_BRANCH_PATTERN_WILDCARDS + 1),
        "?".repeat(MAX_BRANCH_PATTERN_WILDCARDS + 1),
        format!(
            "refs/heads/{}",
            "*".repeat(MAX_BRANCH_PATTERN_WILDCARDS + 1)
        ),
    ] {
        assert!(
            validate_branch_pattern(&pattern).is_err(),
            "通配符超过上限的模式 {pattern:?} 应被拒绝"
        );
    }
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
