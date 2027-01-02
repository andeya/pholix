#!/usr/bin/env bash
# 装真机包并立刻拉起，失败时把崩溃栈打出来。
# 为什么不用 `adb install -r`：MagicOS/鸿蒙等设备上的增量安装（`Performing Incremental Install`）
# 会在会话被系统掐断时留下半个包——图标在、点开没反应。这里强制走整包安装。
# `adb devices` 状态对不上时给下一步操作，而不是只报「没设备」。
device_help() {
  case "${1:-}" in
    unauthorized)
      cat >&2 <<'HELP'
手机已在 adb 里，但没授权：在手机上打开「开发者选项 → USB 调试」，
插着线后等「允许 USB 调试吗」弹窗，勾选「一律允许」再点允许。
没弹窗时把 USB 模式从「仅充电」改成「传输文件/传输图片」，再拔插一次。
HELP
      ;;
    offline)
      echo "手机处于 offline：拔插一次数据线，或 adb kill-server 后重试。" >&2
      ;;
    "")
      cat >&2 <<'HELP'
adb 里看不到手机：先确认开发者选项里「USB 调试」已开、USB 模式是「传输文件」，
数据线支持数据传输（有些充电线只有电源），再拔插一次。荣耀/鸿蒙还需要打开
「USB 安装」开关，否则装包会被系统拦。
HELP
      ;;
  esac
}

set -euo pipefail

# 设备选择：默认不要模拟器（`emulator-5554` 之类），否则插着手机也会装到模拟器上、手机没反应。
devices=$(adb devices | awk 'NR > 1 && NF >= 2 {print $1, $2}')
if [ -n "${1:-}" ]; then
  serial=$1
  state=$(printf '%s\n' "$devices" | awk -v want="$serial" '$1 == want {print $2}')
  if [ "$state" != "device" ]; then
    echo "设备 $serial 当前状态：${state:-未连接}" >&2
    device_help "$state"
    exit 1
  fi
else
  serial=$(printf '%s\n' "$devices" | awk '$2 == "device" && $1 !~ /^emulator-/ {print $1; exit}')
  if [ -z "$serial" ]; then
    echo "没有可用真机：adb devices 里只有模拟器或没有已授权设备" >&2
    device_help "$(printf '%s\n' "$devices" | awk 'NF >= 2 {print $2; exit}')"
    echo "确有需要装模拟器时：bash scripts/android-install.sh emulator-5554" >&2
    exit 1
  fi
fi

abi=$(adb -s "$serial" shell getprop ro.product.cpu.abi | tr -d '\r')
case "$abi" in
  arm64-v8a)   apk=dist/android/pholix-app-arm64-v8a.apk ;;
  armeabi-v7a) apk=dist/android/pholix-app-armeabi-v7a.apk ;;
  x86_64)      apk=dist/android/pholix-app-x86_64.apk ;;
  *) echo "未知 ABI：$abi" >&2; exit 1 ;;
esac
[ -f "$apk" ] || { echo "缺包：$apk（先 cargo dist android --debug）" >&2; exit 1; }

pkg=dev.pholix.app
comp=$pkg/dev.pholix.app.PholixActivity

adb -s "$serial" install --no-incremental -r "$apk" | tail -1

# 包里到底有没有、桌面能不能列出来：这三条能区分「没装上」「装上了但被停用」「装上了但启动器没登记」。
adb -s "$serial" shell pm list packages "$pkg" | tr -d '\r'
adb -s "$serial" shell pm list packages -d "$pkg" | tr -d '\r'   # -d：被停用的包，桌面上会消失
adb -s "$serial" shell cmd package resolve-activity --brief "$pkg" | tail -1 | tr -d '\r'

adb -s "$serial" logcat -c
adb -s "$serial" shell am force-stop "$pkg"
adb -s "$serial" shell am start -W -n "$comp" | grep -E "Status|TotalTime|Error" || true
sleep 6

if adb -s "$serial" shell pidof "$pkg" >/dev/null 2>&1; then
  echo "running: $(adb -s "$serial" shell pidof "$pkg" | tr -d '\r')"
else
  echo "进程不在，取崩溃栈：" >&2
  adb -s "$serial" logcat -d | grep -E "FATAL|AndroidRuntime|JNI_ERR|UnsatisfiedLink|ClassNotFoundException" -A12 | head -40
  exit 1
fi
