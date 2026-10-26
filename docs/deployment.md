# RemoteAndroid 的 Magisk / KernelSU 模块部署

2026-10-26，通过 RemoteAndroid 连接 `192.168.43.155:18022`，核实其实际部署文件和运行进程，再把完整模块复制到 `192.168.43.27`。以下为本次现场结果；IP、PID 会变化。

| 项目 | 来源设备 | 目标设备 |
| --- | --- | --- |
| IP | `192.168.43.155` | `192.168.43.27` |
| 手机 | Redmi K50 / 22011211C / matisse | Sony Xperia XZ2 Premium / aurora |
| 系统 | Android 14 / SDK 34 | Android 15 / SDK 35 |
| Root | KernelSU，`u:r:ksu:s0` | Magisk 31.1，`u:r:magisk:s0` |
| 复制前运行位置 | 模块目录 | `/data/local/tmp/remote-android-agent` |
| 当前运行位置 | `/data/adb/modules/remoteAndroid/remote-android-agent` | 同左 |
| 核验 PID | 30740 | 30984（替换旧进程 25625） |

## 模块结构与启动方式

模块 ID 为 `remoteAndroid`，名称为 `RemoteAndroid Agent`，版本为 `0.1.0`，versionCode 为 `1`，作者为 `JARK006`。两台设备的模块目录均为：

```text
/data/adb/modules/remoteAndroid/
  module.prop             root:root，0644
  customize.sh            root:root，0644
  service.sh              root:root，0755
  skip_mount              root:root，0644，空文件
  remote-android-agent    root:root，0755，Android arm64
```

目录权限为 `0755`，没有 `disable`、`remove` 或 `update` 标记。`skip_mount` 表示无需挂载 system 文件。目标模块文件的 SELinux 标签为 `u:object_r:system_file:s0`。

Magisk / KernelSU 执行模块的 `service.sh`，等待 `sys.boot_completed=1`（最多 300 秒），再以 root 后台启动 agent。脚本使用 `pidof remote-android-agent` 防止重复启动；没有崩溃自动重启功能。源设备上的脚本原文如下，两台完全一致：

```sh
#!/system/bin/sh

MODDIR=${0%/*}
BOOT_TIMEOUT=300
LOG_FILE=/data/local/tmp/remote-android-agent.log

umask 077
i=0
while [ "$(getprop sys.boot_completed)" != "1" ]; do
  i=$((i + 1))
  [ "$i" -ge "$BOOT_TIMEOUT" ] && exit 1
  sleep 1
done

if pidof remote-android-agent >/dev/null 2>&1; then
  exit 0
fi

cd "$MODDIR" || exit 1
nohup "$MODDIR/remote-android-agent" --listen 0.0.0.0:18022 </dev/null >>"$LOG_FILE" 2>&1 &
```

- agent：`0.0.0.0:18022`，v0.1.0，协议版本 1，使用内置默认 PSK，与当前 proxy 配置一致。
- Java sidecar：由 agent 按需启动，监听 `127.0.0.1:18023`；jar 内嵌于 agent，无需安装 APK。
- agent 日志：`/data/local/tmp/remote-android-agent.log`。
- sidecar 日志：`/data/local/tmp/remote-android-ui.log`。
- 手动启动：`/system/bin/sh /data/adb/modules/remoteAndroid/service.sh`（root shell）。如已有临时 agent，脚本会直接退出，必须先安排独立后台进程完成停旧、启新。

## 备份与本次复制步骤

本机 `dist/` 中保留了以下产物（该目录被 gitignore）：

- `remoteAndroid-source-192.168.43.155-20261026.tar`：从 `.155` 实际模块目录打包、经 RemoteAndroid `download_file` 下载的完整备份。
- `remoteAndroid/`：已有本地模块目录，已逐文件确认与源设备备份一致。
- `remote-android-magisk-v0.1.0.zip`：已有安装包，已确认其中五个模块文件与源设备哈希一致；本次采用完整模块目录复制，未通过管理器刷入 ZIP。

