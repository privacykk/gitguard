//! 执行的最终结果与稳定退出码映射。
//!
//! 只有 [`Outcome::Allow`] 与 [`Outcome::AllowAfterConfirmation`] 映射为 0；
//! 其余判定与任何错误都会写一行 `stderr` 并返回非零，
//! 因此不存在「出错但 push 继续」的路径。

use std::io::{Read, Write};

use gitguard_core::{CliExitCode, GitGuardError};

use crate::flow::execute;

/// 一次执行的最终走向。
///
/// 区分 [`Outcome::Allow`] 与 [`Outcome::AllowAfterConfirmation`] 是为了在
/// 终端上给出准确的提示：前者表示不需要确认（保护关闭或受控推送），
/// 后者表示用户刚刚确认过，接下来由原本的 `git push` 继续完成推送。
pub(crate) enum Outcome {
    /// 明确放行本次 push。
    Allow,
    /// 用户已确认且 ref 已重新校验，退出码 0 让原 Git 进程继续推送。
    AllowAfterConfirmation,
    /// 明确拒绝。
    Reject(CliExitCode),
}

/// 所有写往 `stderr` 的文本都先过一道与审计/诊断相同的脱敏（[`gitguard_audit::redact_field`]）：
/// 抹掉 URL 凭据、`KEY=VALUE` 秘密与已知 Token 前缀，过滤控制字符与 ANSI/bidi，
/// 并截断到单行上限。固定文案（无秘密）原样通过，只有含外部输入的错误会被收敛。
pub(crate) fn report<W: Write>(stderr: &mut W, message: &str) {
    let _ = writeln!(stderr, "{}", gitguard_audit::redact_field(message));
}

/// 把执行结果写成提示与退出码：这是「结果 → 进程状态」的唯一映射点。
pub(crate) fn finish<W: Write>(outcome: gitguard_core::Result<Outcome>, stderr: &mut W) -> i32 {
    match outcome {
        Ok(Outcome::Allow) => CliExitCode::Success.as_i32(),
        Ok(Outcome::AllowAfterConfirmation) => {
            // 确认之后由原来的 git push 继续发送数据，因此这里必须返回 0。
            report(
                stderr,
                "gitguard: push confirmed; continuing with the original git push",
            );
            CliExitCode::Success.as_i32()
        }
        Ok(Outcome::Reject(exit_code)) => {
            report(stderr, "gitguard: push rejected");
            exit_code.as_i32()
        }
        Err(error) => {
            let exit_code = exit_code_for_error(&error);
            report(stderr, &format!("gitguard: {error}"));
            exit_code.as_i32()
        }
    }
}

/// 错误类型到退出码的唯一映射点：新增错误变体必须同步这里与退出码测试。
fn exit_code_for_error(error: &GitGuardError) -> CliExitCode {
    match error {
        GitGuardError::InvalidInput(_) => CliExitCode::InvalidInput,
        GitGuardError::PolicyUnavailable(_) => CliExitCode::PolicyUnavailable,
        GitGuardError::Io(_) => CliExitCode::IoError,
        GitGuardError::Internal(_) => CliExitCode::InternalError,
        GitGuardError::IpcError(_) => CliExitCode::IpcError,
    }
}

/// 进程入口：把执行结果统一转换成退出码，并保证错误只写 `stderr`。
///
/// - `args` 是 argv（包含程序名），`input` 通常是 Hook stdin，`stderr` 是错误输出；
/// - 只有 `Allow` 返回 0；其他判定或错误都会写一行提示并返回非零，
///   因此不存在「出错但 push 继续」的路径；
/// - 泛型参数让单元测试能用内存缓冲区代替真实 IO。
pub fn run<I, S, R, W>(args: I, input: &mut R, stderr: &mut W) -> i32
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
    R: Read,
    W: Write,
{
    finish(execute(args, input, stderr), stderr)
}

#[cfg(test)]
mod tests {
    use gitguard_core::{CliExitCode, GitGuardError};

    use super::{exit_code_for_error, finish, Outcome};
    use crate::test_support::{invoke, ordinary_update};

    #[test]
    fn maps_every_decision_to_a_stable_exit_code() {
        // 四种策略结果必须映射为固定退出码（0/1/2/4）。
        assert_eq!(invoke("allow", &ordinary_update()).0, 0);
        assert_eq!(invoke("deny", &ordinary_update()).0, 1);
        assert_eq!(invoke("confirm", &ordinary_update()).0, 2);
        assert_eq!(invoke("unavailable", &ordinary_update()).0, 4);
    }

    #[test]
    fn maps_ipc_errors_to_exit_code_seven() {
        // IPC 失败（桌面端未运行、超时等）不能让 push 继续，固定退出码 7。
        let error = GitGuardError::IpcError("desktop app is not running".into());
        assert_eq!(
            exit_code_for_error(&error).as_i32(),
            CliExitCode::IpcError.as_i32()
        );
        assert_eq!(exit_code_for_error(&error).as_i32(), 7);
    }

    #[test]
    fn stderr_notes_reuse_the_audit_redaction_for_urls_and_secrets() {
        // 含凭据的错误写 stderr 前必须走同一套脱敏，不回显密码。
        let error = GitGuardError::Internal(
            "could not reach remote https://user:secretpw@example.com/x.git".into(),
        );
        let mut stderr = Vec::new();
        let code = finish(Err(error), &mut stderr);
        let text = String::from_utf8(stderr).expect("stderr should be UTF-8");
        assert_eq!(code, CliExitCode::InternalError.as_i32());
        assert!(!text.contains("secretpw"), "凭据不得出现在 stderr: {text}");
        assert!(
            text.contains("https://***@example.com/x.git"),
            "URL 应被脱敏: {text}"
        );
    }

    #[test]
    fn stderr_notes_strip_control_and_bidi_characters() {
        // 错误文本里的 ANSI / bidi 控符写盘前被过滤成空格，不能转义终端。
        let error = GitGuardError::Internal("boom\u{1b}[31mred\u{202e}".into());
        let mut stderr = Vec::new();
        finish(Err(error), &mut stderr);
        let text = String::from_utf8(stderr).expect("stderr should be UTF-8");
        assert!(!text.contains('\u{1b}'));
        assert!(!text.contains('\u{202e}'));
        assert!(text.contains("[31mred"), "只过滤控符，普通文本保留");
    }

    #[test]
    fn confirmation_lets_the_original_push_continue() {
        // 终端或桌面端确认后，由原来的 git push 继续推送，因此 Hook 必须返回 0。
        let mut stderr = Vec::new();
        let code = finish(Ok(Outcome::AllowAfterConfirmation), &mut stderr);
        assert_eq!(code, CliExitCode::Success.as_i32());
        let message = String::from_utf8(stderr).expect("stderr should be UTF-8");
        assert!(message.contains("confirmed"));
        assert!(!message.contains("rejected"));
    }

    #[test]
    fn rejection_outcomes_keep_their_exit_codes() {
        for (outcome, expected) in [
            (Outcome::Reject(CliExitCode::Denied), 1),
            (Outcome::Reject(CliExitCode::ConfirmationRequired), 2),
        ] {
            assert_eq!(finish(Ok(outcome), &mut Vec::new()), expected);
        }
    }
}
