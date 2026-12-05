# GitGuard 优化与缺陷执行清单

> 生成时间：2026-12-05。基线 commit：`27c3981`。
> 基线状态：`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test --workspace`、`pnpm lint`、`pnpm type-check`、`pnpm test:frontend`（89 用例）**全部通过**。本清单不含"编译/测试红"类问题，全部为逻辑级 bug 与优化项。

## 0. 执行约定（所有条目共同遵守）

1. **最小原子**：每条清单项独立可实施、独立可验证；一个提交只处理一个清单项（Conventional Commits，`type(scope): 描述`）。
2. **范围边界**：每项给出"可改文件"与"不得触碰"。超出边界的发现另立新项，不夹带。
3. **验证闭环**：每项给出最小验证命令；行为变更必须带测试；拒绝路径必须同时断言远端 ref 未变化。
4. **安全红线**：任何修复不得削弱 `docs/SECURITY.md` 声明的边界；改动安全边界（如 UNF 中"写 Git 配置"类）必须先改文档再改代码。
5. **完成前统一自检**：`pnpm lint && pnpm type-check && pnpm test:frontend && pnpm build`、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace`。
6. **禁止项**：不用 `#[allow]` / `eslint-disable` / `@ts-ignore` 压诊断；不为统一格式重排无关文件；文档不得声称未实现的能力。
7. 条目 ID 在后续执行记录、提交信息与测试中引用，保持稳定。

## 1. 依赖与执行顺序总览

```text
BUG-01（链式脚本 stdin）      独立，最优先（高，静默破坏用户既有 Hook）
BUG-02（确认弹窗 URL 脱敏）    独立（安全红线）
BUG-03（确认界面元数据过滤）   独立（安全红线）
BUG-04（Hook 校验子串伪造）   ──┐
BUG-05（install 归属判断）     ←┘ BUG-05 依赖 BUG-04 先完成
BUG-06（孤儿备份死锁）        独立，建议与 BUG-04/05 同一批复（同文件）
DOC-01（退出码 1/3 文档修正）  依赖 BUG-14（stdin UTF-8 退出码裁定）的结论
OPT-01（src-tauri 拆分）      建议在 BUG-02/03/08/09 落定后执行，减少冲突
UNF 全部                       多数依赖 M8 或设计裁定，见 §5 依赖列
```

---

## 2. Bug 修复清单

### P0 高严重度

---

#### BUG-01 链式脚本吞掉备份 Hook 的 stdin

- **严重度**：高（用户原有 pre-push Hook 静默收到 EOF，按标准契约读 stdin 的用户 Hook 失效）
- **位置**：`crates/gitguard-hook/src/lib.rs:270-284`（`build_script` 链式分支）
- **问题**：生成的链式脚本先跑 `'{binary}' hook pre-push …`，CLI 侧 `read_to_string`（`crates/gitguard-cli/src/lib.rs:174-176`）把 Hook stdin 读完，随后 `exec '{backup}' "$@"` 继承的是已耗尽的 stdin。已实证：备份 Hook `cat` 到 0 字节。现有测试 `existing_user_hook_is_backed_up_and_chained`（:589-618）的哨兵 Hook 不读 stdin，恰好漏掉。
- **最小修复**：`build_script` 先保存 stdin 再分发：`input=$(cat)`；`printf '%s\n' "$input" | '{binary}' … || exit $?`；`printf '%s\n' "$input" | exec '{backup}' "$@"`（ref 行是纯 ASCII，无 NUL 风险）。
- **范围边界**：可改 `crates/gitguard-hook/src/lib.rs`（`build_script` + 其测试）。不得改动 CLI stdin 读取逻辑、不得改脚本版本标记格式。
- **验证**：把链式测试的哨兵改成 `cat > marker`，断言备份 Hook 收到的字节与 Git 传入的 ref 行完全一致；`cargo test -p gitguard-hook`。

---

#### BUG-02 桌面确认弹窗的 `remote_url` 未脱敏

- **严重度**：高（`git push https://user:token@host/repo.git` 会把凭据明文显示在确认弹窗，违反"展示前必须脱敏含凭据 URL"红线）
- **位置**：`apps/desktop/src-tauri/src/lib.rs:1478`（`build_view`）→ `apps/desktop/src/components/PushConfirmation.vue:86` 渲染
- **问题**：CLI 发送原始 URL，`build_view` 原样拷进 `PushConfirmationView`。同一 URL 在终端通道（`terminal.rs:302` `redact_url`）与审计落盘（`event.rs:149`）都脱敏，唯独桌面确认通道漏了。
- **最小修复**：`build_view` 中改为 `remote_url: gitguard_audit::redact_url(&request.remote_url)`（该字段仅展示，不参与判定；`redact_url` 已含控制字符过滤）。
- **范围边界**：可改 `src-tauri/src/lib.rs` 的 `build_view` 与其测试、`apps/desktop/src/api.test.ts` 补断言。不得改策略层、不得改 IPC 传输的原始 URL（审计与判定的输入保持原样）。
- **验证**：新增「带凭据 URL 的确认视图不含 userinfo」用例；`cargo test --workspace` + `pnpm test:frontend`。

---

### P1 中严重度

---

#### BUG-03 桌面确认界面的提交元数据与 remote 名未过滤控制字符/bidi

- **严重度**：中（含 bidi override 的提交标题可在安全决策界面视觉伪造内容，而用户正是基于这些内容手输 yes）
- **位置**：`apps/desktop/src-tauri/src/lib.rs:1443-1483`（`build_view`）→ `apps/desktop/src/components/CommitList.vue:40-45`
- **问题**：`subject`/`author` 来自 `git log`（`gitguard-git:687-698`，无过滤），`remote_name` 来自 Hook argv，原样进 view。终端通道渲染前统一 `sanitize_text`（`terminal.rs:62`），桌面端无等价物（Vue 转义只防 HTML 注入，不防 bidi）。
- **最小修复**：`build_view` 组装时对 `remote_name`、每条 commit 的 `subject`/`author` 过 `gitguard_audit::sanitize_text`。
- **范围边界**：可改 `src-tauri/src/lib.rs`（`build_view` + 测试）。不得改 `gitguard-git`（保持只读原始数据）、不得改前端组件（不过双重处理）。
- **验证**：构造含 `\u{202E}`/ANSI 的提交，断言 view 输出已滤除；`cargo test --workspace` + `pnpm test:frontend`。

---

#### BUG-04 Hook 健康检查的子串匹配可被注释行伪造

- **严重度**：中（`# hook pre-push --repository-id x` 加标记行与伪造版本行即被判 `Healthy`，篡改检测被绕过；卸载校验同受影响）
- **位置**：`crates/gitguard-hook/src/lib.rs:245-258`（`is_verifiable_gitguard_hook` / `gitguard_hook_version`）
- **问题**：`line.contains("hook pre-push") && line.contains("--repository-id")` 对注释行同样成立；版本行取首个匹配且无上界，可被前置伪造行覆盖。
- **最小修复**：校验行排除 `#` 开头注释，并匹配调用结构（行首可为 `exec`，随后是引号路径 + ` hook pre-push ` + `--repository-id`）；版本行同样只在非注释行取。
- **范围边界**：可改 `crates/gitguard-hook/src/lib.rs`（两个函数 + 测试）。不得改脚本生成格式（避免既有安装被判 Outdated 之外的意外状态）。
- **验证**：新增测试——标记行 + 注释伪造调用行 + 伪造高版本行的脚本必须判 `Modified`；`cargo test -p gitguard-hook`。

---

#### BUG-05 install 的归属判断只看标记行，可无备份覆盖用户 Hook

- **严重度**：中（形式上违反"不得覆盖未备份的用户 Hook"红线：用户脚本恰好含 `HOOK_MARKER` 整行时被当成己有直接重写）
- **位置**：`crates/gitguard-hook/src/lib.rs:98-106`
- **依赖**：**必须先完成 BUG-04**（依赖加严后的 `is_verifiable_gitguard_hook`）。
- **最小修复**：install 归属分支改用 `is_verifiable_gitguard_hook`（标记 + 调用行同时具备才视为己有）。
- **范围边界**：可改 `crates/gitguard-hook/src/lib.rs`（install 归属分支 + 测试）。
- **验证**：含标记行但无 CLI 调用行的外来脚本应被备份而非覆盖；`cargo test -p gitguard-hook`。

---

#### BUG-06 备份建立后的失败留下孤儿备份，install/uninstall 双向死锁

- **严重度**：中（install 失败 → 备份已存在 → 再 install 报"外部修改"误导信息、uninstall 拒绝，用户只能手工删文件）
- **位置**：`crates/gitguard-hook/src/lib.rs:107-133`（install）+ `:143-179`（uninstall）
- **问题**：`fs::copy` 备份 → `set_executable` → `build_script`（可失败）→ `write_hook`（可失败）。任一失败留下"用户 Hook 原样 + 备份已存在"；健康检查还把它误报为 `Modified`（:211）。
- **最小修复**：记录"本次调用是否新建了备份"，后续步骤失败时删除自建备份（或先生成全部内容到临时文件，最后一次性 rename）。
- **范围边界**：可改 `crates/gitguard-hook/src/lib.rs`（install + 测试）。不得改卸载校验逻辑。
- **验证**：构造失败路径（如 hooks 路径含 `\n` 使 `shell_quote` 失败），断言失败后 install 可重试成功且不重复建备份；`cargo test -p gitguard-hook`。

---

#### BUG-07 桌面端确认截止时间在 `build_view` 之后才开始计时

- **严重度**：中（预览构建超过 250ms 余量时，出现"界面显示已确认、实际推送已被 Hook 拒绝"的谎报成功——`lib.rs:93-97` 注释明确要避免的场景）
- **位置**：`apps/desktop/src-tauri/src/lib.rs:1488-1525`（`handle_push_request`）
- **问题**：先跑 `build_view`（逐 ref 起 git 子进程，耗时不设限），到 :1510 才 `Instant::now() + budget`；而 CLI 侧写 socket 前已起算读超时。`CONFIRMATION_DEADLINE_MARGIN`（250ms）覆盖不了 build_view 耗时。
- **最小修复**：在 `handle_push_request` 入口记录起始 `Instant`，deadline 以入口时刻计算；view 的 `timeout_seconds`/`received_at` 相应扣减已耗时。
- **范围边界**：可改 `src-tauri/src/lib.rs`（`handle_push_request` + 测试）。不得改 CLI 侧超时、不得改 `gitguard-ipc`。
- **验证**：构造 build_view 耗时超 timeout 的请求（多 ref + 慢仓库桩），断言确认返回 `NoPendingRequest`，且 IPC 线程不在 CLI 读超时后写出 `Confirmed`；`cargo test -p gitguard-desktop`。

