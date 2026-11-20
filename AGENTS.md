# RemoteAndroid — Agent 工作说明

本文件写给后续在这个工作区继续开发的 AI/人类。先读本文件，再读 `README.md`。

## 1. 项目是什么

RemoteAndroid 是一套 **专门控制 Android 手机** 的 MCP 工具链：

```
MCP client (Claude/Codex/DSH)
  → remote-android-proxy   (PC / proot，stdio MCP)
  → remote-android-agent   (Android 9+ arm64，Rust + NDK)
  → UiAutomation sidecar   (app_process + ra-ui.jar，127.0.0.1:18023)
```

- 协议：RemoteOps v3 框架改写而来，magic `RAND`，协议版本 1，HMAC-SHA256 帧认证 + 序号防重放，可选 PSK。
- agent 以 root（KernelSU/Magisk）或 shell 运行；root 时能力最全。
- proxy 与本机同平台；当前为 Windows x64，proxy 构建为 `x86_64-pc-windows-msvc` 的 `.exe`。原 Linux/proot 构建入口保留。
- agent 构建为 `aarch64-linux-android`（NDK API 28，Android 9+）。
- 当前 MCP 工具 64 个；`screen_capture` 会返回 MCP `image`，其余返回文本/JSON。

## 2. 当前环境（重要）

- 开发机：Windows x64，PowerShell；工作目录 `D:\workSpace\Github\RemoteAndroid`。
- 参考项目：`D:\workSpace\Github\RemoteOps`；本项目复用其协议/工程结构，但 Android 构建使用 NDK。
- Rust：本机 rustup / Cargo，host 为 `x86_64-pc-windows-msvc`；Android target 为 `aarch64-linux-android`。
- 本机 Android SDK：`D:\AndroidSDK`；NDK `29.0.14206865`，Platform `android-36`，Build-Tools `37.0.0`。
- JDK：优先使用 Android Studio 自带的 `C:\Program Files\Android\Android Studio\jbr`（JDK 21），避免 PATH 中 JDK 26 与旧 Java release 目标的兼容问题。
- 路径配置：`toolchain.local.json`（gitignore），示例为 `toolchain.local.example.json`；环境变量优先。
- Windows proxy：`dist/remote-android-proxy-windows-x86_64.exe`。连接手机可使用手机 IP 或 `adb forward tcp:18022 tcp:18022`。
- 旧真机验证环境：Redmi K50（matisse），Android 14 / SDK 34，arm64，1440x3200，KernelSU root。旧 `/root/RemoteAndroid` proot 路径及 DSH/Codex 配置仅为历史信息，不能当成本机已配置或手机已连接。
- RemoteAndroid 默认端口：agent `18022`，Java sidecar `18023`。
- 当前真机部署（2026-10-26）：`192.168.43.155` 使用 KernelSU，`192.168.43.27` 使用 Magisk；均通过模块 `/data/adb/modules/remoteAndroid` 部署，实际 agent 路径为 `/data/adb/modules/remoteAndroid/remote-android-agent`，监听 `0.0.0.0:18022`。部署方式、备份与验证记录见 `docs/deployment.md`；IP 可能随网络变化。
- `/data/local/tmp/remote-android-agent` 是手动部署路径；`.27` 的旧文件保留用于回退，当前进程已切换为模块中的 agent。
- 日志：
  - `/data/local/tmp/ra-agent.log`（开发时手动启动）
  - `/data/local/tmp/remote-android-ui.log`（sidecar）
- 不要在没有确认的情况下 `reboot`、`shutdown`、`pm uninstall`、`pm clear`、改系统分区。

## 3. 目录

