# GitGuard 架构说明（推送二次确认 MVP）

## 依赖方向

```text
Vue 3 UI（apps/desktop/src）
  ↓ invoke / event
Tauri commands（apps/desktop/src-tauri）
  ↓
gitguard-hook / gitguard-git / gitguard-config / gitguard-ipc / gitguard-audit → gitguard-core

Git pre-push Hook（shell 脚本）
  ↓
gitguard-cli ──┬→ gitguard-policy → gitguard-core        （--policy 调试模式）
               ├→ gitguard-audit → gitguard-core        （审计写入，失败不改结果）
               └→ gitguard-config / gitguard-git / gitguard-ipc

gitguard-cli ── Unix Domain Socket ── Tauri commands
```

硬约束：

- `gitguard-core` 只放共享数据、错误和退出码，不执行 Git，不依赖 Tauri、Vue、数据库或 shell。
- `gitguard-policy` 是纯策略函数：不访问 UI/数据库、不弹窗、不执行命令、不读时间或随机数；无法判断时不返回 `Allow`。
- `gitguard-git` 是唯一执行 Git 的地方，统一使用 `Command` 参数数组、`GIT_TERMINAL_PROMPT=0`，外部输入先校验再交给 Git；祖先关系判断（`merge-base --is-ancestor`）只用于展示非快进风险。读取生效身份配置（`git config --list --show-origin --get-regexp`）与 remote 的 fetch/push 双 URL 只用于展示与诊断；唯一的写入口是「应用配置」命令：在预览并确认后只写仓库本地 `user.name` / `user.email`（失败回滚、写后回读），不写 `global` / `system` / worktree 配置、不写 remote 与凭据、不做网络探测（不跑 `ssh -T`、`git ls-remote`）、不参与任何放行判断；环境变量只记录「是否设置」，值不落任何输出。
- `gitguard-ipc` 只搬运请求与响应，不做策略判断；通信失败一律是 `IpcError`。
- `gitguard-hook` 只管理 Hook 文件，不判断是否允许推送，也不启动常驻进程。
- `gitguard-audit` 只记录与展示准备：不判断策略，不执行 Git；写入失败只向上返回错误，由调用方写 `stderr`，绝不改变退出码；所有写入字段先经过脱敏。推送确认事件只由 CLI 写入、桌面端不补记，避免同一次推送出现两条矛盾的记录；身份与绑定变更事件、以及仓库开关 / 分支规则 / 超时 / 紧急开关的配置变更事件只由桌面端命令写入，同样只是配置变更的痕迹，不构成放行依据。
- 桌面端与前端都不实现策略：界面状态、隐藏按钮都不构成安全控制，放行决定只来自 Rust。

## 模块职责

| 模块                     | 职责                                                                                                                                                                                                                                                                                                                                                              |
| ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `gitguard-core`          | `Decision`、`PolicyResult`、`RefUpdate`、`PushConfirmationRequest/Response`、`ConfirmationDecision`、`GitGuardError`、`CliExitCode`                                                                                                                                                                                                                               |
| `gitguard-policy`        | 原型策略 `evaluate`（仅供 `--policy` 调试）与正式策略 `evaluate_push`（优先级链，纯逻辑）                                                                                                                                                                                                                                                                         |
| `gitguard-config`        | 本地 JSON 配置读写（全局默认值与紧急禁用/禁止身份/默认身份、仓库登记与开关/绑定模式与绑定身份/分支规则/remote 快照（含 push URL）、提交身份登记表与状态、Hook 状态），原子写入；损坏时不覆盖。另提供纯比较函数 `check_identity_config`（配置层预期 vs Git 实际生效）与 `effective_identity`（继承/显式取哪一个身份），只算状态不执行 Git；身份操作绝不写 Git 配置 |
| `gitguard-git`           | 仓库根路径、Hook 目录、提交列表、ref 预校验、祖先关系判断；读取生效 `user.name` / `user.email` 及来源层与环境变量存在性（另提供唯一的本地身份写入口，见「身份与绑定模型」）（`effective_identity`，返回 `EffectiveIdentity` / `IdentityConfigEntry` / `ConfigScope`）、remote 的 fetch / push URL（`list_remotes`、`push_url`、`fetch_url`）（`Command` 参数数组，不做策略，不写配置）                            |
| `gitguard-ipc`           | Unix Domain Socket 服务端与客户端、JSON + 换行协议、超时、socket 所在 `ipc/` 子目录权限 `0700` 与文件权限 `0600`                                                                                                                                                                                                                                                                                      |
| `gitguard-hook`          | `pre-push` Hook 的安装、卸载、备份链式调用与健康检查；把仓库 id 与版本标记写进脚本，校验标记行/版本行/CLI 调用行以检测篡改与版本落后，卸载前做内容级校验                                                                                                                                                                                                          |
| `gitguard-audit`         | 审计事件模型（请求/结果/原因码/通道，以及身份/绑定与配置变更事件）、统一脱敏（URL、Token、私钥、控制字符）、JSONL 追加与保留清理、诊断摘要渲染与导出                                                                                                                                                                                                                   |
| `gitguard-cli`           | 参数校验、读取 stdin、逐行解析 ref、按仓库 id / 路径 / 全局开关判定、选择通道、确认后重新校验 ref、写审计事件、退出码映射（bin：`gitguard`）                                                                                                                                                                                                                      |
| `apps/desktop/src-tauri` | `AppState`（配置 + 待确认请求 + IPC 错误 + 审计路径）、IPC 服务端、Tauri commands（含审计读取与诊断导出）、原生菜单构建；确认时只回 `Confirmed`，不执行 Git                                                                                                                                                                                                       |
| `apps/desktop/src`       | Vue 界面、页面导航与 i18n 语言包、状态码到文案的映射、`components/ui` 公共展示组件；只做展示与交互                                                                                                                                                                                                                                                                |

