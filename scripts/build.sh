#!/bin/sh
# Build the UiAutomation sidecar, the arm64 Android agent and a static proxy
# for the current host architecture.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

if [ ! -f vendor/sdk/android-34/android.jar ] || \
   [ ! -f vendor/ndk/android-ndk-r27c/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/aarch64-linux-android/28/libc.so ]; then
  echo "Missing toolchain; running scripts/setup-toolchain.sh first." >&2
  scripts/setup-toolchain.sh
fi

echo "== building UiAutomation sidecar =="
scripts/build-ui-helper.sh

echo "== adding Rust targets =="
rustup target add aarch64-linux-android >/dev/null 2>&1 || true

echo "== building arm64 Android agent =="
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ROOT/scripts/android-clang.sh" \
  cargo build --release --target aarch64-linux-android -p remote-android-agent

HOST=$(uname -m)
case "$HOST" in
  aarch64|arm64) PROXY_TARGET=aarch64-unknown-linux-musl ;;
  x86_64|amd64)  PROXY_TARGET=x86_64-unknown-linux-musl ;;
  *) echo "Unsupported build host: $HOST (build the proxy natively with cargo)" >&2; PROXY_TARGET="" ;;
esac
if [ -n "$PROXY_TARGET" ]; then
  rustup target add "$PROXY_TARGET" >/dev/null 2>&1 || true
  echo "== building proxy for $PROXY_TARGET =="
  cargo build --release --target "$PROXY_TARGET" -p remote-android-proxy
fi

mkdir -p dist
cp target/aarch64-linux-android/release/remote-android-agent dist/remote-android-agent-arm64
if [ -n "$PROXY_TARGET" ]; then
  cp "target/$PROXY_TARGET/release/remote-android-proxy" "dist/remote-android-proxy-linux-$HOST"
fi
cp assets/ra-ui.jar dist/ra-ui.jar

echo
ls -lh dist/
echo
echo "agent: $(ls -lh dist/remote-android-agent-arm64 | awk '{print $5}') (Android arm64; run --version on the phone)"
if [ -n "$PROXY_TARGET" ]; then
  "dist/remote-android-proxy-linux-$HOST" --version
fi
