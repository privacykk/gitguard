# GitGuard 安装、升级与卸载

> 状态：当前没有签名安装包或安装器，**安装 = 本机构建并打开 `.app` + 在应用内登记仓库**；升级靠替换应用包，卸载需要先在应用里移除仓库（卸载 Hook）。Developer ID 签名、公证、SHA-256 与三平台验收仍未实现，见 [出包与发布](GitGuard-出包与发布.md) 与路线图 M8/M9。
>
> 本文只描述当前代码真实支持的动作。Windows 未实现，Linux 只验证过源码运行，出包流程未验证。

## 1. 安装

1. 按 [出包与发布](GitGuard-出包与发布.md) 构建应用包（macOS）：

   ```bash
   pnpm package:macos
   open target/release/bundle/macos/GitGuard.app
   ```

   脚本会把 `gitguard` CLI 嵌进 `GitGuard.app/Contents/MacOS/gitguard`。桌面端只在该目录（或 `GITGUARD_CLI_PATH` 指向的可执行文件）查找 CLI，缺了会返回 `cli_binary_not_found`，也就装不上 Hook。

2. 首次启动会创建配置目录（macOS `~/Library/Application Support/dev.gitguard.desktop/`，Linux `$XDG_CONFIG_HOME/dev.gitguard.desktop/`），里面是 `config.json`、`audit.jsonl` 与 `ipc/` 子目录。
3. 在「仓库管理」里添加仓库并选择是否启用保护。添加动作会：
   - 在仓库里安装 `pre-push` Hook（已有外来 Hook 时先备份为 `pre-push.gitguard-backup` 再链式调用）；
   - 记录登记信息与 remote 快照；
   - 写入 `hook_installed` 审计事件。

GitGuard 不会扫描磁盘，也不会给未登记的仓库安装 Hook。未登记仓库是否拦截由「安全策略」里的全局默认决定（默认关闭）。

## 2. 升级

1. 用新构建替换旧 `.app`（保持同一个路径，Hook 里保存的 CLI 绝对路径才不会失效）。
2. 旧 Hook 一般能继续工作；如果脚本版本落后，总览页与仓库列表会显示「版本落后（需重新安装升级）」。
3. 对需要升级的仓库重新「添加」一次即可就地重写脚本（不会重复备份、不会改仓库开关）。GitGuard 不主动重写用户仓库里的脚本。
4. 配置文件与审计文件在升级中保留；配置结构新增字段都有默认值，旧配置可以直接读入。

## 3. 卸载（推荐顺序）

1. **先在应用里逐个移除仓库**：仓库管理 → 该仓库的「移除」→ 二次确认。
   - 成功：调用 `gitguard_hook::uninstall_hook`，有备份则把用户原来的 `pre-push` 还原回去，没有备份则删除 GitGuard 自己写的脚本；随后删除登记记录并写入 `hook_removed` 审计事件。
   - 失败（Hook 被其它工具替换、标记行或调用行被删改、文件不可写）：提示 `hook_uninstall_failed`，**登记记录保留**，不会删除一个不是 GitGuard 写的 Hook。按第 4 节手工处理后再移除。
2. 退出应用。
3. 删除 `GitGuard.app`。
4. 可选：删除配置目录（见第 6 节的路径表）。删除前注意：
   - `config.json` 里的 remote 快照保存的是**未脱敏的 push URL**，可能包含内嵌凭据；
   - `audit.jsonl` 是普通本地文件（权限 `0600`），不是防篡改凭证，但可能含仓库路径与 remote 信息。
   如果不再使用 GitGuard，建议一并删除；如果要保留排障记录，请自行备份后再删。

## 4. 手工恢复 Hook

只在应用无法完成卸载时使用。操作前先备份当前的 `.git/hooks/pre-push`。

- **存在 `pre-push.gitguard-backup`**（安装前已有用户 Hook）：

  ```bash
  cd <仓库>/.git/hooks
  rm -f pre-push
  mv pre-push.gitguard-backup pre-push
  chmod +x pre-push
  ```

  然后确认脚本内容是用户自己的 Hook，并实际验证一次推送。

- **不存在备份**（安装前没有 Hook）：确认 `pre-push` 含 GitGuard 的标记行与 `hook pre-push` 调用行后再删除；不要删除来源不明的脚本。

如果 Hook 目录由 `core.hooksPath` 指向共享目录，要处理的是 `git rev-parse --git-path hooks` 解析出来的那个路径，而不是 `<仓库>/.git/hooks`。

## 5. 残留与 fail-closed 行为

- **直接删除应用但没卸 Hook**：Hook 里保存的 CLI 绝对路径失效，下一次推送会以非零退出码被拒绝（GitGuard 不会静默放行），按第 4 节恢复或删除 Hook 即可。
- **移动 / 重命名应用**：同上，Hook 里的绝对路径失效；把应用放回原位置，或重新登记仓库以重写脚本。
- **共享 `core.hooksPath` 目录**：卸载只处理该仓库解析出的 Hook 路径；其它使用同一目录的仓库不受影响，但也意味着它们的保护仍在原处。
- **审计与诊断文件**：删除应用不会自动清理，按第 6 节手动处理。

## 6. 文件与目录

| 内容 | 位置 |
| --- | --- |
| 应用（macOS） | `target/release/bundle/macos/GitGuard.app`（本地构建） |
| 配置（macOS / Linux） | `~/Library/Application Support/dev.gitguard.desktop/config.json` / `$XDG_CONFIG_HOME/dev.gitguard.desktop/config.json` |
| 审计 | 同配置目录下的 `audit.jsonl` |
| IPC socket（运行时） | 同配置目录下的 `ipc/gitguard.sock`（目录 `0700`、文件 `0600`，退出应用后可能残留，重启会复用/清理） |
| 诊断导出 | 同配置目录下的 `diagnostics-<毫秒时间戳>.txt` |
| 仓库 Hook | `<git-dir>/hooks/pre-push`（尊重 `core.hooksPath`），备份为 `pre-push.gitguard-backup` |

## 7. 尚未具备（不要对外宣称）

- 签名安装包、自动安装器与自动卸载器；Developer ID 签名、hardened runtime、公证与 stapling；
- SHA-256 校验值、版本构建元数据、已知问题清单与发布清单；
- Linux 出包流程、Windows 实现与三平台真实环境验收记录；
- 卸载时自动清理配置目录、审计与残留 socket。