---

#### BUG-08 `confirm_push` 只收 `request_id`，"手输 yes"在 Rust 侧无等价校验

- **严重度**：中（webview 内任意 JS 即可静默确认推送；终端通道的 yes 校验在 Rust，两个通道强度不一致；违反"放行决定只能来自 Rust"）
- **位置**：`apps/desktop/src-tauri/src/lib.rs:1599-1620`；前端调用点 `apps/desktop/src/App.vue:299`、`apps/desktop/src/api.ts:755-757`
- **最小修复**：`confirm_push` 增加 `confirmation_text: String` 参数，Rust 校验 trim 后等于 `yes`，不匹配返回 `request_invalid`；前端把用户输入透传。
- **范围边界**：可改 `src-tauri/src/lib.rs`（confirm_push）、`apps/desktop/src/api.ts`、`App.vue`（handleConfirm 透传文本）、对应测试。不得放松前端既有的精确 `yes` 校验（双层保留）。
- **验证**：不带文本 / `y` / `YES` 均返回错误码；带 `yes` 且 ref 未变才成功；`cargo test -p gitguard-desktop` + `pnpm test:frontend`。

---

#### BUG-09 `persist()` 的"配置损坏禁写"被错配为领域错误码

- **严重度**：中（配置文件损坏时用户与诊断拿到误导性稳定码，前端按码出错误文案、`last_error_code` 记错码）
- **位置**：`apps/desktop/src-tauri/src/lib.rs:611-618` + 各命令映射（:1737/:1754/:1786/:1872/:1919/:1937）
- **问题**：`persist()` 在 load_error 时返回 `InvalidInput`，命令层一律映射成业务码（`repository_not_found`/`invalid_timeout`/`identity_not_found`/`branch_rule_invalid`/`hook_install_failed`）。对照：`save_identity` 等走 `persist_command`（:911-920）正确返回 `configuration_write_failed`。
- **最小修复**：AppState 内所有 persist 调用统一经 `persist_command` 转成 CommandError；命令层只映射业务校验错误。
- **范围边界**：可改 `src-tauri/src/lib.rs`。不得改 `gitguard-config` 的错误类型、不得新增前端文案 key（`configuration_write_failed` 已有文案）。
- **验证**：写入损坏 config 后逐条调上述六个命令，断言均返回 `configuration_write_failed`；`cargo test -p gitguard-desktop`。

---

#### BUG-10 glob 分支模式匹配存在指数级回溯

- **严重度**：中（模式 `*a`×14（29 字节，远低于 200 字节上限）对 40 字符文本超过 3 分钟未返回；手工编辑或桌面端写入的畸形规则可让 pre-push Hook 挂死。fail-closed 方向的可用性问题，非放行绕过）
- **位置**：`crates/gitguard-policy/src/lib.rs:346-367`（`glob_matches`）；校验侧 `validate_branch_pattern`（:324-339）只限字节数不限通配符数量
- **最小修复**：`glob_matches` 改带备忘的 DP（O(模式×文本)）或迭代双指针；**或**在 `validate_branch_pattern` 增加通配符数量上限（config 侧副本 `crates/gitguard-config/src/lib.rs:779-794` 需同步）。
- **范围边界**：可改 `gitguard-policy`（+ 必要时 `gitguard-config` 的校验副本）。不得改既有合法模式的匹配语义（现有测试全绿为准）。
- **验证**：新增测试——`*a`×30 对 200 字符文本在 100ms 内返回；`cargo test -p gitguard-policy`。

---

#### BUG-11 集成测试 CLI 进程缺 Git 配置隔离变量

- **严重度**：中（违反 AGENTS.md §7 测试隔离硬约束；`/etc/gitconfig` 与环境 `GIT_CONFIG_*` 可渗入 CLI 派生的 git 进程，`url.*.insteadOf` 可能改写 push URL 进而改变策略结论，造成环境依赖的测试行为）
- **位置**：`crates/gitguard-cli/tests/git_hook.rs:354-379`（`run_cli`）、`:1295-1320`（`run_cli_in`）、`:1351-1375`、`:1418-1440`（两处内联 spawn）
- **问题**：`push_with_env`（:337-351）正确设置了隔离变量，但直接 spawn CLI 的路径只设了 `HOME`/`XDG_CONFIG_HOME`。
- **最小修复**：上述四处统一补 `.env("GIT_CONFIG_GLOBAL", "/dev/null")`、`.env("GIT_CONFIG_SYSTEM", "/dev/null")`、`.env("GIT_TERMINAL_PROMPT", "0")`。
- **范围边界**：仅测试文件。
- **验证**：`GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=url.x.insteadOf GIT_CONFIG_VALUE_0=y cargo test -p gitguard-cli --test git_hook` 前后结果一致。

---

#### BUG-12 确认/取消失败时错误提示被立即抹掉

- **严重度**：中（用户看不到失败原因——fail-closed 发生了但界面无反馈）
- **位置**：`apps/desktop/src/App.vue:310-326`（handleCancel）、`:290-308`（handleConfirm）、`:202-209`（applyPending）
- **问题**：`catch` 里 `setError(reason)` 后 `finally` 把 `pending.value = null`；若后端请求仍 pending（取消失败的典型场景），紧随的轮询 `applyPending` 复活同一请求走入 `clearError()`，错误文案在同一 tick 消失。
- **最小修复**：仅命令成功时清 `pending`；或 `applyPending` 复活请求且当前有 errorCode 时不 clearError。
- **范围边界**：可改 `apps/desktop/src/App.vue` + `App.test.ts`。不得改 api.ts 形状校验。
- **验证**：新增「cancel_push 拒绝且请求仍 pending 时错误提示保留」用例；`pnpm test:frontend`。

---

### P2 低严重度

---

#### BUG-13 诊断摘要中 `repository_id`/`request_id` 恒渲染为 `unknown`

- **位置**：`crates/gitguard-audit/src/diagnostics.rs:100,103`
- **问题**：这两个字段走 `sanitize_code`（字母表 `[a-z0-9_]` 不含 `-`），而值是 UUID——诊断摘要里永久失效（已实证）。属过度脱敏，无泄漏风险。
- **最小修复**：这两个字段改用 `redact_field`；`config_error` 等错误码字段保留 `sanitize_code`。
- **范围边界**：`crates/gitguard-audit/src/diagnostics.rs` + 测试。
- **验证**：含 UUID 的事件渲染后断言 `text.contains("repository_id=<uuid>")`；`cargo test -p gitguard-audit`。

---

#### BUG-14 非法 UTF-8 stdin 归为 `Io`→退出码 5，与文档"非法 Hook stdin→3"语义不齐

- **位置**：`crates/gitguard-cli/src/lib.rs:174-176`（`read_to_string` 的 `InvalidData`）
- **裁定项**：二选一——(a) 按 `error.kind() == InvalidData` 归 `InvalidInput`（退出码 3）；(b) 在 README/ARCHITECTURE 码表明确"非 UTF-8 stdin 属 5"。行为已被测试 :1041-1044 固化，改动需同步。
- **范围边界**：`crates/gitguard-cli/src/lib.rs`（映射或注释）+ 对应测试 + 文档（若选 b）。
- **验证**：调整 `read_errors_and_invalid_utf8_do_not_allow` 断言；**本项结论落地后再执行 DOC-01**。

---

#### BUG-15 配置原子写的临时文件名固定，并发写者可撕裂配置

- **位置**：`crates/gitguard-config/src/lib.rs:29,984-998`（`save_config_to` 固定 `.config.json.tmp`）
- **问题**：两个并发写者（如两个桌面端实例）同开一个 inode 交错写入，可能产生撕裂 JSON 并 rename 生效，之后 load 报错、所有 push 卡死（fail-closed 但难恢复）；崩溃残留 `.tmp` 永不清理。
- **最小修复**：临时文件名加进程 id（`gitguard-audit` 的 `write_atomic_private` 已有此做法，`store.rs:321`）；load 或启动时清理残留 `.tmp`。
- **范围边界**：`crates/gitguard-config/src/lib.rs` + 测试。
- **验证**：两线程并发 `save_config_to` 同一路径 100 次，断言每次 load 成功且内容等于其中之一；`cargo test -p gitguard-config`。

---

#### BUG-16 `read_bounded` 的 stat→read 窗口可超限读取

- **位置**：`crates/gitguard-audit/src/store.rs:268-298`
- **问题**：先 `metadata().len()` 再 `read_to_end`，窗口期内文件被写大时实际读取量可超 `MAX_READ_BYTES`（8MiB）。
- **最小修复**：seek 后改用 `file.take(max_bytes).read_to_end(...)`。
- **范围边界**：`crates/gitguard-audit/src/store.rs` + 测试。
- **验证**：断言 `bytes.len() <= max_bytes`；`cargo test -p gitguard-audit`。

---

#### BUG-17 审计 retention 与 append 并发丢行

- **位置**：`crates/gitguard-audit/src/store.rs:60-93,144-190`
- **问题**：`enforce_retention_at` 的"读全量→临时文件→rename"与 `append_line` 无锁并发：两个终端同时 push 时，retention 读取后、rename 前另一进程 append 的行随旧 inode 丢失。审计非信任边界（SECURITY 已声明），定低。
- **最小修复**：二选一——(a) append 与 retention 在同一文件锁下进行；(b) retention 改低频、容忍丢失并在文档写明并发语义。
- **范围边界**：`crates/gitguard-audit/src/store.rs` +（选 b 时）`docs/SECURITY.md`。
- **验证**：线程 A 循环 append、线程 B 循环 retention，断言最终行数 ≥ append 成功数 − 清理删除数（选 a）；`cargo test -p gitguard-audit`。

---

#### BUG-18 IPC socket 目录权限与生命周期三问题

- **位置**：`crates/gitguard-ipc/src/lib.rs:124-143,227-234,252-268`
- **问题**：(a) 注释声称"0600 使同机其他用户无法连接"只在 Linux 成立——macOS/BSD 不强制 socket 文件权限，伪造请求可让桌面端弹钓鱼确认框（影响限于弹窗骚扰，不能劫持响应）；(b) `bind` 到 `set_permissions` 之间有窗口；(c) `start`/`stop` 无条件 `remove_file` 旧 socket，可能误删第二个运行中实例的 socket。
- **最小修复**：socket 放入权限 0700 的专用子目录（`DirBuilderExt::mode`）；启动删旧文件前先 `UnixStream::connect` 探测活性。
- **范围边界**：`crates/gitguard-ipc/src/lib.rs` + 测试；socket 路径变化需同步 `src-tauri` 与 CLI 的路径计算（若路径构造函数在本 crate 内导出则无外部改动）。同步在 `docs/SECURITY.md` 修正 0600 的表述。
- **验证**：测试两个 `IpcServer` 先后 start 同一路径，断言后启动者明确报错或不受影响；`cargo test -p gitguard-ipc`。

