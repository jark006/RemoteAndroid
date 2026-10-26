pub mod android;
pub mod error;
pub mod info;
pub mod service;
pub mod tools;

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use android::apps;
use android::logcat;
use android::screen::{CaptureOptions, screen_capture};
use android::settings;
use android::system;
use android::ui::{self, Selector};
use error::{AgentError, AgentResult};
use tools::jobs::JobManager;

use remote_android_protocol::{DEFAULT_PROCESS_JOB_TIMEOUT_MS, DEFAULT_REBOOT_DELAY_MS};

pub const SUPPORTED_OPERATIONS: &[&str] = &[
    "agent_info",
    "device_info",
    "screen_info",
    "screen_capture",
    "ui_dump",
    "ui_find",
    "ui_wait",
    "ui_click",
    "ui_set_text",
    "ui_scroll",
    "ui_swipe",
    "ui_press",
    "ui_global",
    "current_app",
    "app_list",
    "app_info",
    "app_start",
    "app_stop",
    "app_clear",
    "app_install",
    "app_uninstall",
    "app_set_enabled",
    "open_url",
    "settings_get",
    "settings_put",
    "settings_list",
    "logcat",
    "logcat_clear",
    "device_power",
    "volume",
    "reboot",
    "sh_exec",
    "exec",
    "process_start",
    "process_output",
    "process_wait",
    "process_signal",
    "process_close",
    "pids",
    "process_info",
    "kill",
    "pkill",
    "read_text",
    "read_file_lines",
    "tail_text",
    "write_text",
    "apply_patch",
    "list_files",
    "grep",
    "stat",
    "file_hash",
    "mkdir",
    "remove",
    "move",
    "copy",
    "chmod",
    "symlink",
];