```
crates/protocol/        帧协议 + 上传/下载消息
  src/encoding.rs       有界 JSON 编码（to_vec_bounded 等）
  src/arguments.rs      双端共享的文件/进程参数结构与校验（ValidateArguments）
  src/execution.rs      双端共享的 exec/sh_exec 参数结构与校验
crates/agent/
  src/lib.rs            operation dispatch + 参数结构
  src/service.rs        TCP 监听、连接接管、上传下载、已认证请求
  src/info.rs           agent_info / 能力 / 运行时实例
  src/main.rs           CLI
  src/android/
    exec.rs             /system/bin 命令执行封装（超时、输出上限）
    device.rs           device_info / getprop / 电池 / 内存 / 存储 / 网络
    screen.rs           screen_info / screen_capture（screencap + image resize/JPEG）
    ui.rs               UI 树解析、selector、find/click/text/scroll/press/global、缓存
    ui_helper.rs        常驻 UiAutomation sidecar 的启动/认证/命令封装（内嵌 jar）
    apps.rs             app 列表/信息/启动/停止/安装/卸载/URL
    settings.rs         settings get/put/list
    logcat.rs           logcat 读取/清理
    system.rs           电源、音量
  src/tools/            从 RemoteOps 复用并适配 Android：files/file_ops/command/jobs/process/timefmt
crates/proxy/
  src/mcp.rs            MCP 入口（JSON-RPC 分发、response_mode）
  src/mcp/catalog.rs    工具注册表（Tool 枚举、annotations、batch 资格）
  src/mcp/input.rs      全部工具 inputSchema
  src/mcp/parameters.rs 全部工具参数预检（invalid_params 不触网）
  src/mcp/dispatch.rs   PreparedCall prepare/execute
  src/mcp/batch.rs      整批预检、not_executed 标记
  src/mcp/tests.rs      MCP 边界回归测试
  src/client.rs         认证连接、探活、上传下载、reboot/wait
  src/client/error.rs   结构化错误（source/outcome/request_started/recovery）
  src/response.rs       MCP 边界 compact/full 投影（_response.omitted_fields）
  src/stdio.rs          有界 stdio 循环（超限输入排水、超限输出降级）
  src/main.rs           CLI + stdio::serve
ui-helper/
  src/com/remoteandroid/UiServer.java   Java sidecar（app_process 直接运行）
buildAll.ps1            Windows 一键构建入口
scripts/                本机工具链发现、PowerShell / Linux 构建、部署与冒烟脚本
assets/ra-ui.jar        构建产物，被 agent include_bytes! 内嵌
toolchain.local.json    本机 SDK/NDK/JDK 路径（gitignore）
vendor/                 旧 Linux/proot 工具链（Windows 不使用；gitignore）
```

## 4. 构建

```powershell
cd D:\workSpace\Github\RemoteAndroid
.\buildAll.ps1                 # sidecar + Android agent + Windows proxy → dist/
.\buildAll.ps1 -Check          # 构建 + workspace 测试/检查 + Android 交叉检查
```

单独构建：

```powershell
.\scripts\setup-toolchain.ps1  # 配置当前 PowerShell 进程，必要时安装 Android Rust target
.\scripts\build-ui-helper.ps1
cargo build --release --target aarch64-linux-android -p remote-android-agent
cargo build --release -p remote-android-proxy
```

工具链要点：

- Windows 使用本机 NDK `clang.exe --target=aarch64-linux-android28`，由 `scripts/setup-toolchain.ps1` 设置 Cargo linker、rustflags、AR；不要把个人绝对路径写入 `.cargo/config.toml`。
- PowerShell 流程复用 SDK Platform 的 `android.jar` 和 Build-Tools 的 `lib/d8.jar`，不会下载 `vendor/` 或修改系统/用户环境变量。
- `.cargo/config.toml` 的 `check-android` alias 用于交叉检查；先运行 setup 脚本。
- 旧 Linux/proot 流程仍为 `scripts/setup-toolchain.sh` / `scripts/build.sh`；arm64 Linux 必须用 `scripts/android-clang.sh` 的宿主 clang + NDK sysroot，不能运行官方 x86_64 NDK clang。
- `assets/ra-ui.jar` 必须存在才能 `cargo build`（`include_bytes!`）。先跑本平台的 `build-ui-helper` 脚本。
- 改 Java sidecar 后必须重建 jar，再重建 agent，否则内嵌的是旧 jar。

