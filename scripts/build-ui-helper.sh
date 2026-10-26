#!/bin/sh
# Build the persistent UiAutomation sidecar (assets/ra-ui.jar).
# Requires: javac/java 8+, vendor/r8.jar (D8), vendor/sdk/android-34/android.jar.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
SDK=vendor/sdk/android-34
BUILD=ui-helper/build
rm -rf "$BUILD"
mkdir -p "$BUILD/classes" "$BUILD/dex" assets

javac --release 8 -classpath "$SDK/android.jar" -d "$BUILD/classes" \
  ui-helper/src/com/remoteandroid/UiServer.java

java -cp vendor/r8.jar com.android.tools.r8.D8 \
  --min-api 28 --lib "$SDK/android.jar" --output "$BUILD/dex" \
  $(find "$BUILD/classes" -name '*.class' -print)

rm -f assets/ra-ui.jar
( cd "$BUILD/dex" && jar --create --file "$ROOT/assets/ra-ui.jar" classes.dex )
ls -l assets/ra-ui.jar
