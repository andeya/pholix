#!/usr/bin/env bash
# 单个真实 JAR 站点的进程内探针（开发用，不进默认 CI）。
#
# 用法：
#   bash scripts/jar-probe.sh <配置地址> <站点 key>     # 先跑过一次 sources-matrix（有抓取缓存）
#   bash scripts/jar-probe.sh <配置地址> <站点 key> <ext 原文>
#
# 从 target/sources-matrix/cache 的配置正文里取站点的 jar / api / ext，
# 找到已下载的 jar（target/sources-matrix/data/spider/jar/<sha256(url)>.jar），
# 再用 `pholix-jar` 的 `probe_real_jar` 测试跑 home → 分类 → 详情 → 播放。
# 依赖：bash、jq、shasum（macOS 自带）、cargo。

set -euo pipefail
cd "$(dirname "$0")/.."

CONFIG_URL="${1:?用法: bash scripts/jar-probe.sh <配置地址> <站点 key> [ext]}"
SITE_KEY="${2:?缺少站点 key}"
ROOT="$PWD/target/sources-matrix"
KEY=$(printf '%s' "$CONFIG_URL" | shasum -a 256 | cut -d' ' -f1)
CONFIG="$ROOT/cache/$KEY.txt"
if [ ! -f "$CONFIG" ]; then
  echo "没有抓取缓存：$CONFIG（先跑 bash scripts/sources-matrix.sh，或直接用 PHOLIX_JAR_PROBE=<jar>|<api>|<ext>）" >&2
  exit 2
fi

RESOLVED="$(jq -r --arg key "$SITE_KEY" --arg base "$CONFIG_URL" --arg base "$CONFIG_URL" '
  def resolve($base): . as $v | if ($v|test("^https?://")) or ($v|test("^csp_")) or ($v|test("^[{\\[]")) then $v
    else ($base | sub("#.*$";"") | sub("/[^/]*$";"/")) + ($v|sub("^\\./";"")) end;
  (.spider // "") as $spider |
  (.sites[] | select(.key == $key)) as $s |
  [$s.api // "", ($s.jar // $spider // ""), ($s.ext // "" | tostring)] | .[0], (.[1]|resolve($base)), (.[2]|resolve($base))' "$CONFIG")"
API=$(printf '%s\n' "$RESOLVED" | sed -n 1p)
JAR=$(printf '%s\n' "$RESOLVED" | sed -n 2p)
EXT=$(printf '%s\n' "$RESOLVED" | sed -n '3,$p')

if [ "$#" -gt 2 ]; then EXT="$3"; fi
JAR_URL="${JAR%%;md5;*}"
JAR_PATH="$ROOT/data/spider/jar/$(printf '%s' "$JAR_URL" | shasum -a 256 | cut -d' ' -f1).jar"
if [ ! -f "$JAR_PATH" ]; then
  echo "jar 未缓存，下载：$JAR_URL" >&2
  mkdir -p "$(dirname "$JAR_PATH")"
  curl -fsSL --max-time 120 -A 'okhttp/3.15' "$JAR_URL" -o "$JAR_PATH" || { echo "下载失败" >&2; exit 3; }
fi

# ext 是远端地址时取回正文（配置缓存优先）。
case "$EXT" in
  http://*|https://*)
    EKEY=$(printf '%s' "$EXT" | shasum -a 256 | cut -d' ' -f1)
    if [ -f "$ROOT/cache/$EKEY.txt" ]; then EXT=$(cat "$ROOT/cache/$EKEY.txt"); else EXT=$(curl -fsSL --max-time 60 "$EXT" || true); fi
    ;;
esac

echo "api=$API jar=$JAR_PATH ext=${EXT:0:80}" >&2
PHOLIX_JAR_PROBE="$JAR_PATH|$API|$EXT" cargo test -p pholix-jar --test jar_spider probe_real_jar -- --ignored --nocapture "${@:4}"
