#!/bin/sh
# Linker driver for Rust's aarch64-linux-android target.
#
# The official NDK ships an x86_64 clang, which cannot run on arm64 hosts.
# Rust only needs a linker driver plus the NDK sysroot, so use the host clang
# as a cross-driver (clang is a cross-compiler by design) with the NDK's
# sysroot and compiler-rt/unwind builtins.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
TOOLCHAIN="$ROOT/vendor/ndk/android-ndk-r27c/toolchains/llvm/prebuilt/linux-x86_64"
CLANG_RESOURCE="$TOOLCHAIN/lib/clang/18"
if [ ! -d "$TOOLCHAIN/sysroot/usr/lib/aarch64-linux-android/28" ]; then
  echo "Android NDK sysroot is missing; run scripts/setup-toolchain.sh" >&2
  exit 1
fi
exec clang \
  --target=aarch64-linux-android28 \
  -rtlib=compiler-rt \
  --sysroot="$TOOLCHAIN/sysroot" \
  -resource-dir="$CLANG_RESOURCE" \
  -L"$CLANG_RESOURCE/lib/linux" \
  -L"$CLANG_RESOURCE/lib/linux/aarch64" \
  "$@"
