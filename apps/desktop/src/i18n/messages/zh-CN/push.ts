const push = {
  title: "推送确认",
  intro: "以下内容即将推送到远端，请逐项确认。",
  repository: "仓库",
  remote: "Remote",
  remoteUrl: "Remote 地址",
  targetRef: "目标分支",
  sourceRef: "本地分支",
  commits: "待推送的 Commit",
  noCommits: "无新增 Commit",
  kind: {
    create: "将创建新的远端分支",
    update: "将更新远端分支",
    rewrite:
      "非快进更新：若远端接受本次推送，远端已有但本地没有的提交将被丢弃（通常是 --force / --force-with-lease）",
    delete: "将删除远端分支",
  },
  yesLabel: "要执行本次推送，请输入 yes",
  inputPlaceholder: "yes",
  confirmButton: "确认本次推送",
  cancelButton: "取消",
  executing: "正在确认…",
  remaining: "剩余确认时间：{seconds} 秒",
  expired: "确认已超时，本次推送已被拒绝。",
  confirmed:
    "已确认。原始 git push 将继续执行，推送结果请在终端或 Git 客户端查看。",
};

export default push;
