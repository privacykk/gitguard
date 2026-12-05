use std::path::Path;

use gitguard_core::{CommitInfo, GitGuardError, RefUpdate, Result};

use crate::refs::{log_push_args, valid_oid};
use crate::run::{run_git, stderr_text};

/// `git log` 字段分隔符：`\x1f`（unit separator，单元分隔符）几乎不会出现在提交信息里，
/// 用它分隔字段比用空格更可靠（作者名或标题本身可能包含空格）。
const FIELD_SEPARATOR: char = '\x1f';

/// `git log` 每行的字段顺序：完整 SHA、短 SHA、作者、ISO 8601 时间、标题。
const LOG_FORMAT: &str = "--format=%H%x1f%h%x1f%an%x1f%aI%x1f%s";

/// 列出从 `old_oid` 到 `new_oid` 之间、需要展示给用户的提交。
///
/// - `new_oid` 必须是合法的 40 位（SHA-1）或 64 位（SHA-256）十六进制对象 ID；
///   先校验再交给 Git，避免把未校验的外部输入当作命令行参数。
/// - `old_oid` 全零表示「远端还没有这个 ref」（新建分支），此时列出本地存在、
///   目标 remote 还没有的提交；否则列出 `old_oid..new_oid` 区间内的提交。
/// - `remote_name` 是 Git 传给 Hook 的 remote 名，用于排除「目标远端已有」的提交。
///   这里不能写死 `origin`：推送到 `upstream` 等远端时，用 `origin` 的跟踪分支排除
///   会把目标远端已有的提交也列进预览。名称为空时退化为排除所有 remote。
/// - Git 执行失败返回 [`GitGuardError::Internal`]；命令成功但没有输出时返回空列表。
pub fn list_commits(
    repo_path: &Path,
    remote_name: &str,
    old_oid: &str,
    new_oid: &str,
) -> Result<Vec<CommitInfo>> {
    let mut args: Vec<String> = vec!["log".into(), LOG_FORMAT.into()];
    args.extend(log_push_args(remote_name, old_oid, new_oid)?);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    let output = run_git(repo_path, &args)
        .map_err(|error| GitGuardError::Internal(format!("could not list commits: {error}")))?;
    if !output.status.success() {
        return Err(GitGuardError::Internal(format!(
            "could not list commits: {}",
            stderr_text(&output)
        )));
    }

    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| GitGuardError::Internal("git log output is not valid UTF-8".into()))?;
    Ok(parse_commit_lines(&stdout))
}

/// 收集本次 push 待推送提交的 committer 邮箱（去重、按字典序）。
///
/// 只读取提交元数据（committer email），用于把提交与已登记身份对应；这与 SSH /
/// HTTPS 的远端认证身份无关。删除远端 ref 的更新没有新内容，跳过。邮箱做
/// trim/小写归一化。Git 执行失败或输出非 UTF-8 时返回错误，调用方必须按
/// 「身份无法判断」处理，不能猜一个默认身份。
pub fn collect_committer_emails(
    repo_path: &Path,
    remote_name: &str,
    updates: &[RefUpdate],
) -> Result<Vec<String>> {
    let mut emails: Vec<String> = Vec::new();
    for update in updates {
        if update.is_deletion() {
            continue;
        }
        let mut args: Vec<String> = vec!["log".into(), "--format=%ce".into()];
        args.extend(log_push_args(
            remote_name,
            &update.remote_oid,
            &update.local_oid,
        )?);
        let owned: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = run_git(repo_path, &owned).map_err(|error| {
            GitGuardError::Internal(format!("could not read committer emails: {error}"))
        })?;
        if !output.status.success() {
            return Err(GitGuardError::Internal(format!(
                "could not read committer emails: {}",
                stderr_text(&output)
            )));
        }

        let stdout = String::from_utf8(output.stdout)
            .map_err(|_| GitGuardError::Internal("git log output is not valid UTF-8".into()))?;
        for line in stdout.lines() {
            let email = line.trim().to_ascii_lowercase();
            if !email.is_empty() && !emails.contains(&email) {
                emails.push(email);
            }
        }
    }
    emails.sort();
    Ok(emails)
}

/// 判断 `ancestor_oid` 是否是 `descendant_oid` 的祖先。
///
/// 用于识别「非快进更新」：目标远端已有的提交如果不在本地历史里，这次推送会
/// 改写远端历史（`--force`、`--force-with-lease` 或 refspec 里的 `+`）。
/// 两个 OID 都先校验形状；Git 无法回答（对象缺失、仓库异常）时返回错误，
/// 调用方必须按「无法判断」处理，不能当成普通的快进更新。
pub fn is_ancestor(repo_path: &Path, ancestor_oid: &str, descendant_oid: &str) -> Result<bool> {
    if !valid_oid(ancestor_oid) || !valid_oid(descendant_oid) {
        return Err(GitGuardError::InvalidInput(
            "object IDs must be 40 or 64 hexadecimal characters".into(),
        ));
    }

    let output = run_git(
        repo_path,
        &["merge-base", "--is-ancestor", ancestor_oid, descendant_oid],
    )?;
    match output.status.code() {
        // Git 用退出码表达结论：0 是祖先，1 不是，其它都是执行失败。
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(GitGuardError::Internal(format!(
            "could not compare object ancestry: {}",
            stderr_text(&output)
        ))),
    }
}

/// 本次 ref 更新是否会丢弃目标远端已有的提交（历史改写）。
///
/// 只用于界面上的风险提示，不参与任何放行判断：
/// - 新建与删除不是改写；
/// - tag 按约定不可变，更新已有 tag 一定会替换远端对象，按改写处理；
/// - 远端 OID 是本地 OID 的祖先时是快进，不是改写；
/// - 无法判断时按「可能改写」返回 `true`，宁可多提示一次，也不把未知情况
///   显示成普通更新。
pub fn rewrites_remote_history(repo_path: &Path, update: &RefUpdate) -> bool {
    if update.is_deletion() || update.is_creation() {
        return false;
    }
    // `merge-base --is-ancestor` 会把 annotated tag peel 成 commit，只看祖先关系
    // 会把「把 tag 强移到其后代」误判为快进；tag 更新没有快进语义，一律提示。
    if update.remote_ref.starts_with("refs/tags/") {
        return true;
    }

    !matches!(
        is_ancestor(repo_path, &update.remote_oid, &update.local_oid),
        Ok(true)
    )
}

/// 解析 `git log` 的全部输出，每行一条提交。
///
/// 字段数量不是 5 的行直接跳过：Git 的告警等杂散文本不应该让整个列表失败，
/// 也不应该被误当成一条提交展示给用户。
fn parse_commit_lines(stdout: &str) -> Vec<CommitInfo> {
    stdout.lines().filter_map(parse_commit_line).collect()
}

/// 解析单行提交记录；只有恰好 5 个非空字段才算合法。
fn parse_commit_line(line: &str) -> Option<CommitInfo> {
    let mut fields = line.split(FIELD_SEPARATOR);
    let sha = fields.next()?;
    let short_sha = fields.next()?;
    let author = fields.next()?;
    let timestamp = fields.next()?;
    let subject = fields.next()?;
    // 还有剩余字段说明分隔符数量不对，按坏行跳过。
    if fields.next().is_some() || sha.is_empty() {
        return None;
    }

    Some(CommitInfo {
        sha: sha.into(),
        short_sha: short_sha.into(),
        author: author.into(),
        timestamp: timestamp.into(),
        subject: subject.into(),
    })
}

#[cfg(test)]
mod tests;