---

#### BUG-19 IPC 客户端 `connect` 无超时，注释与实现不符

- **位置**：`crates/gitguard-ipc/src/lib.rs:271-284`
- **问题**：注释声称"连接与写入各有独立超时"，但 `UnixStream::connect` 无超时；对端 backlog 满时 connect 可无限阻塞，Hook 永不返回（现实可达性低）。
- **最小修复**：二选一——(a) 非阻塞 connect + poll 实现带超时连接；(b) 改注释如实说明。
- **范围边界**：`crates/gitguard-ipc/src/lib.rs` + 测试/注释。
- **验证**：（选 a）bind 后塞满 backlog，断言 `send_confirmation_request` 限时返回 `IpcError`；（选 b）核对注释一致。

---

#### BUG-20 `is_zero_oid` 对任意非空全零串返回 true

- **位置**：`crates/gitguard-core/src/lib.rs:76-78` 与 `crates/gitguard-git/src/lib.rs:667-670`（两处副本）
- **问题**：`"0"`、`"00"` 也判 true。当前不可达（CLI `parse_ref_update` 已用 40/64 hex 拦截），但属纵深防御缺口，与函数注释意图不自洽。
- **最小修复**：两处增加 `matches!(oid.len(), 40 | 64)`。
- **范围边界**：两个 crate 的函数 + 单测。
- **验证**：`!is_zero_oid("0")`、`is_zero_oid(&"0".repeat(40))`；`cargo test -p gitguard-core -p gitguard-git`。

---

#### BUG-21 `log_push_args` 把未校验的原始 OID 拼进错误信息

- **位置**：`crates/gitguard-git/src/lib.rs:124-126,139-141`
- **问题**：`InvalidInput` 回显 Hook stdin 来的原始 OID（可含控制字符）。当前 CLI stderr 出口统一 `redact_field` 故无实际泄漏，但 crate 级不变量被外包给调用方；同族 `is_ancestor`（:554-558）就不回显，风格不一。
- **最小修复**：错误信息只写长度/形状（参照 config 的 `<N bytes>` 做法）。
- **范围边界**：`crates/gitguard-git/src/lib.rs` + 单测。
- **验证**：传入含 `\x1b` 的 OID，断言错误文本不含原始字符；`cargo test -p gitguard-git`。

---

#### BUG-22 `validate_repository_id` 与 CLI 的 UUID 校验不对称

- **位置**：`crates/gitguard-hook/src/lib.rs:290-304` vs `crates/gitguard-cli/src/lib.rs:811`
- **问题**：`----`（纯连字符，≤36）能通过安装侧校验写进脚本，但 CLI 侧 `Uuid::parse_str` 拒绝——"安装成功、每次推送恒以退出码 3 失败"。fail-closed 但体验混乱。
- **最小修复**：安装侧同样用 `Uuid::parse_str` 校验。
- **范围边界**：`crates/gitguard-hook/src/lib.rs`（+ 可能需引入 `uuid` 依赖，走 `[workspace.dependencies]`）+ 测试。
- **验证**：合法字符集但非 UUID 的 id 安装报 `InvalidInput`；`cargo test -p gitguard-hook`。

---

#### BUG-23 Hook 备份/还原把用户 Hook 权限统一改写为 0755

- **位置**：`crates/gitguard-hook/src/lib.rs:121-124` + `:367-375`
- **问题**：`fs::copy` 保留权限位，但 `set_executable` 强制 0o755；卸载还原后用户原 0700 的 Hook 变 0755，属静默放宽。
- **最小修复**：备份前记录原权限位，还原前恢复（`fs::metadata` + `set_permissions`）。
- **范围边界**：`crates/gitguard-hook/src/lib.rs` + 测试。
- **验证**：安装 0700 的外来 Hook，卸载后断言权限仍为 0700；`cargo test -p gitguard-hook`。

---

#### BUG-24 `resolve_cli_binary` 不校验可执行位

- **位置**：`apps/desktop/src-tauri/src/lib.rs:1563-1588`
- **问题**：`GITGUARD_CLI_PATH` 或 exe 同目录的 `gitguard` 若是普通文本文件也通过校验并写进 Hook 脚本，推送时 Hook 执行失败→拒绝（fail-closed），但健康检查只校验脚本结构，用户难以定位。
- **最小修复**：Unix 上附加 `PermissionsExt::mode() & 0o111 != 0` 校验。
- **范围边界**：`src-tauri/src/lib.rs` + 测试。
- **验证**：指向不可执行文件时 `add_repository` 返回 `cli_binary_not_found`；`cargo test -p gitguard-desktop`。

---

#### BUG-25 前端规范违例一批（模板/样式层）

逐条独立可修，统一验证 `pnpm lint && pnpm type-check && pnpm test:frontend`：

| 子项 | 位置 | 问题 | 最小修复 |
|---|---|---|---|
| 25a | `apps/desktop/src/views/PoliciesView.vue:445,453` | 全角冒号「：」硬编码在模板，en-US 下渲染夹杂全角符号 | 分隔符合并进文案 key，双语同步 |
| 25b | `apps/desktop/src/views/PoliciesView.vue:405-410` | `binding_broken` 时展示"绑定状态未知"，与同行 StatusTag"绑定失效"自相矛盾 | 换用描述绑定失效的文案 key，同步 `App.test.ts:539` 断言 |
| 25c | `DashboardView.vue:362`、`AppSidebar.vue:80`、`StatCard.vue:61`、`PushActivityGraph.vue:308/326-359` | 圆角魔法值 `rounded-[0.875rem]`/`rounded-[0.625rem]`/`rounded-[2px]` | 替换为 `rounded-card` 等令牌；确需新档先加 `@theme` |
| 25d | `apps/desktop/src/components/AppSidebar.vue:219` | scoped 样式写死 `rgb(59 92 204 / 0.07)` 品牌色 | 改 `color-mix(in srgb, var(--color-brand-600) 7%, transparent)` 或新增令牌 |
| 25e | `DashboardView.vue:373/397/408`、`StatCard.vue:66`、`EmptyPanel.vue:21` | `text-base`/`text-lg`/`text-xl` 不在规定字号档位 | 归并到 text-meta/caption/micro/title 或 Tailwind xs/sm/2xl |
| 25f | `apps/desktop/src/views/AuditView.vue:448` | 失败身份事件裸回显原始 `resultCode` 字符串（审计文件可被改写），与 statusCodes.ts:390"未知码不回显原始字符串"约定不一致 | 删掉裸值行，只保留 StatusTag 映射文案 |

- **范围边界**：仅上述文件；文案改动必须双语同步且 `en-US` 保持 `satisfies MessageSchema`。
- **验证**：`pnpm lint && pnpm type-check && pnpm test:frontend` + 切换 en-US 目检（25a/25b）。

---

#### BUG-26 同类"列不出提交"故障在两条确认通道的退出码不一致

- **位置**：`crates/gitguard-cli/src/lib.rs:320-349`（终端通道预览失败 → `Internal` → 6）vs `:528-539`（桌面通道响应 `Error` → 1）
- **裁定项**：统一归一类稳定映射，并在 ARCHITECTURE 错误边界表登记。
- **范围边界**：`crates/gitguard-cli/src/lib.rs` + 测试 + `docs/ARCHITECTURE.md`。
- **验证**：两条通道各造一次 `git log` 失败，断言退出码与文档码表一致。

---

## 3. 优化项清单

### OPT-A 可维护性（中优先级）

---

#### OPT-01 `src-tauri/src/lib.rs`（3188 行）按职责最小拆分

- **拆分方案**（纯移动、不改行为）：
  - `views.rs`：全部 `*View` 结构与 `from_config`/`from_event`/`*_code` 转换（≈121-336、398-570）
  - `state.rs`：`AppState`/`Configuration`/`PendingPush` 与业务方法
  - `ipc.rs`：`IpcHandler` 实现 + `confirmation_wait_budget`（≈1486-1556）
  - `commands.rs`：`#[tauri::command]` 包装与错误码映射（≈1590-1943）
  - `lib.rs` 只留常量、`run()`、`warn_line`、模块声明
- **时机**：在 BUG-02/03/07/08/09 落定后执行，减少冲突。
- **范围边界**：仅 `apps/desktop/src-tauri/src/`。diff 应仅为代码移动。
- **验证**：`cargo test --workspace` 与 `cargo clippy -D warnings` 全绿。

---

#### OPT-02 `tauri.conf.json` 补 CSP 纵深防御

- **位置**：`apps/desktop/src-tauri/tauri.conf.json:21-23`（`"csp": null`）
- **理由**：确认弹窗渲染攻击者可影响的 git 数据（见 BUG-03），叠加 BUG-08 前确认无 Rust 侧文本校验，CSP 是关键缓解层。
- **最小修复**：生产构建设 `default-src 'self'`（按 Vue/Tailwind/Element Plus 实际需求补 `style-src`）。
- **验证**：`pnpm tauri build` 后 DevTools 无 CSP 违规、界面资源加载正常。
- **依赖**：建议在 BUG-08 之后（双层防御齐备）。

---

#### OPT-03 禁止身份清单变更补审计事件

- **位置**：`apps/desktop/src-tauri/src/lib.rs:1129-1145`（`set_identity_denied` persist 后不写审计）+ `crates/gitguard-audit/src/event.rs:204-221`（`IdentityAuditAction` 无对应动作）
- **理由**：禁止清单直接改变放行判定（策略链"显式禁止身份"层），变更无痕迹与身份/绑定审计的设计目的不一致。
- **最小修复**：audit crate 增加 `IdentityDenied`/`IdentityUndenied` 动作（含 reason 码与文案映射），桌面端 persist 成功后按现有 `record_identity_event` 约定写入（失败只 stderr）。
- **范围边界**：`gitguard-audit`（事件模型 + reason 码表）、`src-tauri/lib.rs`、前端 `statusCodes.ts` 码表与 i18n 文案（双语）。reason 码是稳定契约，需同步 `docs/ARCHITECTURE.md` 码表。
- **验证**：deny/undeny 后 audit.jsonl 出现对应行且读取端可解析；`cargo test -p gitguard-audit -p gitguard-desktop` + `pnpm test:frontend`。

---

#### OPT-04 同步 Tauri 命令在 UI 线程起 git 子进程

