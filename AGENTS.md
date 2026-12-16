# RemoteAndroid — Agent 工作说明

先阅读本文件和 `README.md`。构建命令从仓库根目录运行，真机部署按 `docs/deployment.md` 操作。

## 1. 项目是什么

RemoteAndroid 是一套 **专门控制 Android 手机** 的 MCP 工具链：

```
MCP 客户端
  → remote-android-proxy   (PC / proot，stdio MCP)
  → remote-android-agent   (Android 9+ arm64，Rust + NDK)
  → UiAutomation sidecar   (app_process + ra-ui.jar，127.0.0.1:18023)
```

- 协议：RemoteOps v3 框架改写而来，magic `RAND`，协议版本 1，HMAC-SHA256 帧认证 + 序号防重放，可选 PSK。
- agent 以 root（KernelSU/Magisk）或 shell 运行；root 时能力最全。
- proxy 在 Windows、Linux 或 proot 主机上运行，使用适合主机架构的构建产物。
- agent 构建为 `aarch64-linux-android`（NDK API 28，Android 9+）。
- 当前 MCP 工具 64 个；`screen_capture` 会返回 MCP `image`，其余返回文本/JSON。

## 2. 构建环境与设备配置

- Windows 使用 PowerShell 7 和本机安装的 Rust、Android SDK/NDK、JDK。Linux / proot 使用宿主 Clang 及 `vendor/` 下的构建依赖。
- 自定义安装路径通过环境变量或 Git 忽略的 `toolchain.local.json` 配置。可复制 `toolchain.local.example.json` 后按需填写，`null` 表示自动发现。Windows 主机上的 `sh_exec` 使用 Git Bash，也可用 `REMOTE_ANDROID_GIT_BASH` 指定其可执行文件的绝对路径。
- agent 默认端口为 `18022`，Java sidecar 默认监听手机回环地址的 `18023`。使用 ADB 转发或按实际设备地址配置连接。
- 手动部署通常使用 `/data/local/tmp/remote-android-agent`；模块安装及启动见 `docs/deployment.md`。agent 日志路径由启动命令决定，sidecar 日志为 `/data/local/tmp/remote-android-ui.log`。
- 不要在没有确认的情况下执行 `reboot`、`shutdown`、`pm uninstall`、`pm clear` 或修改系统分区。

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
module/                 Magisk / KernelSU 模块模板
buildAll.ps1            Windows 构建与模块打包入口
scripts/                本机工具链发现、PowerShell / Linux 构建、部署与冒烟脚本
assets/ra-ui.jar        构建产物，被 agent include_bytes! 内嵌
toolchain.local.json    本机 SDK/NDK/JDK 路径（gitignore）
vendor/                 旧 Linux/proot 工具链（Windows 不使用；gitignore）
```

## 4. 构建

```powershell
.\buildAll.ps1                 # sidecar + Android agent + Windows proxy → dist/
.\buildAll.ps1 -Check          # 构建 + workspace 测试/检查 + Android 交叉检查
.\buildAll.ps1 -Check -Module  # 同时生成可刷入的模块 ZIP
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
- Linux/proot 构建使用 `scripts/setup-toolchain.sh` / `scripts/build.sh`；arm64 Linux 必须用 `scripts/android-clang.sh` 的宿主 clang + NDK sysroot，不能运行官方 x86_64 NDK clang。
- Linux/proot 使用 `scripts/build.sh --module` 构建模块。两端使用 Python 3.11+ 运行 `scripts/package_module.py`，产物为 `dist/remote-android-module-v<版本>.zip`。
- `assets/ra-ui.jar` 必须存在才能 `cargo build`（`include_bytes!`）。先跑本平台的 `build-ui-helper` 脚本。
- 改 Java sidecar 后必须重建 jar，再重建 agent，否则内嵌的是旧 jar。

## 5. 部署 / 重启 / 测试

仅在任务要求部署或真机验证且设备已连接时操作。常规部署使用 Releases 中的 Magisk / KernelSU 模块 ZIP，调试自建 agent 可通过 ADB 手动部署。安装、连接和更新步骤见 `docs/deployment.md`。

Windows 使用 `python`，Linux/proot 可使用 `python3`。Python 脚本会自动选择当前系统的 proxy；先验证本地 MCP，再按实际手机连接执行真机测试：

```powershell
python scripts/mcp_smoke.py --local-only  # 无需手机
python scripts/mcp_smoke.py              # 需要 agent
python scripts/ra.py device_info
python scripts/shot.py 540 ./shot.jpg
```

Linux / proot 示例：

```sh
python3 scripts/mcp_smoke.py
python3 scripts/ra.py device_info
python3 scripts/ra.py ui_dump '{"max_nodes":30}'
python3 scripts/ra.py screen_capture '{}'   # 图片输出被摘要
python3 scripts/shot.py 540 ./shot.jpg   # 保存截图后用 read_image 看
```

`scripts/ra.py` 每次新建 proxy 连接；agent 允许新连接接管空闲连接，正常。

### 必测清单（改动后）

- `cargo test --workspace`
- `cargo check --workspace`
- Windows：`.\buildAll.ps1 -Check`；Linux/proot：`scripts/build.sh`
- Windows 本地 MCP：`python scripts/mcp_smoke.py --local-only`
- 模块打包改动后，生成 ZIP 并核对归档根目录、`module.prop` 版本、脚本权限和 Android arm64 二进制。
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
5. 可用 Magisk 或 KernelSU 模块的 `service.sh` 在开机后启动 agent。手动部署的进程需在设备重启后重新启动。
6. `screen_capture` 走 `screencap`；`FLAG_SECURE` 窗口会黑屏，这是系统限制。
7. `input text` 只支持 ASCII；Unicode 必须走 sidecar。sidecar 不可用时 `ui_set_text` 对非 ASCII 会返回 `unsupported`。
8. `screen_info` 用 `dumpsys` 文本解析；MIUI 字段与 AOSP 有差异，缺字段时可用 `sh_exec` 兜底。
9. 改 `crates/protocol` 的 magic/version/PSK 会让旧 proxy/agent 不兼容；两端口径必须一致。
10. 内存受限的环境可降低 `CARGO_BUILD_JOBS`，避免并发运行多个 release 构建。
11. proot 和 Android 宿主可能使用不同的文件系统视图。截图保存路径和上传下载的远端路径由 Android agent 解析。需要跨环境查看时，使用文件传输工具或双方可读的位置。
12. 通过带执行超时的远程 shell 启动长驻进程时，确保新进程脱离原会话且 stdin、stdout、stderr 都已重定向，避免远程命令等待或清理进程树。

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
