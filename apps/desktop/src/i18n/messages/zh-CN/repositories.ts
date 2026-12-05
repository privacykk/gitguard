const repositories = {
  title: "仓库管理",
  subtitle:
    "登记本地仓库并安装 pre-push Hook：推送前先展示目标分支与 Commit，确认后原始 git push 才会继续。",
  listTitle: "已保护的仓库",
  empty: "还没有登记任何仓库。",
  addTitle: "添加仓库",
  addLabel: "仓库路径",
  addPlaceholder: "/absolute/path/to/repository",
  addButton: "添加仓库",
  adding: "正在添加…",
  browseButton: "选择文件夹…",
  browsing: "正在打开…",
  addWithProtection: "添加后启用推送保护",
  toggleLabel: "推送保护：{path}",
  removeButton: "移除",
  removeConfirmTitle: "移除仓库「{path}」？",
  removeConfirmHint:
    "将卸载 GitGuard 的推送拦截脚本并删除这条登记记录。安装前已有其它 Hook 时会还原成你原本的脚本；如果 Hook 已被其它工具替换，卸载会被拒绝，记录也会保留。",
  removeConfirm: "确认移除",
  removeCancel: "取消",
  note: "仓库里已有的其它 pre-push Hook 会先备份为 pre-push.gitguard-backup，再写入链式调用脚本。已登记的仓库再次添加只会刷新 Hook 脚本，保护开关沿用列表中的设置。",
};

export default repositories;