pub fn dispatch(
    operation: &str,
    arguments: Value,
    jobs: &JobManager,
    max_transfer_bytes: u64,
) -> AgentResult<Value> {
    match operation {
        "agent_info" => {
            let _: EmptyArgs = decode(arguments)?;
            Ok(info::agent_info(max_transfer_bytes))
        }
        "device_info" => {
            let _: EmptyArgs = decode(arguments)?;
            android::device::device_info()
        }
        "screen_info" => {
            let _: EmptyArgs = decode(arguments)?;
            android::screen::screen_info()
        }
        "screen_capture" => {
            let args: ScreenshotArgs = decode(arguments)?;
            screen_capture(CaptureOptions {
                format: args.format,
                max_width: args.max_width,
                max_height: args.max_height,
                quality: args.quality,
                inline: args.inline,
                save_path: args.save_path,
            })
        }
        "ui_dump" => {
            let args: UiDumpArgs = decode(arguments)?;
            ui::dump_args(args.max_nodes, args.max_depth, args.include_all, args.fresh)
        }
        "ui_find" => {
            let args: UiFindArgs = decode(arguments)?;
            ui::find_args(
                &args.selector.unwrap_or_default(),
                args.limit,
                args.fresh,
                args.include_invisible,
            )
        }
        "ui_wait" => {
            let args: UiWaitArgs = decode(arguments)?;
            ui::wait_args(
                &args.selector,
                &args.state,
                args.timeout_ms,
                args.interval_ms,
            )
        }
        "ui_click" => {
            let args: UiClickArgs = decode(arguments)?;
            ui::click(ui::ClickArgs {
                selector: args.selector,
                x: args.x,
                y: args.y,
                index: args.index,
                long: args.long,
                double: args.double,
                duration_ms: args.duration_ms,
                wait_after_ms: args.wait_after_ms,
                find_timeout_ms: args.find_timeout_ms,
                fresh: args.fresh,
                verify: args.verify,
                verify_timeout_ms: args.verify_timeout_ms,
            })
        }
        "ui_set_text" => {
            let args: UiSetTextArgs = decode(arguments)?;
            ui::set_text(ui::SetTextArgs {
                selector: args.selector,
                x: args.x,
                y: args.y,
                text: args.text,
                clear: args.clear,
                submit: args.submit,
                wait_after_ms: args.wait_after_ms,
                fresh: args.fresh,
            })
        }
        "ui_scroll" => {
            let args: UiScrollArgs = decode(arguments)?;
            ui::scroll(ui::ScrollArgs {
                selector: args.selector,
                direction: args.direction,
                percent: args.percent,
                duration_ms: args.duration_ms,
                until: args.until,
                max_swipes: args.max_swipes,
                wait_after_ms: args.wait_after_ms,
                fresh: args.fresh,
            })
        }
        "ui_swipe" => {
            let args: UiSwipeArgs = decode(arguments)?;
            ui::swipe_args(ui::SwipeArgs {
                from: (args.from.0, args.from.1),
                to: (args.to.0, args.to.1),
                duration_ms: args.duration_ms,
                wait_after_ms: args.wait_after_ms,
            })
        }
        "ui_press" => {
            let args: UiPressArgs = decode(arguments)?;
            ui::press(&args.key, args.repeat, args.long_press)
        }
        "ui_global" => {
            let args: UiGlobalArgs = decode(arguments)?;
            ui::global(&args.action)
        }
        "current_app" => {
            let _: EmptyArgs = decode(arguments)?;
            apps::current_app()
        }
        "app_list" => {
            let args: AppListArgs = decode(arguments)?;
            apps::app_list(
                &args.scope,
                args.filter.as_deref(),
                args.include_apk_path,
                args.limit,
            )
        }
        "app_info" => {
            let args: PackageArgs = decode(arguments)?;
            apps::app_info(&args.package)
        }
        "app_start" => {
            let args: AppStartArgs = decode(arguments)?;
            apps::app_start(apps::AppStart {
                package: args.package,
                activity: args.activity,
                action: args.action,
                data: args.data,
                extras: args.extras,
                wait_after_ms: args.wait_after_ms,
            })
        }
        "app_stop" => {
            let args: PackageArgs = decode(arguments)?;
            apps::app_stop(&args.package)
        }
        "app_clear" => {
            let args: PackageArgs = decode(arguments)?;
            apps::app_clear(&args.package)
        }
        "app_install" => {
            let args: AppInstallArgs = decode(arguments)?;
            apps::app_install(apps::InstallArgs {
                apk_path: args.apk_path,
                replace: args.replace,
                downgrade: args.downgrade,
                grant_permissions: args.grant_permissions,
                user: args.user,
            })
        }
        "app_uninstall" => {
            let args: AppUninstallArgs = decode(arguments)?;
            apps::app_uninstall(apps::UninstallArgs {
                package: args.package,
                user: args.user,
                keep_data: args.keep_data,
            })
        }
        "app_set_enabled" => {
            let args: AppEnabledArgs = decode(arguments)?;
            apps::app_set_enabled(&args.package, args.enabled)
        }
        "open_url" => {
            let args: OpenUrlArgs = decode(arguments)?;
            apps::open_url(&args.url, args.package.as_deref())
        }
        "settings_get" => {
            let args: SettingsGetArgs = decode(arguments)?;
            settings::get(&args.namespace, &args.key)
        }
        "settings_put" => {
            let args: SettingsPutArgs = decode(arguments)?;
            settings::put(&args.namespace, &args.key, &setting_text(&args.value)?)
        }
        "settings_list" => {
            let args: SettingsListArgs = decode(arguments)?;
            settings::list(&args.namespace, args.filter.as_deref(), args.limit)
        }
        "logcat" => {
            let args: LogcatArgs = decode(arguments)?;
            logcat::logcat(logcat::LogcatArgs {
                lines: args.lines,
                filters: args.filters,
                pid: args.pid,
                buffer: args.buffer,
                clear_before: args.clear_before,
            })
        }
        "logcat_clear" => {
            let args: LogcatClearArgs = decode(arguments)?;
            logcat::clear(args.buffer.as_deref())
        }
        "device_power" => {
            let args: DevicePowerArgs = decode(arguments)?;
            system::power(&args.action, args.delay_ms)
        }
        "reboot" => {
            let args: RebootArgs = decode(arguments)?;
            system::power("reboot", args.delay_ms)
        }
        "volume" => {
            let args: VolumeArgs = decode(arguments)?;
            system::volume(&args.action, &args.stream, args.level)
        }
        "sh_exec" | "shell" => {
            let args: ShArgs = decode(arguments)?;
            tools::command::sh_exec(&args.command, args.timeout_ms)
        }
        "exec" => {
            let args: ExecArgs = decode(arguments)?;
            tools::command::exec(
                &args.program,
                &args.args,
                args.cwd.as_deref(),
                &args.env,
                args.timeout_ms,
            )
        }
        "process_start" => {
            let args: ProcessStartArgs = decode(arguments)?;
            tools::jobs::process_start(
                jobs,
                &args.program,
                &args.args,
                args.cwd.as_deref(),
                &args.env,
                args.timeout_ms,
            )
        }
        "process_output" => {
            let args: ProcessOutputArgs = decode(arguments)?;
            tools::jobs::process_output(
                jobs,
                args.job_id,
                args.stdout_cursor,
                args.stderr_cursor,
                args.max_bytes,
            )
        }
        "process_wait" => {
            let args: ProcessWaitArgs = decode(arguments)?;
            tools::jobs::process_wait(jobs, args.job_id, args.wait_ms)
        }
        "process_signal" => {
            let args: ProcessSignalArgs = decode(arguments)?;
            tools::jobs::process_signal(jobs, args.job_id, args.signal)
        }
        "process_close" => {
            let args: JobIdArgs = decode(arguments)?;
            tools::jobs::process_close(jobs, args.job_id)
        }
        "pids" => {
            let args: PidsArgs = decode(arguments)?;
            tools::process::pids(args.filter.as_deref(), args.cursor.as_deref(), args.limit)
        }
        "process_info" => {
            let args: PidArgs = decode(arguments)?;
            tools::process::process_info(args.pid)
        }
        "kill" => {
            let args: KillArgs = decode(arguments)?;
            tools::process::kill(args.pid, args.signal)
        }
        "pkill" => {
            let args: PkillArgs = decode(arguments)?;
            tools::process::pkill(&args.name, args.signal)
        }
        "read_text" => {
            let args: ReadTextArgs = decode(arguments)?;
            tools::files::read_text(&args.path, args.offset, args.max_bytes)
        }
        "read_file_lines" => {
            let args: ReadFileLinesArgs = decode(arguments)?;
            tools::files::read_file_lines(
                &args.path,
                args.start_line,
                args.end_line,
                args.max_bytes,
            )
        }
        "tail_text" => {
            let args: TailTextArgs = decode(arguments)?;
            tools::files::tail_text(&args.path, args.lines, args.max_bytes)
        }
        "write_text" => {
            let args: WriteTextArgs = decode(arguments)?;
            tools::files::write_text(&args.path, &args.content)
        }
        "apply_patch" => {
            let args: ApplyPatchArgs = decode(arguments)?;
            tools::files::apply_patch(&args.path, &args.patch, args.expected_sha256.as_deref())
        }
        "list_files" => {
            let args: ListFilesArgs = decode(arguments)?;
            tools::files::list_files(
                &args.path,
                args.cursor.as_deref(),
                args.limit,
                args.recursive,
                args.pattern.as_deref(),
                args.max_depth,
            )
        }
        "grep" => {
            let args: GrepArgs = decode(arguments)?;
            tools::files::grep(
                &args.path,
                &args.pattern,
                args.glob.as_deref(),
                args.case_sensitive,
                args.max_results,
                args.max_file_bytes,
            )
        }
        "stat" => {
            let args: PathArgs = decode(arguments)?;
            tools::files::stat(&args.path)
        }
        "file_hash" => {
            let args: HashArgs = decode(arguments)?;
            tools::files::file_hash(&args.path, args.max_bytes)
        }
        "mkdir" => {
            let args: MkdirArgs = decode(arguments)?;
            tools::file_ops::mkdir(&args.path, args.recursive, args.mode)
        }
        "remove" => {
            let args: RemoveArgs = decode(arguments)?;
            tools::file_ops::remove(&args.path, args.recursive)
        }
        "move" => {
            let args: MoveArgs = decode(arguments)?;
            tools::file_ops::move_path(&args.source, &args.destination, args.overwrite)
        }
        "copy" => {
            let args: CopyArgs = decode(arguments)?;
            tools::file_ops::copy_path(
                &args.source,
                &args.destination,
                args.overwrite,
                args.recursive,
            )
        }
        "chmod" => {
            let args: ChmodArgs = decode(arguments)?;
            tools::file_ops::chmod(&args.path, args.mode)
        }
        "symlink" => {
            let args: SymlinkArgs = decode(arguments)?;
            tools::file_ops::symlink(
                &args.target,
                &args.link_path,
                args.overwrite,
                args.target_kind.as_deref(),
            )
        }
        _ => Err(AgentError::invalid(format!(
            "unknown operation: {operation}"
        ))),
    }
}

