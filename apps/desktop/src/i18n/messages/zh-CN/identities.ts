const identities = {
  title: "身份管理",
  subtitle:
    "登记用于匹配推送提交的 committer 身份，并明确它与远端认证的边界。",
  listTitle: "已登记的身份",
  empty: "还没有登记任何身份。",
  addTitle: "新增身份",
  editTitle: "编辑身份",
  labelLabel: "展示名（可选）",
  labelPlaceholder: "例如：公司邮箱",
  nameLabel: "Git 用户名（user.name）",
  namePlaceholder: "例如：张三",
  emailLabel: "提交邮箱（user.email）",
  emailPlaceholder: "name at example.com",
  createButton: "添加身份",
  saveButton: "保存修改",
  saving: "正在保存…",
  cancelButton: "取消编辑",
  deleteButton: "删除",
  editButton: "编辑",
  deniedTag: "已禁止推送",
  allowedTag: "允许推送",
  denyLabel: "禁止该身份推送",
  defaultTag: "全局默认",
  setDefaultButton: "设为默认",
  unsetDefaultButton: "取消默认",
  enableButton: "启用",
  disableButton: "停用",
  referencedCount: "被 {count} 个仓库显式绑定",
  unreferenced: "没有被仓库显式绑定",
  defaultHint:
    "默认身份只作用于「继承模式」的仓库；修改它不会回写任何仓库的绑定与 Git 配置。",
  disableHint:
    "停用后不能再被新仓库绑定，已绑定它的仓库会显示为「绑定失效」；要停用默认身份需先换一个默认。",
  editImpactHint:
    "本次修改会影响 {count} 个显式绑定到该身份的仓库（只改登记表，不写 Git 配置）。",
  currentDefault: "当前全局默认身份：{identity}。",
  noDefault: "尚未设置全局默认身份；处于「继承模式」的仓库因此没有生效身份。",
  replaceTitle: "该身份正在被引用",
  replaceHint:
    "它被仓库显式绑定或是全局默认身份。选一个接管这些绑定的身份后重试，或先在仓库解绑。",
  replaceLabel: "接管绑定的身份",
  replacePlaceholder: "选择一个已启用的身份",
  replaceNoCandidate:
    "没有可接管的已启用身份；请先新增或启用一个身份，再删除这个。",
  replaceConfirm: "换绑并删除",
  replaceCancel: "先不删除",
  emailHint:
    "邮箱用于匹配待推送提交的 committer，大小写与首尾空格会被归一化。",
  boundaryTitle: "安全边界",
  boundaryBody:
    "这里的身份只是提交元数据（committer 名称与邮箱），用于策略匹配。GitGuard 不使用 user.name / user.email 作为远端认证身份，也不会保存 Token、私钥或含密码的 URL。",
  deleteHint:
    "删除身份会同时解除所有仓库对它的绑定，并把它移出全局禁止清单；被引用时必须先换绑。",
};

export default identities;