- **位置**：`src-tauri/src/lib.rs`：`add_repository`（:1717-1741）、`inspect_identity_config`、`sync_remotes`、`get_settings`（逐仓库 `check_hook_health`）
- **问题**：同步 command 在慢仓库/慢盘冻结 UI；`confirm_push` 已用 `spawn_blocking`（:1606），标准不一致。
- **最小修复**：上述命令改 `async` + `spawn_blocking`。
- **验证**：大仓库下调 `add_repository`，UI 可交互；现有测试保持绿。

---

#### OPT-05 `add_repository` 持配置锁跨子进程调用

- **位置**：`src-tauri/src/lib.rs:814-871`（取锁后 `install_hook` 文件 I/O 与 `list_remotes` git 子进程都在持锁区间）
- **问题**：期间 `handle_push_request` 的 `timeout_seconds()`（:1334）被阻塞，吞噬 CLI 等待预算（方向 fail-closed）。`inspect_identity_config`（:1218-1219）已特意"先拷数据再放锁"，此处不一致。
- **最小修复**：取锁前完成路径解析与查重，git 调用只持有必要数据，落盘时再取锁。
- **验证**：并发跑 `add_repository` 与 IPC 请求，确认等待不互相阻塞。

---

#### OPT-06 `run_git` 环境净化

- **位置**：`crates/gitguard-git/src/lib.rs:706-713`
- **问题**：完整继承调用方环境：`GIT_DIR`/`GIT_WORK_TREE` 可把仓库解析定向到别处，`GIT_CONFIG_PARAMETERS`/`GIT_CONFIG_COUNT` 可注入配置（Hook 场景 Git 自设这些变量故无害；桌面端对任意仓库路径调用时属硬化缺口）。
- **最小修复**：`env_remove` 一组 Git 定向变量。
- **验证**：测试设 `GIT_DIR` 指向诱饵仓库，断言解析结果仍是 `repo_path` 的仓库；`cargo test -p gitguard-git`。

---

### OPT-B 健壮性与一致性（低优先级）

| ID | 位置 | 事项 | 最小修复 | 验证 |
|---|---|---|---|---|
| OPT-07 | `crates/gitguard-policy/src/lib.rs:251-256` | 高风险层 `matches!(rewrite, Rewrites \| Unknown)` 非穷尽，未来加变体静默落入不强制确认分支（fail-open 方向） | 改穷尽 `match`，让新变体编译报错 | clippy + 现有测试 |
| OPT-08 | `crates/gitguard-config/src/lib.rs:930-961` | `load_config_from` 加载时不做写入侧的形状校验，手工编辑的非法配置直达策略层（与 BUG-10 叠加） | 加载时整体校验并如实报错 | 手写含非法模式的 config，断言 load 报错 |
| OPT-09 | `crates/gitguard-policy/src/lib.rs:361` | glob 的 `?` 按字节消费，多字节 UTF-8 字符永不匹配 | 注释写明语义，或改按 char 消费（二选一，先裁定） | 单测固定语义 |
| OPT-10 | `crates/gitguard-config/src/lib.rs:371-378` | `validate_label` 按字节限长却报 "120 characters"（中文实际只能 40 字） | 改 `chars().count()` 或改文案 | 单测 41 个汉字标签 |
| OPT-11 | `crates/gitguard-config/src/lib.rs:866-868` | 函数名 `gitguard_audit_sanitize_hint` 误导（在 config crate 内，与 audit 无关） | 改名 `byte_length_hint` 之类 | `cargo build -p gitguard-config` |
| OPT-12 | `crates/gitguard-config/src/lib.rs:59` | `confirmation_timeout_seconds` 配置层无范围校验（src-tauri 有 MIN/MAX，config 层没有） | 写入边界 clamp/校验（与 src-tauri 的 1..=3600 对齐） | 单测边界值 |
| OPT-13 | `crates/gitguard-git/src/lib.rs:94-116` | `list_commits` 无条数上限，大仓库首次推送构建全量列表给 UI | 加 `limit` 参数（**注意**：身份判定的 `collect_committer_emails` 必须保持全量，不可加） | 单测推送 100 提交、limit=50 断言截断 |
| OPT-14 | `crates/gitguard-ipc/src/lib.rs:193-221` | handler panic 只让连接线程悄悄退出，桌面端无日志 | `handle_connection` 加 `catch_unwind` 并记一行日志 | 测试 panic 后服务仍能响应下一请求 |
| OPT-15 | `crates/gitguard-audit/src/event.rs:102-124` | `AuditEvent` 字段全 `pub`，"构造时脱敏"只是约定 | 字段私有化、只经 `AuditSubject::new` 构造；或 struct 文档标明不变量 | 编译期生效 |
| OPT-16 | `crates/gitguard-audit/src/redact.rs:26-38` | `SENSITIVE_KEY_PARTS` 缺 `SIGNATURE`（AWS 预签名 URL）、`JWT`、`BEARER` | 补 key 列表（`AUTH` 保持刻意排除） | 补单测 |
| OPT-17 | `crates/gitguard-cli/src/lib.rs:871` | `fields.iter().any(\|f\| f.is_empty())` 死代码（`split_whitespace` 永不产空串） | 删除该合取项 | 现有解析测试保持绿 |
| OPT-18 | `crates/gitguard-cli/src/lib.rs:227-230 vs :727` | `rewrites_remote_history` 在策略层与终端预览各跑一遍，同一 `merge-base` 执行两次 | 把策略层结论传进预览而非重算 | 现有测试保持绿 |
| OPT-19 | `apps/desktop/src/i18n/messages/*` | 19 个双侧同步的死 key（`app.loading`、`common.save`、`dashboard.quickTitle` 等，已脚本比对确认无引用） | 删除 | `pnpm type-check`（`satisfies` 保证同步）+ `pnpm test:frontend` |
| OPT-20 | `StatusTag.vue`/`StatCard.vue`/`RepoRow.vue`/`BranchRulesEditor.vue` | `<script>` 块 4 空格缩进，违反 `.editorconfig`（eslint 不查故 lint 不拦） | 重缩进（独立格式化提交，不夹带功能改动） | `pnpm lint` |
| OPT-21 | `apps/desktop/src/elementPlus.test.ts` | 只校验 `elementPlus.ts` 注册，不校验 `style.css` 成对引入 `theme-chalk/el-*.css`（漏引 css 不报错只掉样式） | 测试同读 style.css 断言每个 `el-*` 有对应 import（注意 el-icon 在 base.css 的既有例外） | `pnpm test:frontend` |
| OPT-22 | `apps/desktop/src/api.ts:560-564,635-644,516-518` | 可选字段"键存在但类型错"时静默当 `null`，与整体严格度不一致 | 对"键存在且类型错"拒绝整条记录（需同步 api.test.ts:329 等用例） | `pnpm test:frontend` |
| OPT-23 | `PushActivityGraph.vue:190-207` | level 1 与 2 颜色类完全相同，图例却展示 4 档，1 次与 3 次无法区分 | 给 level 2 中间档颜色（先在 `@theme` 补令牌） | 目检 + OPT-25 的聚合测试 |
| OPT-24 | `DashboardView.vue:328-332` + `App.vue:328-342` | `reinstallHookIssues` 每仓库独立触发 `add_repository` + 全量 `loadSettings`，N 仓库 N 次全量重载且 busy 竞争 | App.vue 侧顺序 await 收敛成一次 handler，最后一次 loadSettings | 现有 reinstall 用例 |
| OPT-25 | 前端测试缺口 | ① BranchRulesEditor 决策循环/删除规则；② PushActivityGraph 聚合/分档；③ SettingsView 非法超时输入禁用提交；④ App 轮询复活 pending（覆盖 BUG-12） | 补测试 | `pnpm test:frontend` |
| OPT-26 | `AppSidebar.vue:60-62` | `handleSelect(index: string)` 直接 `as AppView` 强转，非法 index 静默落到 SettingsView | 用 `NAV_VIEWS.includes` 收窄后再 emit | `pnpm type-check` |
| OPT-27 | `PoliciesView.vue:372-383` | bind-target 下拉框 `<label>` 文本随绑定值变化，辅助技术朗读混乱 | label 固定为静态文案，当前值交给 el-select 回显 | 现有 binding 用例 |
| OPT-28 | `SettingsView.vue:59-66` | `settings === null`（未加载）时仍可提交，与其他页的 `settingsReady` 闸门不一致 | 提交按钮与输入框加 `:disabled="settings === null"` | `pnpm test:frontend` 加用例 |

---

## 4. 文档修正清单

> 原则：文档与代码冲突时以代码为准并修正文档（AGENTS.md §2.6）。退出码/reason_code 是稳定契约，改动需三处同步（README、ARCHITECTURE、测试）。

| ID | 严重度 | 位置 | 问题 | 修正范围 | 验证 |
|---|---|---|---|---|---|
| DOC-01 | 高 | `docs/ARCHITECTURE.md:116,152`、`docs/SECURITY.md:11`、`README.md:124-133` | 确认后 ref 重新校验失败的退出码：文档写 1，代码与集成测试（git_hook.rs:1167-1169）实际为 3；且 ARCHITECTURE:247 与 SECURITY:18 自身就写"detached HEAD 重新校验失败（退出码 3）"——文档自相矛盾 | 三处「1」改「3」；README 码表第 3 行补"或确认后 ref 重新校验失败" | `cargo test -p gitguard-cli --test git_hook detached_head_push_is_rejected_when_the_local_ref_cannot_be_reverified`。**依赖 BUG-14 的裁定结论一并处理** |
| DOC-02 | 高 | `docs/CONTRIBUTING.md` §1 L10 | 把已实现的身份/remote 管理、正式策略、Hook 升级与完整性校验列为"规划中但尚未实现"，与 README/ARCHITECTURE/路线图/AGENTS.md 直接冲突 | 删去这三项 | `cargo test -p gitguard-policy -p gitguard-config -p gitguard-hook` 全绿即证 |
| DOC-03 | 中 | `docs/ARCHITECTURE.md:200` | Hook 健康检查枚举缺 `Outdated`，`Modified` 条件描述不全（未提"有标记+调用行被删改"） | 补全判定描述 | `cargo test -p gitguard-hook` |
| DOC-04 | 中 | `docs/ARCHITECTURE.md:142` | 引用不存在的函数 `gitguard_config::push_confirmation_state` | 改为 `resolve_repository` + CLI `request_confirmation` + `evaluate_push` 的实际链路 | `grep -rn push_confirmation_state crates/` 为空 |
| DOC-05 | 中 | `docs/develop/GitGuard-桌面端-信息架构与交互设计.md` §2/§4.2/§4.4/§7/§10 | 多处停留在 M3 状态：身份页/策略页仍写"规划中"（实际已是真实表单页）；§7"页面组件不直接 invoke"与实际 DashboardView 直接调 `getAuditLog` 矛盾；§10 未补记 | 更新信息架构树、数据来源表、例外清单与实现状态 | 对照 `navigation.ts` 与各视图源码 |
| DOC-06 | 低 | `docs/ARCHITECTURE.md:53,59,62` | 视图表缺 `BranchRulesEditor`/`PushActivityGraph` 组件与 DashboardView 的 `get_audit_log` 数据源；PoliciesView 命令清单漏 `set_identity_denied` | 补三行 | 对照代码 |
| DOC-07 | 低 | `README.md:131`、`docs/ARCHITECTURE.md:235`、`crates/gitguard-core/src/lib.rs:155` | 退出码 5 描述"stdin/stderr I/O"偏窄（实际还覆盖 git 执行失败、读配置失败等） | 三处扩为"I/O 与进程执行错误" | 无需测试 |
| DOC-08 | 低 | `docs/develop/GitGuard-MVP-路线图.md` §2.2 | 未实现清单缺 ID-003（认证身份管理）与 ID-006（应用配置动作），与 AGENTS.md §1/README:214 不一致 | 补两项 | 对照 AGENTS.md |
| DOC-09 | 低 | `docs/develop/GitGuard-待办清单.md` §4 | #5 行验收要点仍是 M6 前描述、行内完成标记不统一；§2 M3 行"身份页按规划中呈现"已过时 | 按实际状态改写 | 对照代码 |
| DOC-10 | 低 | `docs/SECURITY.md:24` | 引用 crate 路径 `gitguard_desktop::warn_line`，实际 lib target 名是 `gitguard_desktop_lib` | 改正 | 对照 src-tauri/Cargo.toml:8-10 |
| DOC-11 | 低 | 信息架构文档 §3 L54 | 视觉基线数值过时（`.grid` 20rem vs 实际 CardGrid `min: "22rem"` + Tailwind 类） | 按实际更新 | 对照 CardGrid.vue:8 |

