# 🤖 RemoteAndroid

RemoteAndroid 是一套专门用来让 AI **完整操控 Android 手机**的 MCP 工具链。

它在 [RemoteOps](https://github.com/jark006/RemoteOps) 的认证协议与工程结构基础上重写，但不再是通用 Linux 运维工具，而是围绕 Android 平台能力设计：

- **看屏幕**：截图以 MCP `image` 内容直接返回给模型；同时提供分辨率、旋转、前台应用等状态。
- **看控件**：读取无障碍（Accessibility）层次树，返回资源 id、文本、描述、类名、包名、可点击/可滚动/可编辑状态、屏幕坐标与中心点。
- **模拟操作**：点击、长按、双击、滑动、滚动、按键、输入文本（**支持中文/Unicode**）、系统级返回/主页/最近任务/通知栏/锁屏等。
- **控制 app / 系统**：启动、停止、安装、卸载、启用/禁用、清数据；读写 system/secure/global 设置；读 logcat；调音量；开关屏；重启。
- **文件与 shell**：上传/下载、读写、列目录、grep、hash、移动/复制/删除、root shell、后台进程作业。

```text
Claude Code / Codex / DeepSeek Harness
        │  MCP stdio
        ▼
remote-android-proxy            (Windows PC / Linux / proot)
        │  认证 TCP：HMAC-SHA256 帧 + 序号 + 可选 PSK
        ▼
remote-android-agent            (Android 9+ / arm64 / Rust + NDK)
        ├── app_process → ra-ui.jar (UiAutomation sidecar, 127.0.0.1:18023, token 认证)
        │      ├── 快速 UI 层次树（约 15–60 ms）
        │      ├── MotionEvent / KeyEvent 注入（点击、滑动、按键）
        │      └── ACTION_SET_TEXT（任意 Unicode 文本）
        ├── screencap / am / pm / cmd / settings / dumpsys / logcat
        └── 文件系统 / 上传下载 / 后台进程
```

## ✨ 为什么还要一个 Java sidecar？

Android 自带的 `uiautomator dump` 每次都要新起一个 Java 进程，并且会等待界面进入 idle 状态。在聊天、视频、动画页面里，一次 dump 可能耗时 **10–20 秒**。RemoteAndroid 的 agent 用 `app_process` 启动一个常驻的 `UiAutomation` sidecar：

| 操作 | `uiautomator dump` 方案 | RemoteAndroid sidecar |
| --- | --- | --- |
| UI 层次树 | 约 2.5 s（静态页面），10–20 s（动态页面） | 约 15–60 ms |
| 点击 | `input tap` 约 0.2–0.8 s | 约 20–40 ms |
| 中文输入 | 不支持（`input text` 只能 ASCII） | 支持（`ACTION_SET_TEXT`） |

sidecar 不是 APK，不需要安装、不需要手动开无障碍服务，也不需要 MediaProjection 授权；它由 root/shell 权限的 agent 通过 `app_process` 拉起。Android 9+ 均可使用。

## 🚀 快速开始

### 1. 刷入 Magisk / KernelSU 模块

1. 在已 root 并安装 Magisk 或 KernelSU 的 Android 9+ arm64 手机上，从 GitHub Releases 的 **Assets** 下载模块 ZIP。v0.1.0 的发布包名为 `remote-android-magisk-v0.1.0.zip`。[下载模块](https://github.com/jark006/RemoteAndroid/releases/latest)
2. 打开手机上的 Magisk 或 KernelSU 管理器，在 **模块** 页面选择从本地安装，选中下载的 ZIP。安装成功后重启手机。
3. 开机完成后，模块会以 root 启动 agent。当前发布包默认监听 `0.0.0.0:18022`，使用公开的内置 PSK。长期使用前请按部署指南配置自定义 PSK，通过 USB 连接时可将 agent 限制在手机回环地址。[部署指南](docs/deployment.md)

### 2. 下载控制端 proxy

从 [GitHub Releases](https://github.com/jark006/RemoteAndroid/releases/latest) 下载与控制端系统和 CPU 架构对应的 proxy：

| 控制端 | Release 文件 |
| --- | --- |
| Windows x64 | `remote-android-proxy-x64-win.exe` |
| Windows arm64 | `remote-android-proxy-arm64-win.exe` |
| Linux x64 | `remote-android-proxy-x64-linux` |
| Linux arm64 | `remote-android-proxy-arm64-linux` |
| macOS Intel | `remote-android-proxy-x64-mac` |
| macOS Apple Silicon | `remote-android-proxy-arm64-mac` |

Linux 和 macOS 下载后为文件添加可执行权限，例如 `chmod +x ./remote-android-proxy-x64-linux`。macOS 首次启动未签名的下载文件时，请在“系统设置 → 隐私与安全性”中允许运行。手机端 agent 已包含在模块 ZIP 中，无需在控制端构建 agent。[本地构建发行文件](#完整构建)

### 3. 连接手机并配置 MCP

通过 USB 连接时，在手机上启用 USB 调试并授权控制端，然后在装有 Android SDK Platform-Tools 的控制端运行以下命令。

```sh
adb forward tcp:18022 tcp:18022
```

将下面的 `command` 换成下载后的 proxy 可执行文件绝对路径。通过 USB 转发时，`--remote` 使用 `127.0.0.1:18022`。在可信局域网直连时，使用手机的 `IPv4:18022`，并按部署指南设置自定义 PSK。若 agent 使用自定义 PSK，在 `args` 中追加 `"--psk", "你的PSK"`。[连接和认证设置](docs/deployment.md#连接方式和-psk)

**Claude Code**（`~/.claude.json`）

```json
{
  "mcpServers": {
    "remote-android": {
      "type": "stdio",
      "command": "C:/tools/remote-android-proxy-x64-win.exe",
      "args": ["--remote", "127.0.0.1:18022"]
    }
  }
}
```

**Codex**（`~/.codex/config.toml`）

```toml
[mcp_servers.remote-android]
type = "stdio"
command = "C:/tools/remote-android-proxy-x64-win.exe"
args = ["--remote", "127.0.0.1:18022"]
```

DeepSeek Harness 和其他 MCP 客户端也可将 proxy 配置为 stdio MCP server。配置后调用 `remote_probe` 测试连接。

### 4. 开始操控

典型循环：**截图/抓树 → 找控件 → 操作 → 再观察**。

```text
用户：帮我把手机的 WLAN 关掉。

AI：
1. screen_capture / ui_dump       看当前界面
2. ui_click {selector:{text:"WLAN"}} 进入 WLAN 设置
3. ui_find  {selector:{class:"Switch"}} 找开关
4. ui_click {selector:{class:"Switch"}} 点击
5. screen_capture 验证
```

## 🧰 MCP 工具

proxy 暴露 64 个工具，全部通过同一个认证连接执行。所有工具参数在 proxy 端预检后才发往设备（错误参数直接本地拒绝，`request_started: false`）；响应默认 compact 模式（单行 JSON、省略诊断字段），任何工具传 `response_mode: "full"` 可获得完整 pretty JSON，被省略的字段在 `_response.omitted_fields` 中明确列出。

### 连接 / 设备

| 工具 | 说明 |
| --- | --- |
| `remote_status` | proxy 缓存的连接状态、最后一次探测/错误、agent 信息 |
| `remote_probe` | 主动连接并健康检查，返回延迟 |
| `set_remote` | 运行时切换 agent IPv4/端口 |
| `wait_remote` | 等待 online / offline / offline_then_online |
| `agent_info` | agent 版本、协议、设备、能力、运行时实例 |
| `device_info` | 型号、Android 版本、ABI、内核、屏幕、电池、内存、`/data`、root/SELinux、IPv4 |
| `screen_info` | 分辨率、密度、旋转、亮屏/锁屏、前台包名/Activity |
| `screen_capture` | 截图并以 MCP image 返回，可缩放/JPEG/PNG/保存到手机；屏幕熄灭时返回明确错误，先 `device_power wake` |
| `current_app` | 当前前台应用、Activity、pid |
| `reboot` | 重启并默认等待 agent 重新上线 |

### UI 观察与操作

| 工具 | 说明 |
| --- | --- |
| `ui_dump` | 返回裁剪后的无障碍层次树（节点、文本、id、类名、bounds、center、状态） |
| `ui_find` | 按文本/id/描述/类名/包名/布尔状态查找控件 |
| `ui_wait` | 轮询等待控件出现或消失 |
| `ui_click` | 按 selector 或坐标点击；支持长按、双击、点击后等待验证；会自动选择“可点击祖先” |
| `ui_set_text` | 聚焦输入框并写入文本，**支持中文/Unicode**；可清空、回车提交 |
| `ui_scroll` | 在控件/屏幕内滑动；`direction` 是手指方向（up = 向上滑 = 内容向下滚） |
| `ui_swipe` | 两点直线滑动 |
| `ui_press` | 按键：back/home/recents/enter/delete/tab/方向键/音量/电源等，或数字 keycode |
| `ui_global` | back/home/recents/通知栏/快捷设置/收起/唤醒/休眠/锁屏 |

### app

| 工具 | 说明 |
| --- | --- |
| `app_list` | 第三方/系统/全部包列表，可过滤、可带 APK 路径 |
| `app_info` | 版本、SDK、uid、APK/code path、安装器、ABI、flags、启用状态 |
| `app_start` | 按包名自动解析 launcher Activity 启动；支持显式 component/action/data/extras |
| `app_stop` | 强制停止 |
| `app_clear` | 清空应用数据（危险） |
| `app_install` | 安装手机上已有的 APK（先 `upload_file`） |
| `app_uninstall` | 卸载（危险） |
| `app_set_enabled` | 启用/禁用 |
| `open_url` | ACTION_VIEW 打开 URL/URI |

### 系统

| 工具 | 说明 |
| --- | --- |
| `settings_get` / `settings_put` / `settings_list` | system / secure / global 设置读写 |
| `logcat` / `logcat_clear` | 读日志尾部（可过滤、按 pid、选 buffer）/清日志 |
| `device_power` | 唤醒、休眠、电源、锁屏、重启、关机 |
| `volume` | 获取/调节/静音各音频流音量 |

### 文件、shell、进程

| 工具 | 说明 |
| --- | --- |
| `sh_exec` | `/system/bin/sh -c` 执行（root 级权限） |
| `exec` | 不经 shell 直接执行程序 |
| `upload_file` / `download_file` | 带 SHA-256 校验和断点续传的文件传输 |
| `read_text` / `read_file_lines` / `tail_text` / `write_text` / `apply_patch` | 文本读写与补丁 |
| `list_files` / `grep` / `stat` / `file_hash` | 目录、搜索、元数据、哈希 |
| `mkdir` / `remove` / `move` / `copy` / `chmod` / `symlink` | 文件操作 |
| `pids` / `process_info` / `kill` / `pkill` | 进程查看与信号 |
| `process_start` / `process_output` / `process_wait` / `process_signal` / `process_close` | 后台长任务作业 |
| `batch` | 一次往返执行最多 16 个只读检查工具（另含 sh_exec/exec）；全部子调用先预检再执行首项，不确定错误后剩余项标记 `not_executed` |

## 🔍 Selector 语义

```json
{
  "selector": {
    "text": "WLAN",
    "text_contains": "WLAN",
    "text_regex": "^WLAN.*$",
    "desc": "搜索",
    "desc_contains": "搜索",
    "desc_regex": "...",
    "rid": "com.android.settings:id/header_view",
    "rid_contains": "header",
    "rid_regex": "...",
    "class": "android.widget.Switch",
    "class_contains": "Switch",
    "class_regex": "...",
    "package": "com.android.settings",
    "package_contains": "settings",
    "clickable": true,
    "scrollable": true,
    "editable": true,
    "enabled": true,
    "focused": true,
    "checked": true,
    "visible": true,
    "case_sensitive": false
  },
  "index": 0
}
```

- 所有条件按 **AND** 组合；只写一个条件也可以。
- 字符串默认 **不区分大小写**；`case_sensitive=true` 可关闭。
- `rid` 可写完整 `com.android.settings:id/input`，也可只写 `input`。
- `class` 可写完整类名，也可只写短名（如 `EditText`、`Switch`）。
- `text` 是精确匹配；模糊/正则请用 `text_contains` / `text_regex`。
- `ui_click` 若命中的是文本节点但本身不可点击，会沿父链找到最近的可点击且面积不超过半屏的祖先（RecyclerView/Compose/WebView 行点击更可靠）。
- 坐标统一使用 **屏幕物理像素**，与截图和 `bounds` 一致。

## 📝 示例调用

```jsonc
// 看屏幕（返回 MCP image）
{"name":"screen_capture","arguments":{"max_width":720,"quality":80}}

// 抓树（默认只返回文本/可交互节点及祖先，避免过大）
{"name":"ui_dump","arguments":{"max_nodes":300,"max_depth":50}}

// 找开关
{"name":"ui_find","arguments":{"selector":{"class":"Switch"},"limit":10}}

// 点 WLAN 行（自动点可点击祖先）
{"name":"ui_click","arguments":{"selector":{"text":"WLAN"},"wait_after_ms":500}}

// 输入中文
{"name":"ui_set_text","arguments":{"selector":{"editable":true},"text":"你好，世界","clear":true}}

// 等待搜索完成
{"name":"ui_wait","arguments":{"selector":{"text":"搜索结果"},"timeout_ms":8000}}

// 启动设置并抓屏
{"name":"app_start","arguments":{"package":"com.android.settings"}}
{"name":"screen_capture","arguments":{}}

// 系统控制
{"name":"settings_put","arguments":{"namespace":"system","key":"screen_brightness","value":80}}
{"name":"logcat","arguments":{"lines":200,"filters":["ActivityManager:I","*:S"]}}

// 文件/安装
{"name":"upload_file","arguments":{"local_path":"./app.apk","remote_path":"/data/local/tmp/app.apk","overwrite":true}}
{"name":"app_install","arguments":{"apk_path":"/data/local/tmp/app.apk","replace":true}}
```

## ⚙️ 参数

### agent

```text
remote-android-agent [--listen 0.0.0.0:18022] [--max-transfer-bytes 4294967296]
                     [--psk SECRET] [--self-check] [--version]
```

- `--self-check`：不监听，直接打印设备/agent JSON。
- 环境变量 `REMOTE_ANDROID_PSK` 可替代 `--psk`。
- 默认监听 `0.0.0.0:18022`；默认 PSK 为公开值，非回环监听时会打印安全警告。

### proxy

```text
remote-android-proxy [--remote IPv4:PORT] [--timeout-ms 310000]
                     [--max-transfer-bytes 4294967296] [--response-mode compact|full]
                     [--psk SECRET]
```

- 默认 `--remote 127.0.0.1:18022`（适合 proxy 和 agent 在同一台手机/同一台机器上）。
- 连接 PC 控制手机时改为 `--remote 手机IP:18022`。
- `--response-mode` 设置进程级响应详略（默认 compact）；单次调用也可传 `response_mode` 参数覆盖。
- 也支持 `REMOTE_ANDROID_PSK` 环境变量。

## 🔐 安全

- agent 以 root（KernelSU/Magisk）或 shell 运行，`sh_exec` 等价于远程 root shell。**只连接可信网络**，务必修改 PSK，必要时用 `iptables`/防火墙限制 18022 来源。
- 协议帧使用 HMAC-SHA256 认证并带序号防重放；PSK 不加密内容，敏感场景请走 Tailscale/WireGuard/SSH 隧道。
- UiAutomation sidecar 只监听 `127.0.0.1:18023`，每个连接必须提供 agent 进程启动时生成的 128-bit 随机 token。
- agent 支持 `--psk`，proxy 必须使用相同值。

## 🩺 排障

| 现象 | 处理 |
| --- | --- |
| `could not establish remote connection` | 检查手机 IP/端口、`netstat -ltnp \| grep 18022`、PSK 是否一致、agent 日志 |
| `uiautomator dump failed` | sidecar 可能没起来；看 `/data/local/tmp/remote-android-ui.log`；或屏幕熄灭/锁屏 |
| `UiAutomationService ... already registered` | 有旧的 sidecar 占着 UiAutomation；`pgrep -f com.remoteandroid.UiServer` 后 kill，再重试 |
| 中文输入失败 | 检查 sidecar 日志；确认没有其他自动化工具占用无障碍 |
| 截图全黑 | 目标窗口设置了 `FLAG_SECURE`（银行/隐私页面），属系统限制 |
| `ui_click` 点不到 | 先用 `ui_dump` 看 bounds/center；Compose/WebView 可用坐标点击 |
| 设备重启后连不上 | 检查模块是否启用及 agent 日志，或重新手动启动 agent。使用 USB 转发时确认 `adb forward --list` 中存在映射 |

查看 sidecar 进程和日志：

```sh
pgrep -f com.remoteandroid.UiServer
cat /data/local/tmp/remote-android-ui.log
cat /data/local/tmp/remote-android-agent.log
```

> 在 `sh -c "..."` 里用 `pgrep -f xxx` 时要小心：shell 自己的命令行也包含 `xxx`，可能把自己杀掉。交互式 shell 里直接执行则没有这个问题。

## 🧪 开发与验证

### 完整构建

在仓库根目录运行以下命令。修改 agent 或 Java sidecar、需要手动部署时，可构建全部组件。

**Windows（PowerShell 7）**

安装 Rust 1.88+、Visual Studio C++ Build Tools、Android SDK Platform、Build-Tools、NDK 和 JDK（推荐 JDK 21）。

```powershell
.\buildAll.ps1          # sidecar + Android arm64 agent + Windows proxy → dist/
.\buildAll.ps1 -Check   # 额外执行 workspace 测试、检查和 Android 交叉检查
```

脚本会尝试从 SDK 默认安装位置、`PATH` 和 Android Studio 安装目录查找工具。可用 `ANDROID_SDK_ROOT`（或 `ANDROID_HOME`）、`ANDROID_NDK_HOME`（或 `ANDROID_NDK_ROOT`）和 `JAVA_HOME` 指定自定义安装位置。

也可复制配置模板为仓库根目录的 `toolchain.local.json`，按需填写 `sdkRoot`、`javaHome`、`ndkVersion`、`platform` 或 `buildToolsVersion`。`null` 表示自动发现，环境变量优先于配置文件。[配置模板](toolchain.local.example.json)

单独构建时，可以在同一 PowerShell 会话运行以下命令。

```powershell
.\scripts\setup-toolchain.ps1   # 配置当前会话并准备 Android Rust target
.\scripts\build-ui-helper.ps1   # 编译内嵌在 agent 中的 Java sidecar
cargo build --release --target aarch64-linux-android -p remote-android-agent
cargo build --release -p remote-android-proxy
```

**Linux / proot**

准备 Rust 1.88+（含 `rustup`）、Clang、JDK（推荐 JDK 21）、`curl` 和 `unzip`。脚本会在 `vendor/` 下准备 Android 交叉编译与 Java 打包所需的组件。

```sh
scripts/setup-toolchain.sh   # 首次下载 NDK sysroot、SDK jars 和 R8
scripts/build.sh             # 构建 sidecar、arm64 agent、Linux 静态 proxy
```

**构建 GitHub Release 的全平台 proxy**

准备稳定版 Rust、`rustup`、Zig、Python 3.9+，并安装 `cargo-zigbuild`：

```sh
cargo install cargo-zigbuild
python scripts/build-proxies.py
```

脚本交叉构建 Windows、Linux、macOS 的 x64 和 arm64 proxy，并将文件及 `manifest.json`、`SHA256SUMS` 放入 `Releases/v<版本>/`。同一版本需要重新构建时运行 `python scripts/build-proxies.py --replace`。将六个 proxy 文件、`manifest.json` 和 `SHA256SUMS` 作为 GitHub Release assets 发布。Linux / macOS 使用 `python3` 代替 `python` 时也可运行此脚本。

一键构建将产物放在 `dist/`。`<arch>` 是运行 proxy 的主机架构，例如 `x86_64`。

```text
dist/remote-android-agent-arm64              # Android 9+ arm64
dist/remote-android-proxy-windows-<arch>.exe   # Windows proxy
dist/remote-android-proxy-linux-<arch>        # Linux 静态 proxy（musl）
dist/ra-ui.jar                               # 调试用，已内嵌进 agent
```

agent 的目标为 `aarch64-linux-android`，默认最低 API 为 28（Android 9）。编译 Java sidecar 所用的 SDK Platform 可采用更高版本。

### 构建模块 ZIP

模块打包需要 Python 3.11 或更新版本。在仓库根目录运行对应平台的命令，构建 sidecar、Android agent 和 proxy，并生成 `dist/remote-android-module-v<版本>.zip`。

```powershell
.\buildAll.ps1 -Check -Module
```

```sh
scripts/build.sh --module
```

已有同一版本的 Android agent 时，可直接运行 `python scripts/package_module.py`（Linux / proot 使用 `python3`）。默认读取 `dist/remote-android-agent-arm64`，可用 `--agent` 和 `--output-dir` 指定二进制与输出目录。脚本检查 Android arm64 ELF 和最低 API，并输出 ZIP 的 SHA-256。[模块发布与验证](docs/deployment.md#构建与发布模块)

### 测试

```powershell
cargo test --workspace          # 协议 / 文件 / 进程 / 单元测试
cargo check --workspace
.\scripts\setup-toolchain.ps1
cargo check-android             # Android arm64 agent 交叉检查

# 无需手机，验证 proxy 的 MCP 初始化、工具列表和本地状态
python scripts/mcp_smoke.py --local-only

# 真机验证（USB 转发或局域网连接，有自定义 PSK 时先设置 REMOTE_ANDROID_PSK）
python scripts/mcp_smoke.py
python scripts/ra.py device_info
python scripts/shot.py 540 ./shot.jpg
```

Python 脚本会按主机平台查找 `dist/` 或 Cargo 构建产物。可设 `PROXY` 指定可执行文件，或设 `REMOTE` 指定手机的 `IPv4:端口`，默认使用 `127.0.0.1:18022`。Linux / proot 可用 `python3` 执行这些脚本，并在运行真机验证前用 `export` 设置所需环境变量。

开发新工具的顺序：

1. agent `crates/agent/src/lib.rs` 增加 operation 与参数结构；Android 能力放 `crates/agent/src/android/`。
2. 在 `crates/proxy/src/mcp/` 同步更新工具注册、输入 schema、参数预检和调用分发。
3. 如果涉及 UI 变化，记得 `ui::invalidate_cache()`。
4. Windows 运行 `.\buildAll.ps1 -Check`（Linux/proot 使用 `scripts/build.sh`），上传 agent，重启，跑 `scripts/mcp_smoke.py` / 真机验证。
5. 更新 README 工具表。

## 📁 目录

```text
crates/protocol/      认证帧协议（HMAC、序号、上传/下载元数据）
crates/agent/         Android agent（Rust，arm64）
  src/android/        设备、截图、UI、app、设置、日志、系统、UiAutomation sidecar 客户端
  src/tools/          文件、shell、进程作业（复用 RemoteOps 的成熟实现）
crates/proxy/         MCP stdio server + 认证 client + 工具定义
ui-helper/            Java sidecar 源码（编译成 assets/ra-ui.jar 并内嵌进 agent）
module/               Magisk / KernelSU 模块模板
buildAll.ps1          Windows 一键构建入口（与 RemoteOps 命名一致）
scripts/              本机工具链发现、PowerShell / Linux 构建、部署、冒烟测试
docs/                 部署指南与截图资源
toolchain.local.json  SDK/NDK/JDK 路径与版本配置（不入库）
vendor/               Linux/proot 构建依赖（不入库）
```

## 🚧 已知限制 / 后续方向

- 目前只构建 **arm64** Android；x86_64 目标只需补 NDK sysroot 与 `x86_64-linux-android` Rust target。
- 不支持多点触控/双指缩放（可基于 `UiAutomation.dispatchGesture` 扩展）。
- 剪贴板读写、通知列表解析、IME 切换、录屏/实时视频流尚未实现。
- Android 9/10 未在真机验证（API 使用均 >= 21；欢迎反馈）；截图始终走 `screencap`，不依赖 API 30 的 `UiAutomation.takeScreenshot`。
- 模块安装由 `service.sh` 提供开机自启。更新时刷入 Releases 中的新 ZIP 并重启设备。手动部署的实例需自行替换二进制和重启进程。
- 部分厂商 ROM 的 `dumpsys` 输出格式不同，`screen_info`/`current_app` 的解析做了容错但可能缺字段；可用 `sh_exec` 兜底。

## 🙏 致谢

协议帧、文件工具、进程作业等基础实现参考了 [RemoteOps](https://github.com/jark006/RemoteOps)（MIT）。
