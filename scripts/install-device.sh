#!/bin/sh
# Optional adb-based installer.  If adb is not available, use the MCP
# `remote-ops` upload_file tool (or any other file channel) to copy
# dist/remote-android-agent-arm64 to /data/local/tmp/ on the phone.
#
# Usage: scripts/install-device.sh [--psk SECRET] [--listen 0.0.0.0:18022]
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
BINARY="$ROOT/dist/remote-android-agent-arm64"
PSK=""
LISTEN="0.0.0.0:18022"
while [ $# -gt 0 ]; do
  case "$1" in
    --psk) PSK="$2"; shift 2 ;;
    --listen) LISTEN="$2"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
if [ ! -f "$BINARY" ]; then
  echo "missing $BINARY; run scripts/build.sh first" >&2
  exit 1
fi
if ! command -v adb >/dev/null 2>&1; then
  echo "adb not found. Copy $BINARY to /data/local/tmp/remote-android-agent yourself," >&2
  echo "then start it as root:" >&2
  echo "  su -c 'nohup /data/local/tmp/remote-android-agent --listen $LISTEN${PSK:+ --psk $PSK} >/data/local/tmp/remote-android-agent.log 2>&1 &'" >&2
  exit 1
fi
adb push "$BINARY" /data/local/tmp/remote-android-agent
adb shell chmod 755 /data/local/tmp/remote-android-agent
# Use `pidof` (exact process name) rather than `pkill -f`: the remote shell's
# own command line contains the pattern and would otherwise kill itself.
adb shell "su -c 'pidof remote-android-agent | xargs -r kill -9'" || true
if [ -n "$PSK" ]; then
  adb shell "su -c 'nohup /data/local/tmp/remote-android-agent --listen $LISTEN --psk $PSK >/data/local/tmp/remote-android-agent.log 2>&1 &'"
else
  adb shell "su -c 'nohup /data/local/tmp/remote-android-agent --listen $LISTEN >/data/local/tmp/remote-android-agent.log 2>&1 &'"
fi
echo "installed; check /data/local/tmp/remote-android-agent.log"