---

## 5. 未完成项清单

> 来源：`docs/develop/GitGuard-MVP-路线图.md`、`docs/develop/GitGuard-待办清单.md`、AGENTS.md §1「尚不存在」，逐项与代码核对后的实际状态。
> **执行边界声明**：以下多数项涉及安全边界变化（写 Git 配置、凭据、网络），按执行约定第 4 条，**必须先更新 `docs/SECURITY.md` / `docs/ARCHITECTURE.md` 再动代码**；标"需裁定"的项在裁定前不得开工。

### UNF-A Git 边界与并发时序（M7 残余，可立即安排验证）

| ID | 模块 | 事项 | 当前状态（代码证据） | 依赖 | 最小验证方式 |
|---|---|---|---|---|---|
| UNF-01 | gitguard-git / cli | 同一 remote 配置多个 `pushurl` 的推送行为验证 | **已验证并修复**（§9.1）：Git 对每个 pushurl 各跑一次 Hook，`get-url --push` 只回读第一个；`remote_state` 现在同时比较 Hook 收到的 URL，其余地址按 `remote_invalid` 强制确认 | 无 | `cargo test -p gitguard-cli`、`cargo test -p gitguard-cli --test git_hook` |
| UNF-02 | desktop / ipc | 系统休眠后的请求回收 | **部分完成**（§9.2）：截止时间改用墙钟 `SystemTime`，休眠计入预算、回拨按过期处理；真实休眠 / 唤醒仍待人工验收 | 无 | 人工验收：pending 请求中休眠唤醒，断言超时回收且不误放行 |

### UNF-B 平台（M8，未开始）

| ID | 模块 | 事项 | 当前状态 | 依赖 |
|---|---|---|---|---|
| UNF-03 | gitguard-ipc | Windows 命名管道实现 | 未实现：全 crate 基于 `std::os::unix::net`（ipc:15-16） | UNF-01/02 收尾（待办 #8←#7） |
| UNF-04 | gitguard-hook / terminal | Windows Hook 可执行入口与终端确认 | 未实现：脚本写死 `#!/bin/sh`（hook:273），`open_control_terminal` 非 Unix 恒 `None`（terminal:213-216） | UNF-03 |
| UNF-05 | 全流程 | 三平台安装/升级/卸载/真实 push 验收记录 | 未实现 | UNF-03、UNF-04 |
| UNF-06 | 发布 | 签名、公证与分发包格式 | 未实现 | UNF-05 |

### UNF-C 发布（M9，未开始）

| ID | 模块 | 事项 | 依赖 |
|---|---|---|---|
| UNF-07 | 工程 | 版本号、构建元数据、SHA-256 校验值（workspace 仍为 `0.1.0`） | UNF-06 |
| UNF-08 | 文档 | 安装/升级/卸载与 Hook 恢复说明、已知问题清单、发布清单 | **部分完成**（§15）：安装/升级/卸载与 Hook 恢复说明已落地（`docs/develop/GitGuard-安装升级与卸载.md`）；已知问题清单与发布清单未实现 | UNF-06 |

### UNF-D 范围待定（待办 #10，需裁定）

| ID | 模块 | 事项 | 当前状态 | 依赖 |
|---|---|---|---|---|
| UNF-09 | gitguard-config | SQLite 与数据模型 | 未实现：无 sqlite 依赖，配置为 JSON 原子写 | **需先裁定**迁移/失败/备份语义 |
| UNF-10 | 安全 | 系统凭据库 | 未实现 | UNF-09 范围裁定 |
| UNF-11 | 授权 | 一次性批准之外的授权模型 | 未实现：仅 `request_id` 取出即消费 | UNF-09 范围裁定 |

### UNF-E 身份 P1（待办 #11–#15）

| ID | 模块 | 事项 | 当前状态 | 依赖 |
|---|---|---|---|---|
| UNF-12 | 身份（ID-006，待办 #11） | 「预览差异 → 确认 → 写入 `git config` → 回读验证」修复动作 | **已完成**（§16）：SECURITY 边界条目先更新，`gitguard-git` 新增唯一写入口（只写 `--local`），桌面端提供预览 / 写入 / 回读 / 回滚与审计事件 | — |
| UNF-13 | 认证（ID-003，待办 #12） | 远程认证身份的引用登记与连接测试 | 未实现：无 `ssh -T`/`ls-remote`/凭据登记代码 | UNF-10 凭据边界裁定；**涉及网络探测，须先改 SECURITY/ARCHITECTURE** |
| UNF-14 | 确认界面（待办 #13） | 推送确认界面身份区（提交者预览 + 绑定状态提醒） | 未实现：PushConfirmation.vue 无 identity 内容，`PushConfirmationRequest` 无身份字段 | UNF-12；需先在 `gitguard-core` 扩展请求结构 |
| UNF-15 | 策略（待办 #14） | `Disabled` 身份是否参与策略匹配的语义裁定 | 现状固化：`find_identity_by_email` 不看 status（config:616-632），停用身份仍命中 `Known` | **纯设计裁定**；改语义需同步原因码与文案 |
| UNF-16 | 平台（待办 #15） | Windows 支持后的生效配置读取验收 | 未开始 | UNF-03/04、UNF-12 |

### UNF-F SECURITY 后续安全任务（SECURITY.md:61）

| ID | 模块 | 事项 | 当前状态 | 依赖 |
|---|---|---|---|---|
| UNF-17 | gitguard-ipc | IPC 身份认证与请求签名 | 未实现：仅靠 socket 文件权限（SECURITY:40 已列削弱点；BUG-18 先行收敛） | 需裁定方案 |
| UNF-18 | gitguard-hook | 脚本正文字节摘要级完整性校验 | 未实现：仅结构校验（BUG-04 先行加严结构校验） | 需裁定哈希存储位置 |
| UNF-19 | gitguard-audit | 审计防篡改 | 未实现：SECURITY:50 声明非防篡改凭证 | 需裁定 |
| UNF-20 | gitguard-audit | 除身份/绑定以外的配置变更记录（仓库开关/分支规则/超时/Hook 安装卸载） | **已完成**（§12/§14）：配置事件族覆盖仓库开关、未登记仓库默认、分支规则、确认超时、紧急开关与 Hook 安装/卸载的动作；具体取值仍不记录（单列为「配置变更取值的记录」） | — |
| UNF-21 | gitguard-cli | 策略直接 `Deny` 不写审计 | 现状限制：审计上下文在 `evaluate_push` 返回 RequireConfirmation 后才创建（cli:274 先 return）；SECURITY:50 已声明 | **需裁定是否立项** |

### UNF-G 文档自述的未验收项（信息架构 §10，人工验收）

| ID | 事项 | 验证方式 |
|---|---|---|
| UNF-22 | `pnpm tauri dev` 真机窗口、Element Plus + Tailwind 实际观感、Linux 桌面环境菜单行为 | 人工验收并补记到 §10 |

---

## 6. 统计

| 类别 | 数量 | 其中高/中/低 |
|---|---|---|
| Bug | 26（BUG-25 含 6 个子项） | 高 2 / 中 10 / 低 14 |
| 优化 | 28（OPT-01~28） | 中 6 / 低 22 |
| 文档修正 | 11 | 高 2 / 中 3 / 低 6 |
| 未完成项 | 22 | 可立即验证 2 / 需裁定 7 / 依赖 M8+ 8 / 人工验收 1 / 其他 4 |

**建议执行批次**：
1. **第一批（安全红线）**：BUG-01、BUG-02、BUG-03 → DOC-01（连 BUG-14 裁定）
2. **第二批（Hook 健壮性）**：BUG-04 → BUG-05 → BUG-06、BUG-22、BUG-23
3. **第三批（桌面确认链路）**：BUG-07、BUG-08、BUG-09、BUG-12、BUG-24 → OPT-02
4. **第四批（core 健壮性）**：BUG-10、BUG-13、BUG-15~21 → OPT-06~18
5. **第五批（重构与前端）**：OPT-01（拆分）→ OPT-03/04/05 → BUG-25、OPT-19~28
6. **第六批（文档收口）**：DOC-02~11
7. **之后**：UNF-01/02 验证；UNF-D/E/F 裁定后排期；UNF-B/C 按 M8/M9 路线图

---

## 7. 执行记录（2026-12-05，改动仍在工作区，未提交）

> 全部**行为变更**都带测试；下列命令的真实退出码见 §7.3。

### 7.1 已完成

**第一批（安全红线）：BUG-01、BUG-02、BUG-03、BUG-14 裁定、DOC-01**

