#!/usr/bin/env bash
# Use the in-repo cargo-rune-pkg dev build (ander/tools/rune-pkg) before any
# installed cargo-rune-pkg: the dev tree tracks the packaging contract this
# project relies on (headless, android run, verify --bless, size, doctor).
set -euo pipefail

tool_dir=${RUNE_PKG_SRC:-/Users/andeya/programming/workpath/src/ander/tools/rune-pkg}

# rquickjs-sys 在 Android 上没有预生成绑定，靠 bindgen 现场生成：需要宿主 libclang
# 和 NDK sysroot 的头文件搜索路径。已显式设置的环境变量优先。
prepare_bindgen() {
  [ "${1:-}" = android ] || return 0
  local abi=x86_64 arg
  for arg in "$@"; do
    case "$arg" in
      --abi=*) abi=${arg#--abi=} ;;
      arm64-v8a|aarch64|armeabi-v7a|x86|x86_64) abi=$arg ;;
    esac
  done
  local target
  case "$abi" in
    arm64-v8a|aarch64) target=aarch64-linux-android ;;
    armeabi-v7a) target=armv7-linux-androideabi ;;
    x86) target=i686-linux-android ;;
    *) target=x86_64-linux-android ;;
  esac
  local xcode=/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/lib
  if [ -z "${LIBCLANG_PATH:-}" ] && [ -d "$xcode" ]; then
    export LIBCLANG_PATH=$xcode
  fi
  local ndk=${NDK_HOME:-${ANDROID_NDK_HOME:-}}
  if [ -z "$ndk" ] && [ -d "$HOME/Library/Android/sdk/ndk" ]; then
    ndk=$(find "$HOME/Library/Android/sdk/ndk" -maxdepth 1 -mindepth 1 -type d | sort -V | tail -1)
  fi
  [ -n "$ndk" ] && [ -d "$ndk/toolchains/llvm/prebuilt" ] || return 0
  local host
  case "$(uname -s)" in
    Darwin) host=darwin-x86_64 ;;
    Linux) host=linux-x86_64 ;;
    *) return 0 ;;
  esac
  local sysroot=$ndk/toolchains/llvm/prebuilt/$host/sysroot
  [ -d "$sysroot" ] || return 0
  if [ -z "${BINDGEN_EXTRA_CLANG_ARGS:-}" ]; then
    export BINDGEN_EXTRA_CLANG_ARGS="--target=$target --sysroot=$sysroot -I$sysroot/usr/include -I$sysroot/usr/include/$target"
  fi
}

prepare_bindgen "$@"

if [ -f "$tool_dir/Cargo.toml" ]; then
  cargo build --quiet --manifest-path "$tool_dir/Cargo.toml"
  exec "$tool_dir/target/debug/cargo-rune-pkg" "$@"
fi

if command -v cargo-rune-pkg >/dev/null 2>&1; then
  exec cargo-rune-pkg "$@"
fi

echo "rune-pkg not found: set RUNE_PKG_SRC to ander/tools/rune-pkg or install cargo-rune-pkg" >&2
exit 1
