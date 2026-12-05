//! Hook stdin 的读取与逐行 ref 解析。
//!
//! Git 通过 stdin 传入待推送的 ref 行，每行四个字段。任何读失败、非法 UTF-8
//! 或坏行都必须 fail-closed：不跳过坏行，也不把空输入当成「无事发生」。

use std::io::{ErrorKind, Read};

use gitguard_core::{GitGuardError, RefUpdate};

/// 完整读取 Hook stdin。
///
/// 读失败按 I/O 错误（退出码 5）处理；而 `read_to_string` 用 `InvalidData`
/// 报告非法 UTF-8，这一种属于「Hook stdin 非法」，归入 `InvalidInput`（退出码 3），
/// 与 README / ARCHITECTURE 的「非法 Hook stdin → 3」保持一致。
pub(crate) fn read_hook_stdin<R: Read>(input: &mut R) -> gitguard_core::Result<String> {
    let mut raw_input = String::new();
    input.read_to_string(&mut raw_input).map_err(|error| {
        // 非法 UTF-8 是「Hook stdin 非法」而不是 I/O 故障：`read_to_string` 用
        // `InvalidData` 报告它，这里归入 `InvalidInput`（退出码 3），与 README /
        // ARCHITECTURE 的「非法 Hook stdin → 3」保持一致；真正的读失败仍是 I/O（5）。
        if error.kind() == ErrorKind::InvalidData {
            GitGuardError::InvalidInput(format!("hook stdin is not valid UTF-8: {error}"))
        } else {
            GitGuardError::Io(format!("could not read hook stdin: {error}"))
        }
    })?;
    Ok(raw_input)
}

/// 按行解析 Hook stdin。
///
/// stdin 为空说明调用方使用方式不对（或没有待推送的 ref），直接报错；
/// 不能当作「无事发生」而静默放行。
pub(crate) fn parse_hook_input(input: &str) -> gitguard_core::Result<Vec<RefUpdate>> {
    if input.is_empty() {
        return Err(GitGuardError::InvalidInput("hook stdin is empty".into()));
    }

    input
        .lines()
        .enumerate()
        .map(|(index, line)| parse_ref_update(line, index + 1))
        .collect()
}

/// 解析一行 ref 记录：必须恰好四个字段，且两个 OID 都合法。
///
/// - 先去掉行尾 `\r`（Windows 换行）再按空白切分；
/// - 任意一行非法都会拒绝整个请求，不会只跳过坏行。
fn parse_ref_update(line: &str, line_number: usize) -> gitguard_core::Result<RefUpdate> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() != 4 {
        return Err(GitGuardError::InvalidInput(format!(
            "hook stdin line {line_number} must contain four fields"
        )));
    }
    if !valid_oid(fields[1]) || !valid_oid(fields[3]) {
        return Err(GitGuardError::InvalidInput(format!(
            "hook stdin line {line_number} contains an invalid object ID"
        )));
    }

    Ok(RefUpdate {
        local_ref: fields[0].into(),
        local_oid: fields[1].into(),
        remote_ref: fields[2].into(),
        remote_oid: fields[3].into(),
    })
}

/// OID 只接受 40 位（SHA-1）或 64 位（SHA-256）十六进制字符串。
/// 这里只校验形状，不校验对象是否真的存在于仓库中。
fn valid_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use std::io::{self, Cursor, Read};

    use gitguard_core::CliExitCode;

    use super::parse_hook_input;
    use crate::run;
    use crate::test_support::{args, invoke, ordinary_update, OID_A, OID_B, ZERO};

    #[test]
    fn reads_all_refs_and_rejects_an_invalid_later_line() {
        // 第 1 行合法、第 2 行非法时，不能先处理完第 1 行就返回成功。
        let input = format!("{}\ninvalid\n", ordinary_update().trim_end());
        let (code, stderr) = invoke("allow", &input);
        assert_eq!(code, CliExitCode::InvalidInput.as_i32());
        assert!(stderr.contains("line 2"));
    }

    #[test]
    fn parses_multiple_creation_deletion_and_update_records() {
        // 三种常见形态：普通更新、新建（远端全零）、删除（本地全零）。
        let input = format!(
            "refs/heads/main {OID_A} refs/heads/main {OID_B}\n\
             refs/heads/new {OID_A} refs/heads/new {ZERO}\r\n\
             (delete) {ZERO} refs/heads/old {OID_B}\n"
        );
        let updates = parse_hook_input(&input).expect("valid hook input");
        assert_eq!(updates.len(), 3);
        assert!(!updates[0].is_creation());
        assert!(updates[1].is_creation());
        assert!(updates[2].is_deletion());
    }

    #[test]
    fn rejects_empty_blank_and_malformed_input() {
        for input in [
            "",
            "\n",
            "refs/heads/main\n",
            &ordinary_update().replace(OID_A, "xyz"),
        ] {
            assert_eq!(invoke("allow", input).0, CliExitCode::InvalidInput.as_i32());
        }
    }

    #[test]
    fn read_errors_and_invalid_utf8_do_not_allow() {
        // 模拟 stdin 读取失败（如管道断开）与非法 UTF-8，两者都必须 fail-closed。
        // 但两者归入不同的稳定码：读失败是 I/O（5），非法 UTF-8 是「Hook stdin
        // 非法」（3）——后者与 README / ARCHITECTURE 的「非法 Hook stdin → 3」一致。
        struct BrokenReader;
        impl Read for BrokenReader {
            fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("broken pipe"))
            }
        }

        let mut stderr = Vec::new();
        assert_eq!(
            run(args("allow"), &mut BrokenReader, &mut stderr),
            CliExitCode::IoError.as_i32()
        );
        assert_eq!(
            run(args("allow"), &mut Cursor::new([0xff]), &mut Vec::new()),
            CliExitCode::InvalidInput.as_i32()
        );
    }
}