## 5. 部署 / 重启 / 测试

当前开发机可通过 adb 部署（仅在用户要求部署或执行真机验证时操作）：

```powershell
adb push dist/remote-android-agent-arm64 /data/local/tmp/remote-android-agent
adb shell chmod 755 /data/local/tmp/remote-android-agent
adb forward tcp:18022 tcp:18022
```

历史 proot 环境通过 remote-ops（手机宿主机真 root）部署的方式：

```text
mcp__remote-ops__upload_file local_path=/root/RemoteAndroid/target/aarch64-linux-android/release/remote-android-agent
  remote_path=/data/local/tmp/remote-android-agent overwrite=true
mcp__remote-ops__sh_exec:
  for pid in $(pidof remote-android-agent); do kill -9 $pid; done
  cd /data/local/tmp
  nohup /data/local/tmp/remote-android-agent --listen 127.0.0.1:18022 > /data/local/tmp/ra-agent.log 2>&1 &
```

Windows 使用 `python`，Linux/proot 可使用 `python3`。Python 脚本会自动选择当前系统的 proxy；先验证本地 MCP，再按实际手机连接执行真机测试：

```powershell
python scripts/mcp_smoke.py --local-only  # 无需手机
python scripts/mcp_smoke.py              # 需要 agent
python scripts/ra.py device_info
python scripts/shot.py 540 "$env:TEMP/shot.jpg"
```

历史 proot 示例：

```sh
python3 scripts/mcp_smoke.py
python3 scripts/ra.py device_info
python3 scripts/ra.py ui_dump '{"max_nodes":30}'
python3 scripts/ra.py screen_capture '{}'   # 图片输出被摘要
python3 scripts/shot.py 540 /tmp/shot.jpg   # 保存截图后用 read_image 看
```

`scripts/ra.py` 每次新建 proxy 连接；agent 允许新连接接管空闲连接，正常。

### 必测清单（改动后）

- `cargo test --workspace`
- `cargo check --workspace`
- Windows：`.\buildAll.ps1 -Check`；Linux/proot：`scripts/build.sh`
- Windows 本地 MCP：`python scripts/mcp_smoke.py --local-only`
- 以下为真机回归项：仅在手机已连接且任务涉及真机验证/部署时执行；没有连接时明确记录未测，不能把旧验证结果当作当前结果。
- 部署/重启 agent，`python scripts/mcp_smoke.py`
- `device_info` / `screen_info` / `screen_capture`（看图）
- `ui_dump`（`source` 应为 `uiautomation`，`dump_ms` 通常 < 100）
- `ui_find` / `ui_click`（文本节点 → 可点击祖先）
- `ui_set_text` Unicode（例如在设置搜索框输入“中文测试123”，再 `ui_find` 验证）
- `ui_scroll` 无 `until` 时只滑一次
- `ui_press back`、`ui_global home`
- `app_start` 后立即 `ui_dump`（默认等待 300 ms，应看到目标 app）
- `sh_exec` / `write_text` / `upload_file` / `download_file`
- `response_mode`：默认 compact（`agent_info`/`remote_status` 等带 `_response.omitted_fields`）；`response_mode=full` 返回完整字段
- `batch`：全部预检后再执行首项；参数错误整批拒绝；不确定错误（transport/protocol）后剩余项报 `not_executed`
- 错误参数快速拒绝：任何工具传未知字段/越界值应得 JSON-RPC `-32602`（`source=proxy`、`outcome=not_sent`），不触网
- sidecar 失败时 fallback `uiautomator` 仍可用（但慢；先确保没有 stale sidecar）

## 6. 已知坑

