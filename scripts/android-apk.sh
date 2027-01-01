#!/usr/bin/env bash
# 把宿主 API dex 裹进 APK：`rune android build` 只编译 Kotlin/Java 源码，不接预编译 dex，
# 而 CatVod 加固 JAR 的 `BaseSpiderGuard extends com.github.catvod.crawler.Spider` 要求
# 这个父类在 **应用类加载器** 里可见（TVBox/FongMi 就是这么做的）。
#
# 做法：构建后把 `crates/pholix-jar/api/catvod-api.dex` 作为 `classes2.dex` 注入，
# 用 Rune 自己的 debug keystore 重签，保证覆盖安装不因签名不一致被拒。
#
# 用法：bash scripts/android-apk.sh [abi，默认 arm64-v8a] [--skip-build]
set -euo pipefail
cd "$(dirname "$0")/.."

abi=arm64-v8a
skip_build=0
for arg in "$@"; do
  case "$arg" in
    --skip-build) skip_build=1 ;;
    *) abi=$arg ;;
  esac
done

apk="dist/android/pholix-app-${abi}.apk"
# 宿主侧要提供的类：CatVod API（Spider/SpiderDebug）+ 载荷静态引用的第三方库
# （okhttp3/okio/gson；加固载荷的 merge 类在 <clinit> 里直接引 `okhttp3.ConnectionPool`）。
api_dex=crates/pholix-jar/api/catvod-api.dex
deps_dex=crates/pholix-jar/api/host-deps.dex
keystore=target/android/debug.keystore

[ -f "$api_dex" ] || { echo "缺少 $api_dex" >&2; exit 1; }

if [ "$skip_build" -eq 0 ]; then
  cargo pkg android --debug --abi "$abi"
fi

[ -f "$apk" ] || { echo "没有 $apk，先构建" >&2; exit 1; }
[ -f "$keystore" ] || { echo "缺少 Rune 的 debug keystore（跑一次 cargo pkg android 生成）" >&2; exit 1; }

sdk=${ANDROID_HOME:-$HOME/Library/Android/sdk}
build_tools=$(ls -d "$sdk"/build-tools/* 2>/dev/null | sort -V | tail -1)
[ -n "$build_tools" ] || { echo "找不到 Android build-tools（设置 ANDROID_HOME）" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# 在原 zip 上增补，保持其余条目的顺序与压缩方式不变：整包重新打包会让
# `resources.arsc` 等条目改变存储方式，设备的包解析器会直接报「解析包时出现问题」。
cp "$apk" "$work/repacked.apk"
zip -q -d "$work/repacked.apk" 'META-INF/*' >/dev/null 2>&1 || true
mkdir -p "$work/add"
cp "$api_dex" "$work/add/classes2.dex"
(cd "$work/add" && zip -q -X "$work/repacked.apk" classes2.dex)
if [ -f "$deps_dex" ]; then
  cp "$deps_dex" "$work/add/classes3.dex"
  (cd "$work/add" && zip -q -X "$work/repacked.apk" classes3.dex)
fi
"$build_tools/zipalign" -f -p 4 "$work/repacked.apk" "$work/aligned.apk"
"$build_tools/apksigner" sign \
  --min-sdk-version 26 --v1-signing-enabled false \
  --ks "$keystore" --ks-key-alias androiddebugkey \
  --ks-pass pass:android --key-pass pass:android \
  --out "$work/signed.apk" "$work/aligned.apk"
"$build_tools/apksigner" verify --print-certs "$work/signed.apk" >/dev/null
cp "$work/signed.apk" "$apk"
echo "已注入宿主 API dex 并重签：$apk"
"$build_tools/aapt2" dump badging "$apk" 2>/dev/null | head -1
unzip -l "$apk" | grep -E "classes.?.dex" | sed 's/^/  /'
