const approval = {
  title: "推送确认",
  subtitle: "确认前请核对仓库、remote、目标 ref 与待推送的 Commit。",
  pendingTitle: "有推送请求等待确认",
  pendingBody:
    "桌面端同一时间只保存一个请求；新请求到来时，旧请求会按取消处理。",
  goToApproval: "前往确认",
  emptyTitle: "当前没有待确认的推送",
  emptyBody:
    "当图形客户端（SourceTree、Fork、VS Code 等）触发推送时，请求会出现在这里。必须在倒计时结束前手动输入 yes。",
  flowTitle: "确认流程",
  flowStep1: "Hook 拦截 git push，读取目标 ref 与待推送 Commit。",
  flowStep2: "桌面端展示请求，并等待你在倒计时内输入 yes。",
  flowStep3: "确认后重新校验 ref；通过才放行，推送仍由原始 git push 完成。",
  flowTerminal: "在终端里执行推送时，确认直接发生在终端，不会出现在这里。",
  readOnly: "没有桌面端后端，无法接收确认请求。",
};

export default approval;
