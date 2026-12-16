#!/system/bin/sh

[ "$ARCH" = arm64 ] || abort '! RemoteAndroid requires an arm64 Android device'
[ "$API" -ge @MIN_API@ ] || abort '! RemoteAndroid requires Android API @MIN_API@ or newer'

set_perm "$MODPATH/service.sh" 0 0 0755
set_perm "$MODPATH/remote-android-agent" 0 0 0755
