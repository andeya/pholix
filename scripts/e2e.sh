#!/usr/bin/env bash
# P0 端到端冒烟：起本地语料站点，把应用指向它，逐端检查。
#
# 用法：
#   bash scripts/e2e.sh            # 跑全部可用端（缺工具的端自动跳过并标注）
#   bash scripts/e2e.sh mac        # 只跑 macOS
#   bash scripts/e2e.sh android    # 只跑 Android 模拟器
#   bash scripts/e2e.sh web        # 只跑 Web（wasm 构建与产物检查）
#
# 各端检查什么（依据见 docs/evidence/「下一步计划」P0.2）：
#   mac      真实点击链路（cargo test fixture_site_end_to_end）+ headless 首屏
#   android  构建、安装、启动，并确认应用从语料站点取到了配置
#   web      wasm 能构建且产物齐全；浏览器内交互本机无自动化，不在此覆盖
#
# 语料站点是 scripts/fixture-site/（零依赖）。产物在 target/e2e/。任何一端失败，
# 脚本以非零退出。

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
pass() { printf 'ok   %s\n' "$*"; }
fail() {
  printf 'FAIL %s\n' "$*"
  FAILED=1
}
skip() { printf 'skip %s\n' "$*"; }
FAILED=0

# --- 语料站点 ---------------------------------------------------------------
if curl -sf --max-time 1 "$BASE/config.json" >/dev/null 2>&1; then
  echo "port $PORT already answers; stop that process or set E2E_PORT to a free port"
  exit 1
fi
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

# 语料站点是否收到过这些路径（只比对路径，忽略查询串）。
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

# --- macOS ------------------------------------------------------------------
if [[ " $TARGETS " == *" mac "* ]]; then
  log ""
  log "== mac =="

  # 1) 真实点击链路：配置 → 三个站点规则（XML/JSON/ Demo JS）→ 每页点击与返回。
  if cargo test -p pholix-app --lib fixture_site >"$OUT/mac-e2e.log" 2>&1; then
    pass "mac: fixture site end-to-end and click matrix passed"
  else
    fail "mac: fixture site tests failed (see $OUT/mac-e2e.log)"
  fi
  # 进程内语料站点的请求由测试自身断言（`site.requested("/demo.js")` 等）。

  # 2) headless 首屏：http 配置地址先进入「选择点播配置」页（按 Enter 才载入，
  #    headless 不能按键，所以这里断言的是选择页，而不是站点）。
  : >"$LOG"
  if PHOLIX_CONFIG="$BASE/config.json" PHOLIX_DATA_DIR="$OUT/mac-data" \
    bash scripts/rune-pkg.sh headless --scene home-depot --theme dark --size 960x600 \
    >"$OUT/mac-headless.log" 2>&1; then
    pass "mac: headless home rendered"
  else
    fail "mac: headless home failed (see $OUT/mac-headless.log)"
  fi
  expect_requests mac /config.json
  TREE=target/dev/headless/home-depot-dark.json
  if [ -f "$TREE" ]; then
    mkdir -p "$OUT/mac"
    cp "$TREE" "$OUT/mac/home-depot-dark.json"
    cp target/dev/headless/home-depot-dark.png "$OUT/mac/" 2>/dev/null
    grep -qF '"depot-0"' "$TREE" \
      && pass "mac: remote config shows the depot page" \
      || fail "mac: depot page not rendered"
    jq -e '(.warnings // []) | length == 0' "$TREE" >/dev/null 2>&1 \
      && pass "mac: no layout warnings" || fail "mac: layout warnings present"
  else
    fail "mac: layout tree missing"
  fi
fi

