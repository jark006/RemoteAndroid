# 部署 RemoteAndroid agent

## 手动部署

在已开启 USB 调试的 Android 9+ arm64 设备上，可用 ADB 推送并启动 agent。通过 USB 控制时，让 agent 监听手机回环地址，然后用 `adb forward` 将控制端端口映射到设备。需要局域网直连时，使用目标设备的局域网 IPv4 地址和自定义 PSK。[README 快速开始](../README.md#2-部署-agent-到手机)

`/data/local/tmp/remote-android-agent` 是手动部署的示例路径。使用多个 ADB 设备时，在相应命令的 `adb` 后加 `-s SERIAL`，用 `adb devices` 查看序列号。

## 通过 Magisk 或 KernelSU 开机启动

在装有 Magisk 或 KernelSU 的设备上，可将同一个 arm64 agent 放进模块，由管理器在开机后启动。准备以下文件，脚本使用 LF 换行。

```text
module.prop
customize.sh
service.sh
skip_mount
remote-android-agent
```

将构建得到的 `dist/remote-android-agent-arm64` 复制到模块目录并命名为 `remote-android-agent`。创建空的 `skip_mount` 文件。下面的 `module.prop` 提供模块元数据，更新模块时按实际版本更新 `version` 和 `versionCode`。

```properties
id=remoteAndroid
name=RemoteAndroid Agent
version=0.1.0
versionCode=1
author=RemoteAndroid contributors
description=Starts RemoteAndroid agent after Android boots.
```

安装器通过 `customize.sh` 设置 agent 和启动脚本的执行权限。

```sh
set_perm "$MODPATH/remote-android-agent" 0 0 0755
set_perm "$MODPATH/service.sh" 0 0 0755
```

`service.sh` 等待 Android 开机完成，检查是否已有 agent 在运行，然后启动进程并把输出追加到日志。

```sh
#!/system/bin/sh

MODDIR=${0%/*}
LISTEN=127.0.0.1:18022
LOG_FILE=/data/local/tmp/remote-android-agent.log

umask 077
attempt=0
until [ "$(getprop sys.boot_completed)" = 1 ]; do
  [ "$attempt" -lt 300 ] || exit 1
  attempt=$((attempt + 1))
  sleep 1
done

if pidof remote-android-agent >/dev/null 2>&1; then
  exit 0
fi

if [ -f "$MODDIR/agent.psk" ]; then
  REMOTE_ANDROID_PSK=$(cat "$MODDIR/agent.psk") || exit 1
  export REMOTE_ANDROID_PSK
fi

nohup "$MODDIR/remote-android-agent" --listen "$LISTEN" </dev/null >>"$LOG_FILE" 2>&1 &
```

在模块文件所在目录打包，再通过 Magisk 或 KernelSU 管理器安装生成的 ZIP。

```sh
python -m zipfile -c ../remote-android-module.zip module.prop customize.sh service.sh skip_mount remote-android-agent
```

模块启用后，agent 由 `service.sh` 启动。可在设备的已安装模块目录创建仅 root 可读的 `agent.psk`（权限 `0600`），文件内填写一行自定义 PSK。agent 下次启动时读取该值，proxy 需使用同一个值。USB 转发适用脚本中的回环地址。需要局域网直连时，在 `service.sh` 中配置监听地址，并设置自定义 PSK。

模块目录通常为 `/data/adb/modules/remoteAndroid`。若要在 root shell 手动启动已就绪的模块，使用实际模块目录运行 `/system/bin/sh /data/adb/modules/remoteAndroid/service.sh`。若此前已手动启动 agent，先核实正在运行的是哪个实例，再停止该实例并启动模块中的 agent。

## 验证和更新

1. 在设备上运行 agent 的 `--self-check`，确认设备架构和 agent 信息。查看 `/data/local/tmp/remote-android-agent.log` 确认启动情况，或按手动部署时选用的路径查看日志。
2. 用 MCP 的 `remote_probe` 验证连接，再调用 `agent_info` 核对进程路径、权限和版本。检查 UI 操作时可查看 `/data/local/tmp/remote-android-ui.log`。
3. 从构建主机运行 `python scripts/mcp_smoke.py`，按连接方式设置 `REMOTE` 和 `REMOTE_ANDROID_PSK`。USB 转发的默认连接地址为 `127.0.0.1:18022`。验证截图前先唤醒设备。
4. 更新模块前保留可用的安装包和设备侧配置。更新后检查 agent 版本，若需要验证开机启动，在设备重启后重新确认模块进程和 MCP 连接。通过 ADB 或其他独立通道执行需要中断 agent 的更新步骤。
