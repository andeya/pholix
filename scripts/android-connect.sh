#!/usr/bin/env bash
# 等手机接上 adb，并自己判断卡在哪一层：线/口、开发者选项、还是授权。
# 用法：bash scripts/android-connect.sh [秒数，默认 60]
set -uo pipefail

seconds=${1:-60}
pkg=dev.pholix.app

adb start-server >/dev/null 2>&1 || true

echo "等待 adb 设备（最多 ${seconds}s）…"
deadline=$((SECONDS + seconds))
last=""
while [ "$SECONDS" -lt "$deadline" ]; do
  line=$(adb devices | awk 'NR > 1 && NF >= 2 && $1 !~ /^emulator-/ {print $1" "$2}' | head -1)
  if [ "$line" != "$last" ]; then
    printf '%s\n' "${line:-（没有设备）}"
    last=$line
  fi
  case "$line" in
    *" device"*) echo "已连接：${line%% *}"; exit 0 ;;
  esac
  sleep 1
done

echo
echo "—— 诊断 ——"
if adb devices | awk 'NR > 1 && NF >= 2 && $1 !~ /^emulator-/ {print $2}' | grep -q unauthorized; then
  cat <<'HELP'
手机已在 adb 里但没授权：手机上「开发者选项 → USB 调试 → 撤销 USB 调试授权」，
拔插一次，等「允许 USB 调试吗」弹窗，勾「一律允许」后点允许。
HELP
elif system_profiler SPUSBDataType 2>/dev/null | grep -qiE "HONOR|HUAWEI|Android|google"; then
  cat <<'HELP'
电脑在 USB 上能看到手机，但 adb 没有接口：说明数据线没问题，是手机侧没开调试。
打开「开发者选项」里的 USB 调试；荣耀/华为还要开「仅充电模式下允许 ADB 调试」；
插线后在通知栏把「仅充电」改成「传输文件（MTP）」。
HELP
else
  cat <<'HELP'
电脑的 USB 树里根本没有手机：这一层是物理链路问题，先排除硬件。
1. 换数据线（很多线只有电源、没有数据对）。
2. 换电脑上的另一个口，别用扩展坞/集线器。
3. 荣耀的 USB 口有灰尘会只充电，清理或换口再试。
插好后通知栏应出现「正在通过 USB 充电/传输文件」，能在里面切到「传输文件」。
HELP
fi
echo
echo "确认后重跑：bash scripts/android-install.sh   （装 ${pkg}）"
exit 1
