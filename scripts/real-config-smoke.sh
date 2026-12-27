#!/usr/bin/env bash
# 真实外源配置冒烟（手动 / 夜间任务，不进入默认 CI 与 golden）。
#
# 默认使用 / 生态里含直连普通站点的两份社区配置；也可以显式传入配置地址或本地文件：
#   bash scripts/real-config-smoke.sh
#   bash scripts/real-config-smoke.sh https://example.com/config.json local-config.json
#   SKIP_HEADLESS=1 bash scripts/real-config-smoke.sh
#
# 每个配置验证三件事：
#   1. JSON 是合法的点播配置且站点非空；
#   2. real_config_smoke（`--ignored`）解析配置、渲染首页，并从一个直连普通站点
#      真实拉取首页（至少一个站点可用即通过，失效站点只打印）；
#   3. headless 首页渲染出站点卡与搜索入口，且无布局 warning。
#
# 依赖：curl、jq、cargo；需要网络。外源站点随时可能失效或限流，结果只作冒烟参考。

set -euo pipefail
cd "$(dirname "$0")/.."

OUT=target/real-config
mkdir -p "$OUT"

if [ "$#" -gt 0 ]; then
  URLS=("$@")
else
  URLS=(
    "https://raw.githubusercontent.com/qist/tvbox/master/jsm.json"
    "https://raw.githubusercontent.com/qist/tvbox/master/0821.json"
  )
fi

for url in "${URLS[@]}"; do
  name=$(basename "$url")
  file="$OUT/$name"
  echo "== $url"
  case "$url" in
    http://* | https://*)
      curl -fsSL --connect-timeout 10 --max-time 40 "$url" -o "$file"
      ;;
    *)
      cp "$url" "$file"
      ;;
  esac
  jq -e '(.sites | type == "array") and (.sites | length > 0)' "$file" >/dev/null \
    || { echo "not a VOD config with sites: $file"; exit 1; }
  echo "sites: $(jq '.sites | length' "$file")"

  PHOLIX_REAL_CONFIG="$file" \
    cargo test -p pholix-app --lib real_config_smoke -- --ignored --nocapture

  if [ "${SKIP_HEADLESS:-0}" != "1" ]; then
    render="$OUT/$name.render"
    data="$OUT/data-$name"
    rm -rf "$render" "$data"
    mkdir -p "$data"
    PHOLIX_CONFIG="$file" PHOLIX_DATA_DIR="$data" \
      bash scripts/rune-pkg.sh headless --scene home --theme dark --size 960x600 -o "$render" >/dev/null
    tree="$render/headless/home-dark.json"
    jq -e '(.warnings // []) | length == 0' "$tree" >/dev/null \
      || { echo "layout warnings in $tree"; exit 1; }
    grep -q '"home-search"' "$tree" || { echo "home did not render the search entry in $tree"; exit 1; }
    echo "ok headless: $render/headless/home-dark.png"
  fi
done