- BUG-01：链式脚本改为 `input=$(cat)` 后分别喂给 CLI 与备份 Hook；`HOOK_VERSION` 1→2（脚本结构变化，既有安装会被判 `Outdated` 并提示重装升级——这是让用户真正拿到修复的唯一提示）。新增 `chained_hook_forwards_stdin_to_the_backed_up_hook`：备份 Hook 改成 `cat > 文件`，断言收到的字节与 Git 传入的 ref 行完全一致；测试侧 `stub_binary` 也改成会读完 stdin（原来不读，正好掩盖了 bug）。
- BUG-02/03：`build_view` 对 `remote_url` 走 `redact_url`，对 `remote_name` 与每条 commit 的 `subject`/`author` 走 `sanitize_text`（抽出 `sanitize_commit`）；IPC 传输的原始 URL 与判定输入不变。
- BUG-14：裁定选 **(a)**，`read_to_string` 的 `InvalidData` 归 `InvalidInput`（退出码 3），真 I/O 失败仍是 5；测试与 README/ARCHITECTURE 码表同步。

**第二批（Hook 健壮性）：BUG-04、BUG-05、BUG-06、BUG-22、BUG-23**

- BUG-04：调用行改为「非注释行 + 结构片段 `' hook pre-push --repository-id '`」判定；版本行只在整行标记行**之后**取，前置伪造版本行不再生效。
- BUG-05：install 的归属判断改用 `is_verifiable_gitguard_hook`（标记 + 调用行齐备才算己有），只含标记行的外来脚本改为被备份。
- BUG-06：安装过程记录「本次是否新建备份」，后续任何失败都回滚；`write_hook` 把 `set_executable` 挪到 `rename` 之前，保证 rename 失败时 Hook 文件完全没被动过（否则会出现「Hook 已替换、备份已删」的丢数据路径）。
- BUG-22：安装侧改用 `uuid::Uuid::parse_str`（新增 `uuid` 依赖，走 `[workspace.dependencies]`），与 CLI 同一解析器。
- BUG-23：备份只补「属主可执行位」（`mode & 0o7777 | 0o100`），原本 0700 的 Hook 卸载后仍是 0700。

**第三批（桌面确认链路）：BUG-02（同批）、BUG-07、BUG-08、BUG-09、BUG-12、BUG-24、OPT-02（未做，见 7.2）**

- BUG-07：`handle_push_request` 入口记 `Instant` 并按入口时刻算 deadline，视图 `timeout_seconds` 扣减构建耗时（`remaining_timeout_seconds`，saturating）；补纯函数测试与「预览超预算后不能再被确认」的行为测试。
- BUG-08：`confirm_push(request_id, confirmation_text)`，Rust 侧 `trim() == "yes"` 才继续，否则 `request_invalid`；`PushConfirmation.vue` / `ApprovalView.vue` / `App.vue` / `api.ts` 透传手输文本，前端既有的精确校验保留（双层）。
- BUG-09：`AppState` 内所有 persist 统一经 `persist_command`，配置损坏时命令返回 `configuration_write_failed` 而不是业务码。
- BUG-12：只有命令成功才清 `pending`；失败时轮询不会复活同一请求并抹掉错误提示。
- BUG-24：`resolve_cli_binary` 在 Unix 上要求 `is_file && mode & 0o111 != 0`。

**第四批（core 健壮性）**

- BUG-10：`glob_matches` 改为按 `char` 的带备忘 DP（O(模式 × 文本)）；`MAX_BRANCH_PATTERN_WILDCARDS = 64` 在 policy 与 config 两侧同步（同名常量、同文案）。
- BUG-13：诊断摘要的 `repository_id` / `request_id` 改走 `redact_field`，不再恒渲染 `unknown`。
- BUG-15：临时文件名改为 `.config.json.<pid>.<序号>.tmp`（进程内并发也唯一），并在写入前清理超过 60 秒的残留临时文件；新增「两线程各写 100 次后仍能完整加载」「残留被清理、新鲜的保留」两个用例。
- BUG-16：`read_bounded` 改 `file.take(max_bytes).read_to_end`。
- BUG-17：`append_line` 与 `enforce_retention_at` 共用进程内互斥量（**未引入依赖**，跨进程窗口写进 SECURITY 削弱点）。
- BUG-18：应用数据目录收紧到 `0700`（仅当属主与 socket 属主一致）、bind 前不再有权限窗口、启动时 `connect` 探测活性后再决定是否删除残留 socket、清理按 inode 比对；**没有**新建「专用子目录」（cli 集成测试按硬编码路径复刻 `default_socket_path()`，改路径会让整批集成测试失配——列为后续独立项）。
- BUG-19：裁定选 **(b)**，`send_confirmation_request` 注释如实说明「连接无超时、读 5 分钟、写 30 秒」。
- BUG-20：两处 `is_zero_oid` 增加 `matches!(len, 40 | 64)`。
- BUG-21：`log_push_args` 的错误只写 `<N bytes>`，不回显原始 OID。
- BUG-11：四处直接 spawn CLI 的集成测试补 `GIT_CONFIG_GLOBAL` / `GIT_CONFIG_SYSTEM` / `GIT_TERMINAL_PROMPT`。
- BUG-26：裁定统一为**退出码 6**（两条通道「列不出提交」都是 GitGuard 自己的预览/执行链路无法完成；5 继续表示 I/O 与进程执行错误），README / ARCHITECTURE / SECURITY / 路线图 / 待办清单同步。

**第五批（优化与前端）**

- OPT-06：`run_git` `env_remove` 一组 Git 定向变量（`GIT_DIR`、`GIT_WORK_TREE`、`GIT_CONFIG_PARAMETERS`、`GIT_CONFIG_COUNT` 等）。
- OPT-07：高风险层改穷尽 `match`（`RewriteState::is_high_risk()`）。
- OPT-08：配置**加载时**做与写入侧相同的形状校验（超时范围、分支模式、remote 快照、身份字段），错误带字段路径。**比清单更严**：非法身份字段的旧配置现在会加载失败（fail-closed）。
- OPT-09：glob 语义裁定为**按 Unicode 字符**（`?` 一个字符、`*` 不跨 `/`、`**` 跨 `/`），写进函数文档并用单测固定。
- OPT-10：`validate_label` 改 `chars().count()`。
- OPT-11：`gitguard_audit_sanitize_hint` → `byte_length_hint`。
- OPT-12：config 侧 `confirmation_timeout_seconds` 加 `1..=3600` 校验，与 src-tauri 对齐。
- OPT-14：IPC `handle_connection` 加 `catch_unwind` + 一行脱敏日志，panic 后服务继续工作。
- OPT-15：**退一步**只补不变量文档，未私有化字段（`src-tauri` 的 `AuditEventView::from_event` 逐字段读取，私有化会迫使跨 crate 改签名）。
- OPT-16：`SENSITIVE_KEY_PARTS` 补 `SIGNATURE` / `JWT` / `BEARER`。
- OPT-17/18：删掉 `is_empty()` 死代码；预览改用策略层已算好的 `RewriteState`，不再重复跑 `merge-base`。
- OPT-19：删除 **18** 个无引用文案 key（清单估 19，脚本按「动态拼接前缀」复核后确认实际为 18），双语同步。
- OPT-20：`StatusTag` / `StatCard` / `RepoRow` / `BranchRulesEditor` 的 `<script>` 块 4 空格改 2 空格。
- OPT-21：`elementPlus.test.ts` 新增「每个 `el-*` 都有对应 `theme-chalk/el-*.css`」与「例外表指向的文件真实存在」两条用例（`el-icon`→`base.css`、`el-menu-item`→`el-menu.css`、`el-tooltip`→`el-popper.css`）；`vite.config.ts` 打开 `test.css` 才能读到 `style.css` 原文。
- OPT-22：`api.ts` 对「键存在但类型错」的可选字段拒绝整条记录（`readOptionalString`）。
- OPT-23：活动图第 2 档单独着色（新增 `--color-success-200` / `--color-danger-200`），图例补第 5 档。
- OPT-24：总览页「重新安装」改为一次发出整批仓库，App 侧顺序执行且**只重载一次设置**；新增回归用例断言 `get_settings` 只多一次。
- OPT-25：①`BranchRulesEditor` 决策循环/删除/空模式过滤/busy（6 例）、②`PushActivityGraph` 聚合/分档/拒绝档/窗口外（4 例）、③`SettingsView` 非法超时禁用提交、④App 轮询复活 pending（由 BUG-12 用例覆盖）。
- OPT-26：`AppSidebar` 的 `handleSelect` 用 `isAppView` 收窄（含 `settings` 入口），非法 index 直接忽略而不是 `as` 强转。
- OPT-27：绑定目标 `<label>` 固定为静态文案（新增 `policies.bindTargetLabel`），当前值交给 `el-select` 回显。
- OPT-28：`settings === null` 时超时输入与提交按钮一并禁用。
- BUG-25（6 个子项）：分隔符进 `common.labelSeparator`（中英各一）；`binding_broken` 改用 `policies.identityStatusBrokenHint`；`rounded-[…]`/`text-base|lg|xl` 归并到令牌（新增 `--radius-tile`、`--text-metric`）；侧边栏品牌色改 `color-mix(in srgb, var(--color-brand-600) 7%, transparent)`；审计页删掉裸回显 `resultCode` 的行。

**第六批（文档）：DOC-01 ~ DOC-11 全部完成**，另同步了：IPC 权限表述（`0700` 目录 + `0600` 文件）、审计并发削弱点、IPC panic 行为、glob 按字符语义与通配符上限、配置加载校验、`gitguard-ipc` 依赖方向补充、`AGENTS.md` 的 ipc/hook 两行、core 的错误注释（DOC-07 第三处）。

### 7.2 未执行（附原因）

| ID | 状态 | 原因 |
|---|---|---|
| OPT-01 | 未做 | `src-tauri/src/lib.rs` 已在本轮新增约 700 行（BUG-07/08/09/24 与测试），再叠加 3000 行纯移动会让 diff 无法审查；建议单独一次「只移动」提交，用 `cargo test --workspace` + `clippy` 复核 |
| OPT-02 | 未做 | 需要 `pnpm tauri build` + DevTools 目检才能断言「无 CSP 违规」，本轮环境无法验证，不做未经证实的声明 |
| OPT-03 | 已完成（§11） | `identity_denied` / `identity_undenied` 已在审计事件、桌面端写入、前端码表、双语文案与 ARCHITECTURE 同步落地 |
| OPT-04/05 | 未做 | 同步命令改 async、收窄配置锁都影响「IPC 等待预算」，需要在真机上观察死锁与 UI 冻结，不能在无 GUI 验收的情况下声称完成 |
| OPT-13 | 未做 | 给 `list_commits` 加 `limit` 会改 `gitguard-git` 公开签名并波及 cli 与 src-tauri 两侧调用点，适合独立提交（且必须保持 `collect_committer_emails` 全量） |
| UNF-01/02 | 未做 | 需要新增集成测试（多 pushurl）与休眠唤醒验收；UNF-03 起是 Windows/发布/裁定项，不在本轮范围 |
| BUG-18 子目录化 | 已完成（§10） | socket 移入应用数据目录下专用的 `ipc/` 子目录，集成测试复刻的路径同步更新 |
| 审计跨进程互斥 | 未做 | 标准库文件锁要 MSRV ≥ 1.89（当前 1.88），`fs2` 属新增依赖，需裁定 |