## 桌面端界面结构

界面是单窗口 + 侧边栏导航，不引入路由库：当前页保存在 `apps/desktop/src/navigation.ts` 导出的 `AppView` 联合类型里，`App.vue` 持有状态并用 `v-if` 切换视图。

前端技术栈与分层：

- Element Plus 2 提供按钮、输入、开关、标签、菜单、进度条等控件，在 `src/elementPlus.ts` 按需注册（只登记界面用到的组件，`main.ts` 与前端测试共用同一份清单）；Tailwind CSS 4 通过 `@tailwindcss/vite` 提供布局与间距，设计令牌集中在 `src/style.css` 的 `@theme`，并把 `--el-*` 变量对齐到同一套颜色。Element Plus 的样式以组件为单位引入 `theme-chalk/el-*.css`，与注册清单成对维护，同样包在 `layer(element-plus)` 里，排在 preflight 与 utilities 之间，保证原子类能覆盖组件默认宽度与颜色，同时不让 preflight 破坏组件样式。`src/elementPlus.test.ts` 会扫描模板里的 `el-*` 标签，防止新增组件忘记注册；它不检查 `style.css` 是否引入了对应的 `theme-chalk/el-*.css`，样式仍需手工成对补上。
- 重复结构封装在 `src/components/ui`：`PageHeader`（标题+说明+动作）、`SurfaceCard`（卡片容器，`tone="planned"` 自带「规划中」标签）、`CardGrid`（自适应列）、`StatCard`、`StatusTag`、`SettingRow`、`RepoRow`、`PathText`、`NoticeBanner`、`EmptyPanel`、`StepList`、`PlannedList`、`BranchRulesEditor`（分支规则编辑）、`PushActivityGraph`（推送活跃度图）。页面只组合这些组件。
- 这些组件只影响外观：状态色由 `statusCodes.ts` 的白名单映射给出，未知状态一律用警示色；组件不判断是否放行。
- 字号与颜色一样走令牌：`text-meta`（13px）、`text-caption`（12px）、`text-micro`（11px）、`text-title`（15px）定义在 `@theme`，组件不写任意值。`src/shims-vue.d.ts` 只是给不识别 `.vue` 的语言服务兜底的默认导出声明，不参与运行时，以 `vue-tsc` 的推导为准；工作区用 `.vscode/settings.json` 关掉 Vetur 校验，避免与 Volar 重复报错。

| 视图               | 数据来源                                                                                                                                                        | 边界                                                                                                             |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `DashboardView`    | `get_settings`、`get_audit_log`、待确认请求、Hook 健康状态                                                                                                      | 只汇总展示；未知 Hook 状态计入「异常」而不是「正常」                                                             |
| `IdentitiesView`   | `save_identity`、`remove_identity`（可带接管身份 id）、`set_identity_denied`、`set_identity_status`、`set_default_identity`                                     | 只展示与录入；身份只按 `user.email` 匹配提交，不当作远端认证身份；所有写操作都不触碰 Git 配置                    |
| `RepositoriesView` | `add_repository`、`toggle_repo_protection`、`open`（目录选择）                                                                                                  | 目录选择返回值不被信任，一律在 Rust 侧重新校验                                                                   |
| `PoliciesView`     | `get_settings`、`set_unregistered_protection`、`set_emergency_push_disabled`、`set_identity_denied`、`set_repo_binding`、`set_branch_rules`、`inspect_identity_config`、`preview_identity_apply`、`apply_identity_config`、`sync_remotes` | 只录入配置与展示判定顺序；优先级计算仍在 `gitguard-policy`，界面不实现策略；生效检测只读，应用配置只写仓库本地身份，二者都不构成放行依据 |
| `ApprovalView`     | 待确认请求、`confirm_push` / `cancel_push`                                                                                                                      | 复用 `PushConfirmation`；`requestId` 作 key，新请求清空已输入内容                                                |
| `AuditView`        | `get_audit_log`、`build_diagnostics`、`export_diagnostics`                                                                                                      | 只读展示推送确认事件与身份/绑定变更事件；页面内容不构成审计凭证，不参与任何放行判断                              |
| `SettingsView`     | `get_settings`、`set_confirmation_timeout`、`set_app_menu`                                                                                                      | 超时只做格式校验，越界由后端拒绝；语言切换不改变任何放行决定                                                     |

导航交互：