# --- Android 模拟器 ---------------------------------------------------------
if [[ " $TARGETS " == *" android "* ]]; then
  log ""
  log "== android (emulator) =="
  ADB=$(command -v adb || true)
  SERIAL=${ANDROID_SERIAL:-emulator-5554}
  if [ -z "$ADB" ] || ! "$ADB" -s "$SERIAL" get-state >/dev/null 2>&1; then
    skip "android: no running emulator ($SERIAL)"
  else
    # 设备内的 127.0.0.1:$PORT 经 adb reverse 到达本机语料站点。
    "$ADB" -s "$SERIAL" reverse "tcp:$PORT" "tcp:$PORT" >/dev/null

    # 应用启动时读配置。清单未声明存储权限，用 /data/local/tmp（adb push 可写、0666 可读），
    # 这是 config_candidates 里的设备路径之一；先清掉私有目录里的旧配置以免抢先命中。
    adb_shell() { "$ADB" -s "$SERIAL" shell "$@"; }
    adb_shell run-as dev.pholix.app rm -f files/config.json >/dev/null 2>&1 || true

    mkdir -p "$OUT/android"
    curl -s "$BASE/config.json" >"$OUT/android/config.json"
    if "$ADB" -s "$SERIAL" push "$OUT/android/config.json" /data/local/tmp/pholix-config.json \
        >"$OUT/android-config.log" 2>&1; then
      pass "android: fixture config pushed to /data/local/tmp"
    else
      fail "android: could not push the fixture config (see $OUT/android-config.log)"
    fi

    # 构建 + 安装（不启动），随后冷启动，保证启动时配置已在。
    if bash scripts/rune-pkg.sh android --debug --abi x86_64 >"$OUT/android-build.log" 2>&1; then
      pass "android: apk built"
    else
      fail "android: build failed (see $OUT/android-build.log)"
    fi
    APK=dist/android/pholix-app-x86_64.apk
    if "$ADB" -s "$SERIAL" install -r "$APK" >"$OUT/android-install.log" 2>&1; then
      pass "android: apk installed"
    else
      fail "android: install failed (see $OUT/android-install.log)"
    fi

    adb_shell am force-stop dev.pholix.app >/dev/null 2>&1 || true
    if adb_shell monkey -p dev.pholix.app -c android.intent.category.LAUNCHER 1 \
        >"$OUT/android-run.log" 2>&1; then
      pass "android: app launched"
    else
      fail "android: launch failed (see $OUT/android-run.log)"
    fi

    # 软件渲染下 Rust 运行时初始化要十秒级，太早发键会被丢弃：先等进程起来再等首帧。
    for _ in $(seq 1 30); do
      adb_shell pidof dev.pholix.app >/dev/null 2>&1 && break
      sleep 1
    done
    sleep 8
    "$ADB" -s "$SERIAL" exec-out screencap -p >"$OUT/android-home.png" || true

    # 真实交互：方向键把焦点移到站点卡、Enter 打开；偶发丢键时重试直到站点 API 被请求。
    opened=""
    for attempt in 1 2 3 4 5 6; do
      for _ in 1 2 3; do adb_shell input keyevent KEYCODE_DPAD_DOWN >/dev/null 2>&1; done
      adb_shell input keyevent KEYCODE_ENTER >/dev/null 2>&1
      sleep 4
      if grep -q '/xml/api' "$LOG" 2>/dev/null; then opened=1; break; fi
    done
    "$ADB" -s "$SERIAL" exec-out screencap -p >"$OUT/android-site.png" || true
    if [ -n "$opened" ]; then
      pass "android: selected a fixture site and fetched its home"
    fi

    # 应用读的是本地配置，因此不请求 /config.json；打开站点后才请求站点 API。
    # 焦点在两张卡片间的落点取决于设备与丢键，XML 站（/xml/api）与 JSON 站（/json/api）都算通过。
    if grep -qE 'GET /(xml|json)/api' "$LOG" 2>/dev/null; then
      pass "android: requests reached the fixture site"
    else
      fail "android: no site api request reached the fixture site"
    fi
  fi
fi

# --- Web --------------------------------------------------------------------
if [[ " $TARGETS " == *" web "* ]]; then
  log ""
  log "== web =="
  if bash scripts/rune-pkg.sh wasm --debug >"$OUT/web-build.log" 2>&1; then
    pass "web: wasm package built"
    ls -la dist/web 2>/dev/null | sed 's/^/     /'
    [ -s dist/web/pholix_bg.wasm ] \
      && pass "web: pholix_bg.wasm present" || fail "web: wasm missing"
  else
    fail "web: wasm build failed (see $OUT/web-build.log)"
  fi
  skip "web: in-browser interaction is not automated on this machine"
fi

log ""
if [ "$FAILED" -ne 0 ]; then
  log "RESULT: FAIL"
  exit 1
fi
log "RESULT: PASS"
