# GitGuard 出包与发布（macOS）

> 状态：本地可运行的 `.app` 已可用；安装 / 升级 / 卸载与 Hook 恢复的操作说明见 [安装、升级与卸载](GitGuard-安装升级与卸载.md)。**Developer ID 签名、公证、SHA-256 与正式安装包仍未实现**（路线图 M8/M9、执行清单 UNF-06/07/08）。本文只描述当前真实可执行的部分，不要把这里的产物当成可对外分发的正式安装包。

## 1. 产物与适用范围

当前脚本 `scripts/package-macos.sh` 产出：

| 产物 | 路径 | 说明 |
| --- | --- | --- |
| 应用包 | `target/release/bundle/macos/GitGuard.app` | 本地可直接运行的 macOS 应用 |
| 桌面端主程序 | `GitGuard.app/Contents/MacOS/gitguard-desktop` | Tauri 编译出的可执行文件 |
| CLI | `GitGuard.app/Contents/MacOS/gitguard` | 脚本显式嵌入，桌面端安装 Hook 时要用 |
| DMG（可选） | `target/package/GitGuard_<版本>_<架构>.dmg` | 仅在 `--dmg` 且 `hdiutil` 可用时生成 |

范围与限制：

- 已在 **macOS arm64** 上验证构建；Intel 与 universal 构建未验证。
- Linux 出包流程未验证；Windows 实现尚未开始。
- 不含 Developer ID 签名、公证、自动更新、SHA-256 校验值与正式安装文档。
- 当前会话里 `hdiutil` 被环境拒绝（`hdiutil: create failed - 操作不被允许` / `目录非空`），因此 **DMG 路径尚未在本环境验证**；脚本的 DMG 失败会以非零退出并给出提示，需要在普通终端重试。

## 2. 前置条件

- macOS，且已安装 Xcode Command Line Tools（Tauri 编译需要）：

  ```bash
  xcode-select -p
  ```

- Node.js 22、pnpm 9.2.0（Corepack 固定）、Rust stable（含 `clippy`、`rustfmt`）。
- 已安装依赖：

  ```bash
  corepack enable
  pnpm install --frozen-lockfile
  ```

- 确认本机 Rust target：

  ```bash
  rustup target list --installed
  # 当前验证环境只有 aarch64-apple-darwin
  ```

## 3. 一键出包

先跑质量门禁（与 CI 一致）：

```bash
pnpm lint
pnpm type-check
pnpm test:frontend

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```

再出包：

```bash
# 只生成 .app
pnpm package:macos

# 额外生成 DMG
pnpm package:macos:dmg
```

脚本会依次执行：

1. `cargo build --release -p gitguard-cli`；
2. `pnpm --dir apps/desktop tauri build --bundles app`（内部会跑 `pnpm build`，即类型检查 + Vite 构建）；
3. 从 `Info.plist` 读取 `CFBundleExecutable`，确认主程序存在；
4. 把 `target/release/gitguard` 以 `0755` 安装到 `Contents/MacOS/gitguard`；
5. 对 CLI 与应用做 ad-hoc 重签名，并用 `codesign --verify --deep --strict` 校验；
6. 传 `--dmg` 时，用 `ditto` 组装「应用 + `/Applications` 软链」的暂存目录，再用 `hdiutil` 生成压缩镜像；
7. 打印产物路径与未公证警告。

## 4. 手动等价步骤

需要排查脚本时，可以直接执行同样的步骤：

```bash
cargo build --release -p gitguard-cli

pnpm --dir apps/desktop tauri build --bundles app

install -m 755 target/release/gitguard \
  target/release/bundle/macos/GitGuard.app/Contents/MacOS/gitguard

# 嵌入 CLI 后重新做 ad-hoc 签名，并校验 bundle 结构
codesign --force --sign - \
  target/release/bundle/macos/GitGuard.app/Contents/MacOS/gitguard
codesign --force --sign - target/release/bundle/macos/GitGuard.app
codesign --verify --deep --strict target/release/bundle/macos/GitGuard.app
```

为什么必须放在 `Contents/MacOS`：桌面端按以下顺序解析 CLI（见 `apps/desktop/src-tauri/src/commands.rs`）：

1. 环境变量 `GITGUARD_CLI_PATH`（必须是绝对路径且可执行）；
2. 主可执行文件同目录下的 `gitguard`。