- 选择侧边栏项调用 `navigate(view)`；离开设置页时记住上一页，`Esc` 与「返回」按钮回到该页。
- 侧边栏可收起/展开（`AppSidebar` 的 `data-sidebar-toggle`）：状态由 `App.vue` 持有并写入 `localStorage` 的 `gitguard.sidebarCollapsed`，收起后只保留图标并用 `aria-label` / `title` 保留可读名称；窄窗下侧边栏保持固定宽度，不切换成顶栏。
- 宽度自适应：侧边栏展开 15rem、收起 4.75rem（Tailwind `w-60` / `w-19`），内容区用 `max-w-7xl` 居中，`CardGrid` 用 `auto-fit` 在窄窗回落单列；收起与宽度变化只影响布局，不影响导航与命令行为。
- 新请求到达（`applyPending`）时，若 `requestId` 与当前不同则清空确认态并自动跳到推送确认页；已有请求时不重复跳转，避免打断输入。
- 停在其它页且有未处理请求时，顶部横幅提示并可直接跳转。
- 快捷键监听在 `window` 上：`(metaKey || ctrlKey) && key === ","` 打开设置，不区分平台以避免判断误差；快捷键与菜单事件都只是导航，不构成安全控制。

原生菜单：

- `apps/desktop/src-tauri/src/menu.rs` 按 `MenuLanguage`（`ZhCn` / `EnUs`）构建应用、编辑、视图、窗口四个子菜单；未知 locale 回落到中文。
- 前端在挂载与 `locale` 变化时调用 `set_app_menu(locale)`；构建或应用失败只写 `stderr` 并返回 `internal_error`，不影响确认链路。
- “设置…”菜单项的 accelerator 为 `CmdOrCtrl+,`，点击后由 `on_menu_event` 向前端发 `open-settings` 事件（`EVENT_OPEN_SETTINGS`）。
- 菜单不读配置、不判断策略；因为没有“推送”菜单项，也就不存在绕过 Hook 的入口。

## 身份与绑定模型

身份只回答「这次推送里的提交是谁写的」，与 SSH/HTTPS 的远端认证身份严格区分；本节里的所有状态都是**配置层派生状态**，只用于展示，不进入策略链。

- 登记记录（`IdentityConfig`）：`identity_id`（去重键，同一邮箱可以登记多条）、`label`（形状校验：长度上限、无控制字符）、`name` / `email`、`status`（`Active` / `Disabled`）、创建与修改时间。匹配仍按归一化 `email`（`find_identity_by_email`），因此 `identity_denied` / `identity_unresolved` 的语义不受登记粒度影响。
- 全局默认身份（`global.default_identity_id`）：只能指向已登记且 `Active` 的身份；它是默认身份时不能被停用或删除（需先换一个默认）。修改默认身份只影响「继承模式」的仓库，绝不回写任何仓库的绑定与 Git 配置。
- 仓库绑定（`RepoConfig`）：`binding_mode`（`Inherit` / `Explicit`）+ `bound_identity_id`。`Explicit` 必须指向已登记且启用的身份；`effective_identity` 按模式取身份，绑定目标已被删除或停用时返回「绑定失效」（`BindingBroken`），不静默回落到全局默认。已停用的身份仍能在策略里被匹配到（本轮不改策略语义），只是不能接受新绑定。
- 删除与换绑：`remove_identity` 在被显式引用或自身是默认身份时回 `identity_in_use`；带 `replacement` 时先把引用它的仓库换绑再删除，并级联清掉禁止清单。
- 生效检测（`inspect_identity_config` = `gitguard_git::effective_identity` + `gitguard_config::check_identity_config`）：给出预期与实际 `user.name` / `user.email`、每条配置的来源层（`ConfigScope`）、是否存在 Git 身份相关环境变量，以及一个稳定结论：`aligned` / `git_config_mismatch` / `unbound` / `binding_broken` / `indeterminate`。读不到就是 `indeterminate`，绝不当成「正常」。
- 身份差异的修复只通过「应用配置」：先预览（目标层 `local`、改前 / 改后值、环境变量提醒），用户确认后写仓库本地 `user.name` / `user.email`，写后回读生效身份，不一致则回滚并报错。除此之外不写任何 Git 配置（不写 global / system / worktree）、不管理远程认证配置与凭据、不做 `ssh -T` / `git ls-remote` 等网络探测。

## 策略优先级链与原因码

`gitguard-policy::evaluate_push` 是纯函数，输入由 CLI 收集（配置 + `gitguard-git` 的只读结论），输出 `Decision` + 稳定原因码。链序与「同层先 `Deny`、再 `RequireConfirmation`、最后 `Allow`」共同实现 `Deny > RequireConfirmation > Allow` 的冲突裁决；`Allow` 只可能出现在第 6、7、8 层，因此身份无法判断（第 4 层）与高风险改写 / remote 失效（第 5 层）一定在任何显式放行路径之前被拦下。

