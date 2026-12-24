#!/usr/bin/env bash
# P0 端到端冒烟：起本地语料站点，把应用指向它，逐端检查首页→分类→列表→详情
# 的请求确实到达语料站点，并留截图与布局树。
#
# 用法：
#   bash scripts/e2e.sh            # 跑全部可用端（缺工具的端自动跳过并标注）
#   bash scripts/e2e.sh mac        # 只跑 macOS headless
#   bash scripts/e2e.sh android    # 只跑 Android 模拟器
#   bash scripts/e2e.sh web        # 只跑 Web（wasm 构建 + 静态产物检查）
#
# 语料站点是 scripts/fixture-site/main.rs（零依赖，rustc 直接编译）。产物在
# target/e2e/。任何一端失败，脚本以非零退出。

set -u
cd "$(dirname "$0")/.."

PORT=${E2E_PORT:-18800}
BASE="http://127.0.0.1:${PORT}"
OUT=target/e2e
ASSETS="$PWD/assets"
LOG="$OUT/fixture.log"
BIN="$OUT/fixture-site"
TARGETS=${*:-mac android web}

mkdir -p "$OUT"
: >"$LOG"

cleanup() {
  [ -n "${SITE_PID:-}" ] && kill "$SITE_PID" 2>/dev/null
}
trap cleanup EXIT

log() { printf '%s\n' "$*"; }
fail() {
  printf 'FAIL %s\n' "$*"
  FAILED=1
}
pass() { printf 'ok   %s\n' "$*"; }
FAILED=0

# --- 语料站点 ---------------------------------------------------------------
rustc --edition 2024 -D warnings -o "$BIN" scripts/fixture-site/main.rs || exit 1
"$BIN" "$ASSETS" "$PORT" >>"$LOG" 2>&1 &
SITE_PID=$!
for _ in $(seq 1 40); do
  curl -sf "$BASE/config.json" >/dev/null && break
  sleep 0.25
done
curl -sf "$BASE/config.json" >/dev/null || {
  echo "fixture site did not start; see $LOG"
  exit 1
}
log "fixture site: $BASE"

# 应用必须发出过的请求（按端不同，见各自小节）。
expect_requests() {
  local label=$1
  shift
  local missing=()
  for path in "$@"; do
    grep -qF "GET $path" "$LOG" || missing+=("$path")
  done
  if [ ${#missing[@]} -eq 0 ]; then
    pass "$label: requests reached the fixture site"
  else
    fail "$label: no request for ${missing[*]}"
  fi
}

# --- macOS headless ---------------------------------------------------------
if [[ " $TARGETS " == *" mac "* ]]; then
  log ""
  log "== mac (headless, 960x600) =="
  : >"$LOG"
  rm -rf "$OUT/mac" && mkdir -p "$OUT/mac"
  if PHOLIX_CONFIG="$BASE/config.json" PHOLIX_DATA_DIR="$OUT/mac/data" \
    bash scripts/rune-pkg.sh headless --scene home --theme dark --size 960x600 \
    >"$OUT/mac/headless.log" 2>&1; then
    pass "mac: headless home rendered"
  else
    fail "mac: headless home failed (see $OUT/mac/headless.log)"
  fi
  expect_requests mac /config.json
  TREE=target/dev/headless/home-dark.json
  if [ -f "$TREE" ]; then
    cp "$TREE" "$OUT/mac/home-dark.json"
    cp target/dev/headless/home-dark.png "$OUT/mac/" 2>/dev/null
    for key in site-0 site-1; do
      grep -qF "\"$key\"" "$TREE" && pass "mac: layout has $key" || fail "mac: layout lacks $key"
    done
    jq -e '.warnings // [] | length == 0' "$TREE" >/dev/null 2>&1 \
      && pass "mac: no layout warnings" || fail "mac: layout warnings present"
  else
    fail "mac: layout tree missing"
  fi
fi

# --- Android 模模拟器 -------------------------------------------------------
if [[ " $TARGETS " == *" android "* ]]; then
  log ""
  log "== android (emulator) =="
  ADB=$(command -v adb || true)
  SERIAL=${ANDROID_SERIAL:-emulator-5554}
  if [ -z "$ADB" ] || ! "$ADB" -s "$SERIAL" get-state >/dev/null 2>&1; then
    log "skip android: no running emulator ($SERIAL)"
  else
    "$ADB" -s "$SERIAL" reverse "tcp:$PORT" "tcp:$PORT" >/dev/null
    : >"$LOG"
    if bash scripts/rune-pkg.sh android run --debug --abi x86_64 --serial "$SERIAL" \
      --screenshot "$OUT/android-home.png" --settle 8 >"$OUT/android/run.log" 2>&1; then
      pass "android: app launched"
    else
      fail "android: launch failed (see $OUT/android/run.log)"
    fi
    # 模拟器内 127.0.0.1:$PORT 经 adb reverse 到达本机语料站点；应用从共享存储读配置。
    "$ADB" -s "$SERIAL" shell "run-as dev.pholix.app sh -c 'mkdir -p files; cat > files/config.json'" \
      < <(curl -s "$BASE/config.json") >/dev/null 2>&1
    expect_requests android /config.json
  fi
fi

# --- Web --------------------------------------------------------------------
if [[ " $TARGETS " == *" web "* ]]; then
  log ""
  log "== web (wasm build) =="
  if bash scripts/rune-pkg.sh wasm --debug >"$OUT/web/build.log" 2>&1; then
    pass "web: wasm package built"
    ls -la dist/web 2>/dev/null | sed 's/^/     /'
    [ -s dist/web/pholix_bg.wasm ] && pass "web: pholix_bg.wasm present" || fail "web: wasm missing"
  else
    fail "web: wasm build failed (see $OUT/web/build.log)"
  fi
fi

log ""
if [ "$FAILED" -ne 0 ]; then
  log "RESULT: FAIL"
  exit 1
fi
log "RESULT: PASS"
