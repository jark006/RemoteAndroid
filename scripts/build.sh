#!/bin/sh
# Build the UiAutomation sidecar, the arm64 Android agent and a static proxy
# for the current host architecture. Pass --module to build the module ZIP too.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

if [ "$#" -gt 1 ] || { [ "$#" -eq 1 ] && [ "$1" != --module ]; }; then
  echo 'Usage: scripts/build.sh [--module]' >&2
  exit 2
fi
if [ "$#" -eq 1 ] && ! python3 -c 'import tomllib'; then
  echo 'Packaging the module requires Python 3.11 or newer.' >&2
  exit 1
fi

if [ ! -f vendor/sdk/android-34/android.jar ] || \
   [ ! -f vendor/r8.jar ] || \
   [ ! -f vendor/ndk/android-ndk-r27c/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/aarch64-linux-android/28/libc.so ]; then
  echo "Missing toolchain; running scripts/setup-toolchain.sh first." >&2
  scripts/setup-toolchain.sh
fi

echo "== building UiAutomation sidecar =="
scripts/build-ui-helper.sh

echo "== adding Rust targets =="
rustup target add aarch64-linux-android

echo "== building arm64 Android agent =="
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ROOT/scripts/android-clang.sh" \
  cargo build --locked --release --target aarch64-linux-android -p remote-android-agent

HOST=$(uname -m)
case "$HOST" in
  aarch64|arm64) PROXY_TARGET=aarch64-unknown-linux-musl ;;
  x86_64|amd64)  PROXY_TARGET=x86_64-unknown-linux-musl ;;
  *) echo "Unsupported build host: $HOST (build the proxy natively with cargo)" >&2; PROXY_TARGET="" ;;
esac
if [ -n "$PROXY_TARGET" ]; then
  rustup target add "$PROXY_TARGET"
  echo "== building proxy for $PROXY_TARGET =="
  cargo build --locked --release --target "$PROXY_TARGET" -p remote-android-proxy
fi

TARGET_DIR=${CARGO_TARGET_DIR:-${CARGO_BUILD_TARGET_DIR:-target}}
mkdir -p dist
cp "$TARGET_DIR/aarch64-linux-android/release/remote-android-agent" dist/remote-android-agent-arm64
if [ -n "$PROXY_TARGET" ]; then
  cp "$TARGET_DIR/$PROXY_TARGET/release/remote-android-proxy" "dist/remote-android-proxy-linux-$HOST"
fi
cp assets/ra-ui.jar dist/ra-ui.jar
if [ "$#" -eq 1 ]; then
  python3 scripts/package_module.py --agent dist/remote-android-agent-arm64
fi

echo
ls -lh dist/
echo
echo "agent: $(ls -lh dist/remote-android-agent-arm64 | awk '{print $5}') (Android arm64; run --version on the phone)"
if [ -n "$PROXY_TARGET" ]; then
  "dist/remote-android-proxy-linux-$HOST" --version
fi
