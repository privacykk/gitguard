# GitGuard 需求实现状态与待办清单

> 本文件是对 [推送二次确认 MVP 路线图](GitGuard-MVP-路线图.md) 的派生核对快照：只保留「当前代码落到哪一步」与剩余待办，不重复路线图里的里程碑范围与能力描述；两者冲突时以路线图与代码为准，并顺手修正本文件。

## 1. 状态

M1–M6 已完成，M7 部分完成（已验证项见 §2，残余未验证项见 §3），M8–M9 未开始；各里程碑的范围、验收标准与复选框以[路线图 §4](GitGuard-MVP-路线图.md#4-里程碑)为准。SQLite / 系统凭据库 / 一次性批准之外的授权模型暂无范围结论。M5 的身份管理已做过一轮 P0 细化（状态与默认身份、绑定模式、删除引用检查、只读的生效检测），身份差异的「应用配置」动作已完成（§2 补充），剩下的身份类待办集中在 §4 #12–#14。

## 2. 已完成（验证入口）

能力细节见路线图；这里只记录可复跑的验证入口：

- M1：`cargo test --workspace` 包含临时仓库 + 本地 bare remote 的真实 Hook 集成测试，拒绝路径断言远端 ref 未变化。
- M2：终端确认走 `/dev/tty`（分页、`y` / `yes`、EOF / 超时 / 未知输入不放行、控制字符与 ANSI 过滤、URL 凭据脱敏）；IPC 使用 Unix Domain Socket（`0600`、64 KiB、超时）；桌面端确认只回 `Confirmed`，确认前后都重新校验 ref。
- M2 补充：非快进更新（`--force`、`--force-with-lease`、refspec 里的 `+`）在终端标为 `(rewrite)`、桌面端标为 `rewrite` 风险，tag 更新一律按改写提示；祖先关系无法判断时（对象存在但不是 commit、Git 比对失败）同样按改写提示；远端对象在本地缺失时提交列表无法列出，按既有 fail-closed 规则拒绝。该标记不参与放行判断，`confirmed_non_fast_forward_update_exits_zero_without_pushing` 覆盖「确认后仍返回 0 且 CLI 不自行 push」。
- M3：总览 / 身份 / 仓库 / 策略 / 推送确认 / 日志 / 设置七个视图，侧边栏折叠写入 `localStorage`，`⌘,` / `Ctrl+,` 与原生菜单同步语言；身份页与策略页已是真实表单页（身份登记与编辑、启用/停用、全局默认、禁止名单、带接管身份的删除；紧急禁用、未添加仓库全局默认、禁止身份、逐仓库绑定与只读配置生效检测、分支规则、remote 快照刷新），不再是「规划中」占位。
- M4：`gitguard-audit` 定义推送确认事件、统一脱敏与 JSONL 存储（`audit.jsonl`，`0600`，保留 30 天 / 2000 条，读取只取尾部 8 MiB，坏行只计数）；CLI 在推送进程内写入，写入与清理失败只往 `stderr` 加一行、不改变退出码；桌面端审计页经 `get_audit_log` 只读，`build_diagnostics` / `export_diagnostics` 默认脱敏，导出目标已存在时拒绝覆盖。验证入口：`cargo test -p gitguard-audit`、`cargo test -p gitguard-desktop`、`pnpm test:frontend`。
- M5：提交身份登记（按归一化 `user.email` 匹配，与 SSH/HTTPS 认证身份严格区分）、remote 快照与 URL 变更失效、正式策略优先级（`evaluate_push`：紧急禁用 → 记录/输入不可信 → 显式禁止 → 高风险强制确认 → 分支规则 → 仓库开关 → 全局默认，冲突 `Deny > RequireConfirmation > Allow`，输出稳定原因码）；身份/策略真实页面替换占位。验证入口：`cargo test -p gitguard-policy`、`cargo test -p gitguard-config`、`cargo test -p gitguard-desktop`、`pnpm test:frontend`。
- M6：Hook 脚本写入版本标记行，`check_hook_health` 同时校验标记行、版本行与 CLI 调用行（版本缺失/落后→`Outdated`，保留标记但删改调用行→`Modified`）；重新安装就地升级旧脚本不重复备份，卸载前做内容级校验、只剩标记的脚本拒绝删除。验证入口：`cargo test -p gitguard-hook`、`pnpm test:frontend`。
- 补充（M6 后）：CLI 写往 `stderr` 的每一行提示（含错误摘要与审计失败告警）统一复用 `gitguard-audit::redact_field` 脱敏；验证入口：`cargo test -p gitguard-cli --lib`。
- 补充（身份管理 P0 细化）：登记去重键改为身份 id（同一邮箱可登记多条，策略匹配仍按归一化 `user.email`）；`IdentityConfig` 增加启用/停用状态与时间戳，`global.default_identity_id` 只作用于「继承模式」的仓库且绝不回写任何仓库；仓库绑定区分 `inherit` / `explicit`，目标被删除或停用时派生为「绑定失效」而不静默回落；删除前做引用检查，支持带接管身份的换绑；remote 快照区分 push URL 与 fetch URL（旧记录 `fetch_url` 为 `None` 只表示「当时没区分」）；`check_identity_config` 纯比较给出 `aligned` / `git_config_mismatch` / `unbound` / `binding_broken` / `indeterminate`，读不到时永远不给「正常」；`gitguard-git` 只读地取生效配置与来源层（环境变量只记是否设置，值不落输出）；桌面端新命令 `set_identity_status` / `set_default_identity` / `set_repo_binding` / `inspect_identity_config` 与稳定码 `identity_in_use`；身份与绑定变更写审计事件（同一 `audit.jsonl` 的另一种行形状）；CLI 在确认流程里展示 `[identity_config_mismatch]` / `[identity_config_unresolved]` 警告行。**只诊断不修复**：不写任何 Git 配置、不做网络探测、不参与策略求值与退出码。验证入口：`cargo test -p gitguard-config`、`cargo test -p gitguard-git`、`cargo test -p gitguard-audit`、`cargo test -p gitguard-cli --lib`、`cargo test -p gitguard-desktop`、`pnpm test:frontend`。
- M7（大部分完成）：`pushurl` 分离与 `insteadOf` URL rewrite 比较以解析后的真实 push 地址为准；直接 URL 推送对同步过快照的记录按「输入不可信」要求确认（仓库开关关闭也不跳过）；`core.hooksPath` 共享目录的 Hook 按 id 命中登记记录判定，保护开启即拒（削弱点已写入 SECURITY）；linked worktree 共用主仓库 Hook、按登记 id 命中原记录且拿不到确认即拒；detached HEAD 确认后重新校验失败退出码 3；浅克隆快进可确认、缺历史由桌面端预览拒绝（`Error` → CLI 退出码 6，与终端通道「列不出提交」一致）；多仓库并发在传输层隔离、崩溃断连退出码 7；仓库移动按 id 仍命中登记（既有单测）。同一 remote 多个 `pushurl` 已验证（其余地址按 `remote_invalid` 强制确认）；系统休眠回收改为墙钟截止时间并留真实休眠人工验收。验证入口：`cargo test -p gitguard-cli --test git_hook`、`cargo test -p gitguard-git`、`cargo test -p gitguard-desktop`。

## 3. 部分实现（有基础能力，但未达到验收）

| 能力                         | 现状                                                                                                | 缺口                                                                                       |
| ---------------------------- | --------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| 并发                         | IPC 每连接独立线程；两仓库并发隔离、崩溃断连（退出码 7）已由集成测试验证                            | 真实休眠 / 唤醒后的请求回收待人工验收（截止时间已改用墙钟）                                |
| Git 边界                     | `pushurl`（含多 pushurl）、URL rewrite、直接 URL、共享 `hooksPath`、worktree、detached HEAD、浅克隆已由集成测试验证 | 共享 `hooksPath` 开关关闭时的放行列为削弱点                                                |
| 平台                         | macOS / Linux                                                                                       | Windows IPC 与终端确认未实现                                                               |
| 认证配置管理（ID-003）       | 只做引用建模与展示边界：不复制凭据、不读 Keychain、不做任何网络探测                                 | 远程认证身份（SSH / Token / Helper）的配置登记、完整性检查与连接测试未实现                 |
| 身份切换与应用配置（ID-006） | **已完成**：预览差异 → 确认 → 只写仓库本地 `user.name` / `user.email` → 回读校验（不一致回滚）      | 不写 global / system / worktree 配置、不碰 remote 与凭据；环境变量覆盖仍只提醒                      |

## 4. 待办清单（按建议执行顺序）

| #   | 任务                                                                                                 | 验收要点                                                                                                                                                                                                                                    | 依赖  |
| --- | ---------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----- |
| 1   | M5 身份管理 **已完成**                                                                               | `user.name` / `user.email` 与 SSH / HTTPS 认证身份严格区分；只诊断不写 Git 配置                                                                                                                                                             | —     |
| 2   | M5 remote 管理与名称 / URL 变更后的失效处理                                                          | **已完成**：登记仓库时自动同步一次快照，此后可手动刷新；名称改动 / 地址改动 / 推送到未登记的 remote 均按 `remote_invalid` 要求确认。边界：从未同步过快照的旧记录不触发这一层，已列为 SECURITY 削弱点                                        | 1     |
| 3   | M5 正式策略配置与优先级 **已完成**                                                                  | 紧急禁用 → 记录丢失 → 显式禁止（身份/分支）→ 身份无法判断 → 高风险改写 / remote 失效 → 分支规则 → 仓库开关 → 全局默认；冲突按 `Deny > RequireConfirmation > Allow`，输出稳定原因码（码表见 `docs/ARCHITECTURE.md`「策略优先级链与原因码」） | 1, 2  |
| 4   | M6 Hook 版本标记与内容校验 **已完成**                                                               | 版本缺失 / 落后→`Outdated`；保留标记但删改 CLI 调用行→`Modified`；仍是结构校验（标记行 / 版本行 / 调用行），不是正文字节哈希                                                                                                                | —     |
| 5   | M6 升级 / 修复流程与卸载前内容级校验 **已完成**                                                     | 重新安装就地刷新脚本、不重复建备份；卸载前做内容级校验，只剩标记的脚本拒绝删除；GitGuard 不主动重写脚本，需重新添加仓库才会刷新版本                                                                                                        | 4     |
| 6   | M7 Git 边界 **已完成**                                                                               | 无法安全判断时拒绝，远端 ref 未变化；多 pushurl 时快照只覆盖第一个地址，其余地址强制确认                                                                                                                                                    | —     |
| 7   | M7 异常时序：并发隔离、崩溃断连 **已完成**；休眠 / 重启后的请求回收待验证                            | 异常时序下请求可回收或拒绝，不误放行                                                                                                                                                                                                        | 6     |
| 8   | M8 Windows 命名管道、Hook 入口、三平台独立验收、签名公证与打包                                       | 每个平台有独立验收记录，未覆盖项列为限制                                                                                                                                                                                                    | 7     |
| 9   | M9 版本元数据、SHA-256、已知问题与发布清单（安装 / 升级 / 卸载与 Hook 恢复说明已完成）                | 干净环境按文档完成安装与核心流程，失败路径仍不放行                                                                                                                                                   | 8     |
| 10  | 范围待定：SQLite 与数据模型、系统凭据库、一次性批准之外的授权模型                                    | 先定义迁移、失败与备份语义，再评估是否引入                                                                                                                                                                                                  | —     |
| 11  | 身份差异的修复动作（ID-006）**已完成**                                                             | 预览显示仓库、目标层 `local`、改前/改后值与环境变量提醒；只写仓库本地 `user.name` / `user.email`；写入失败回滚，回读不一致按失败处理并回滚；不参与也不削弱放行判断                                                                        | 1     |
| 12  | 远程认证身份的引用登记与连接测试（ID-003）                                                           | 先裁定凭据边界（只记引用路径 / 权限检查 / helper 来源，还是引入系统凭据库），再评估 `ssh -T` / `git ls-remote` 类探测能否突破「无网络与无凭据处理」                                                                                         | 10    |
| 13  | 推送确认界面的身份区（提交者预览 + 绑定状态提醒）                                                    | 只展示与提醒：不新增 `evaluate_push` 输入、不改退出码，绝不因身份诊断而绕过或自动授予二次确认                                                                                                                                               | 11    |
| 14  | `Disabled` 身份是否参与策略匹配（当前仍按归一化 email 命中 `Known`）                                 | 单测已固化现状；要改语义需先裁定「停用 = 不参与匹配」还是「停用仅作展示/绑定约束」，并同步原因码与界面文案                                                                                                                                  | 1     |
| 15  | Windows 支持后的生效配置读取验收                                                                     | 来源层判定（local / global / system / worktree）与环境变量覆盖在三个平台给出一致结论                                                                                                                                                        | 8, 11 |

> 待办从 #7 的残余项（系统休眠后请求回收）、#6 的残余（同一 remote 多个 pushurl）与 #8（M8）开始；#1–#5（M5 身份/remote/策略、M6 Hook 版本与完整性）与 #6/#7 的已测部分已完成，保留于此便于追溯依赖关系。#3 依赖身份与 remote 的稳定标识，不能先做规则再加标识。#11–#15 是身份管理 P0 细化后的 P1 项（只按主题登记，编号只在设计文档明确出现过的 ID-003 / ID-006 上引用）；其中 #11 会改变「写 Git 配置」这一安全边界，开工前需先更新 SECURITY 的保证条目。

## 5. 维护约定

- 每完成一项：在路线图对应里程碑把条目改成 `[x]`，并从本文件「待办」移出，补一句实际落地的边界（例如「仅展示，不参与判断」）。
- 新增待办必须能从路线图的「未实现」或验收标准找到出处，避免本文件变成第二份范围声明。
- 不得把未实现能力写成本文件里的「已完成」，也不得用「原型能跑通」推断安全能力。
