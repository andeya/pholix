#!/usr/bin/env bash
# 真实内容源全量扫描（手动 / 夜间任务，不进默认 CI 与 golden）。
#
# 用法：
#   bash scripts/sources-matrix.sh                 # 全部 80 条，抓取缓存后逐站点探测
#   bash scripts/sources-matrix.sh 5               # 只跑前 5 条（先验证管道）
#   PHOLIX_SOURCES_MATCH=de5.net bash scripts/sources-matrix.sh
#   PHOLIX_SOURCES_SKIP_PROBE=1 bash scripts/sources-matrix.sh   # 只抓取+解析配置
#
# 产物：target/sources-matrix/report.json 与 report.md（cache/ 为抓取缓存）。
# 依赖：cargo；需要外网。外源随时失效或限流，结论只作冒烟参考。

set -euo pipefail
cd "$(dirname "$0")/.."

ROOT="$PWD/target/sources-matrix"
mkdir -p "$ROOT/cache" "$ROOT/data"
export PHOLIX_SOURCES_MATRIX="$ROOT"
export PHOLIX_DATA_DIR="$ROOT/data"

if [ "$#" -gt 0 ]; then
  export PHOLIX_SOURCES_LIMIT="$1"
  shift
fi

cargo test -p pholix-app --lib sources_matrix -- --ignored --nocapture "$@"
echo "report: $ROOT/report.md"