| 优先级 | 触发条件                                          | 决策                            | 原因码                      |
| ------ | ------------------------------------------------- | ------------------------------- | --------------------------- |
| 1      | 全局紧急禁用                                      | `Deny`                          | `emergency_disabled`        |
| 2      | Hook 带仓库 id 但配置里没有对应记录               | `RequireConfirmation`           | `repository_record_missing` |
| 3      | 提交身份命中显式禁止清单                          | `Deny`                          | `identity_denied`           |
| 3      | 分支命中显式禁止规则                              | `Deny`                          | `branch_denied`             |
| 4      | 读不到提交、committer 邮箱形状非法、多 ref 不一致 | `RequireConfirmation`           | `identity_unresolved`       |
| 5      | 非快进改写、tag 移动、无法判断是否改写            | `RequireConfirmation`           | `high_risk_rewrite`         |
| 5      | 目标 remote 相对登记快照已改名 / 改地址 / 读不到  | `RequireConfirmation`           | `remote_invalid`            |
| 6      | 分支命中强制确认规则                              | `RequireConfirmation`           | `branch_confirmation`       |
| 6      | 分支命中允许规则                                  | `Allow`                         | `branch_allowed`            |
| 7      | 仓库登记记录显式关闭保护                          | `Allow`                         | `repository_disabled`       |
| 7      | 仓库保护开启                                      | `RequireConfirmation`           | `repository_protected`      |
| 8      | 未登记仓库回落到全局默认                          | `Allow` / `RequireConfirmation` | `global_default`            |

- 原因码是机器可读契约：只出现在 CLI 拒绝时的 `stderr` 一行（`push blocked by policy (<code>)`）与单测断言里，不写进审计、不返回给前端；文案可以改，这些字符串不能漂。改动必须同步本节、`README.md` 与 `gitguard-policy` 的测试。
- `repository_protected` 故意不用 `confirmation_required`：后者属于审计命名空间（`gitguard_audit::reason`），两套码同值会让排障时无法判断来源。
- 删除远端 ref（`RewriteState::Deletion`）不属于第 5 层的「高风险改写」——那一层比的是丢弃已有提交；删除仍受第 3 层禁止规则与第 6~8 层的分支规则、开关裁决，保护开启时照样要求确认。`RewriteState::Unknown` 与任何未被显式列出的状态都按 fail-closed 处理，绝不构成放行理由。
- 第 5 层的 remote 判定以**本次真实推送目的地**为准：除 `git remote get-url --push`（`insteadOf` 已在其中解析）之外，还要把 Hook 收到的 `<remote-url>` 与登记快照比较。同一个 remote 可以配置多个 `pushurl`，Git 会为每个地址各跑一次 Hook，而 `get-url --push` 只回读第一个地址；第二个及之后的地址因此按「地址已变化」强制确认，不会被第一个地址的匹配顺带放行。
- 分支规则的 glob 按 Unicode 字符匹配（不是按字节）：`?` 恰好匹配一个字符，`*` 不跨 `/`，`**` 可以跨 `/`；一条模式最多 64 个通配符（`*` 与 `?` 各计 1），超限在写入与加载两侧都拒绝。匹配用带备忘的 DP（O(模式长度 × 文本长度)），畸形模式不会让 Hook 挂死。改动匹配语义必须同步本节与该 crate 的单测。
- 配置文件在**加载时**做与写入侧相同的形状校验（超时 `1..=3600`、分支模式、remote 快照、身份字段），手工编辑出的非法配置直接报错（错误里带字段路径），不会带着非法值进入策略层。
- 审计的追加与保留清理在同一进程内互斥（进程内互斥量，未引入跨进程文件锁）；跨进程并发仍有丢行窗口，见 `docs/SECURITY.md` 的已知削弱点。
- `RequireConfirmation` 之后的退出码取决于确认通道与重新校验结果（见「推送确认链路」与「错误边界」）：确认且 ref 未变 → 0，用户取消 / 超时 → 1，确认后 ref 重新校验失败 → 3，桌面端确认响应为 `Error`（无法构建预览或确认时重新校验失败）→ 6，IPC 不可用 → 7。

## 确认通道选择

确认在哪里展示由运行环境自动决定，不提供配置项：

| 场景                                                    | 判据                                          | 确认方式                           |
| ------------------------------------------------------- | --------------------------------------------- | ---------------------------------- |
| 终端里执行（系统终端、VS Code / JetBrains 内置终端）    | stdout 或 stderr 是终端，且 `/dev/tty` 可打开 | CLI 在终端内直接确认，桌面端不参与 |
| 图形客户端一键推送（SourceTree、Fork、GitHub Desktop…） | 没有控制终端（输出被管道接管）                | CLI 经 IPC 请求桌面端确认          |
| CI / 未启动桌面端                                       | 没有控制终端且 IPC 不可用                     | 退出码 7，远端不变                 |