1. **不要在 `sh -c` 里用 `pkill -f <模式>` / `pgrep -f <模式>`**，shell 自己的 cmdline 会包含模式，可能把自己杀掉。用 `pidof <精确进程名>`，或运行时拼接模式：
   ```sh
   pat=$(printf 'com.remoteandroid.Ui%s' Server); pgrep -f "$pat"
   ```
2. **stale sidecar 会占住 UiAutomation**：新 sidecar 报
   `UiAutomationService ... already registered`。agent 的 `kill_stale()` 会按
   `com.remoteandroid.UiServer` 匹配并 `kill -9`，然后等 18023 端口释放。
   如果失败，手动：
   ```sh
   pat=$(printf 'com.remoteandroid.Ui%s' Server); for p in $(pgrep -f "$pat"); do kill -9 $p; done
   ```
3. sidecar 每个 agent 进程启动时生成新 token；旧 sidecar token 不匹配，agent 会杀掉重启。不要手动用固定 token 启动后不管，否则新 agent 首次 UI 调用会先清理它。
4. `uiautomator dump` 在动态页面可能 10–20 s，并会与常驻 sidecar 抢 UiAutomation；它只是 fallback。看到 `source: "uiautomator"` 且 `dump_ms` 很大，先修 sidecar。
5. agent 二进制本身没有开机自启；已安装的 Magisk / KernelSU 模块通过 `service.sh` 等待开机完成后启动。两台当前设备已安装模块，但尚未通过重启实测自启；手动部署到 `/data/local/tmp` 的实例仍需自行启动。模块无崩溃自动重启功能。
6. `screen_capture` 走 `screencap`；`FLAG_SECURE` 窗口会黑屏，这是系统限制。
7. `input text` 只支持 ASCII；Unicode 必须走 sidecar。sidecar 不可用时 `ui_set_text` 对非 ASCII 会返回 `unsupported`。
8. `screen_info` 用 `dumpsys` 文本解析；MIUI 字段与 AOSP 有差异，缺字段时可用 `sh_exec` 兜底。
9. 改 `crates/protocol` 的 magic/version/PSK 会让旧 proxy/agent 不兼容；两端口径必须一致。
10. 旧 proot 环境内存常 < 1 GiB，release LTO 构建用 `CARGO_BUILD_JOBS=3`；当前 Windows 开发机无需照搬该限制。不要并发跑多个大构建。
11. `/sdcard` 在 proot 可写但不可执行、不能建链接；把测试文件放 `/tmp` 或 `/root`。宿主机 `/data/local/tmp` 与 proot 不共享，读宿主机文件要用 remote-ops 的 `read_text`，或写到 `/sdcard` 共享。
12. 截图/XML 测试路径：sidecar 和 agent 都在宿主机，文件路径是**宿主机**路径；proot 里看不到 `/data/local/tmp`。调试时写到 `/sdcard/...` 两边都能读。
13. **用 remote-ops `sh_exec` 启动长驻进程必须 `setsid` + 全部 fd 重定向**：`cd DIR && setsid nohup ./prog --listen ... </dev/null >>log 2>&1 &`。若整条 AND-list 被后台化或进程持有 sh_exec 的 stdout/stderr 管道，remote-ops 会一直等到超时并清理整棵进程树（nohup 挡不住组杀），刚启动的进程会被一起杀掉。`.155` 部署时两次踩坑后用 setsid 解决。

## 7. 扩展工具

1. `crates/agent/src/lib.rs`：增加 operation 字符串、参数结构体、`dispatch` 分支、`SUPPORTED_OPERATIONS`。
2. Android 实现放 `crates/agent/src/android/`；命令用 `android::exec::run`（无 shell、超时、输出上限），避免字符串拼接注入。
3. `crates/proxy/src/mcp/`（四处同步，缺一不可）：
   - `catalog.rs` 注册表加 `Tool` 枚举项与 batch 资格、annotations；
   - `input.rs` 加 inputSchema（`tool()` helper 自动注入 response_mode）；
   - `parameters.rs` 加参数结构与预检（Android 专属走 `validators!` 宏；文件/进程/exec 类直接复用 protocol 共享结构 + `ValidateArguments`）；
   - `dispatch.rs` 在 `prepare()` 加分支（Android 工具转发原始 arguments，本地工具加 `Action` 分支）。