`.app` 的主可执行文件是 `Contents/MacOS/gitguard-desktop`，所以 CLI 只能放在 `Contents/MacOS`；放进 `Contents/Resources` 找不到，登记仓库时会返回 `cli_binary_not_found`。

**不要直接用 `pnpm tauri build` 的 DMG 作为交付物**：配置里 `bundle.targets` 是 `all`，它会先生成 `.app` 再生成 DMG，但 DMG 里不包含后面才嵌入的 CLI。需要镜像时用 `pnpm package:macos:dmg`。

每次 `.app` 构建都会重建 bundle：`pnpm tauri build` 会覆盖已嵌入的 CLI，`pnpm package:macos` 会重新嵌入。改完代码后统一跑后者，不要在两次构建之间手工拼装。

## 5. 出包后验收

1. 启动应用：

   ```bash
   open target/release/bundle/macos/GitGuard.app
   ```

2. 在**临时仓库**里添加仓库并安装 Hook，检查 `.git/hooks/pre-push` 中的 CLI 绝对路径指向：

   ```text
   .../GitGuard.app/Contents/MacOS/gitguard hook pre-push --repository-id '<uuid>'
   ```

3. 在临时仓库执行一次真实推送：
   - 输入 `n` 或等待超时：推送失败，远端 ref 未变化；
   - 输入 `yes`：只由原 `git push` 完成一次推送，不重复推送。
4. 检查配置目录下的 `audit.jsonl`：进入确认流程写入 `request_created`，随后写入本次结果事件。
5. 验证 CLI 解析：
   - `GITGUARD_CLI_PATH` 指向不存在的文件或普通文本文件时，登记仓库返回 `cli_binary_not_found`；
   - 指向真实可执行文件时，Hook 使用该路径。
6. 移动应用位置后，已安装 Hook 里的绝对路径会失效，推送 fail-closed 被拒；应把应用放到最终位置后重新登记 / 安装 Hook。

验收只使用临时仓库与本地 bare remote，不访问真实远端，不读取或修改用户全局 Git 配置。

## 6. 版本号与架构

发版前对齐三处版本（当前均为 `0.1.0`）：

- `Cargo.toml` 的 `[workspace.package].version`
- `apps/desktop/package.json` 的 `version`
- `apps/desktop/src-tauri/tauri.conf.json` 的 `version`

改完让 Cargo 自动更新 `Cargo.lock`，不要手工编辑锁文件。

当前脚本只按本机架构构建。要支持 Intel 或 universal 需要额外准备 `x86_64-apple-darwin`、调整 CLI 的交叉编译与合并方式，并修改脚本里的产物路径；这些尚未实现，也没有验证记录。

## 7. 尚未具备（不要对外宣称）

- Developer ID 签名、hardened runtime、公证（notarization）与 stapling；
- DMG 的正式分发验证（当前环境 `hdiutil` 被拒，脚本的 `--dmg` 失败路径会明确报错）；
- 版本构建元数据与 SHA-256 校验值；
- 已知问题清单与发布清单（安装 / 升级 / 卸载与 Hook 恢复说明见 [安装、升级与卸载](GitGuard-安装升级与卸载.md)）；
- Linux 出包流程与 Windows 实现；
- 三平台真实环境验收记录。

在这些补齐之前，产物只能用于本机开发与内测，不能作为正式安装包对外分发。

## 8. 安全注意

- 当前 `.app` 只做 ad-hoc 重签名、未公证的本地构建；从网络下载的副本会被 Gatekeeper 拦截。不要通过关闭 Gatekeeper 或 `xattr -d com.apple.quarantine` 来「解决」分发问题，正确做法是 Developer ID 签名与公证。
- ad-hoc 重签名只保证 bundle 结构自洽，不提供身份，也不能替代 Developer ID；签名必须在嵌入 CLI **之后**进行，先签名再改 bundle 会让签名失效。
- Hook 脚本保存 CLI 的绝对路径，应用移动、重命名或删除后推送会 fail-closed 被拒，不会静默放行。
- 不要把 Token、私钥或含凭据的 URL 写进构建脚本、DMG 名称或文档。
- `audit.jsonl` 是普通本地文件，不是防篡改凭证；出包验收不能只看审计记录，必须同时确认远端 ref 的变化。
