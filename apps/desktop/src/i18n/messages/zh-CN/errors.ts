const errors = {
  unknown: "操作失败，原因未识别；推送仍保持被拒绝状态。",
  configuration_unreadable:
    "配置文件无法读取，已停止写入以避免覆盖原始内容。",
  configuration_write_failed: "无法写入配置文件。",
  repository_not_found: "找不到该仓库的配置记录。",
  hook_install_failed: "Hook 安装失败。",
  hook_uninstall_failed:
    "卸载 Hook 失败，仓库仍保留在登记列表中（未改动它的 Hook 文件）。",
  cli_binary_not_found: "找不到 gitguard CLI，无法写入 Hook。",
  not_a_repository: "所选路径不是 Git 仓库。",
  path_not_absolute:
    "请填写仓库的绝对路径（可用「选择文件夹」按钮），相对路径无法确定位置。",
  no_pending_request: "该确认请求已超时或被取消。",
  request_invalid: "仓库状态在确认期间发生变化，已放弃推送。",
  invalid_timeout: "超时时间必须是 1 到 3600 之间的整数秒。",
  ipc_unavailable: "桌面端 IPC 服务未启动，Hook 无法连接。",
  internal_error: "桌面端内部错误。",
  audit_unreadable: "审计文件无法读取。",
  diagnostics_write_failed: "诊断摘要无法写入配置目录。",
  identity_invalid: "身份的名称或邮箱不合法，未保存。",
  identity_not_found: "找不到该身份，可能已被删除。",
  identity_in_use: "该身份正被仓库显式绑定或是全局默认身份，未删除。",
  identity_apply_unavailable:
    "当前没有可应用的身份（未绑定、绑定失效或读不到 Git 配置）。",
  identity_apply_failed: "写入仓库本地 Git 配置失败，已尝试回滚。",
  identity_apply_verification_failed:
    "写入后回读不一致，已回滚；请检查 worktree 配置或手动改过的 Git 配置。",
  branch_rule_invalid:
    "分支规则不合法（模式为空、含禁止字符或决策取值未知）。",
  remote_sync_failed: "无法读取仓库的 remote，快照未刷新。",
  hints: {
    unknown: "可复制诊断摘要后重试；问题持续时检查 IPC 与 Hook 状态。",
    configuration_unreadable:
      "检查配置文件是否为合法 JSON；GitGuard 不会覆盖无法读取的文件。",
    configuration_write_failed:
      "确认配置目录可写（目录权限与磁盘空间），然后重试。",
    repository_not_found: "刷新设置页；该仓库可能已被移出登记列表。",
    hook_install_failed:
      "确认仓库的 .git/hooks 可写，然后在仓库管理中重新添加该仓库。",
    hook_uninstall_failed:
      "检查仓库的 .git/hooks/pre-push 是否已被其它工具替换或手动改动；先处理这个文件，再试一次移除。",
    cli_binary_not_found:
      "确认 gitguard CLI 与桌面端在同一目录，或设置 GITGUARD_CLI_PATH。",
    not_a_repository: "选择包含 .git 的目录；子目录也必须在 Git 仓库内。",
    path_not_absolute: "用「选择文件夹」按钮填写绝对路径。",
    no_pending_request:
      "请求可能已超时或被取消；在终端或 Git 客户端重新发起推送。",
    request_invalid: "确认期间仓库发生变化；检查待推送内容后再推一次。",
    invalid_timeout: "填写 1 到 3600 之间的整数秒。",
    ipc_unavailable:
      "重启桌面端；仍失败时检查配置目录下的 socket 文件是否被占用。",
    internal_error: "重启桌面端后重试；仍失败就复制诊断摘要。",
    audit_unreadable:
      "检查审计文件路径与权限；文件被删除后重新推送一次即可重建。",
    diagnostics_write_failed:
      "确认配置目录可写（目录权限与磁盘空间），或先复制摘要。",
    identity_invalid:
      "检查名称非空且不含控制字符，邮箱需包含完整的用户名与域名。",
    identity_not_found: "刷新身份列表；该身份可能已在其它窗口被删除。",
    identity_in_use:
      "先在删除弹窗里选一个接管绑定的身份，或到安全策略页把这些仓库改为继承/解绑。",
    identity_apply_unavailable:
      "先在安全策略页绑定一个启用的身份（或设置全局默认），再重试。",
    identity_apply_failed:
      "确认仓库的 .git/config 可写，然后重试；失败不会留下部分改动。",
    identity_apply_verification_failed:
      "检查该仓库是否启用了 worktree 配置覆盖 user.name / user.email；处理后重试。",
    branch_rule_invalid:
      "模式不能为空或过长，且不得含空白、控制字符、花括号与反斜杠；决策只选允许/拒绝/确认。",
    remote_sync_failed:
      "确认该目录仍是有效仓库且已配置 remote，然后在仓库管理中重新添加。",
  },
};

export default errors;