来源设备使用以下命令打包，再通过 MCP 下载至本机：

```sh
cd /data/adb/modules
tar -cf /data/local/tmp/remoteAndroid-source-20261026.tar remoteAndroid
```

随后切换 RemoteAndroid 到 `.27:18022`，通过 `upload_file` 上传备份至 `/data/local/tmp/remoteAndroid-source-192.168.43.155-20261026.tar`（权限 `0600`）。确认目标没有同名模块或待更新模块后，在目标 root shell 执行：

```sh
set -e
test ! -e /data/adb/modules/remoteAndroid
test ! -e /data/adb/modules_update/remoteAndroid
tar -xf /data/local/tmp/remoteAndroid-source-192.168.43.155-20261026.tar -C /data/adb/modules
chown -R 0:0 /data/adb/modules/remoteAndroid
chmod 755 /data/adb/modules/remoteAndroid \
  /data/adb/modules/remoteAndroid/service.sh \
  /data/adb/modules/remoteAndroid/remote-android-agent
chmod 644 /data/adb/modules/remoteAndroid/module.prop \
  /data/adb/modules/remoteAndroid/customize.sh \
  /data/adb/modules/remoteAndroid/skip_mount
/system/bin/sh -n /data/adb/modules/remoteAndroid/service.sh
/data/adb/modules/remoteAndroid/remote-android-agent --self-check
```

切换进程使用独立的 `nohup` 后台脚本，在确认旧 PID 的 `/proc/PID/exe` 为临时 agent 后发送 TERM，等待退出，再执行模块 `service.sh`。若模块启动失败，脚本会尝试从原位置启动旧 agent。切换日志为目标设备的 `/data/local/tmp/remoteAndroid-migrate-20261026.log`，记录新 PID 为 `30984`。旧二进制仍保留在 `/data/local/tmp/remote-android-agent`，本次未触发回退。

## 文件校验

源设备、目标设备及本地模块文件均已核验一致：

| 文件 | SHA-256 |
| --- | --- |
| `remote-android-agent` | `44dd14fe98cfed994935950512aaacb2fccba3c88ba7e1e73e75e6ccc4a28c7f` |
| `service.sh` | `0f694e6b482d9103889ef0ed08a6e62ef9096c71cccb2677eb1f35936268038d` |
| `module.prop` | `e2f8b178a2916b9759abb4ce3fa339a1ddf489b28eecb1e3f2cab99eaef686e9` |
| `customize.sh` | `debe5a097aa9d54973893d7bddbd6be697a98d8904a91bee4c5f7c68f47eecaf` |
| `skip_mount` | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |
| 完整模块 tar 备份 | `8e04662330693457af654b8cb5ccf6b6364c985d854c267f9bc6ff569aba7da8` |

## 目标设备验证结果

- `agent_info` 确认 root、v0.1.0、模块内 executable 和新 PID `30984`。
- `--self-check`、脚本语法、文件权限、哈希及启用状态通过；再次执行 `service.sh` 后 PID 不变。
- `python scripts/mcp_smoke.py`（`REMOTE=192.168.43.27:18022`）验证 MCP 初始化、64 个工具、设备信息、屏幕信息、前台信息、应用列表、设置读取、UI 树、UI 查找和 logcat；截图步骤因手机熄屏返回明确错误。
- 随后单独临时唤醒手机，`screen_capture` 成功返回 360×640 JPEG，并已查看锁屏画面；完成后执行 sleep，恢复熄屏。未解锁手机。
- 后续 `ui_dump` 的 `source=uiautomation`，`dump_ms=16`。
- MCP 工具当前连接目标为 `192.168.43.27:18022`；未修改本机 MCP 持久配置。

本次未重启手机，因此开机自启仅完成模块和脚本核验，尚未通过重启实测。未执行完整点击、输入、滚动回归，也未重新构建 Rust / Java 源码；本次使用与源设备完全相同的产物。

Windows 本机连接示例：

```powershell
.\dist\remote-android-proxy-windows-x86_64.exe --remote 192.168.43.27:18022
```