- Hook 的 stdin 已被 Git 占用（传 ref 列表），因此终端交互必须另开 `/dev/tty`；stdout/stderr 是否终端只用于判断「用户能否看到输出」，两个条件同时成立才走终端确认。
- 桌面端通道不依赖任何客户端能力：收到请求后保存为待确认请求，并把主窗口切到前台、请求系统注意力提示，避免用户看着图形客户端干等。
- 终端界面每页 30 行，`m` / `b` 翻页，`y` / `yes` 确认，`n` / `no` 取消；EOF、超时与无法识别的输入一律按「未确认」处理。
- 终端界面只展示必要信息：分支/标签名取 `refs/heads/`、`refs/tags/` 之后的简称（`branch: test (update)`），只有改名推送才显示 `local -> remote`；每条提交同时列出作者与分钟级时间；新建绿、快进更新黄、历史改写（非快进）与删除红，`NO_COLOR` 或 `TERM=dumb` 时不着色。单页时不显示页码。
- 进入确认流程前，CLI 会比对仓库绑定身份与该仓库实际生效的 `user.name` / `user.email`：不一致写一行 `[identity_config_mismatch]`，绑定已断或读不到 Git 配置写一行 `[identity_config_unresolved]`。这一步只写 `stderr`（走同一套脱敏与 ANSI 过滤），不增加 `evaluate_push` 的输入、不改判定与退出码，也不会把警告当成「已确认」。
- 渲染前过滤控制字符、ANSI 转义与 bidi 控制符，remote URL 中的用户名/密码替换为 `***`，避免伪造界面或泄漏凭据。
- 非快进更新（`--force`、`--force-with-lease` 或 refspec 里的 `+`）标为 `rewrite`，桌面端同样区分，tag 更新一律按改写提示；祖先关系无法判断时（对象存在但不是 commit、Git 比对失败）也按改写展示。远端对象在本地缺失时提交列表无法列出，按 fail-closed 拒绝，不会出现标记。该标记只影响展示，不参与任何判定。
- 读终端使用独立线程 + `mpsc::recv_timeout`，超时后主线程不会被阻塞，Hook 仍能按超时拒绝。

## 推送确认链路

1. `git push` 触发 `pre-push`，Git 通过参数传入 `<remote-name> <remote-url>`，通过 stdin 传入四字段 ref 行。
2. Hook 脚本执行 `gitguard hook pre-push --repository-id <uuid> <remote-name> <remote-url>`；脚本里没有任何「跳过确认」的开关。存在被备份的用户 Hook 时，只有 CLI 以 0 放行后才会 `exec` 它；CLI 拒绝则 `|| exit $?` 立即结束，不会绕到原 Hook。`--repository-id` 是桌面端写入脚本的登记记录 id，只用于确认「这条 Hook 属于哪次登记」。
3. CLI 完整读取 stdin，逐行解析 `local ref / local oid / remote ref / remote oid`；任意一行非法都拒绝整个请求。
4. CLI 通过 `git rev-parse --show-toplevel` 得到仓库规范路径，读取配置；只有该仓库被显式关闭保护时才直接放行（退出码 0）。判定顺序由 `gitguard_config::resolve_repository` 解析登记记录、CLI 把记录与其余事实组装成 `PolicyInput`、再由 `gitguard_policy::evaluate_push` 裁决：脚本带 id 且配置里有同 id 记录 → 只看该记录的开关（仓库移动后仍沿用原选择）；带 id 但配置里找不到 → `RecordMissing`，按「记录丢失」处理，仍要求确认并提示重新登记；不带 id（旧版脚本）→ 按规范路径查记录，查不到才回落全局开关。
5. 否则按上一节选择确认通道：终端通道在本地渲染并等待输入；桌面端通道构造 `PushConfirmationRequest`（`uuid` v4 作为 `request_id`），经 IPC 发送并等待响应，等待上限取配置值（最少 1 秒）。
6. 桌面端收到请求后列出每个 ref 的待推送提交（列不出即回 `Error`），把非快进更新标为 `rewrite` 风险，把它存为当前唯一待确认请求，向前端发 `push-request-received` 事件，并在最长「配置超时」内等待用户决定。
7. 前端展示仓库、remote、目标 ref、提交列表与倒计时；用户必须手工输入 `yes` 才允许确认。
8. 用户确认时，桌面端先 `verify_push_preconditions`（ref 仍指向请求中的 OID）；失败则回 `Error`，让 Hook 拒绝本次 push；通过则只回 `Confirmed`，不执行任何 Git 命令。
9. CLI 收到 `Confirmed` 后再次 `verify_push_preconditions`，通过则输出提示并以退出码 0 结束，由原本的 `git push` 继续发送数据——推送只发生一次，且发生在用户自己的终端或客户端里。

| Hook 收到的响应                 | CLI 行为                     |
| ------------------------------- | ---------------------------- |
| `Confirmed` 且 ref 重新校验通过 | 退出码 0，原 `git push` 继续 |
| `Confirmed` 但 ref 已变化       | 退出码 3，远端不变           |
| `Cancelled` / `Timeout`         | 退出码 1，远端不变           |
| `Error`                         | 退出码 6，远端不变           |
| 无响应 / 连接失败               | 退出码 7，远端不变           |
| `request_id` 不匹配             | 退出码 7，远端不变           |

`Error` 表示桌面端无法完成这次确认（列不出提交，或确认时重新校验 ref 失败）：与终端通道「列不出提交」同属内部错误，统一映射为 6，两条通道对同一类故障给出同一个稳定码。用户取消与超时才是「明确拒绝」（1）。

## 一次性批准与并发

