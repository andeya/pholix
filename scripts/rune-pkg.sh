#!/usr/bin/env bash
# Use the in-repo cargo-rune-pkg dev build (ander/tools/rune-pkg) before any
# installed cargo-rune-pkg: the dev tree tracks the packaging contract this
# project relies on (headless, android run, verify --bless, size, doctor).
#
# bindgen 的宿主环境（`LIBCLANG_PATH`、`BINDGEN_EXTRA_CLANG_ARGS`）由 rune-pkg 自己按目标
# 推导并注入（`src/bindgen.rs`），这里不再设置，避免用一个猜出来的 ABI 覆盖它。
set -euo pipefail

tool_dir=${RUNE_PKG_SRC:-/Users/andeya/programming/workpath/src/ander/tools/rune-pkg}

if [ -f "$tool_dir/Cargo.toml" ]; then
  cargo build --quiet --manifest-path "$tool_dir/Cargo.toml"
  tool=$tool_dir/target/debug/cargo-rune-pkg
elif command -v cargo-rune-pkg >/dev/null 2>&1; then
  tool=$(command -v cargo-rune-pkg)
else
  echo "rune-pkg not found: set RUNE_PKG_SRC to ander/tools/rune-pkg or install cargo-rune-pkg" >&2
  exit 1
fi

# Android 打包默认打开体积开关：release 档 + 去符号 + 压缩 .so/dex。
# `rune android` 不支持自定义 cargo profile，所以体积只能靠这两条 flag 与
# Cargo.toml 的 release 档开关（lto/strip/panic=abort）。调用方显式给了就不重复。
# 必须放在多 ABI 循环之前：那个循环会 shift 后自行 exit。
if [ "${1:-}" = android ]; then
  is_run=""
  has_debug=""
  has_strip=""
  has_compress=""
  for arg in "$@"; do
    case "$arg" in
      run) is_run=1 ;;
      --debug|--debug=true) has_debug=1 ;;
      --strip|--strip=*) has_strip=1 ;;
      --compress-native-libs) has_compress=1 ;;
    esac
  done
  if [ -z "$is_run" ] && [ -z "$has_debug" ]; then
    set -- "$@" --release
    [ -n "$has_strip" ] || set -- "$@" --strip=symbols
    [ -n "$has_compress" ] || set -- "$@" --compress-native-libs
  fi
fi

# Android：上游 `rune android build` 在一次调用里串行构建多个 ABI，而 bindgen 的
# `BINDGEN_EXTRA_CLANG_ARGS` 只能指定一个 `--target`（rquickjs-sys 每个 ABI 都要重新生成
# 绑定，32/64 位结构体布局不同）。所以没有显式 `--abi` 时按 rune.toml 的 `[android] abis`
# 逐个 ABI 调用，各自产出单 ABI 的 APK。
if [ "${1:-}" = android ]; then
  explicit=""
  for arg in "$@"; do
    case "$arg" in --abi*) explicit=1 ;; esac
  done
  if [ -z "$explicit" ]; then
    abis=$(sed -n '/^\[android\]/,/^\[/p' rune.toml 2>/dev/null |
      sed -n 's/^abis *= *\[\(.*\)\]/\1/p' | tr -d '" ' | tr ',' '\n' | sed '/^$/d')
    if [ "$(printf '%s\n' "$abis" | sed '/^$/d' | wc -l | tr -d ' ')" -gt 1 ]; then
      shift
      for abi in $abis; do
        "$tool" android "--abi=$abi" "$@"
      done
      exit 0
    fi
  fi
fi

