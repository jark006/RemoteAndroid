//! Proxy-side argument decoding and validation. Every tool argument is decoded
//! and range-checked here before any device I/O, so invalid parameters fail
//! fast as preflight errors and batch calls never partially execute.
//!
//! Most structs below are decode-only mirrors of the agent's argument types:
//! their fields exist to pin the accepted wire shape, and validated arguments
//! are forwarded untouched, so unread fields are expected.
#![allow(dead_code)]

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::client::ClientError;

use remote_android_protocol::arguments::{
    HashArgs, KillArgs, PathArgs, PidArgs, PidsArgs, ReadFileLinesArgs, ReadTextArgs, TailTextArgs,
    ValidateArguments, WriteTextArgs,
};
use remote_android_protocol::execution::{ExecArgs, ShExecArgs};
use remote_android_protocol::{
    DEFAULT_PROCESS_JOB_TIMEOUT_MS, DEFAULT_PROCESS_OUTPUT_BYTES, DEFAULT_PROCESS_WAIT_MS,
    DEFAULT_REBOOT_DELAY_MS, DEFAULT_REMOTE_PROBE_TIMEOUT_MS, DEFAULT_WAIT_REMOTE_POLL_MS,
    DEFAULT_WAIT_REMOTE_TIMEOUT_MS, MAX_PROCESS_JOB_TIMEOUT_MS, MAX_PROCESS_OUTPUT_BYTES,
    MAX_PROCESS_WAIT_MS, MAX_REBOOT_DELAY_MS, MAX_REMOTE_PROBE_TIMEOUT_MS, MAX_WAIT_REMOTE_POLL_MS,
    MAX_WAIT_REMOTE_TIMEOUT_MS, MIN_REBOOT_DELAY_MS, MIN_REMOTE_PROBE_TIMEOUT_MS,
    MIN_WAIT_REMOTE_POLL_MS,
};

pub(super) fn decode_transfer<T: for<'de> Deserialize<'de>>(
    value: &Value,
) -> Result<T, ClientError> {
    serde_json::from_value(value.clone())
        .map_err(|error| ClientError::local("invalid_params", error.to_string()))
}

pub(super) fn invalid_params<T, E: Into<String>>(message: E) -> Result<T, ClientError> {
    Err(ClientError::local("invalid_params", message))
}

fn validated<T: for<'de> Deserialize<'de> + ValidateArguments>(
    value: &Value,
) -> Result<T, ClientError> {
    let args: T = decode_transfer(value)?;
    args.validate()
        .map_err(|message| ClientError::local("invalid_params", message))?;
    Ok(args)
}

