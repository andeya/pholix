#!/usr/bin/env bash
# 装真机包并立刻拉起，失败时把崩溃栈打出来。
# 为什么不用 `adb install -r`：MagicOS/鸿蒙等设备上的增量安装（`Performing Incremental Install`）
# 会在会话被系统掐断时留下半个包——图标在、点开没反应。这里强制走整包安装。
set -euo pipefail

serial=${1:-$(adb devices | awk '$2 == "device" {print $1; exit}')}
[ -n "$serial" ] || { echo "没有已授权的设备：adb devices" >&2; exit 1; }

abi=$(adb -s "$serial" shell getprop ro.product.cpu.abi | tr -d '\r')
case "$abi" in
  arm64-v8a)   apk=dist/android/pholix-app-arm64-v8a.apk ;;
  armeabi-v7a) apk=dist/android/pholix-app-armeabi-v7a.apk ;;
  x86_64)      apk=dist/android/pholix-app-x86_64.apk ;;
  *) echo "未知 ABI：$abi" >&2; exit 1 ;;
esac
[ -f "$apk" ] || { echo "缺包：$apk（先 cargo pkg android --debug）" >&2; exit 1; }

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