- 同一时刻只保存一个待确认请求；新请求到来时，旧请求按 `Cancelled` 结束。
- `request_id` 是取出凭据：取出后立即消费，重复确认或 ID 不匹配返回 `no_pending_request`。
- 若 Hook 已超时离开（响应通道关闭），桌面端的确认回执无处可达；由于桌面端不再执行 Git 命令，此时不会出现「界面显示超时但远端已被更新」。
- 超时只清理仍匹配当前 `request_id` 的请求，不会误删更新的请求。
- 桌面端的确认截止时间用墙钟（`SystemTime`）记录：单调时钟在系统休眠期间不前进，只有墙钟才能让休眠时间计入确认预算；唤醒时已经过期的请求按超时拒绝。墙钟回拨导致 `duration_since` 失败时按 0 处理（同样拒绝，fail-closed）。
- 确认只对本次请求的 ref 集合有效，不产生任何可复用的授权。
- 多仓库并发推送：IPC 服务端每连接独立线程，请求在传输层互不串扰，各自等待确认并重新校验自己的 ref；桌面端同时只保留一个待确认请求，后到的请求把旧请求按 `Cancelled` 结束（对应推送退出码 1）。服务端崩溃或连接中断时 CLI 以退出码 7 拒绝；待确认请求只存在于内存，重启后残留请求无法被确认，同样不会误放行（集成测试 `concurrent_pushes_from_two_repositories_are_isolated`、`desktop_crash_mid_request_exits_with_an_ipc_error`）。

## 审计与诊断

- 写入方：推送确认事件只由 `gitguard-cli` 写（一次推送的请求与结果都在同一进程里），桌面端只提供读取命令（`get_audit_log`、`build_diagnostics`、`export_diagnostics`），不补写推送结果，避免同一次推送出现两条矛盾的记录。身份与绑定变更事件、配置变更事件由桌面端在命令成功后由状态层写入同一个 `audit.jsonl`（`append_identity_event_to` / `append_config_event_to`）；写失败只 `eprintln` 一行，不改变命令结果，也不参与任何放行判断。
- 事件类型（`AuditEventKind`）：`request_created`、`confirmed`、`cancelled`、`timeout`、`failure`；结果（`AuditResult`）：`pending`、`allowed`、`rejected`；通道（`AuditChannel`）：`terminal`、`desktop`。
- 字段：`timestamp_epoch_secs`、`event`、`result`、`reason_code`、`channel`、`repository_path`、`repository_id`（可选）、`remote_name`、`remote_url`、`request_id`（可选）、`ref_count`。原因码是稳定契约（见 `gitguard_audit::reason`），文案可变，界面与程序只依赖这些字符串。
- 身份与绑定变更事件（`IdentityAuditEvent`）：同一文件的另一种行形状，靠 `line_kind: "identity"` 区分；字段为 `timestamp_epoch_secs`、`action`（`identity_created` / `identity_updated` / `identity_removed` / `identity_enabled` / `identity_disabled` / `identity_denied` / `identity_undenied` / `identity_default_changed` / `identity_config_applied` / `repository_bound` / `repository_unbound`）、`result_code`（如 `ok`、`identity_in_use`）与可选的 `target_label` / `target_id` / `repository_id`。文本字段写入前同样过 `redact_field`。审计页按行形状分派；旧文件没有这类行时读为空列表，不推断成「没做过变更」。
- 配置变更事件（`ConfigAuditEvent`）：第三种行形状，带 `line_kind: "config"`；字段为 `timestamp_epoch_secs`、`action`（`repository_protection_changed` / `unregistered_protection_changed` / `emergency_push_changed` / `confirmation_timeout_changed` / `branch_rules_changed` / `hook_installed` / `hook_removed`）、`result_code`（当前恒为 `ok`）与可选的 `target_label` / `target_id` / `repository_id`。只记录「哪个配置被改过」，不记录开关新状态、超时秒数、规则模式与决策；涉及仓库的两类动作带仓库规范路径与 id，其余三类没有 target。读取端按 `line_kind` 三分派，保留清理对三类行统一按时间戳处理。
- 存储：`<配置目录>/audit.jsonl`，一行一个事件，追加写，Unix 权限 `0600`。保留 30 天 / 2000 条，写完后清理一次；清理用「同目录临时文件 + rename」，没有需要删除的内容时不重写。读取只取尾部 8 MiB，丢弃截断出来的半行，坏行只计数。
- 脱敏：所有写入与渲染字段都经过 `gitguard_audit` 的 `redact_url` / `redact_secrets` / `sanitize_text`；终端确认界面复用同一套函数，不再各自实现一份规则。
- 失败处理：追加写或保留清理失败只往 `stderr` 写一行提示，`Outcome` 与退出码保持不变；审计不是安全边界，绝不把「写不成审计」当成拒绝或放行的理由。
- 诊断摘要：`DiagnosticReport::render` 输出稳定 `key: value` 文本（应用版本、平台、配置 / 审计路径、配置与 IPC 错误码、仓库计数、最近 10 条事件、前端最近一次错误码）。导出写入 `<配置目录>/diagnostics-<毫秒时间戳>.txt`，目标已存在时拒绝覆盖。
- 边界：审计文件可被本机用户修改，不构成防篡改凭证；界面内容不代替 Git 的推送记录。审计覆盖推送确认、身份/绑定变更，以及仓库开关、未登记仓库默认、分支规则、确认超时、紧急开关与 Hook 安装/卸载的变更动作（不含具体取值）。审计本身不构成防篡改凭证。

## 配置文件与运行文件

