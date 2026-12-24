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

exec "$tool" "$@"
