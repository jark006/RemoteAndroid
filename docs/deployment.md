# 部署 RemoteAndroid agent

## 刷入正式发布的模块

使用已 root、装有 Magisk 或 KernelSU 的 Android 9+ arm64 设备。

1. 在 GitHub Releases 的 **Assets** 下载模块 ZIP。v0.1.0 的资产名为 `remote-android-magisk-v0.1.0.zip`，同一个包适用于 Magisk 和 KernelSU。[下载模块](https://github.com/jark006/RemoteAndroid/releases/latest)
2. 打开手机上的 Magisk 或 KernelSU 管理器，进入 **模块** 页面，选择从本地安装并选中 ZIP。
3. 安装成功后重启手机。确认 **RemoteAndroid Agent** 模块已启用，Android 开机完成后，模块的 `service.sh` 会以 root 启动 agent。
4. 按使用场景配置连接和认证，再设置控制端的 proxy。[README 快速开始](../README.md#3-连接手机并配置-mcp)

模块 ID 为 `remoteAndroid`，通常安装到 `/data/adb/modules/remoteAndroid`。启动日志为 `/data/local/tmp/remote-android-agent.log`，UiAutomation sidecar 日志为 `/data/local/tmp/remote-android-ui.log`。

## 连接方式和 PSK

v0.1.0 发布包中的 `service.sh` 默认使用 `--listen 0.0.0.0:18022`，因此 agent 接受手机各网络接口上的连接。默认 PSK 是公开的，长期使用前请设置自定义 PSK。

- **USB 转发**。在手机上开启 USB 调试并授权 ADB。在控制端运行 `adb forward tcp:18022 tcp:18022`，proxy 使用 `--remote 127.0.0.1:18022`。只通过 USB 使用时，将手机侧 agent 的监听地址改为 `127.0.0.1:18022`。
- **局域网直连**。在可信网络上，将 proxy 的 `--remote` 设为手机的实际 IPv4 地址和端口 `18022`。两端使用相同的自定义 PSK。

要设置自定义 PSK，可用 root 权限编辑模块目录的 `service.sh`，在现有 agent 启动命令中加入 `--psk REPLACE_WITH_RANDOM_PSK`。将占位符替换为随机十六进制密钥。需要限制为 USB 时，同时将 `--listen` 的值改为 `127.0.0.1:18022`。重启手机使修改生效，再给 proxy 传入相同的 `--psk`，或在其启动环境中设置 `REMOTE_ANDROID_PSK`。

## 验证和更新

1. 调用 `remote_probe` 验证连接，再用 `agent_info` 核对版本、权限和进程路径。排障时可在设备的 root shell 运行 `/data/adb/modules/remoteAndroid/remote-android-agent --self-check` 并查看启动日志。
2. 需要跑回归时，在仓库根目录运行 `python scripts/mcp_smoke.py`。局域网连接通过 `REMOTE` 指定目标，使用自定义密钥时设置 `REMOTE_ANDROID_PSK`。验证截图前先唤醒设备。
3. 更新时，保留可用的旧 ZIP 和自定义启动设置，在原管理器中刷入新 Release 的 ZIP。升级包可能覆盖 `service.sh`，重启后请核对监听和认证配置，再检查 `agent_info` 的版本。

## 构建与发布模块

1. 发布新版本时，更新 `Cargo.toml` 的 workspace 版本，通过 `cargo update --workspace` 同步 `Cargo.lock`，并递增 `module/module.prop` 的 `versionCode`。模块 ID `remoteAndroid` 用于识别已有安装。
2. 安装构建依赖和 Python 3.11 或更新版本。Windows 运行 `.\buildAll.ps1 -Check -Module`，Linux / proot 运行 `scripts/build.sh --module`。构建流程先编译并内嵌 Java sidecar，再交叉编译 Android agent，最后使用 `module/` 下的模板生成 ZIP。[构建依赖](../README.md#完整构建)
3. 核对 `dist/remote-android-module-v<版本>.zip` 和打包器输出的 SHA-256。归档根目录包含 `module.prop`、`service.sh`、`customize.sh`、`skip_mount`、`remote-android-agent` 以及 Magisk 安装入口 `META-INF/`。打包器从 Cargo 读取 `version`，从 Android agent 的 ELF 读取最低 API 并写入安装检查。
4. 在测试设备上通过模块管理器刷入 ZIP，重启后用 `remote_probe` 和 `agent_info` 核实连接、版本与模块中的可执行路径。将验证过的 ZIP 上传到对应版本的 GitHub Release 的 **Assets**。

只重新打包时可从仓库根目录运行 `python scripts/package_module.py --agent dist/remote-android-agent-arm64`，Linux / proot 使用 `python3`。使用与当前源码版本对应的 Android agent。

## 通过 ADB 手动部署

调试自建 agent 时，可在已 root、已开启 USB 调试并授权 ADB 的设备上手动部署。先确认模块中没有 agent 正在占用 `18022`。将 `REPLACE_WITH_RANDOM_PSK` 替换为生成的随机十六进制密钥，启动 proxy 时使用相同的值。[完整构建说明](../README.md#完整构建)

```sh
adb push dist/remote-android-agent-arm64 /data/local/tmp/remote-android-agent
adb shell chmod 755 /data/local/tmp/remote-android-agent
adb shell "su -c 'nohup /data/local/tmp/remote-android-agent --listen 127.0.0.1:18022 --psk REPLACE_WITH_RANDOM_PSK </dev/null >/data/local/tmp/remote-android-agent.log 2>&1 &'"
adb forward tcp:18022 tcp:18022
```

Linux / proot 可用 `scripts/install-device.sh --listen 127.0.0.1:18022 --psk REPLACE_WITH_RANDOM_PSK` 推送并启动 agent，再执行 `adb forward`。如果连接了多台设备，先用 `adb devices` 查序列号，为各条手动命令在 `adb` 后加 `-s SERIAL`。手动启动的 agent 在设备重启后需重新启动。