# Android 的 C 工具链：`rquickjs-sys` 等带 C 源码的 crate 用 `cc` 编译，而 `cc` 按
# `x86_64-linux-android-clang` 找编译器，NDK 只提供带 API 级别的包装器
# （`x86_64-linux-android26-clang`）。这里按 `--abi` 推导 `CC/AR/CXX_<target>`，与清单的
# minSdk 对齐；已显式导出的值不覆盖。全局 `RUSTC_WRAPPER=sccache` 会让 `cc` 把交叉
# 编译器也交给 sccache 并报 ToolNotFound，所以 Android 构建期间取消它。
if [ "${1:-}" = android ]; then
  abi=""
  for arg in "$@"; do
    case "$arg" in
      --abi=*) abi=${arg#--abi=} ;;
      --abi) next_abi=1 ;;
      *) [ -n "${next_abi:-}" ] && { abi=$arg; next_abi=; } ;;
    esac
  done
  host="$(printf '%s' "$(uname -s)" | tr '[:upper:]' '[:lower:]')-$(uname -m)"
  prebuilt="${NDK_HOME:-${ANDROID_NDK_HOME:-}}/toolchains/llvm/prebuilt/$host"
  # 三处命名不同，必须分开：Rust triple 决定环境变量名，clang 包装器用 armv7a 前缀，
  # sysroot 的架构头目录又是 arm-linux-androideabi。
  rust=""
  clang=""
  inc=""
  case "$abi" in
    x86_64)      rust=x86_64-linux-android;    clang=$rust;                    inc=$rust ;;
    arm64-v8a)   rust=aarch64-linux-android;   clang=$rust;                    inc=$rust ;;
    armeabi-v7a) rust=armv7-linux-androideabi; clang=armv7a-linux-androideabi; inc=arm-linux-androideabi ;;
  esac
  api=26
  if [ -n "$rust" ] && [ -x "$prebuilt/bin/$clang$api-clang" ]; then
    export CC_${rust//-/_}="$prebuilt/bin/$clang$api-clang"
    export CXX_${rust//-/_}="$prebuilt/bin/$clang$api-clang++"
    export AR_${rust//-/_}="$prebuilt/bin/llvm-ar"
    [ "${RUSTC_WRAPPER:-}" = sccache ] && unset RUSTC_WRAPPER
    # bindgen 用宿主 libclang 预处理目标头文件，需要显式指向 NDK sysroot 与目标。
    # 多 ABI 循环会继承上一轮的 `BINDGEN_EXTRA_CLANG_ARGS`；指向别的目标的旧值会让 bindgen
    # 按错误位宽生成绑定（32 位 ABI 得到 64 位布局）。与当前 ABI 不匹配时覆盖并清理。
    if [ -z "${BINDGEN_EXTRA_CLANG_ARGS:-}" ] ||
      ! printf '%s' "$BINDGEN_EXTRA_CLANG_ARGS" | grep -q -- "--target=$clang"; then
      export BINDGEN_EXTRA_CLANG_ARGS="--target=$clang$api --sysroot=$prebuilt/sysroot -I$prebuilt/sysroot/usr/include -I$prebuilt/sysroot/usr/include/$inc"
      # rquickjs-sys 的 build.rs 不声明 rerun-if-env-changed 覆盖这些参数，cargo 会复用
      # 上一次（常是宿主 triple 生成的 64 位布局）绑定，32 位 ABI 因此编译失败。构建前清掉。
      rm -rf "target/$rust/debug/build/rquickjs-sys" "target/$rust/release/build/rquickjs-sys"
    fi
  fi
fi

# macOS 产物的最低系统版本：Info.plist 的 LSMinimumSystemVersion 来自 rune.toml
# 的 `min_macos`，二进制自身的 LC_BUILD_VERSION 来自编译期的 MACOSX_DEPLOYMENT_TARGET，
# 两者必须一致，否则 plist 声称支持 13.x 而二进制实际要求更高（上游默认 13.0）。
# 产品底线是 macOS 13：12.x 落到 CPU 渲染器，画不出视频表面。
if [ "${1:-}" = mac ] || [ "${1:-}" = all ]; then
  export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"
fi

exec "$tool" "$@"
