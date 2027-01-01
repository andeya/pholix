#!/usr/bin/env bash
# 等手机接上 adb，并自己判断卡在哪一层：线/口、开发者选项、还是授权。
# 用法：bash scripts/android-connect.sh [秒数，默认 60] [--deep]
#   --deep  把 USB 主控故障的内核日志窗口从 20 分钟扩大到 6 小时（慢，约 1~2 分钟）
set -uo pipefail

seconds=60
case "${1:-}" in
  ''|--deep) ;;
  *[0-9]*) seconds=$1 ;;
esac
pkg=dev.pholix.app
wedge_window=${PHOLIX_WEDGE_WINDOW:-20m}
if [ -z "${PHOLIX_WEDGE_WINDOW:-}" ]; then
  for arg in "$@"; do
    case "$arg" in
      --deep) wedge_window=6h ;;
    esac
  done
fi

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

# macOS 上最常见的一层既不是线也不是手机：USB 主控自己卡死了。判据是内核日志里
# XHCI 命令环超时 + 端口枚举失败，此时端口仍然供电（手机只充电），但永远枚举不出设备。
usb_controller_wedged() {
  [ "$(uname -s)" = Darwin ] || return 1
  command -v log >/dev/null 2>&1 || return 1
  local out
  # 只认内核自己的记录：log 命令会把自身参数写进日志，不加 process 过滤会自己匹配自己。
  out=$(log show --last "$wedge_window" --style compact 2>/dev/null --predicate \
    'process == "kernel" AND (eventMessage CONTAINS "executeCommand: command" AND eventMessage CONTAINS "timeout" OR eventMessage CONTAINS "persistent enumeration failures" OR eventMessage CONTAINS "createDevice: failed")' \
    | grep -E 'kernel\[' | head -3)
  [ -n "$out" ] || return 1
  printf '%s\n' "$out"
}

echo
echo "—— 诊断 ——"
if usb_controller_wedged > /tmp/pholix-usb-wedge.txt; then
  cat <<HELP
这是电脑侧的 USB 主控故障，不是线也不是手机：内核日志里 XHCI 命令环超时、端口枚举
反复失败（端口仍在供电，所以手机只充电）。重启 App 或重插都没用，必须断电复位主控：
1. 拔掉手机和所有 USB-C 设备。
2. 完全关机。
3. 按住电源键 10 秒（Intel T2 机型这一步同时复位 SMC），松开，等 5 秒再开机。
4. 开机后先插手机，跑 bash scripts/android-connect.sh 90 确认 usb 树里出现手机。
注意：要复位的是这台电脑，重启手机没有用。本机当前的连续运行时间如下，
重启后会归零，用它确认是否真的重启过：
HELP
  uptime
  cat <<HELP2

不想重启也能先把手机上的活干完：走无线调试，不碰这条 USB 主控。
手机上「开发者选项 → 无线调试」打开，点「使用配对码配对设备」：
  adb pair <手机IP>:<配对端口>     # 输入手机上的 6 位配对码
  adb connect <手机IP>:<调试端口>  # 无线调试页面上显示的那个端口
  adb devices -l                  # 出现 <手机IP>:<端口> device 即可装包
证据（近 ${wedge_window} 内核日志；插拔一次手机会刷新，据此可确认是主控而非线）：
HELP2
  sed 's/^/  /' /tmp/pholix-usb-wedge.txt
elif adb devices | awk 'NR > 1 && NF >= 2 && $1 !~ /^emulator-/ {print $2}' | grep -q unauthorized; then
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
