#!/system/bin/sh

MODDIR=${0%/*}
LOG_FILE=/data/local/tmp/remote-android-agent.log

umask 077
attempt=0
while [ "$(getprop sys.boot_completed)" != 1 ]; do
  [ "$attempt" -lt 300 ] || exit 1
  attempt=$((attempt + 1))
  sleep 1
done

if pidof remote-android-agent >/dev/null 2>&1; then
  exit 0
fi

cd "$MODDIR" || exit 1
nohup "$MODDIR/remote-android-agent" --listen 0.0.0.0:18022 </dev/null >>"$LOG_FILE" 2>&1 &