fn setting_text(value: &Value) -> AgentResult<String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Bool(flag) => Ok(if *flag {
            "1".to_string()
        } else {
            "0".to_string()
        }),
        Value::Number(number) => Ok(number.to_string()),
        Value::Null => Err(AgentError::invalid("value must not be null")),
        _ => Err(AgentError::invalid(
            "value must be a string, number or boolean",
        )),
    }
}

fn decode<T: for<'de> Deserialize<'de>>(value: Value) -> AgentResult<T> {
    serde_json::from_value(value).map_err(|err| AgentError::invalid(err.to_string()))
}

fn default_true() -> bool {
    true
}
fn default_read_bytes() -> usize {
    1024 * 1024
}
fn default_tail_bytes() -> usize {
    256 * 1024
}
fn default_line_bytes() -> usize {
    256 * 1024
}
fn default_lines() -> usize {
    100
}
fn default_start_line() -> u64 {
    1
}
fn default_list_limit() -> usize {
    200
}
fn default_list_depth() -> usize {
    16
}
fn default_grep_results() -> usize {
    200
}
fn default_grep_file_bytes() -> u64 {
    1024 * 1024
}
fn default_pid_limit() -> usize {
    1024
}
fn default_timeout() -> u64 {
    tools::command::DEFAULT_TIMEOUT_MS
}
fn default_signal() -> i32 {
    15
}
fn default_hash_bytes() -> u64 {
    tools::files::FILE_HASH_MAX_BYTES
}
fn default_process_job_timeout() -> u64 {
    DEFAULT_PROCESS_JOB_TIMEOUT_MS
}
fn default_process_output_bytes() -> usize {
    remote_android_protocol::DEFAULT_PROCESS_OUTPUT_BYTES
}
fn default_process_wait() -> u64 {
    remote_android_protocol::DEFAULT_PROCESS_WAIT_MS
}
fn default_reboot_delay() -> u64 {
    DEFAULT_REBOOT_DELAY_MS
}
fn default_screenshot_width() -> u32 {
    720
}
fn default_screenshot_quality() -> u8 {
    80
}
fn default_screenshot_format() -> String {
    "jpeg".to_string()
}
fn default_ui_max_nodes() -> usize {
    300
}
fn default_ui_max_depth() -> usize {
    50
}
fn default_ui_find_limit() -> usize {
    20
}
fn default_ui_index() -> usize {
    0
}
fn default_ui_click_duration() -> u64 {
    700
}
fn default_ui_wait_after() -> u64 {
    300
}
fn default_ui_find_timeout() -> u64 {
    2_000
}
fn default_ui_verify_timeout() -> u64 {
    3_000
}
fn default_ui_text_wait() -> u64 {
    150
}
fn default_scroll_percent() -> u32 {
    60
}
fn default_scroll_duration() -> u64 {
    300
}
fn default_scroll_swipes() -> u32 {
    5
}
fn default_scroll_wait() -> u64 {
    250
}
fn default_wait_timeout() -> u64 {
    5_000
}
fn default_wait_interval() -> u64 {
    500
}
fn default_press_repeat() -> u32 {
    1
}
fn default_global_state() -> String {
    "present".to_string()
}
fn default_app_scope() -> String {
    "third_party".to_string()
}
fn default_app_limit() -> usize {
    500
}
fn default_app_wait() -> u64 {
    300
}
fn default_logcat_lines() -> usize {
    200
}
fn default_volume_action() -> String {
    "get".to_string()
}
fn default_volume_stream() -> String {
    "music".to_string()
}
fn default_settings_limit() -> usize {
    200
}
fn default_power_delay() -> u64 {
    1_000
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScreenshotArgs {
    #[serde(default = "default_screenshot_format")]
    format: String,
    #[serde(default = "default_screenshot_width")]
    max_width: u32,
    #[serde(default)]
    max_height: u32,
    #[serde(default = "default_screenshot_quality")]
    quality: u8,
    #[serde(default = "default_true")]
    inline: bool,
    save_path: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiDumpArgs {
    #[serde(default = "default_ui_max_nodes")]
    max_nodes: usize,
    #[serde(default = "default_ui_max_depth")]
    max_depth: usize,
    #[serde(default)]
    include_all: bool,
    #[serde(default = "default_true")]
    fresh: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiFindArgs {
    selector: Option<Selector>,
    #[serde(default = "default_ui_find_limit")]
    limit: usize,
    #[serde(default)]
    fresh: bool,
    #[serde(default)]
    include_invisible: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiWaitArgs {
    selector: Selector,
    #[serde(default = "default_global_state")]
    state: String,
    #[serde(default = "default_wait_timeout")]
    timeout_ms: u64,
    #[serde(default = "default_wait_interval")]
    interval_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiClickArgs {
    selector: Option<Selector>,
    x: Option<i32>,
    y: Option<i32>,
    #[serde(default = "default_ui_index")]
    index: usize,
    #[serde(default)]
    long: bool,
    #[serde(default)]
    double: bool,
    #[serde(default = "default_ui_click_duration")]
    duration_ms: u64,
    #[serde(default = "default_ui_wait_after")]
    wait_after_ms: u64,
    #[serde(default = "default_ui_find_timeout")]
    find_timeout_ms: u64,
    #[serde(default = "default_true")]
    fresh: bool,
    verify: Option<Selector>,
    #[serde(default = "default_ui_verify_timeout")]
    verify_timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiSetTextArgs {
    selector: Option<Selector>,
    x: Option<i32>,
    y: Option<i32>,
    text: String,
    #[serde(default = "default_true")]
    clear: bool,
    #[serde(default)]
    submit: bool,
    #[serde(default = "default_ui_text_wait")]
    wait_after_ms: u64,
    #[serde(default = "default_true")]
    fresh: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiScrollArgs {
    selector: Option<Selector>,
    #[serde(default = "default_scroll_up")]
    direction: String,
    #[serde(default = "default_scroll_percent")]
    percent: u32,
    #[serde(default = "default_scroll_duration")]
    duration_ms: u64,
    until: Option<Selector>,
    #[serde(default = "default_scroll_swipes")]
    max_swipes: u32,
    #[serde(default = "default_scroll_wait")]
    wait_after_ms: u64,
    #[serde(default = "default_true")]
    fresh: bool,
}

fn default_scroll_up() -> String {
    "up".to_string()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiSwipeArgs {
    from: (i32, i32),
    to: (i32, i32),
    #[serde(default = "default_scroll_duration")]
    duration_ms: u64,
    #[serde(default = "default_ui_wait_after")]
    wait_after_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiPressArgs {
    key: String,
    #[serde(default = "default_press_repeat")]
    repeat: u32,
    #[serde(default)]
    long_press: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UiGlobalArgs {
    action: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppListArgs {
    #[serde(default = "default_app_scope")]
    scope: String,
    filter: Option<String>,
    #[serde(default)]
    include_apk_path: bool,
    #[serde(default = "default_app_limit")]
    limit: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackageArgs {
    package: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppStartArgs {
    package: Option<String>,
    activity: Option<String>,
    action: Option<String>,
    data: Option<String>,
    #[serde(default)]
    extras: BTreeMap<String, Value>,
    #[serde(default = "default_app_wait")]
    wait_after_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppInstallArgs {
    apk_path: String,
    #[serde(default = "default_true")]
    replace: bool,
    #[serde(default)]
    downgrade: bool,
    #[serde(default)]
    grant_permissions: bool,
    user: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppUninstallArgs {
    package: String,
    user: Option<String>,
    #[serde(default)]
    keep_data: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppEnabledArgs {
    package: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenUrlArgs {
    url: String,
    package: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsGetArgs {
    #[serde(default = "default_system_namespace")]
    namespace: String,
    key: String,
}

fn default_system_namespace() -> String {
    "system".to_string()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsPutArgs {
    #[serde(default = "default_system_namespace")]
    namespace: String,
    key: String,
    value: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsListArgs {
    #[serde(default = "default_system_namespace")]
    namespace: String,
    filter: Option<String>,
    #[serde(default = "default_settings_limit")]
    limit: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LogcatArgs {
    #[serde(default = "default_logcat_lines")]
    lines: usize,
    #[serde(default)]
    filters: Vec<String>,
    pid: Option<u32>,
    buffer: Option<String>,
    #[serde(default)]
    clear_before: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LogcatClearArgs {
    buffer: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DevicePowerArgs {
    action: String,
    #[serde(default = "default_power_delay")]
    delay_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RebootArgs {
    #[serde(default = "default_reboot_delay")]
    delay_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VolumeArgs {
    #[serde(default = "default_volume_action")]
    action: String,
    #[serde(default = "default_volume_stream")]
    stream: String,
    level: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadTextArgs {
    path: String,
    #[serde(default)]
    offset: u64,
    #[serde(default = "default_read_bytes")]
    max_bytes: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadFileLinesArgs {
    path: String,
    #[serde(default = "default_start_line")]
    start_line: u64,
    end_line: Option<u64>,
    #[serde(default = "default_line_bytes")]
    max_bytes: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TailTextArgs {
    path: String,
    #[serde(default = "default_lines")]
    lines: usize,
    #[serde(default = "default_tail_bytes")]
    max_bytes: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteTextArgs {
    path: String,
    content: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyPatchArgs {
    path: String,
    patch: String,
    expected_sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListFilesArgs {
    path: String,
    cursor: Option<String>,
    #[serde(default = "default_list_limit")]
    limit: usize,
    #[serde(default)]
    recursive: bool,
    pattern: Option<String>,
    #[serde(default = "default_list_depth")]
    max_depth: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GrepArgs {
    path: String,
    pattern: String,
    glob: Option<String>,
    #[serde(default = "default_true")]
    case_sensitive: bool,
    #[serde(default = "default_grep_results")]
    max_results: usize,
    #[serde(default = "default_grep_file_bytes")]
    max_file_bytes: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathArgs {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HashArgs {
    path: String,
    #[serde(default = "default_hash_bytes")]
    max_bytes: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MkdirArgs {
    path: String,
    #[serde(default)]
    recursive: bool,
    mode: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveArgs {
    path: String,
    #[serde(default)]
    recursive: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveArgs {
    source: String,
    destination: String,
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyArgs {
    source: String,
    destination: String,
    #[serde(default)]
    overwrite: bool,
    #[serde(default)]
    recursive: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChmodArgs {
    path: String,
    mode: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SymlinkArgs {
    target: String,
    link_path: String,
    #[serde(default)]
    overwrite: bool,
    target_kind: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShArgs {
    command: String,
    #[serde(default = "default_timeout")]
    timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExecArgs {
    program: String,
    #[serde(default)]
    args: Vec<String>,
    cwd: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default = "default_timeout")]
    timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcessStartArgs {
    program: String,
    #[serde(default)]
    args: Vec<String>,
    cwd: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default = "default_process_job_timeout")]
    timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcessOutputArgs {
    job_id: u64,
    #[serde(default)]
    stdout_cursor: u64,
    #[serde(default)]
    stderr_cursor: u64,
    #[serde(default = "default_process_output_bytes")]
    max_bytes: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcessWaitArgs {
    job_id: u64,
    #[serde(default = "default_process_wait")]
    wait_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcessSignalArgs {
    job_id: u64,
    #[serde(default = "default_signal")]
    signal: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobIdArgs {
    job_id: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PidsArgs {
    filter: Option<String>,
    cursor: Option<String>,
    #[serde(default = "default_pid_limit")]
    limit: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PidArgs {
    pid: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KillArgs {
    pid: i32,
    #[serde(default = "default_signal")]
    signal: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PkillArgs {
    name: String,
    #[serde(default = "default_signal")]
    signal: i32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_unknown_arguments() {
        let jobs = JobManager::new();
        let error = dispatch(
            "stat",
            json!({"path": ".", "extra": true}),
            &jobs,
            remote_android_protocol::DEFAULT_MAX_TRANSFER_BYTES,
        )
        .unwrap_err();
        assert_eq!(error.kind, "invalid_params");
    }

    #[test]
    fn file_tools_operate_on_binary_safe_paths() {
        let jobs = JobManager::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hello.txt");
        dispatch(
            "write_text",
            json!({"path": path, "content": "hello"}),
            &jobs,
            remote_android_protocol::DEFAULT_MAX_TRANSFER_BYTES,
        )
        .unwrap();
        let result = dispatch(
            "read_text",
            json!({"path": path}),
            &jobs,
            remote_android_protocol::DEFAULT_MAX_TRANSFER_BYTES,
        )
        .unwrap();
        assert_eq!(result["text"], "hello");
    }

    #[test]
    fn unknown_operation_is_rejected() {
        let jobs = JobManager::new();
        let error = dispatch(
            "not_a_tool",
            json!({}),
            &jobs,
            remote_android_protocol::DEFAULT_MAX_TRANSFER_BYTES,
        )
        .unwrap_err();
        assert!(error.message.contains("unknown operation"));
    }
}
