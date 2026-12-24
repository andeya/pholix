#!/usr/bin/env bash
# 质量度量：分层守卫 + 复杂度（crapper）+ 重复度（dryer）。
#
# 计划见 docs/architecture-plan.md §4 P0。默认只报告，不因数字未达标而失败；
# 硬规则（依赖方向 / lints / 无非 Rust 源文件）由 arch-check 决定退出码。
#
#   bash scripts/quality.sh                  # 报告 + 摘要
#   bash scripts/quality.sh --baseline FILE  # 另把摘要写入 FILE，供后续阶段对比
set -euo pipefail
cd "$(dirname "$0")/.."

baseline=""
if [ "${1:-}" = "--baseline" ]; then
    baseline=${2:?--baseline 需要文件路径}
fi

for tool in crapper dryer; do
    command -v "$tool" > /dev/null || {
        printf 'quality: 缺少 %s（见 docs/architecture-plan.md）\n' "$tool" >&2
        exit 2
    }
done

bash scripts/arch-check.sh

# 阶段 1：crapper 表头之后、CC 列（第 3 列）> 10 的行。
cc_report=$(crapper --no-coverage -s src -s crates 2>&1 || true)
cc_over=$(printf '%s\n' "$cc_report" | awk '
    /^Function/ { header = 1; next }
    header && NF >= 5 && $3 ~ /^[0-9]+$/ && $3 + 0 > 10 { count++ }
    END { print count + 0 }')
cc_top=$(printf '%s\n' "$cc_report" | awk '
    /^Function/ { header = 1; next }
    header && NF >= 5 && $3 ~ /^[0-9]+$/ && $3 + 0 > 10 && shown < 20 { print; shown++ }')

dup_report=$(dryer src crates 2>&1 || true)
dup_all=$(printf '%s\n' "$dup_report" | awk '/DUPLICATE score/ { n++ } END { print n + 0 }')
dup_high=$(printf '%s\n' "$dup_report" | awk '/DUPLICATE score=0\.9/ { n++ } END { print n + 0 }')
dup_top=$(printf '%s\n' "$dup_report" | awk '
    /DUPLICATE score=0\.9/ && blocks < 3 { show = 3; blocks++ }
    show > 0 { print; show-- }')

# 输出一次成文：管道里用 head 会在 set -o pipefail 下以 SIGPIPE 杀掉脚本。
printf '\n== CC > 10（%s 个函数）==\n%s\n' "$cc_over" "$cc_top"
printf '\n== 重复度（>=0.80: %s 组；>=0.90: %s 组）==\n%s\n' "$dup_all" "$dup_high" "$dup_top"

summary=$(printf 'cc_over_10=%s dup_ge_080=%s dup_ge_090=%s' "$cc_over" "$dup_all" "$dup_high")
printf '\n== 摘要 ==\n%s\n' "$summary"

if [ -n "$baseline" ]; then
    printf '%s\n' "$summary" > "$baseline"
    printf 'quality: 基线写入 %s\n' "$baseline"
fi
