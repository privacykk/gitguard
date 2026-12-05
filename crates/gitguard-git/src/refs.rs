use std::path::Path;

use gitguard_core::{GitGuardError, RefUpdate, Result};

use crate::run::run_git;

/// 构造 `git log` 用来圈定「本次要推送的提交」范围的参数（不含子命令与 `--format`）。
///
/// 新建分支（`old_oid` 全零）用 `--not --remotes=<name>` 排除目标远端已有的提交；
/// 否则取 `old..new` 区间。两个 OID 都先校验形状再交给 Git；形状不合法时错误信息
/// 只写长度，不回显原始内容（见 [`oid_shape_hint`]）。
pub(crate) fn log_push_args(
    remote_name: &str,
    old_oid: &str,
    new_oid: &str,
) -> Result<Vec<String>> {
    if !valid_oid(new_oid) {
        return Err(GitGuardError::InvalidInput(format!(
            "new object ID is invalid: {}",
            oid_shape_hint(new_oid)
        )));
    }

    let mut args: Vec<String> = Vec::new();
    if is_zero_oid(old_oid) {
        let remotes = if remote_name.is_empty() {
            "--remotes".to_string()
        } else {
            format!("--remotes={remote_name}")
        };
        args.extend([new_oid.to_string(), "--not".into(), remotes]);
    } else {
        if !valid_oid(old_oid) {
            return Err(GitGuardError::InvalidInput(format!(
                "old object ID is invalid: {}",
                oid_shape_hint(old_oid)
            )));
        }
        args.push(format!("{old_oid}..{new_oid}"));
    }
    Ok(args)
}

/// 描述一个非法 OID 的形状，而不是回显它的内容。
///
/// OID 来自 Hook stdin，属于外部输入：把未经校验的原始串拼进错误信息，等于把
/// 其中的控制字符 / ANSI 序列交给调用方，crate 级的不变量就被外包了出去
/// （同族的 [`is_ancestor`](crate::history::is_ancestor) 本来就不回显）。这里只写字节长度，足够区分
/// 「传了短 SHA」「传了空串」这类排查场景。
fn oid_shape_hint(oid: &str) -> String {
    format!("<{} bytes>", oid.len())
}

/// OID 只接受 40 位（SHA-1）或 64 位（SHA-256）十六进制字符串。
/// 这里只校验形状，不校验对象是否真的存在于仓库中。
pub(crate) fn valid_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Git 用「全零 OID」表示该位置没有对象。
///
/// 只有 40 位（SHA-1）或 64 位（SHA-256）的全零串才算全零：空字符串、`"0"`
/// 这类长度不对的串都不算，避免把非法输入误判为创建或删除。
fn is_zero_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|byte| byte == b'0')
}

/// ref 名来自 Hook stdin，属于外部输入：拒绝空值、以 `-` 开头的值、内嵌 NUL，
/// 以及会被 refspec 语法误读的空白与 `:`。
/// 参数数组只能防止 shell 注入，以 `-` 开头的字符串仍可能被 Git 当成命令行选项。
fn validate_ref_name(local_ref: &str) -> Result<()> {
    if local_ref.is_empty()
        || local_ref.starts_with('-')
        || local_ref.contains('\0')
        || local_ref.contains(':')
        || local_ref.chars().any(char::is_whitespace)
    {
        return Err(GitGuardError::InvalidInput(
            "local ref name is invalid".into(),
        ));
    }
    Ok(())
}

/// 「ref 在确认请求之后发生了变化」这一错误的唯一构造点，保证提示文案一致。
fn ref_changed(local_ref: &str) -> GitGuardError {
    GitGuardError::InvalidInput(format!(
        "ref {local_ref} has changed since confirmation request"
    ))
}

/// 确认「用户看到并同意的 ref」在执行 push 前没有变化。
///
/// 对每个非删除的 ref 更新执行 `git rev-parse --verify <local_ref>`，与请求里的
/// `local_oid` 比较；只要有一个对不上（ref 被移动、重命名或删除），就返回
/// [`GitGuardError::InvalidInput`]，调用方必须放弃这次 push 并重新确认。
/// 删除远端 ref 时本地没有对应对象，直接跳过。
pub fn verify_push_preconditions(repo_path: &Path, ref_updates: &[RefUpdate]) -> Result<()> {
    for update in ref_updates {
        if update.is_deletion() {
            continue;
        }
        validate_ref_name(&update.local_ref)?;
        if !valid_oid(&update.local_oid) {
            return Err(GitGuardError::InvalidInput(format!(
                "ref {} has an invalid local object ID",
                update.local_ref
            )));
        }

        let output = run_git(
            repo_path,
            &["rev-parse", "--verify", update.local_ref.as_str()],
        )?;
        // 读取失败通常意味着 ref 已经被删除，和「值变了」一样都不能继续推送。
        if !output.status.success() {
            return Err(ref_changed(&update.local_ref));
        }

        let current = String::from_utf8(output.stdout)
            .map_err(|_| GitGuardError::Internal("git rev-parse output is not UTF-8".into()))?;
        if !current.trim().eq_ignore_ascii_case(&update.local_oid) {
            return Err(ref_changed(&update.local_ref));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests;
