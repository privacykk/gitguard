#!/usr/bin/env bash
# 构建可运行的 macOS .app，并把 gitguard CLI 放进 Contents/MacOS。
#
# 这里只做本地可运行包；Developer ID 签名、公证、SHA-256 与安装/升级/卸载
# 文档仍是路线图 M9 的未实现项，产物不能当作可对外分发的正式安装包。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="GitGuard"
APP="$ROOT/target/release/bundle/macos/$APP_NAME.app"
CLI="$ROOT/target/release/gitguard"
PACKAGE_DIR="$ROOT/target/package"

usage() {
    cat <<'EOF'
用法：bash scripts/package-macos.sh [--dmg]

构建 GitGuard.app，并把 gitguard CLI 放进 Contents/MacOS。

  --dmg   额外生成 DMG（需要 hdiutil 可用）
  -h      显示本帮助
EOF
}

WANT_DMG=0
for arg in "$@"; do
    case "$arg" in
        --dmg)
            WANT_DMG=1
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            printf '未知参数：%s\n' "$arg" >&2
            usage >&2
            exit 2
            ;;
    esac
done

fail() {
    printf '出包失败：%s\n' "$1" >&2
    exit 1
}

if [ "$(uname -s)" != "Darwin" ]; then
    fail "当前只支持 macOS；Linux 与 Windows 的打包尚未验证。"
fi

for tool in cargo pnpm; do
    command -v "$tool" >/dev/null 2>&1 || fail "找不到 $tool，请先按 README 准备环境。"
done

if [ ! -d "$ROOT/node_modules" ]; then
    fail "缺少 node_modules，请先执行 pnpm install --frozen-lockfile。"
fi

cd "$ROOT"

printf '==> 1/4 构建 release CLI\n'
cargo build --release -p gitguard-cli
[ -x "$CLI" ] || fail "没有生成可执行的 CLI：$CLI"

printf '==> 2/4 构建桌面端 .app（不生成 DMG）\n'
# 配置里的 targets 是 all；这里显式只要 app，避免启动 Tauri 的 DMG 流程。
# Tauri 的 DMG 在 app 生成后直接打包，无法插入 CLI；需要 DMG 时用 --dmg，
# 由本脚本在嵌入 CLI 之后重新组装。
pnpm --dir apps/desktop tauri build --bundles app

[ -d "$APP" ] || fail "没有生成应用包：$APP"
PLIST="$APP/Contents/Info.plist"
[ -f "$PLIST" ] || fail "应用包缺少 Info.plist：$PLIST"
MAIN_BIN_NAME="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$PLIST")"
[ -n "$MAIN_BIN_NAME" ] || fail "Info.plist 里没有 CFBundleExecutable"
MAIN_BIN="$APP/Contents/MacOS/$MAIN_BIN_NAME"
[ -x "$MAIN_BIN" ] || fail "应用主可执行文件不存在或不可执行：$MAIN_BIN"

printf '==> 3/4 嵌入 gitguard CLI\n'
# 桌面端按 GITGUARD_CLI_PATH → 主可执行文件同目录的 gitguard 查找 CLI，
# 所以必须放在 Contents/MacOS，而不是 Contents/Resources。
install -m 755 "$CLI" "$APP/Contents/MacOS/gitguard"
[ -x "$APP/Contents/MacOS/gitguard" ] || fail "CLI 嵌入失败：$APP/Contents/MacOS/gitguard"

printf '==> 4/4 ad-hoc 重签名并校验\n'
# 嵌入 CLI 后 Tauri 留下的 linker-signed 签名不再覆盖整个 bundle；这里做
# ad-hoc 重签名让 codesign 校验通过。它不提供任何身份，也不等于可分发签名。
command -v codesign >/dev/null 2>&1 || fail "找不到 codesign。"
codesign --force --sign - "$APP/Contents/MacOS/gitguard" >/dev/null 2>&1 \
    || fail "CLI 的 ad-hoc 签名失败。"
codesign --force --sign - "$APP" >/dev/null 2>&1 \
    || fail "应用的 ad-hoc 重签名失败。"
codesign --verify --deep --strict "$APP" >/dev/null 2>&1 \
    || fail "重签名后 codesign 校验未通过。"

VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$PLIST")"

if [ "$WANT_DMG" -eq 1 ]; then
    command -v hdiutil >/dev/null 2>&1 || fail "找不到 hdiutil，无法生成 DMG。"
    STAGE="$PACKAGE_DIR/dmg-stage"
    case "$STAGE" in
        "$PACKAGE_DIR"/*) ;;
        *) fail "拒绝清理意外路径：$STAGE" ;;
    esac
    mkdir -p "$PACKAGE_DIR"
    rm -rf -- "$STAGE"
    mkdir -p "$STAGE"
    /usr/bin/ditto "$APP" "$STAGE/$APP_NAME.app"
    ln -s /Applications "$STAGE/Applications"

    DMG="$PACKAGE_DIR/${APP_NAME}_${VERSION}_$(uname -m).dmg"
    rm -f -- "$DMG"
    if ! hdiutil create -volname "$APP_NAME" -srcfolder "$STAGE" -ov -format UDZO "$DMG"; then
        fail "hdiutil 生成 DMG 失败；请在普通终端重试，并确认磁盘镜像权限可用。"
    fi
    printf 'DMG：%s\n' "$DMG"
fi

printf '\n应用包：%s\n' "$APP"
printf '主程序：%s\n' "$MAIN_BIN"
printf 'CLI：   %s\n' "$APP/Contents/MacOS/gitguard"

cat <<'EOF'

警告：
- 当前产物只做了 ad-hoc 重签名、未公证，不能直接对外分发。
- Hook 脚本会写入 CLI 的绝对路径；请先把应用放到最终位置，再在桌面端登记仓库。
  之后移动或重命名应用，已安装的 Hook 会因路径失效而 fail-closed。
EOF