4. 涉及 UI 的操作后调用 `ui::invalidate_cache()`。
5. 更新 `README.md` 工具表与 `AGENTS.md` 必测清单。
6. 工具返回值尽量 JSON 化；大文本/图片走特殊 result 处理（参考 `screen_capture`、`read_text`；文本工具走 `render_result` 透传）。
7. 响应详略：诊断型大字段（如 `agent_info.supported_operations/limits` 及 lifecycle 结果内嵌 agent_info）加入 `response.rs` 的 `omitted_paths`，compact 模式自动省略并在 `_response.omitted_fields` 报告；不要无条件删 null/false 字段。

## 8. 当前验证状态（2026-11-21）

### 真机部署与回归（.155，Redmi K50 / Android 14 / KernelSU）

- 新版 agent（sha256 `a3ac11e7…`）经旧 agent 的 `upload_file`+`sh_exec` 自部署：staged → self-check → 备份 `/data/local/tmp/remote-android-agent.bak-20261121`（旧版 `44dd14fe…`）→ 替换 `/data/adb/modules/remoteAndroid/remote-android-agent` → 重启。旧 agent 被 kill 时连接中断，改经 remote-ops（.155:8022，v2.0.0/v4）带外通道完成替换与启动；agent 现以 root 运行（pid 22518），模块路径不变，重启后 service.sh 仍有效。
- 真机回归全部通过：`mcp_smoke.py` 全量（screen_capture 正确报熄屏错误）；device_info/screen_info；`ui_dump` source=uiautomation（热 dump 33 ms）；ui_find/ui_click（可点击祖先）；ui_set_text 中文「中文测试123」（sidecar 路径，ui_find 与截图双验证）；ui_scroll 无 until 恰好一次；ui_press back、ui_global home/unlock；app_start→ui_dump；write/read/patch/lines/hash；upload/download 往返 SHA-256 一致；remote_probe 243 ms。
- 新行为真机验证：预检拒绝 `-32602`（outcome=not_sent、不触网）；**远端确定性错误后会话保留**（`app_info` 未知包名 → tool_error 带 source=remote/outcome=remote_error 详情，随后 `remote_status` connected=true，旧代理为 false）；compact 省略 `supported_operations/limits` 并报 `_response.omitted_fields`，full 返回完整 57 项；batch 一轮往返两项成功、坏子项整批拒绝；PNG 截图 + `save_path` 设备存档 + 回传查看正常。
- 屏幕为安全锁屏时 MENU 解锁无效（keyguard 不消失），交互类测试在用户解锁后进行；测毕已恢复熄屏并清理 `/data/local/tmp/ra-test*`。开机自启仍未重启实测。未修改 Java sidecar；本轮无代码改动，未 commit。

### 代理边界工程化（本次，移植 RemoteOps 2.x 改进）

