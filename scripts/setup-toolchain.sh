#!/bin/sh
# Download the pieces needed to cross-compile the Android agent and to build
# the Java UiAutomation sidecar.  Everything stays under vendor/.
#
#   - Android NDK r27c: only sysroot + compiler-rt/unwind are used.  The
#     official clang binary is x86_64-only, so the host clang is used as a
#     cross-driver (see scripts/android-clang.sh).
#   - Android SDK platform 34: compile-time android.jar/uiautomator.jar for
#     the Java sidecar.
#   - R8/D8: dex conversion for the sidecar.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
mkdir -p vendor

NDK_ZIP=vendor/android-ndk-r27c-linux.zip
NDK_DIR=vendor/ndk/android-ndk-r27c/toolchains/llvm/prebuilt/linux-x86_64
if [ ! -f "$NDK_DIR/sysroot/usr/lib/aarch64-linux-android/28/libc.so" ] || \
   [ ! -f "$NDK_DIR/lib/clang/18/lib/linux/libclang_rt.builtins-aarch64-android.a" ]; then
  echo "== downloading Android NDK r27c =="
  curl -fL --retry 3 -C - -o "$NDK_ZIP" \
    https://dl.google.com/android/repository/android-ndk-r27c-linux.zip
  echo "== extracting NDK sysroot and clang resource dir =="
  rm -rf vendor/ndk
  mkdir -p vendor/ndk
  unzip -q -o "$NDK_ZIP" \
    'android-ndk-r27c/toolchains/llvm/prebuilt/linux-x86_64/sysroot/*' \
    'android-ndk-r27c/toolchains/llvm/prebuilt/linux-x86_64/lib/clang/18/*' \
    -d vendor/ndk
  rm -f "$NDK_ZIP"
else
  echo "== NDK sysroot already present =="
fi

SDK_DIR=vendor/sdk/android-34
if [ ! -f "$SDK_DIR/android.jar" ] || [ ! -f "$SDK_DIR/uiautomator.jar" ]; then
  PLATFORM_ZIP=vendor/platform-34-ext7_r03.zip
  echo "== downloading Android SDK platform 34 =="
  curl -fL --retry 3 -C - -o "$PLATFORM_ZIP" \
    https://dl.google.com/android/repository/platform-34-ext7_r03.zip
  mkdir -p vendor/sdk
  unzip -q -o "$PLATFORM_ZIP" \
    'android-34/android.jar' \
    'android-34/uiautomator.jar' \
    'android-34/optional/android.test.base.jar' \
    -d vendor/sdk
  rm -f "$PLATFORM_ZIP"
else
  echo "== SDK platform 34 already present =="
fi

if [ ! -f vendor/r8.jar ]; then
  echo "== downloading R8/D8 =="
  curl -fL --retry 3 -o vendor/r8.jar \
    https://maven.google.com/com/android/tools/r8/8.7.18/r8-8.7.18.jar
else
  echo "== R8 already present =="
fi

echo
echo "Toolchain ready:"
echo "  NDK sysroot : $NDK_DIR/sysroot"
echo "  SDK jars    : $SDK_DIR"
echo "  D8          : vendor/r8.jar"