### 7.3 验证（取真实退出码，未接管道）

```text
cargo fmt --all -- --check                                              EXIT 0
cargo clippy --workspace --all-targets --all-features -- -D warnings    EXIT 0
cargo test --workspace                                                   EXIT 0（290 用例 / 21 个测试目标）
pnpm lint                                                               EXIT 0
pnpm type-check                                                         EXIT 0
pnpm test:frontend                                                      EXIT 0（7 文件 / 108 用例）
pnpm build                                                              EXIT 0
GIT_CONFIG_COUNT=1 … cargo test -p gitguard-cli --test git_hook         EXIT 0（注入 url.*.insteadOf 前后一致）
grep -rn push_confirmation_state crates/                                无匹配
```

基线为 89 个前端用例，本轮为 108 个（+19）；新增用例分布在 `App.test.ts`、`api.test.ts`、`elementPlus.test.ts` 与两个新增的组件测试文件（`BranchRulesEditor.test.ts`、`PushActivityGraph.test.ts`）。

---

## 8. 模块化重构记录（2026-12-05，接在 §7 之后，仍未提交）

> 目标：消除「单文件数千行」。**全部为纯移动式拆分**——不改逻辑、签名、可见性对外语义、错误文案、常量、渲染输出与测试断言；`lib.rs` 只留 crate 文档 + `mod` + `pub use`；测试跟随被测模块放到 `tests.rs` / `tests/`。

### 8.1 拆分结果

| 位置 | 拆分前 | 拆分后 | 最大文件 |
| --- | --- | --- | --- |
| `apps/desktop/src-tauri/src/lib.rs` | **3716** | `lib` 111 + `prelude` 25 + `error` 84 + `views` 417 + `state/{mod,repositories,identities,rules,confirmation}` 341/158/340/73/185 + `ipc` 122 + `commands` 380 + `tests/{mod,preview,settings,audit,repositories,identities,rules,confirmation}` | 417 |
| `crates/gitguard-config/src/lib.rs` | **2566** | `lib` 56 + `model` 202 + `validation` 246 + `store` 260 + `repository` 154 + `identity` 282 + `resolution` 99（各带 `tests.rs`） | 282（测试 413） |
| `crates/gitguard-git/src/lib.rs` | **1648** | `lib` 24 + `run` 70 + `repo` 70 + `refs` 131 + `history` 178 + `identity` 270 + `remotes` 99（各带 `tests.rs`） | 270 |
| `crates/gitguard-cli/src/lib.rs` | **1515** | `lib` 41 + `args` 229 + `input` 146 + `flow` 417 + `policy_input` 321 + `preview` 173 + `audit` 96 + `outcome` 161 | 417 |
| `crates/gitguard-hook/src/lib.rs` | **1207** | `lib` 34 + `paths` 37 + `script` 115 + `install` 276 + `health` 112（各带 `tests.rs`） | 276（测试 410） |
| `apps/desktop/src/api.ts` | **1143** | `api/index` 10 + `shapes` 225 + `guards` 41 + `parsePush` 108 + `parseSettings` 161 + `parseIdentity` 117 + `parseAudit` 149 + `commands` 391 | 391 |
| `apps/desktop/src/App.test.ts` | **1405** | `testing/appHarness` 248 + `App.{shell,dashboard,repositories,identities,policies,settings,audit,push}.test.ts` | 290 |
| `apps/desktop/src/api.test.ts` | **538** | `api.shapes.test.ts` 250 + `api.commands.test.ts` 305 | 305 |
| `crates/gitguard-policy/src/lib.rs` | **926** | `lib` 22 + `types` 100 + `glob` 73 + `rewrite` 31 + `evaluate` 148 + `prototype` 68（各带 `tests.rs`） | 148（测试 371） |
| `crates/gitguard-ipc/src/lib.rs` | **842** | `lib` 29 + `protocol` 21 + `paths` 41 + `client` 86 + `server` 317（含 `server/permissions` 74） | 317 |
| `crates/gitguard-audit/src/store.rs` | **819** | `store/mod` 198 + `store/read` 155 + `store/write` 121（测试拆 `store/tests/{read,retention,write}`） | 198（测试 175） |
| `crates/gitguard-cli/src/terminal.rs` | **755** | `terminal/mod` 143 + `terminal/render` 281 + `terminal/input` 60（测试各带 `tests.rs`） | 281（测试 237） |

同时给出 `AGENTS.md §3.1 模块划分`，把「实现文件 ≤ 约 500 行、测试文件 ≤ 约 600 行、`lib.rs` ≤ 约 120 行」写成规范，避免重新长回单文件上千行。

### 8.2 行为不变的依据（每个拆分都做了机械校验）

- **公开面逐字一致**：拆分前后 `grep -rhE "^pub (fn|struct|enum|const|type) " <crate>/src` 排序后 `diff` 为空（config / git / hook / cli / policy / ipc / audit 各自验证）；`lib.rs` 用 `pub use` 重导出，下游 crate 一行未改。
- **纯移动**：把新文件的代码行（去掉新增 `use`/`mod`/`pub(crate)`/分组空行）与原文件做多重集比对；差异只有 rustfmt 因缩进变化产生的续行合并、以及可枚举的文档链接路径修正。
- **测试原样**：用例名与断言逐字未改，数量与拆分前一致（hook 29、config 44、git 31、cli 38+31、desktop 42）；`gitguard-hook` 还用 md5 逐字节比对了 `build_script` 的 4 种脚本输出。
- `gitguard-cli` 有一处**唯一的结构性动作**：把 `execute` 里「读 stdin + UTF-8 错误分类」的 10 行提取成 `input::read_hook_stdin`（函数体逐字搬移，语义与退出码映射不变，仍由 `read_errors_and_invalid_utf8_do_not_allow` 覆盖）。

### 8.3 验证（取真实退出码）

```text
cargo fmt --all -- --check                                            EXIT 0
cargo clippy --workspace --all-targets --all-features -- -D warnings   EXIT 0
cargo test --workspace                                                 EXIT 0（290 用例 / 21 个测试目标）
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps（8 个库 crate）           EXIT 0（顺带修掉 3 处指向私有项的文档链接）
pnpm lint / type-check / test:frontend / build                         全部 EXIT 0（15 个测试文件 / 108 用例）
```

拆分后各 crate 的 `lib.rs` 行数：policy 22、git 24、ipc 29、audit 31、hook 34、cli 41、config 56、core 373（数据与错误定义，无需再拆）、src-tauri 111。**实现文件最大 417 行**（`gitguard-cli/src/flow.rs` 与 `src-tauri/src/views.rs`），测试文件最大 413 行。

### 8.4 未拆分与后续

- ~~`crates/gitguard-cli/tests/git_hook.rs`（1626 行）~~：已在 §13 拆成目录式测试目标 `tests/git_hook/`（main / common / basic / boundaries / timing），最大文件 534 行。
- 前端大文件已拆（§17）：`App.vue` 839→292（composables）；`PoliciesView.vue` 712→217（`components/policies/` 7 个卡片/区块组件）、`DashboardView.vue` 558→253（`components/dashboard/` 4 个组件 + 类型）、`IdentitiesView.vue` 528→250（`components/identities/` 3 个组件 + 标题辅助）；`i18n/messages/{zh-CN,en-US}.ts` 按页面拆成模块（每文件 ≤123 行，key 与文案逐字不变）。全部为纯结构移动，DOM 与 `data-*` 未变，117 个前端用例原样通过。
- §2–§5 里的行号定位基于基线 commit `27c3981` 的原始文件；拆分后行号已变化，按模块名 + 符号名检索即可。


---

## 9. M7 残余验证与确认截止时间（2026-12-05）

### 9.1 UNF-01 多 `pushurl`：已验证并修复

- **事实**：同一个 remote 配多个 `pushurl` 时，`git push` 会对每个地址各跑一次 `pre-push`，Hook 收到的是对应地址；`git remote get-url --push` 只回读第一个。
- **修复前**：`remote_state` 只比较配置侧回读的第一个地址，第二个目的地不在快照里也能跟着仓库开关被放行（`repository_disabled`），与 SECURITY「按真实推送地址判定」不符。
- **改动**：`gitguard-cli::policy_input::remote_state` 增加 `hook_remote_url` 参数，与快照不一致时返回 `UrlChanged` → `remote_invalid`；旧 Hook 不传 URL 时行为不变。
- **测试**：`a_second_pushurl_is_not_covered_by_the_snapshot`（单元，含旧 Hook / 空串回退）、`multiple_pushurls_confirm_every_destination`（确认请求只针对不在快照里的地址）、`a_pushurl_outside_the_snapshot_is_rejected_without_touching_any_remote`（桌面端不可用时两个远端都没有 ref）。

### 9.2 UNF-02 系统休眠：行为改进，真实休眠仍待人工验收

- **事实**：`Instant`（macOS `mach_absolute_time`、Linux `CLOCK_MONOTONIC`）在系统休眠期间不前进，原来的截止时间会让待确认请求在唤醒后保留完整剩余预算。
- **改动**：`PendingPush.deadline` 与 `remaining_timeout_seconds` 改用墙钟 `SystemTime`；墙钟回拨导致 `duration_since` 失败时按 0 处理（拒绝，fail-closed）。`ipc.rs` 的等待与 `confirm_push` 的过期判断共用 `remaining_until`。
- **测试**：`cargo test -p gitguard-desktop`（过期确认被拒、预算扣减、预览超预算后不可确认等 42 例）。
- **残余**：真实休眠 / 唤醒无法在本环境执行，已在 SECURITY「明确不属于当前保证」写明。

### 9.3 验证（真实退出码，未接管道）

```text
cargo fmt --all -- --check                                              EXIT 0
cargo clippy --workspace --all-targets --all-features -- -D warnings    EXIT 0
cargo test --workspace                                                   EXIT 0（293 用例 / 21 个测试目标）
pnpm lint                                                               EXIT 0
pnpm type-check                                                         EXIT 0
pnpm test:frontend                                                      EXIT 0（15 文件 / 108 用例）
```


---

## 10. BUG-18 残余：IPC 专用子目录（2026-12-05）