| 内容          | 位置                                                                                   |
| ------------- | -------------------------------------------------------------------------------------- |
| 配置（macOS） | `~/Library/Application Support/dev.gitguard.desktop/config.json`                       |
| 配置（Linux） | `$XDG_CONFIG_HOME/gitguard/config.json`（未设置时为 `~/.config/gitguard/config.json`） |
| IPC socket    | 平台配置目录下 `dev.gitguard.desktop/ipc/gitguard.sock`（`ipc/` 目录 `0700`、socket 文件 `0600`） |
| Hook 备份     | `<hooks 目录>/pre-push.gitguard-backup`                                                |
| 审计日志      | 与配置文件同目录的 `audit.jsonl`（JSONL，权限 `0600`）                                 |
| 诊断摘要      | 导出时写入配置文件同目录的 `diagnostics-<毫秒时间戳>.txt`（权限 `0600`）               |

- `schema_version` 当前为 1；版本不认识或 JSON 损坏时返回错误，调用方停止写盘，绝不用默认值覆盖用户文件。
- 身份模型的新字段（`identity.status` / `created_at` / `updated_at`、`global.default_identity_id`、`repo.binding_mode`、`remote.fetch_url`）都带 `#[serde(default)]`，旧配置能直接读入且不递增 `schema_version`（先例是 `denied_identity_ids`）；缺字段意味着「不知道」，而不是「没有 / 相同」：旧记录的 `fetch_url` 为 `None` 只表示当时没区分，不能推断 fetch 与 push 一致。
- 写入采用「同目录临时文件 + `rename`」原子替换。
- 全局设置：`require_confirmation_for_unregistered_repositories = false`，只作为未登记仓库的末位默认值；`confirmation_timeout_seconds = 180`（命令层限制为 1–3600）。旧配置里的 `default_push_confirmation` 仍能读入，保存时改写为新键。

## Hook 生命周期

- Hook 目录由 `git rev-parse --git-path hooks` 解析，因此尊重用户的 `core.hooksPath`；linked worktree 的 `--git-path hooks` 指向主仓库公共 hooks 目录，worktree 推送同样触发已安装的 Hook。
- 安装：没有 Hook 时直接写入；已是 GitGuard 的 Hook 时按当前 CLI 路径与仓库 id 重写；存在外来 Hook 时备份为 `pre-push.gitguard-backup` 并写入链式脚本；外来 Hook 且备份已存在时拒绝安装。仓库 id 只接受 UUID 字符集，否则拒绝写脚本。
- 卸载：有备份则还原为 `pre-push`；没有备份则删除；Hook 已被其它工具替换时拒绝删除。
- 健康检查只读文件：Hook 不存在为 `Missing`；有标记但 CLI 调用行被删改为 `Modified`；有标记与合法调用行、但缺版本行或版本落后为 `Outdated`；有标记、合法调用行且版本不低于当前为 `Healthy`；无标记且存在备份为 `Modified`（有人绕过 GitGuard 改过 Hook）；无标记且没有备份为 `Conflict`（用户自己的 Hook 占着位置）；Hook 目录解析或文件读取失败为 `Unknown`。以上都是结构校验，不计算脚本正文字节哈希。
- 安装只发生在用户通过桌面端「添加仓库」时；卸载只发生在用户显式「移除仓库」时（调用 `uninstall_hook`，失败则保留登记并返回 `hook_uninstall_failed`）。GitGuard 不会扫描或修改未登记的仓库，也不会静默卸载。

## 仓库登记与保护开关

- 目录选择走 `@tauri-apps/plugin-dialog` 的 `open({ directory: true })`；capability 只授予 `dialog:allow-open`，对话框返回值不被信任，一律在 Rust 侧重新校验。
- `add_repository` 先校验：非绝对路径返回 `path_not_absolute`，不是目录返回 `not_a_repository`；通过后用 `git rev-parse --show-toplevel` 归一化为仓库根路径，配置里保存的是绝对路径，不保存相对路径。
- 界面分工：逐仓库开关在「仓库管理」，全局默认值在「安全策略」，确认超时在「设置」；三个页面调用同一组 command，不存在第二套判定逻辑。
- 添加时通过 `enabled` 传入该仓库的推送保护初始值，因此不必「先添加再点一次开关」；对已登记的路径则忽略该值，沿用原记录的开关与 `repository_id`，只刷新 Hook 脚本（升级后用同一操作清掉旧脚本）。
- `toggle_repo_protection` 只改单个仓库的 `push_confirmation_enabled`；`set_unregistered_protection` 只改全局 `require_confirmation_for_unregistered_repositories`，只对未登记仓库生效，不回头改写已登记仓库。
- 判断顺序：登记过的仓库只看自己的开关，不读全局设置；只有查不到记录的仓库才回落到全局值。因此「添加仓库」就是开启保护的唯一入口，全局开关不能把已添加的仓库关掉。
- 带仓库 id 的 Hook 在配置里找不到对应记录（配置文件被删除/回滚、仓库被复制）时按「记录丢失」处理：仍要求确认，并提示重新登记，不回落成放行。旧版脚本不带 id，这条检测不适用，见 `docs/SECURITY.md` 的已知削弱点。
- 开关只影响 CLI 是否发起确认：关闭保护的仓库在确认前直接放行（退出码 0），其余路径仍 fail-closed。

## 界面文案与状态码

