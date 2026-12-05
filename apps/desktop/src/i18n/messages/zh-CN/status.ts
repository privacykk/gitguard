export const hookStatus = {
  label: "Hook 状态",
  healthy: "正常",
  outdated: "版本落后（需重新安装升级）",
  missing: "未安装",
  modified: "内容被修改",
  conflict: "与其它 Hook 冲突",
  unknown: "无法判断（按 fail-closed 处理）",
};

export const identityStatus = {
  active: "已启用",
  disabled: "已停用",
};

export const bindingMode = {
  inherit: "继承全局默认",
  explicit: "显式绑定",
};

export const repoIdentityStatus = {
  unbound: "未绑定身份",
  inherited: "继承默认身份",
  explicit: "已显式绑定",
  binding_broken: "绑定失效（身份已删除或停用）",
};

export const identityConfigStatus = {
  aligned: "与 Git 实际一致",
  git_config_mismatch: "与 Git 实际不一致",
  unbound: "没有生效身份",
  binding_broken: "绑定失效（身份已删除或停用）",
  indeterminate: "无法判断（没读到 Git 配置）",
};

export const gitConfigScope = {
  local: "仓库本地配置",
  worktree: "worktree 配置",
  global: "用户全局配置",
  system: "系统配置",
  command_line: "命令行传入",
  standard_input: "标准输入",
  unknown: "来源不明",
};