- 移植范围：协议层新增 `encoding.rs`（有界 JSON 编码）、`arguments.rs`/`execution.rs`（双端共享参数结构，agent 端 read/tail/write/stat/hash/pids/kill/exec/sh_exec 改用共享结构 + `decode_validated`）；agent `service.rs` 新增有界响应发送，响应超 2 MiB 回退 `response_too_large` 错误而不再断连；proxy 新增 `client/error.rs` 结构化错误（source/outcome/request_started/prior_requests/recovery），普通调用对远端确定性错误保留会话复用（传输类错误仍断开）；proxy 新增 `stdio.rs` 有界循环（超限输入排水、超限输出降级为 `response_limited`）；proxy 新增 `response.rs` compact/full 投影（默认 compact 单行 JSON，`agent_info`/`remote_probe`/`remote_status`/`set_remote`/`wait_remote`/`reboot` 省略 `supported_operations`/`limits` 并在 `_response.omitted_fields` 报告）；`mcp.rs` 拆分为 catalog/input/parameters/dispatch/batch/tests，全部 64 工具 proxy 端参数预检，batch 整批预检后才执行首项、不确定错误后剩余项标 `not_executed`；proxy 增加 `--response-mode` 参数；proxy 移除未使用的 base64/regex 依赖。
- 兼容性：wire 协议不变（magic `RAND`/protocol v1），`response_too_large` 仅为新增 error kind 字符串，新旧 proxy↔agent 互通；工具输入仅新增可选 `response_mode`。
- 验证：`cargo test --workspace` 79 项通过（protocol 16、agent 44、proxy 19）；`cargo check --workspace`、`cargo fmt --all -- --check` 通过；`python scripts/mcp_smoke.py --local-only` 通过（含 response_mode schema、preflight 拒绝、batch 预检/not_executed、超大输入排水断言）；`.uildAll.ps1 -Check` 通过，dist 产物已刷新。
- 未做：真机部署与真机回归（agent/proxy 二进制已重建但未推送手机）；本次未修改 Java sidecar。

### 真机模块部署（2026-10-26）

- 通过 RemoteAndroid 核实 `.155` 的 KernelSU 模块，并将完整模块复制至 `.27`（Sony Xperia XZ2 Premium，Android 15 / SDK 35，Magisk 31.1）。
- 模块文件 SHA-256 全部一致；`.27` 当前 agent 从模块目录以 root 运行，PID 30984；重复执行 `service.sh` 未产生新进程。
- `.27` MCP 冒烟中的设备信息、屏幕信息、应用列表、设置读取、UI 树、UI 查找、logcat 通过；另行临时唤醒后截图成功并已查看，随后恢复熄屏。UI 树来源 `uiautomation`，后续抓取约 16 ms。
- 未重启手机，开机自启未实测；未执行完整交互回归。本次未修改或重建 Rust / Java 源码。详情见 `docs/deployment.md`。

### Windows 开发环境迁移（此前）

- Windows 本机 `buildAll.ps1 -Check` 通过：sidecar、Android arm64 agent、Windows x64 proxy 均已构建，产物在 `dist/`。
- 使用 Rust 1.98.1、NDK `29.0.14206865`、SDK Platform 36、Build-Tools 37.0.0 和 Android Studio JDK 21；agent 的 ELF 元数据确认 AArch64、API 28、NDK r29。
- `cargo test --workspace` 共 59 项通过；`cargo check --workspace`、`cargo check-android`、`cargo fmt --all -- --check` 通过。
- Windows proxy 本地 MCP 冒烟通过：初始化、64 个工具、`remote_status`；Python 脚本支持从其他工作目录自动定位本机产物。
- 此次为开发环境迁移，未部署/重启手机，未重新执行 Android 真机回归。

### 历史真机验证（2026-10-18）

- 真机 Android 14 验证通过：device_info、screen_info、screen_capture（MCP image，含 screen_on/keyguard 元数据；屏幕熄灭返回明确错误）、ui_dump（sidecar 15–60 ms，`source=uiautomation`）、ui_find、ui_click（含可点击祖先）、ui_set_text（中文 `中文测试123` / `测试wifi`、clear=false 追加）、ui_scroll（无 until 只滑一次）、ui_swipe、ui_press back、ui_global notifications/collapse、app_start（默认等待 300 ms）/stop、app_list/info、settings get/put/list、logcat、volume get、upload/download（SHA-256 一致）、文件工具、sh_exec、后台进程作业、MCP batch、remote_probe/status/wait_remote。
- DSH 内的 `mcp__remote-android__*` 工具已实际调用验证（agent_info、remote_probe、screen_info、ui_dump、screen_capture）。
- 未验证：app_install/uninstall（避免动用户应用）、reboot（避免重启）、x86_64 agent、Android 9/10 真机。