- Tauri command 只返回稳定错误码（如 `not_a_repository`、`hook_install_failed`、`identity_in_use`）与状态码取值，不返回面向用户的句子。
- 前端在 `apps/desktop/src/statusCodes.ts` 做白名单收窄；未知错误码统一渲染 fail-closed 文案，不推断推送结果；`toCommandErrorHintKey` 同时给出该码的排查建议（`errors.hints.*`）。
- 身份相关的码组同样有白名单与 fail-closed 回落：`identityStatus`（`active` / `disabled`，未知按「已停用」展示）、`bindingMode`（`inherit` / `explicit`）、`repoIdentityStatus`（`unbound` / `inherited` / `explicit` / `binding_broken`，未知按「绑定失效」）、`identityConfigStatus`（`aligned` / `git_config_mismatch` / `unbound` / `binding_broken` / `indeterminate`，未知按「无法判断」，绝不回落成 `aligned`）、`gitConfigScope`（未知来源统一说「未知来源」）、`audit.identityActions`（8 个动作码 + `unknown`）。
- 审计字段同样先收窄：`audit.events` / `audit.results` / `audit.channels` / `audit.reasons` 只白名单命中的码才有文案，未知值落到 `unknown`，不回显原始字符串。
- command 返回值在 `apps/desktop/src/api/` 做形状校验（`shapes.ts` 契约、`parse*.ts` 逐条校验、`commands.ts` 调 `invoke`；`index.ts` 是对外入口）；形状不完整时按「没有待确认请求」处理，不会凭空生成可确认的界面。
- 支持 `zh-CN` 与 `en-US`。初始语言优先级：本地记忆（`localStorage` 键 `gitguard.locale`）→ 系统语言 → `zh-CN`；切换后写回本地记忆并同步 `document.lang`。
- 语言切换时同时调用 `set_app_menu(locale)` 重建原生菜单；`en-US` 语言包使用 `satisfies MessageSchema`，结构缺失会在 `vue-tsc` 阶段报错。
- `SettingsView` 额外返回 `configPath`（camelCase），供设置页展示实际配置文件位置；前端对字段做形状校验，缺失时按加载失败处理而不是编造路径。
- 文案与语言切换只影响展示，不改变退出码或任何放行决定。

## 错误边界

| 错误                                                              | 退出码 |
| ----------------------------------------------------------------- | ------ |
| 明确允许                                                          | 0      |
| 明确拒绝 / 用户取消 / 超时                                        | 1      |
| 原型调试模式要求确认（不推送）                                    | 2      |
| 参数、空输入、非法行、非法 OID、非法 UTF-8 stdin，或确认后 ref 重新校验失败 | 3      |
| 策略不可用                                                        | 4      |
| I/O 与进程执行错误                                                | 5      |
| 内部错误（含列不出提交、桌面端确认响应为 `Error`）                | 6      |
| IPC 连接、超时、响应非法、`request_id` 不匹配                     | 7      |

只有显式 `Allow` 映射为 0。可预期错误通过 `Result` 传到 CLI 边界；业务逻辑不解析日志文本，错误信息只写 `stderr`。

## 测试边界

- 策略、Hook stdin 解析、退出码映射、配置读写、Hook 生命周期、IPC 往返、桌面端命令均有单元测试。
- 身份相关的测试覆盖：登记去重键是 id（同邮箱多条）、默认身份约束与停用默认身份被拒、`Disabled` 身份在策略层仍按 `email` 匹配（固化现状，本轮不改语义）、删除前的引用检查与换绑、`binding_mode` 与旧配置兼容往返、`check_identity_config` 的每种派生状态（读不到 Git 时为 `Indeterminate`）、remote 快照的 push / fetch 双 URL；`gitguard-git` 用临时仓库与 `GIT_CONFIG_GLOBAL` 验证来源层判定、环境变量存在性与失败返回 `Err`；桌面端命令测试覆盖绑定失效、差异稳定码与身份审计事件落盘脱敏；CLI 测试断言警告行只多一行输出、不改变 allow/deny 结果与退出码。
- `gitguard-audit` 单测覆盖脱敏（URL、Token、私钥、控制字符）、事件序列化、保留与读取、诊断渲染与导出；CLI 集成测试在 IPC 失败与确认路径上断言审计已写出且不含凭据，并用目录占位证明写入失败不改变退出码。
- `gitguard-git` 与 `gitguard-hook` 的测试使用 `tempfile` 临时仓库；桌面端命令测试通过注入配置路径与临时仓库隔离真实用户配置。
- Unix 集成测试在临时工作仓库与本地 bare remote 之间真实执行 `git push`，覆盖放行、拒绝、IPC 不可用、仓库级关闭保护与「记录丢失」，并断言被拒绝时远端 ref 未变化；另覆盖 `pushurl` 分离、`insteadOf` URL rewrite、直接 URL 推送（按输入不可信要求确认）、`core.hooksPath` 共享目录、worktree 共享 Hook fail-closed、detached HEAD 重新校验失败（退出码 3）、浅克隆快进可确认、桌面端列不出提交回 `Error`（退出码 6，与终端通道一致）、多仓库并发隔离与崩溃断连（退出码 7）。
- IPC 仅实现 Unix（macOS/Linux）；Windows 需要命名管道实现，相关集成测试带 `#![cfg(unix)]` 并在 Windows 跳过。
- CI（Actions 页面手动触发）在构建前端后执行完整 workspace 检查，确保 Tauri `frontendDist` 可用。