fn enum_string(value: &str, allowed: &[&str], field: &str) -> Result<(), ClientError> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        invalid_params(format!(
            "{field} must be one of {}",
            allowed
                .iter()
                .map(|option| format!("{option:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }
}

fn bounded(min: u64, max: u64, actual: u64, field: &str) -> Result<(), ClientError> {
    if (min..=max).contains(&actual) {
        Ok(())
    } else {
        invalid_params(format!("{field} must be in range {min}..={max}"))
    }
}

fn non_empty(value: &str, field: &str) -> Result<(), ClientError> {
    if value.is_empty() || value.contains('\0') {
        invalid_params(format!("{field} must be non-empty without NUL"))
    } else {
        Ok(())
    }
}

pub(super) fn decode_empty(arguments: &Value) -> Result<(), ClientError> {
    let _: EmptyArgs = decode_transfer(arguments)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EmptyArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UploadArgs {
    pub(super) local_path: String,
    pub(super) remote_path: String,
    #[serde(default)]
    pub(super) overwrite: bool,
    #[serde(default = "default_true")]
    pub(super) resume: bool,
    pub(super) mode: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DownloadArgs {
    pub(super) remote_path: String,
    pub(super) local_path: String,
    #[serde(default)]
    pub(super) overwrite: bool,
    #[serde(default = "default_true")]
    pub(super) resume: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SetRemoteArgs {
    pub(super) ip: Option<String>,
    pub(super) port: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProbeArgs {
    #[serde(default = "default_probe_timeout")]
    pub(super) timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WaitRemoteArgs {
    pub(super) wait_for: Option<String>,
    #[serde(default = "default_wait_timeout")]
    pub(super) timeout_ms: u64,
    #[serde(default = "default_wait_poll")]
    pub(super) poll_interval_ms: u64,
    #[serde(default = "default_probe_timeout")]
    pub(super) probe_timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RebootArgs {
    #[serde(default = "default_reboot_delay")]
    pub(super) delay_ms: u64,
    #[serde(default = "default_true")]
    pub(super) wait: bool,
    #[serde(default = "default_wait_timeout")]
    pub(super) timeout_ms: u64,
    #[serde(default = "default_wait_poll")]
    pub(super) poll_interval_ms: u64,
    #[serde(default = "default_probe_timeout")]
    pub(super) probe_timeout_ms: u64,
}

fn default_true() -> bool {
    true
}
fn default_probe_timeout() -> u64 {
    DEFAULT_REMOTE_PROBE_TIMEOUT_MS
}
fn default_wait_timeout() -> u64 {
    DEFAULT_WAIT_REMOTE_TIMEOUT_MS
}
fn default_wait_poll() -> u64 {
    DEFAULT_WAIT_REMOTE_POLL_MS
}
fn default_reboot_delay() -> u64 {
    DEFAULT_REBOOT_DELAY_MS
}

pub(super) fn validate_upload_args(args: UploadArgs) -> Result<UploadArgs, ClientError> {
    if args.local_path.is_empty() || args.remote_path.is_empty() {
        return invalid_params("local_path and remote_path must not be empty");
    }
    if args.mode.is_some_and(|mode| mode > 0o7777) {
        return invalid_params("mode must be in range 0..=4095");
    }
    Ok(args)
}

pub(super) fn validate_download_args(args: DownloadArgs) -> Result<DownloadArgs, ClientError> {
    if args.local_path.is_empty() || args.remote_path.is_empty() {
        return invalid_params("local_path and remote_path must not be empty");
    }
    Ok(args)
}

pub(super) fn validate_set_remote_args(args: SetRemoteArgs) -> Result<SetRemoteArgs, ClientError> {
    if args.ip.is_none() && args.port.is_none() {
        return invalid_params("at least one of ip or port must be provided");
    }
    if args.port == Some(0) {
        return invalid_params("port must be in range 1..=65535");
    }
    if let Some(ip) = &args.ip {
        ip.parse::<std::net::Ipv4Addr>()
            .map_err(|_| ClientError::local("invalid_params", "ip must be an IPv4 address"))?;
    }
    Ok(args)
}

pub(super) fn validate_probe_args(args: ProbeArgs) -> Result<ProbeArgs, ClientError> {
    bounded(
        MIN_REMOTE_PROBE_TIMEOUT_MS,
        MAX_REMOTE_PROBE_TIMEOUT_MS,
        args.timeout_ms,
        "timeout_ms",
    )?;
    Ok(args)
}

pub(super) fn validate_wait_remote_args(
    args: WaitRemoteArgs,
) -> Result<WaitRemoteArgs, ClientError> {
    if !matches!(
        args.wait_for.as_deref(),
        None | Some("online" | "offline" | "offline_then_online")
    ) {
        return invalid_params("wait_for must be online, offline or offline_then_online");
    }
    if args.timeout_ms > MAX_WAIT_REMOTE_TIMEOUT_MS {
        return invalid_params(format!(
            "timeout_ms must be <= {MAX_WAIT_REMOTE_TIMEOUT_MS}"
        ));
    }
    bounded(
        MIN_WAIT_REMOTE_POLL_MS,
        MAX_WAIT_REMOTE_POLL_MS,
        args.poll_interval_ms,
        "poll_interval_ms",
    )?;
    bounded(
        MIN_REMOTE_PROBE_TIMEOUT_MS,
        MAX_REMOTE_PROBE_TIMEOUT_MS,
        args.probe_timeout_ms,
        "probe_timeout_ms",
    )?;
    Ok(args)
}

pub(super) fn validate_reboot_args(args: RebootArgs) -> Result<RebootArgs, ClientError> {
    bounded(
        MIN_REBOOT_DELAY_MS,
        MAX_REBOOT_DELAY_MS,
        args.delay_ms,
        "delay_ms",
    )?;
    if args.timeout_ms > MAX_WAIT_REMOTE_TIMEOUT_MS {
        return invalid_params(format!(
            "timeout_ms must be <= {MAX_WAIT_REMOTE_TIMEOUT_MS}"
        ));
    }
    bounded(
        MIN_WAIT_REMOTE_POLL_MS,
        MAX_WAIT_REMOTE_POLL_MS,
        args.poll_interval_ms,
        "poll_interval_ms",
    )?;
    bounded(
        MIN_REMOTE_PROBE_TIMEOUT_MS,
        MAX_REMOTE_PROBE_TIMEOUT_MS,
        args.probe_timeout_ms,
        "probe_timeout_ms",
    )?;
    Ok(args)
}

// ---- Android screen / UI tools ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ScreenshotArgs {
    #[serde(default = "default_screenshot_format")]
    pub(super) format: String,
    #[serde(default = "default_screenshot_width")]
    pub(super) max_width: u32,
    #[serde(default)]
    pub(super) max_height: u32,
    #[serde(default = "default_screenshot_quality")]
    pub(super) quality: u8,
    #[serde(default = "default_true")]
    pub(super) inline: bool,
    pub(super) save_path: Option<String>,
}

fn default_screenshot_format() -> String {
    "jpeg".to_string()
}
fn default_screenshot_width() -> u32 {
    720
}
fn default_screenshot_quality() -> u8 {
    80
}

impl ScreenshotArgs {
    fn validate(&self) -> Result<(), ClientError> {
        enum_string(&self.format, &["jpeg", "png"], "format")?;
        bounded(160, 2000, self.max_width.into(), "max_width")?;
        bounded(0, 2000, self.max_height.into(), "max_height")?;
        bounded(30, 95, self.quality.into(), "quality")?;
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SelectorArgs {
    pub(super) text: Option<String>,
    pub(super) text_contains: Option<String>,
    pub(super) text_regex: Option<String>,
    pub(super) desc: Option<String>,
    pub(super) desc_contains: Option<String>,
    pub(super) desc_regex: Option<String>,
    pub(super) rid: Option<String>,
    pub(super) rid_contains: Option<String>,
    pub(super) rid_regex: Option<String>,
    pub(super) class: Option<String>,
    pub(super) class_contains: Option<String>,
    pub(super) class_regex: Option<String>,
    pub(super) package: Option<String>,
    pub(super) package_contains: Option<String>,
    pub(super) clickable: Option<bool>,
    pub(super) long_clickable: Option<bool>,
    pub(super) scrollable: Option<bool>,
    pub(super) checkable: Option<bool>,
    pub(super) checked: Option<bool>,
    pub(super) enabled: Option<bool>,
    pub(super) focusable: Option<bool>,
    pub(super) focused: Option<bool>,
    pub(super) selected: Option<bool>,
    pub(super) editable: Option<bool>,
    pub(super) password: Option<bool>,
    pub(super) visible: Option<bool>,
    pub(super) case_sensitive: Option<bool>,
}

impl SelectorArgs {
    fn is_empty(&self) -> bool {
        self.text.is_none()
            && self.text_contains.is_none()
            && self.text_regex.is_none()
            && self.desc.is_none()
            && self.desc_contains.is_none()
            && self.desc_regex.is_none()
            && self.rid.is_none()
            && self.rid_contains.is_none()
            && self.rid_regex.is_none()
            && self.class.is_none()
            && self.class_contains.is_none()
            && self.class_regex.is_none()
            && self.package.is_none()
            && self.package_contains.is_none()
            && self.clickable.is_none()
            && self.long_clickable.is_none()
            && self.scrollable.is_none()
            && self.checkable.is_none()
            && self.checked.is_none()
            && self.enabled.is_none()
            && self.focusable.is_none()
            && self.focused.is_none()
            && self.selected.is_none()
            && self.editable.is_none()
            && self.password.is_none()
            && self.visible.is_none()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UiDumpArgs {
    #[serde(default = "default_ui_max_nodes")]
    pub(super) max_nodes: usize,
    #[serde(default = "default_ui_max_depth")]
    pub(super) max_depth: usize,
    #[serde(default)]
    pub(super) include_all: bool,
    #[serde(default = "default_true")]
    pub(super) fresh: bool,
}

fn default_ui_max_nodes() -> usize {
    300
}
fn default_ui_max_depth() -> usize {
    50
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UiFindArgs {
    pub(super) selector: Option<SelectorArgs>,
    #[serde(default = "default_ui_find_limit")]
    pub(super) limit: usize,
    #[serde(default)]
    pub(super) fresh: bool,
    #[serde(default)]
    pub(super) include_invisible: bool,
}

fn default_ui_find_limit() -> usize {
    20
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UiWaitArgs {
    pub(super) selector: SelectorArgs,
    #[serde(default = "default_wait_state")]
    pub(super) state: String,
    #[serde(default = "default_ui_wait_timeout")]
    pub(super) timeout_ms: u64,
    #[serde(default = "default_ui_wait_interval")]
    pub(super) interval_ms: u64,
}

fn default_wait_state() -> String {
    "present".to_string()
}
fn default_ui_wait_timeout() -> u64 {
    5_000
}
fn default_ui_wait_interval() -> u64 {
    500
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UiClickArgs {
    pub(super) selector: Option<SelectorArgs>,
    pub(super) x: Option<i32>,
    pub(super) y: Option<i32>,
    #[serde(default)]
    pub(super) index: usize,
    #[serde(default)]
    pub(super) long: bool,
    #[serde(default)]
    pub(super) double: bool,
    #[serde(default = "default_ui_click_duration")]
    pub(super) duration_ms: u64,
    #[serde(default = "default_ui_wait_after")]
    pub(super) wait_after_ms: u64,
    #[serde(default = "default_ui_find_timeout")]
    pub(super) find_timeout_ms: u64,
    #[serde(default = "default_true")]
    pub(super) fresh: bool,
    pub(super) verify: Option<SelectorArgs>,
    #[serde(default = "default_ui_verify_timeout")]
    pub(super) verify_timeout_ms: u64,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UiSetTextArgs {
    pub(super) selector: Option<SelectorArgs>,
    pub(super) x: Option<i32>,
    pub(super) y: Option<i32>,
    pub(super) text: String,
    #[serde(default = "default_true")]
    pub(super) clear: bool,
    #[serde(default)]
    pub(super) submit: bool,
    #[serde(default = "default_ui_text_wait")]
    pub(super) wait_after_ms: u64,
    #[serde(default = "default_true")]
    pub(super) fresh: bool,
}

fn default_ui_text_wait() -> u64 {
    150
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UiScrollArgs {
    pub(super) selector: Option<SelectorArgs>,
    #[serde(default = "default_scroll_direction")]
    pub(super) direction: String,
    #[serde(default = "default_scroll_percent")]
    pub(super) percent: u32,
    #[serde(default = "default_scroll_duration")]
    pub(super) duration_ms: u64,
    pub(super) until: Option<SelectorArgs>,
    #[serde(default = "default_scroll_swipes")]
    pub(super) max_swipes: u32,
    #[serde(default = "default_scroll_wait")]
    pub(super) wait_after_ms: u64,
    #[serde(default = "default_true")]
    pub(super) fresh: bool,
}

fn default_scroll_direction() -> String {
    "up".to_string()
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UiSwipeArgs {
    pub(super) from: (i32, i32),
    pub(super) to: (i32, i32),
    #[serde(default = "default_scroll_duration")]
    pub(super) duration_ms: u64,
    #[serde(default = "default_ui_wait_after")]
    pub(super) wait_after_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UiPressArgs {
    pub(super) key: String,
    #[serde(default = "default_press_repeat")]
    pub(super) repeat: u32,
    #[serde(default)]
    pub(super) long_press: bool,
}

fn default_press_repeat() -> u32 {
    1
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UiGlobalArgs {
    pub(super) action: String,
}

const UI_GLOBAL_ACTIONS: &[&str] = &[
    "back",
    "home",
    "recents",
    "notifications",
    "quick_settings",
    "collapse",
    "wake",
    "sleep",
    "power",
    "lock",
    "unlock",
];

fn validate_selector(selector: &SelectorArgs, field: &str) -> Result<(), ClientError> {
    if selector.is_empty() {
        invalid_params(format!("{field} must contain at least one constraint"))
    } else {
        Ok(())
    }
}

fn validate_optional_selector(
    selector: &Option<SelectorArgs>,
    field: &str,
) -> Result<(), ClientError> {
    if let Some(selector) = selector {
        validate_selector(selector, field)?;
    }
    Ok(())
}

fn validate_coordinates(x: Option<i32>, y: Option<i32>) -> Result<(), ClientError> {
    for (field, value) in [("x", x), ("y", y)] {
        if let Some(value) = value
            && !(0..=20_000).contains(&value)
        {
            return invalid_params(format!("{field} must be in range 0..=20000"));
        }
    }
    Ok(())
}

// ---- App / settings / system tools ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AppListArgs {
    #[serde(default = "default_app_scope")]
    pub(super) scope: String,
    pub(super) filter: Option<String>,
    #[serde(default)]
    pub(super) include_apk_path: bool,
    #[serde(default = "default_app_limit")]
    pub(super) limit: usize,
}

fn default_app_scope() -> String {
    "third_party".to_string()
}
fn default_app_limit() -> usize {
    500
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PackageArgs {
    pub(super) package: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AppStartArgs {
    pub(super) package: Option<String>,
    pub(super) activity: Option<String>,
    pub(super) action: Option<String>,
    pub(super) data: Option<String>,
    #[serde(default)]
    pub(super) extras: BTreeMap<String, Value>,
    #[serde(default)]
    pub(super) wait_after_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AppInstallArgs {
    pub(super) apk_path: String,
    #[serde(default = "default_true")]
    pub(super) replace: bool,
    #[serde(default)]
    pub(super) downgrade: bool,
    #[serde(default)]
    pub(super) grant_permissions: bool,
    pub(super) user: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AppUninstallArgs {
    pub(super) package: String,
    pub(super) user: Option<String>,
    #[serde(default)]
    pub(super) keep_data: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AppEnabledArgs {
    pub(super) package: String,
    pub(super) enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OpenUrlArgs {
    pub(super) url: String,
    pub(super) package: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SettingsGetArgs {
    #[serde(default = "default_namespace")]
    pub(super) namespace: String,
    pub(super) key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SettingsPutArgs {
    #[serde(default = "default_namespace")]
    pub(super) namespace: String,
    pub(super) key: String,
    pub(super) value: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SettingsListArgs {
    #[serde(default = "default_namespace")]
    pub(super) namespace: String,
    pub(super) filter: Option<String>,
    #[serde(default = "default_settings_limit")]
    pub(super) limit: usize,
}

fn default_namespace() -> String {
    "system".to_string()
}
fn default_settings_limit() -> usize {
    200
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LogcatArgs {
    #[serde(default = "default_logcat_lines")]
    pub(super) lines: usize,
    #[serde(default)]
    pub(super) filters: Vec<String>,
    pub(super) pid: Option<u32>,
    pub(super) buffer: Option<String>,
    #[serde(default)]
    pub(super) clear_before: bool,
}

fn default_logcat_lines() -> usize {
    200
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LogcatClearArgs {
    pub(super) buffer: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DevicePowerArgs {
    pub(super) action: String,
    #[serde(default = "default_power_delay")]
    pub(super) delay_ms: u64,
}

fn default_power_delay() -> u64 {
    1_000
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VolumeArgs {
    #[serde(default = "default_volume_action")]
    pub(super) action: String,
    #[serde(default = "default_volume_stream")]
    pub(super) stream: String,
    pub(super) level: Option<u32>,
}

fn default_volume_action() -> String {
    "get".to_string()
}
fn default_volume_stream() -> String {
    "music".to_string()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ApplyPatchArgs {
    pub(super) path: String,
    pub(super) patch: String,
    pub expected_sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ListFilesArgs {
    pub(super) path: String,
    pub(super) cursor: Option<String>,
    #[serde(default = "default_list_limit")]
    pub(super) limit: usize,
    #[serde(default)]
    pub(super) recursive: bool,
    pub(super) pattern: Option<String>,
    #[serde(default = "default_list_depth")]
    pub(super) max_depth: usize,
}

fn default_list_limit() -> usize {
    200
}
fn default_list_depth() -> usize {
    16
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GrepArgs {
    pub(super) path: String,
    pub(super) pattern: String,
    pub(super) glob: Option<String>,
    #[serde(default = "default_true")]
    pub(super) case_sensitive: bool,
    #[serde(default = "default_grep_results")]
    pub(super) max_results: usize,
    #[serde(default = "default_grep_file_bytes")]
    pub(super) max_file_bytes: u64,
}

fn default_grep_results() -> usize {
    200
}
fn default_grep_file_bytes() -> u64 {
    1024 * 1024
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MkdirArgs {
    pub(super) path: String,
    #[serde(default)]
    pub(super) recursive: bool,
    pub(super) mode: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RemoveArgs {
    pub(super) path: String,
    #[serde(default)]
    pub(super) recursive: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MoveArgs {
    pub(super) source: String,
    pub(super) destination: String,
    #[serde(default)]
    pub(super) overwrite: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CopyArgs {
    pub(super) source: String,
    pub(super) destination: String,
    #[serde(default)]
    pub(super) overwrite: bool,
    #[serde(default)]
    pub(super) recursive: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChmodArgs {
    pub(super) path: String,
    pub(super) mode: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SymlinkArgs {
    pub(super) target: String,
    pub(super) link_path: String,
    #[serde(default)]
    pub(super) overwrite: bool,
    pub(super) target_kind: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProcessStartArgs {
    pub(super) program: String,
    #[serde(default)]
    pub(super) args: Vec<String>,
    pub(super) cwd: Option<String>,
    #[serde(default)]
    pub(super) env: BTreeMap<String, String>,
    #[serde(default = "default_process_job_timeout")]
    pub(super) timeout_ms: u64,
}

fn default_process_job_timeout() -> u64 {
    DEFAULT_PROCESS_JOB_TIMEOUT_MS
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProcessOutputArgs {
    pub(super) job_id: u64,
    #[serde(default)]
    pub(super) stdout_cursor: u64,
    #[serde(default)]
    pub(super) stderr_cursor: u64,
    #[serde(default = "default_process_output_bytes")]
    pub(super) max_bytes: usize,
}

fn default_process_output_bytes() -> usize {
    DEFAULT_PROCESS_OUTPUT_BYTES
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProcessWaitArgs {
    pub(super) job_id: u64,
    #[serde(default = "default_process_wait")]
    pub(super) wait_ms: u64,
}

fn default_process_wait() -> u64 {
    DEFAULT_PROCESS_WAIT_MS
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct JobSignalArgs {
    pub(super) job_id: u64,
    #[serde(default = "default_signal")]
    pub(super) signal: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct JobIdArgs {
    pub(super) job_id: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PkillArgs {
    pub(super) name: String,
    #[serde(default = "default_signal")]
    pub(super) signal: i32,
}

fn default_signal() -> i32 {
    15
}

fn validate_program_args(
    program: &str,
    args: &[String],
    cwd: Option<&str>,
) -> Result<(), ClientError> {
    non_empty(program, "program")?;
    if args.iter().any(|arg| arg.contains('\0')) {
        return invalid_params("args must not contain NUL");
    }
    if cwd.is_some_and(|cwd| cwd.is_empty() || cwd.contains('\0')) {
        return invalid_params("cwd must be non-empty without NUL");
    }
    Ok(())
}

fn validate_env_args(env: &BTreeMap<String, String>) -> Result<(), ClientError> {
    if env
        .iter()
        .any(|(name, value)| name.is_empty() || name.contains(['\0', '=']) || value.contains('\0'))
    {
        return invalid_params(
            "environment names must be non-empty without NUL or '=' and values must not contain NUL",
        );
    }
    Ok(())
}

fn validate_package_name(package: &str) -> Result<(), ClientError> {
    non_empty(package, "package")
}

fn validate_settings_value(value: &Value) -> Result<(), ClientError> {
    match value {
        Value::String(text) => {
            if text.contains('\0') || text.len() > 4096 {
                return invalid_params("value must not contain NUL and must not exceed 4096 bytes");
            }
            Ok(())
        }
        Value::Number(_) | Value::Bool(_) => Ok(()),
        _ => invalid_params("value must be a string, number or boolean"),
    }
}

// ---- Public validation entry points used by dispatch ----

macro_rules! validators {
    ($( $name:ident: $args:ty => |$v:ident| $body:expr ),* $(,)?) => {
        $(
            pub(super) fn $name(arguments: &Value) -> Result<$args, ClientError> {
                let $v: $args = decode_transfer(arguments)?;
                $body;
                Ok($v)
            }
        )*
    };
}

validators! {
    validate_screen_capture: ScreenshotArgs => |args| args.validate()?,
    validate_ui_dump: UiDumpArgs => |args| {
        bounded(1, 2000, args.max_nodes as u64, "max_nodes")?;
        bounded(1, 200, args.max_depth as u64, "max_depth")?;
    },
    validate_ui_find: UiFindArgs => |args| {
        bounded(1, 200, args.limit as u64, "limit")?;
        validate_optional_selector(&args.selector, "selector")?;
    },
    validate_ui_wait: UiWaitArgs => |args| {
        validate_selector(&args.selector, "selector")?;
        enum_string(&args.state, &["present", "absent"], "state")?;
        bounded(100, 120_000, args.timeout_ms, "timeout_ms")?;
        bounded(100, 5_000, args.interval_ms, "interval_ms")?;
    },
    validate_ui_click: UiClickArgs => |args| {
        validate_coordinates(args.x, args.y)?;
        validate_optional_selector(&args.selector, "selector")?;
        validate_optional_selector(&args.verify, "verify")?;
        bounded(0, 199, args.index as u64, "index")?;
        bounded(400, 20_000, args.duration_ms, "duration_ms")?;
        bounded(0, 30_000, args.wait_after_ms, "wait_after_ms")?;
        bounded(0, 60_000, args.find_timeout_ms, "find_timeout_ms")?;
        bounded(0, 60_000, args.verify_timeout_ms, "verify_timeout_ms")?;
    },
    validate_ui_set_text: UiSetTextArgs => |args| {
        validate_coordinates(args.x, args.y)?;
        validate_optional_selector(&args.selector, "selector")?;
        non_empty(&args.text, "text")?;
        if args.text.chars().count() > 4000 {
            return invalid_params("text must not exceed 4000 characters");
        }
        bounded(0, 30_000, args.wait_after_ms, "wait_after_ms")?;
    },
    validate_ui_scroll: UiScrollArgs => |args| {
        validate_optional_selector(&args.selector, "selector")?;
        validate_optional_selector(&args.until, "until")?;
        enum_string(&args.direction, &["up", "down", "left", "right"], "direction")?;
        bounded(10, 90, args.percent.into(), "percent")?;
        bounded(10, 60_000, args.duration_ms, "duration_ms")?;
        bounded(1, 30, args.max_swipes.into(), "max_swipes")?;
        bounded(0, 30_000, args.wait_after_ms, "wait_after_ms")?;
    },
    validate_ui_swipe: UiSwipeArgs => |args| {
        validate_coordinates(Some(args.from.0), Some(args.from.1))?;
        validate_coordinates(Some(args.to.0), Some(args.to.1))?;
        if args.from == args.to {
            return invalid_params("from and to must differ");
        }
        bounded(10, 60_000, args.duration_ms, "duration_ms")?;
        bounded(0, 30_000, args.wait_after_ms, "wait_after_ms")?;
    },
    validate_ui_press: UiPressArgs => |args| {
        non_empty(&args.key, "key")?;
        bounded(1, 50, args.repeat.into(), "repeat")?;
    },
    validate_ui_global: UiGlobalArgs => |args| enum_string(&args.action, UI_GLOBAL_ACTIONS, "action")?,
    validate_app_list: AppListArgs => |args| {
        enum_string(&args.scope, &["third_party", "system", "all"], "scope")?;
        bounded(1, 2000, args.limit as u64, "limit")?;
    },
    validate_package: PackageArgs => |args| validate_package_name(&args.package)?,
    validate_app_start: AppStartArgs => |args| {
        if let Some(package) = &args.package {
            validate_package_name(package)?;
        }
        bounded(0, 10_000, args.wait_after_ms, "wait_after_ms")?;
        for (name, value) in &args.extras {
            non_empty(name, "extras key")?;
            if !matches!(value, Value::String(_) | Value::Bool(_) | Value::Number(_)) {
                return invalid_params("extras values must be strings, booleans or numbers");
            }
        }
    },
    validate_app_install: AppInstallArgs => |args| non_empty(&args.apk_path, "apk_path")?,
    validate_app_uninstall: AppUninstallArgs => |args| validate_package_name(&args.package)?,
    validate_app_set_enabled: AppEnabledArgs => |args| validate_package_name(&args.package)?,
    validate_open_url: OpenUrlArgs => |args| non_empty(&args.url, "url")?,
    validate_settings_get: SettingsGetArgs => |args| {
        enum_string(&args.namespace, &["system", "secure", "global"], "namespace")?;
        non_empty(&args.key, "key")?;
    },
    validate_settings_put: SettingsPutArgs => |args| {
        enum_string(&args.namespace, &["system", "secure", "global"], "namespace")?;
        non_empty(&args.key, "key")?;
        validate_settings_value(&args.value)?;
    },
    validate_settings_list: SettingsListArgs => |args| {
        enum_string(&args.namespace, &["system", "secure", "global"], "namespace")?;
        bounded(1, 1000, args.limit as u64, "limit")?;
    },
    validate_logcat: LogcatArgs => |args| {
        bounded(1, 10_000, args.lines as u64, "lines")?;
        if args.filters.len() > 32 {
            return invalid_params("filters must contain at most 32 entries");
        }
        for filter in &args.filters {
            non_empty(filter, "filter")?;
            if filter.len() > 256 {
                return invalid_params("logcat filters must be at most 256 bytes");
            }
        }
        if let Some(buffer) = &args.buffer {
            enum_string(buffer, &["main", "system", "crash", "events", "all"], "buffer")?;
        }
    },
    validate_logcat_clear: LogcatClearArgs => |args| {
        if let Some(buffer) = &args.buffer {
            enum_string(buffer, &["main", "system", "crash", "events", "all"], "buffer")?;
        }
    },
    validate_device_power: DevicePowerArgs => |args| {
        enum_string(&args.action, &["wake", "sleep", "power", "lock", "reboot", "shutdown"], "action")?;
        bounded(0, 10_000, args.delay_ms, "delay_ms")?;
    },
    validate_volume: VolumeArgs => |args| {
        enum_string(&args.action, &["get", "up", "down", "mute", "set"], "action")?;
        enum_string(&args.stream, &["music", "ring", "alarm", "notification", "system", "voice_call", "dtmf", "accessibility"], "stream")?;
        if args.action == "set" {
            let level = args.level.ok_or_else(|| {
                ClientError::local("invalid_params", "level is required for action=set")
            })?;
            bounded(0, 100, level.into(), "level")?;
        } else if let Some(level) = args.level {
            bounded(0, 100, level.into(), "level")?;
        }
    },
    validate_apply_patch: ApplyPatchArgs => |args| {
        non_empty(&args.path, "path")?;
        non_empty(&args.patch, "patch")?;
        if let Some(expected) = &args.expected_sha256
            && !(expected.len() == 64 && expected.chars().all(|c| c.is_ascii_hexdigit()))
        {
            return invalid_params("expected_sha256 must be a 64-character hex digest");
        }
    },
    validate_list_files: ListFilesArgs => |args| {
        non_empty(&args.path, "path")?;
        bounded(1, 1000, args.limit as u64, "limit")?;
        bounded(1, 64, args.max_depth as u64, "max_depth")?;
    },
    validate_grep: GrepArgs => |args| {
        non_empty(&args.path, "path")?;
        non_empty(&args.pattern, "pattern")?;
        if args.pattern.len() > 4 * 1024 {
            return invalid_params("pattern must be at most 4096 bytes");
        }
        bounded(1, 1000, args.max_results as u64, "max_results")?;
        bounded(1, 16_777_216, args.max_file_bytes, "max_file_bytes")?;
    },
    validate_mkdir: MkdirArgs => |args| {
        non_empty(&args.path, "path")?;
        if let Some(mode) = args.mode {
            bounded(0, 0o7777, mode.into(), "mode")?;
        }
    },
    validate_remove: RemoveArgs => |args| non_empty(&args.path, "path")?,
    validate_move: MoveArgs => |args| {
        non_empty(&args.source, "source")?;
        non_empty(&args.destination, "destination")?;
    },
    validate_copy: CopyArgs => |args| {
        non_empty(&args.source, "source")?;
        non_empty(&args.destination, "destination")?;
    },
    validate_chmod: ChmodArgs => |args| {
        non_empty(&args.path, "path")?;
        bounded(0, 0o7777, args.mode.into(), "mode")?;
    },
    validate_symlink: SymlinkArgs => |args| {
        non_empty(&args.target, "target")?;
        non_empty(&args.link_path, "link_path")?;
        if let Some(kind) = &args.target_kind {
            enum_string(kind, &["file", "dir"], "target_kind")?;
        }
    },
    validate_process_start: ProcessStartArgs => |args| {
        validate_program_args(&args.program, &args.args, args.cwd.as_deref())?;
        validate_env_args(&args.env)?;
        bounded(0, MAX_PROCESS_JOB_TIMEOUT_MS, args.timeout_ms, "timeout_ms")?;
    },
    validate_process_output: ProcessOutputArgs => |args| {
        bounded(1, u64::MAX, args.job_id, "job_id")?;
        bounded(0, MAX_PROCESS_OUTPUT_BYTES as u64, args.max_bytes as u64, "max_bytes")?;
    },
    validate_process_wait: ProcessWaitArgs => |args| {
        bounded(1, u64::MAX, args.job_id, "job_id")?;
        bounded(0, MAX_PROCESS_WAIT_MS, args.wait_ms, "wait_ms")?;
    },
    validate_job_signal: JobSignalArgs => |args| {
        bounded(1, u64::MAX, args.job_id, "job_id")?;
        bounded(1, 64, args.signal as u64, "signal")?;
    },
    validate_job_id: JobIdArgs => |args| bounded(1, u64::MAX, args.job_id, "job_id")?,
    validate_pkill: PkillArgs => |args| {
        non_empty(&args.name, "name")?;
        bounded(1, 64, args.signal as u64, "signal")?;
    },
}

// Shared core tools come from the protocol crate so both ends validate
// identically; dispatch calls the per-tool wrappers below.
pub(super) fn validate_read_text(arguments: &Value) -> Result<ReadTextArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_read_file_lines(
    arguments: &Value,
) -> Result<ReadFileLinesArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_tail_text(arguments: &Value) -> Result<TailTextArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_write_text(arguments: &Value) -> Result<WriteTextArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_stat(arguments: &Value) -> Result<PathArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_file_hash(arguments: &Value) -> Result<HashArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_pids(arguments: &Value) -> Result<PidsArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_process_info(arguments: &Value) -> Result<PidArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_kill(arguments: &Value) -> Result<KillArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_exec(arguments: &Value) -> Result<ExecArgs, ClientError> {
    validated(arguments)
}
pub(super) fn validate_sh_exec(arguments: &Value) -> Result<ShExecArgs, ClientError> {
    validated(arguments)
}