- **动机**：socket 原来与 `config.json`、`audit.jsonl` 同层，`0700` 边界靠启动时收紧整个应用数据目录；把 socket 放进专用子目录后，权限只作用于 socket 自己，不再依赖（也不改动）配置目录的权限，升级时也不会因为目录属主判断而放弃收紧。
- **改动**：`gitguard-ipc::paths` 增加 `IPC_DIR_NAME = "ipc"`，默认路径变为 `<应用数据目录>/dev.gitguard.desktop/ipc/gitguard.sock`；`IpcServer::start` 仍以 `0700` 创建/收紧父目录，socket 文件 `0600`。
- **测试**：`cargo test -p gitguard-ipc`（路径形状、目录与文件权限、占用探测、残留清理）、`cargo test -p gitguard-cli --test git_hook`（集成测试复刻的 socket 路径同步更新后 33 例全通过）。
- **文档**：README 运行文件表、ARCHITECTURE 运行文件表与模块职责、SECURITY「本地传输最小权限」、AGENTS §3/§5 同步新路径。
- **兼容性**：升级后旧路径的 socket 文件成为残留；新版本所有读写方都走新路径，残留文件不影响运行（下次清理不受影响）。


---

## 11. OPT-03 禁止清单补审计事件（2026-12-05）

- **动机**：禁止清单直接改变策略链「显式禁止身份」层，变更却没有痕迹，与身份/绑定审计的设计目的不一致。
- **改动**：`gitguard_audit::IdentityAuditAction` 增加 `IdentityDenied` / `IdentityUndenied`（`as_str` 为 `identity_denied` / `identity_undenied`）；桌面端 `set_identity_denied` 在 persist 成功后按既有 `record_identity_event` 约定写一行（失败只 stderr，不改变命令结果）；前端 `IDENTITY_AUDIT_ACTION_CODES` 与 `toIdentityAuditActionTone`（禁止用警示色）、`zh-CN` / `en-US` 文案、`docs/ARCHITECTURE.md` 动作码表同步。
- **测试**：`cargo test -p gitguard-audit -p gitguard-desktop`（身份事件测试追加禁止与解禁两条并断言可解析）、`pnpm test:frontend`（动作码表与文案联动）。
- **边界**：只记录「禁止 / 解禁」这一动作本身，不记录推送结果；审计仍然不是防篡改凭证，也不参与任何放行判断。


---

## 12. UNF-20 配置变更审计（2026-12-05，两类代理并行）

- **设计**：没有把配置变更塞进 `IdentityAuditAction`，而是新增第三种行形状 `line_kind: "config"`（`ConfigAuditEvent` / `ConfigAuditAction`），与推送事件（无标记）、身份事件（`line_kind: "identity"`）并列。读取端 `parse_line` 三分派，`AuditTail.config_events` 独立限流；保留清理显式识别 config 行，避免被当坏行删掉。
- **动作码**：`repository_protection_changed`、`unregistered_protection_changed`、`emergency_push_changed`、`confirmation_timeout_changed`、`branch_rules_changed`。
- **写入点**：桌面端 `record_config_event`，五个命令在 persist 成功后各写一行（失败只 `warn_line`）；涉及仓库的两类带规范路径 + repository_id，其余无 target。未知 id / 非法超时 / 写盘失败都不写事件。
- **边界**：只记「哪个配置变了」，不记开关新状态、超时秒数、规则模式与决策；`result_code` 当前恒为 `ok`；诊断摘要仍只统计推送事件；旧审计文件无 config 行时读为空列表，旧版桌面端读新文件会把 config 行计入 `skippedLines`（只计数，不影响放行）。
- **前端**：`CONFIG_AUDIT_ACTION_CODES`、`toConfigAuditActionMessageKey` / `toConfigAuditActionTone`（`emergency_push_changed` 用 warning）、`audit.configActions.*` 双语文案、审计页独立「配置变更」区块（`data-audit-config-event`）、`configEvents` 形状校验（缺省按空数组，显式 `null` 或未知动作拒绝整页）。
- **验证**：`cargo test -p gitguard-audit -p gitguard-desktop`（audit 45 / desktop 43）、`pnpm type-check` / `pnpm test:frontend`（112 用例）全部通过；全量门禁 `cargo fmt --check` / `clippy -D warnings` / `cargo test --workspace`（301 用例）/ `pnpm lint` / `pnpm build` 均为 0。


---

## 13. 拆分 gitguard-cli Hook 集成测试（2026-12-05，与 §12 并行）

- 目录式测试目标 `crates/gitguard-cli/tests/git_hook/`：`main.rs`（12 行，crate 属性与 mod 声明）、`common.rs`（534 行：夹具 + IPC handlers）、`basic.rs`（527 行 / 20 例）、`boundaries.rs`（527 行 / 10 例）、`timing.rs`（215 行 / 3 例）。
- 纯移动：33 个测试名与断言逐字不变（脚本校验 `names_equal=True verbatim=True`），仅新增 `pub(crate)` 可见性、`mod` 与 `use`；未使用 `#[allow]`。
- 验证：`cargo test -p gitguard-cli --test git_hook` 33 passed；`cargo clippy -p gitguard-cli --all-targets -- -D warnings` 通过。


---

## 14. 卸载链路与 Hook 安装/卸载审计（2026-12-05，代理执行）

- **缺口**：`gitguard_hook::uninstall_hook` 早已实现并有完整单测，但桌面端没有任何调用点——用户无法移除仓库或卸载 Hook；`ConfigAuditAction` 也没有 Hook 生命周期事件。
- **改动**：`gitguard_config::remove_repo`（按 id 移除，未知 id 返回 false）；`ConfigAuditAction::{HookInstalled, HookRemoved}`（`hook_installed` / `hook_removed`）；桌面端 `remove_repository` 先调用 `uninstall_hook`（还原备份 / 只删自己的脚本 / 外来 Hook 拒绝），成功后再删记录并 persist，persist 后才写 `hook_removed`；`add_repository` 成功后写 `hook_installed`。新稳定错误码 `hook_uninstall_failed`，失败时保留登记、不写审计。
- **前端**：仓库行的「移除」按钮 + 行内二次确认（未确认不发命令）、`removeRepository` 命令包装、错误码与提示、双语文案；失败时列表不自行删除，状态仍以 Rust 为准。
- **测试**：`cargo test -p gitguard-config -p gitguard-audit -p gitguard-desktop`（46 / 46 / 47）、`pnpm test:frontend`（116 用例）全部通过；覆盖 add→remove 全链路、用户 Hook 还原、外来 Hook 拒绝且记录保留、未知 id、未确认不执行。

## 15. 安装/升级/卸载与 Hook 恢复说明（2026-12-05）

- 新增 `docs/develop/GitGuard-安装升级与卸载.md`：安装（本机 `.app` + 应用内登记）、升级（替换应用、重新添加刷新脚本、配置保留）、卸载（先移除仓库再删应用）、手工恢复 Hook（备份还原 / 无备份时核对标记行）、残留文件与 fail-closed 行为、文件路径表。
- 明确未覆盖：安装器/自动卸载器、签名公证、SHA-256、Linux 出包、Windows、已知问题清单与发布清单；M9 因此只标记为部分完成。


---

## 16. 身份配置应用（ID-006，2026-12-05）

- **文档先行**：先改 `docs/SECURITY.md`「应用配置只写仓库本地身份」条目与「回读只看 Git 配置」削弱点，再改 `docs/ARCHITECTURE.md` / `AGENTS.md` / `README.md` / 路线图，最后动代码。
- **写入口**：`gitguard-git` 新增 `local_identity` / `write_local_identity` / `restore_local_identity`，只执行 `git config --local`；写入前校验值（非空、长度、无控制字符），写 name 或 email 任一步失败都回滚到写入前快照，参数以 `Command` 数组传给 Git。
- **桌面端**：`preview_identity_apply`（只读，返回仓库路径、目标层、改前 / 改后值、环境变量提醒、稳定状态码）与 `apply_identity_config`（写入 → 回读生效身份 → 与预期比对 → 不一致回滚并返回 `identity_apply_verification_failed` → 成功写 `identity_config_applied` 身份审计事件）。新增稳定错误码 `identity_apply_unavailable` / `identity_apply_failed` / `identity_apply_verification_failed`。
- **前端**：PoliciesView 增加「应用配置」按钮与差异面板（目标层 / 将写入 / 本地当前值 / Git 实际生效 / 环境变量提醒 / 确认 / 取消），确认前不发写命令；确认后刷新设置与预览。
- **测试**：`cargo test -p gitguard-git`（写入 / 回滚 / 拒绝非法值 / 只动 local 层）、`cargo test -p gitguard-desktop`（预览只读、应用后对齐、无预期身份不可应用、worktree 覆盖导致回读失败并回滚、失败不写审计）、`pnpm test:frontend`（预览 → 确认 → 应用的完整流程）。
- **边界**：不写 global / system / worktree 配置、不碰 remote 与凭据；环境变量覆盖只提醒（界面已说明无法改变）；本机管理员仍可手动改回。


---

## 17. 前端 UI 重构（2026-12-05，三个代理并行）

- **App.vue**（839 → 292）：编排逻辑移到 `apps/desktop/src/composables/`（`useCommandFeedback` / `useNavigation` / `usePushFlow` / `useIdentityPanel` / `useSettingsMutations`），模板逐字保留。
- **PoliciesView**（712 → 217）：`components/policies/` 下拆出全局默认、紧急开关、判定优先级、禁止身份、单仓库区块（绑定 / 检测 / 应用配置 / 分支规则 / remote 快照）、确认通道；单仓库区块 455 行。
- **DashboardView**（558 → 253）与 **IdentitiesView**（528 → 250）：`components/dashboard/`（Hero / Health / Activity / Repos + 类型）与 `components/identities/`（Row / Editor / ReplaceDialog + 标题辅助）。
- **i18n**：`zh-CN/` 与 `en-US/` 各自按页面拆成 16 个模块 + `index.ts`；key 与文案逐字不变（脚本比对 440/440 keys，重组后 560/560、612/612 行一致），`MessageSchema` 仍由 zh-CN 组合对象导出。
- **验证**：`pnpm type-check` / `lint` / `test:frontend`（117 用例）/ `build` 与 `cargo fmt --check` / `clippy -D warnings` / `cargo test --workspace` 全部通过。拆分期间发现并修复一处事件名不匹配（子组件 `saveBranchRules` 与父组件监听 `set-branch-rules`）。
- **残余风险**：纯结构移动，DOM 与 `data-*` 机械比对一致；视觉与交互（布局、折叠、快捷键、语言切换）仍需在 `pnpm tauri dev` 真机目检。
