#!/usr/bin/env bash
# 架构守卫：依赖方向与 lint 继承。
#
# 规则（docs/architecture.md D4 / §4.1）：
#   1. 只有 pholix-ui、pholix-platform、features/* 可以依赖 rune / rune-kit。
#   2. 领域 crate 不得依赖 features/*、pholix-ui、pholix-platform。
#   3. feature crate 之间不得互相依赖。
#   4. 每个 crate 必须 [lints] workspace = true。
#   5. 项目自有代码 100% Rust：src/crates/features 下不得出现 Kotlin/Java/Swift/ObjC/C/C++。
set -euo pipefail

cd "$(dirname "$0")/.."
status=0

fail() {
    printf 'arch-check: %s\n' "$*" >&2
    status=1
}

check_manifest() {
    local manifest=$1 dir rel
    dir=$(dirname "$manifest")
    rel=${dir#./}

    if ! awk '
        /^\[lints\]/ { in_lints = 1; next }
        /^\[/ { in_lints = 0 }
        in_lints && /^[[:space:]]*workspace[[:space:]]*=[[:space:]]*true/ { found = 1 }
        END { exit found ? 0 : 1 }
    ' "$manifest"; then
        fail "$rel 缺少 [lints] workspace = true"
    fi

    while IFS=$'\t' read -r dep line; do
        [ -n "$dep" ] || continue

        if { [ "$dep" = rune ] || [ "$dep" = rune-kit ] || [ "$dep" = rune-i18n ]; } &&
            [ "$rel" != "crates/pholix-ui" ] &&
            [ "$rel" != "crates/pholix-platform" ] &&
            [[ "$rel" != features/* ]]; then
            fail "$rel 依赖 $dep；只有 pholix-ui/pholix-platform/features 可以依赖 Rune"
        fi

        case "$line" in
            *'path = "'*)
                local path target
                path=$(printf '%s' "$line" | sed -n 's/.*path = "\([^"]*\)".*/\1/p')
                [ -n "$path" ] || continue
                target=$(cd "$dir/$path" 2>/dev/null && pwd -P) || {
                    fail "$rel 的路径依赖不存在: $path"
                    continue
                }
                target=${target#"$PWD"/}

                if [[ "$rel" == features/* && "$target" == features/* ]]; then
                    fail "$rel 依赖另一个 feature: $target"
                fi
                if [[ "$rel" == crates/pholix-* && ( "$target" == features/* ||
                    "$target" == crates/pholix-ui || "$target" == crates/pholix-platform ) ]]; then
                    fail "$rel 反向依赖 UI/平台层: $target"
                fi
                ;;
        esac
    done < <(awk '
        /^\[/ { section = $0; next }
        section ~ /dependencies\]$/ && /^[A-Za-z0-9_.-]+[[:space:]]*=/ {
            name = $1
            sub(/[[:space:]]*=.*/, "", name)
            print name "\t" $0
        }
    ' "$manifest")
}

while IFS= read -r foreign; do
    fail "非 Rust 源文件: ${foreign}（约定见 AGENTS.md）"
done < <(find src crates features android ios -type f \( \
    -name '*.kt' -o -name '*.java' -o -name '*.swift' -o -name '*.m' -o -name '*.mm' \
    -o -name '*.c' -o -name '*.cc' -o -name '*.cpp' \) 2>/dev/null)

for manifest in crates/pholix-*/Cargo.toml features/*/Cargo.toml; do
    [ -f "$manifest" ] || continue
    check_manifest "$manifest"
done

# 系统 WebView 的平台集合只允许有一种写法：新增平台时改一处、全仓同步，
# 否则某条路径（如 Linux）会悄悄落到「不支持」分支。
# 只检查提到 WebView 的源文件； 其它平台集合（如 macOS+iOS 的媒体后端）与此无关。
webview_pred='any(target_os = "macos", target_os = "windows", target_os = "linux", target_os = "ios", target_os = "android")'
webview_pred_flat=$(printf '%s' "$webview_pred" | tr -d ' \n')
while IFS= read -r file; do
    flat=$(tr -d ' \n\t' < "$file")
    case "$flat" in
        *"$webview_pred_flat"*) ;;
        *) fail "系统 WebView 平台集合与约定不一致: $file（应为 $webview_pred）" ;;
    esac
done < <(grep -rli 'webview' --include='*.rs' src crates features 2>/dev/null |
    xargs grep -l 'target_os = "ios"' 2>/dev/null)


if [ "$status" -ne 0 ]; then
    exit "$status"
fi
printf 'arch-check: ok (%s crates)\n' \
    "$(find crates features -mindepth 2 -maxdepth 2 -name Cargo.toml | wc -l | tr -d ' ')"
