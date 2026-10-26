//! MCP stdio server exposing RemoteAndroid device-control tools.

use std::net::Ipv4Addr;

use remote_android_protocol::{
    DEFAULT_PROCESS_JOB_TIMEOUT_MS, DEFAULT_PROCESS_OUTPUT_BYTES, DEFAULT_PROCESS_WAIT_MS,
    DEFAULT_REBOOT_DELAY_MS, DEFAULT_REMOTE_PROBE_TIMEOUT_MS, DEFAULT_WAIT_REMOTE_POLL_MS,
    DEFAULT_WAIT_REMOTE_TIMEOUT_MS, MAX_PROCESS_JOB_TIMEOUT_MS, MAX_PROCESS_OUTPUT_BYTES,
    MAX_PROCESS_WAIT_MS, MAX_REBOOT_DELAY_MS, MAX_REMOTE_PROBE_TIMEOUT_MS, MAX_WAIT_REMOTE_POLL_MS,
    MAX_WAIT_REMOTE_TIMEOUT_MS, MIN_REBOOT_DELAY_MS, MIN_REMOTE_PROBE_TIMEOUT_MS,
    MIN_WAIT_REMOTE_POLL_MS,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::client::{ClientError, RemoteClient};

pub const MCP_PROTOCOL_VERSION: &str = "2025-06-18";

pub fn handle_message(message: Value, client: &mut RemoteClient) -> Option<Value> {
    let id = message.get("id").cloned();
    if message.get("jsonrpc") != Some(&Value::String("2.0".to_string())) {
        return id.map(|id| rpc_error(id, -32600, "invalid JSON-RPC request"));
    }
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return id.map(|id| rpc_error(id, -32600, "method must be a string"));
    };
    let id = id?;
    match method {
        "initialize" => Some(initialize(id, message.get("params"))),
        "ping" => Some(rpc_result(id, json!({}))),
        "tools/list" => Some(rpc_result(id, json!({"tools": tool_definitions()}))),
        "tools/call" => Some(call_tool(id, message.get("params"), client)),
        "resources/list" => Some(rpc_result(id, json!({"resources": []}))),
        "resources/templates/list" => Some(rpc_result(id, json!({"resourceTemplates": []}))),
        "prompts/list" => Some(rpc_result(id, json!({"prompts": []}))),
        _ => Some(rpc_error(id, -32601, "method not found")),
    }
}

fn initialize(id: Value, params: Option<&Value>) -> Value {
    let requested = params
        .and_then(|params| params.get("protocolVersion"))
        .and_then(Value::as_str)
        .unwrap_or(MCP_PROTOCOL_VERSION);
    let protocol_version = if requested.is_empty() {
        MCP_PROTOCOL_VERSION
    } else {
        requested
    };
    rpc_result(
        id,
        json!({
            "protocolVersion": protocol_version,
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": "remote-android-proxy", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "RemoteAndroid controls an Android phone (Android 9+, arm64) through a root/shell agent. Typical loop: screen_capture or ui_dump to observe, ui_find to locate controls, then ui_click / ui_set_text / ui_scroll / ui_press to act. Selectors accept text, text_contains, rid, desc, class, package and boolean flags. ui_set_text supports Unicode through the UiAutomation sidecar. Use app_start/app_stop/settings_*/logcat/sh_exec for app and system control."
        }),
    )
}

fn call_tool(id: Value, params: Option<&Value>, client: &mut RemoteClient) -> Value {
    let Some(params) = params.and_then(Value::as_object) else {
        return rpc_error(id, -32602, "tools/call params must be an object");
    };
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return rpc_error(id, -32602, "tool name must be a string");
    };
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !arguments.is_object() {
        return rpc_error(id, -32602, "tool arguments must be an object");
    }
    if !tool_names().contains(&name) {
        return rpc_error(id, -32602, "unknown tool");
    }
    if name == "batch" {
        let result = decode::<BatchArgs>(&arguments)
            .and_then(validate_batch)
            .and_then(|args| execute_batch(client, args));
        return finish_tool_call(id, name, result);
    }
    let result = execute_single_tool(client, name, &arguments);
    finish_tool_call(id, name, result)
}

fn execute_single_tool(
    client: &mut RemoteClient,
    name: &str,
    arguments: &Value,
) -> Result<Value, ClientError> {
    match name {
        "upload_file" => decode::<UploadArgs>(arguments)
            .and_then(validate_upload)
            .and_then(|args| {
                client.upload(
                    &args.local_path,
                    &args.remote_path,
                    args.overwrite,
                    args.mode,
                    args.resume,
                )
            }),
        "download_file" => decode::<DownloadArgs>(arguments)
            .and_then(validate_download)
            .and_then(|args| {
                client.download(
                    &args.remote_path,
                    &args.local_path,
                    args.overwrite,
                    args.resume,
                )
            }),
        "remote_status" => Ok(client.remote_status()),
        "set_remote" => decode::<SetRemoteArgs>(arguments).and_then(|args| {
            let ip = match args.ip.as_deref() {
                Some(value) => Some(value.parse::<Ipv4Addr>().map_err(|_| {
                    ClientError::local("invalid_params", "ip must be an IPv4 address")
                })?),
                None => None,
            };
            client.set_remote(ip, args.port)
        }),
        "remote_probe" => decode::<ProbeArgs>(arguments).and_then(|args| {
            validate_probe_timeout(args.timeout_ms)?;
            Ok(client.remote_probe(args.timeout_ms))
        }),
        "wait_remote" => decode::<WaitRemoteArgs>(arguments).and_then(|args| {
            validate_wait(&args)?;
            Ok(client.wait_remote(
                args.wait_for.as_deref(),
                args.timeout_ms,
                args.poll_interval_ms,
                args.probe_timeout_ms,
            ))
        }),
        "reboot" => decode::<RebootArgs>(arguments).and_then(|args| {
            validate_reboot(&args)?;
            client.reboot(
                args.delay_ms,
                args.wait,
                args.timeout_ms,
                args.poll_interval_ms,
                args.probe_timeout_ms,
            )
        }),
        _ => client.call(name, arguments.clone()),
    }
}

fn finish_tool_call(id: Value, name: &str, result: Result<Value, ClientError>) -> Value {
    match result {
        Ok(value) => rpc_result(id, successful_tool_result(name, value)),
        Err(error) if error.kind == "invalid_params" => rpc_error(id, -32602, &error.message),
        Err(error) => rpc_result(
            id,
            json!({
                "content": [{"type": "text", "text": format!("{}: {}", error.kind, error.message)}],
                "isError": true
            }),
        ),
    }
}

fn successful_tool_result(name: &str, value: Value) -> Value {
    if name == "screen_capture" {
        let mut metadata = value.clone();
        if let Some(object) = metadata.as_object_mut() {
            object.remove("image_base64");
        }
        let mut content = Vec::new();
        if let Some(data) = value.get("image_base64").and_then(Value::as_str)
            && !data.is_empty()
        {
            content.push(json!({
                "type": "image",
                "data": data,
                "mimeType": value.get("mime_type").and_then(Value::as_str).unwrap_or("image/jpeg")
            }));
        }
        content.push(json!({
            "type": "text",
            "text": serde_json::to_string_pretty(&metadata).unwrap_or_else(|_| "{}".to_string())
        }));
        return json!({"content": content, "isError": false});
    }
    if matches!(name, "read_text" | "read_file_lines" | "tail_text") {
        let text = value
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let metadata = value.get("metadata").cloned().unwrap_or_else(|| json!({}));
        return json!({
            "content": [{"type": "text", "text": text}],
            "structuredContent": metadata,
            "isError": false
        });
    }
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string());
    json!({"content": [{"type": "text", "text": text}], "structuredContent": value, "isError": false})
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}
fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn decode<T: for<'de> Deserialize<'de>>(value: &Value) -> Result<T, ClientError> {
    serde_json::from_value(value.clone())
        .map_err(|error| ClientError::local("invalid_params", error.to_string()))
}

fn validate_upload(args: UploadArgs) -> Result<UploadArgs, ClientError> {
    if args.local_path.is_empty() || args.remote_path.is_empty() {
        return Err(ClientError::local(
            "invalid_params",
            "local_path and remote_path must not be empty",
        ));
    }
    if args.mode.is_some_and(|mode| mode > 0o7777) {
        return Err(ClientError::local(
            "invalid_params",
            "mode must be in range 0..=4095",
        ));
    }
    Ok(args)
}

fn validate_download(args: DownloadArgs) -> Result<DownloadArgs, ClientError> {
    if args.local_path.is_empty() || args.remote_path.is_empty() {
        return Err(ClientError::local(
            "invalid_params",
            "local_path and remote_path must not be empty",
        ));
    }
    Ok(args)
}

fn validate_probe_timeout(timeout_ms: u64) -> Result<(), ClientError> {
    if !(MIN_REMOTE_PROBE_TIMEOUT_MS..=MAX_REMOTE_PROBE_TIMEOUT_MS).contains(&timeout_ms) {
        return Err(ClientError::local(
            "invalid_params",
            format!(
                "timeout_ms must be in range {MIN_REMOTE_PROBE_TIMEOUT_MS}..={MAX_REMOTE_PROBE_TIMEOUT_MS}"
            ),
        ));
    }
    Ok(())
}

fn validate_wait(args: &WaitRemoteArgs) -> Result<(), ClientError> {
    if !matches!(
        args.wait_for.as_deref(),
        None | Some("online" | "offline" | "offline_then_online")
    ) {
        return Err(ClientError::local(
            "invalid_params",
            "wait_for must be online, offline or offline_then_online",
        ));
    }
    if !(MIN_WAIT_REMOTE_POLL_MS..=MAX_WAIT_REMOTE_POLL_MS).contains(&args.poll_interval_ms) {
        return Err(ClientError::local(
            "invalid_params",
            format!(
                "poll_interval_ms must be in range {MIN_WAIT_REMOTE_POLL_MS}..={MAX_WAIT_REMOTE_POLL_MS}"
            ),
        ));
    }
    if args.timeout_ms > MAX_WAIT_REMOTE_TIMEOUT_MS {
        return Err(ClientError::local(
            "invalid_params",
            format!("timeout_ms must be <= {MAX_WAIT_REMOTE_TIMEOUT_MS}"),
        ));
    }
    validate_probe_timeout(args.probe_timeout_ms)
}

fn validate_reboot(args: &RebootArgs) -> Result<(), ClientError> {
    if !(MIN_REBOOT_DELAY_MS..=MAX_REBOOT_DELAY_MS).contains(&args.delay_ms) {
        return Err(ClientError::local(
            "invalid_params",
            format!("delay_ms must be in range {MIN_REBOOT_DELAY_MS}..={MAX_REBOOT_DELAY_MS}"),
        ));
    }
    if args.timeout_ms > MAX_WAIT_REMOTE_TIMEOUT_MS {
        return Err(ClientError::local(
            "invalid_params",
            format!("timeout_ms must be <= {MAX_WAIT_REMOTE_TIMEOUT_MS}"),
        ));
    }
    Ok(())
}

const BATCH_ALLOWED_TOOLS: &[&str] = &[
    "read_text",
    "read_file_lines",
    "tail_text",
    "list_files",
    "grep",
    "stat",
    "file_hash",
    "pids",
    "process_info",
    "agent_info",
    "device_info",
    "screen_info",
    "ui_dump",
    "ui_find",
    "app_list",
    "app_info",
    "current_app",
    "settings_get",
    "settings_list",
    "logcat",
    "remote_status",
    "sh_exec",
    "exec",
];

const BATCH_MAX_CALLS: usize = 16;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchCall {
    tool: String,
    #[serde(default)]
    arguments: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchArgs {
    calls: Vec<BatchCall>,
}

fn validate_batch(args: BatchArgs) -> Result<BatchArgs, ClientError> {
    if args.calls.is_empty() || args.calls.len() > BATCH_MAX_CALLS {
        return Err(ClientError::local(
            "invalid_params",
            format!("calls must contain 1..={BATCH_MAX_CALLS} entries"),
        ));
    }
    for call in &args.calls {
        if !BATCH_ALLOWED_TOOLS.contains(&call.tool.as_str()) {
            return Err(ClientError::local(
                "invalid_params",
                format!(
                    "tool {:?} is not allowed in batch; batch supports read-only inspection tools only",
                    call.tool
                ),
            ));
        }
        if !call.arguments.is_object() {
            return Err(ClientError::local(
                "invalid_params",
                format!("arguments for tool {:?} must be an object", call.tool),
            ));
        }
    }
    Ok(args)
}

fn execute_batch(client: &mut RemoteClient, args: BatchArgs) -> Result<Value, ClientError> {
    let mut results = Vec::with_capacity(args.calls.len());
    for call in args.calls {
        let entry = match execute_single_tool(client, &call.tool, &call.arguments) {
            Ok(value) => json!({"tool": call.tool, "ok": true, "result": value}),
            Err(error) => json!({
                "tool": call.tool,
                "ok": false,
                "error": {"kind": error.kind, "message": error.message}
            }),
        };
        results.push(entry);
    }
    Ok(json!({"results": results}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadArgs {
    local_path: String,
    remote_path: String,
    #[serde(default)]
    overwrite: bool,
    #[serde(default = "default_true")]
    resume: bool,
    mode: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DownloadArgs {
    remote_path: String,
    local_path: String,
    #[serde(default)]
    overwrite: bool,
    #[serde(default = "default_true")]
    resume: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetRemoteArgs {
    ip: Option<String>,
    port: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeArgs {
    #[serde(default = "default_probe_timeout")]
    timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitRemoteArgs {
    wait_for: Option<String>,
    #[serde(default = "default_wait_timeout")]
    timeout_ms: u64,
    #[serde(default = "default_wait_poll")]
    poll_interval_ms: u64,
    #[serde(default = "default_probe_timeout")]
    probe_timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RebootArgs {
    #[serde(default = "default_reboot_delay")]
    delay_ms: u64,
    #[serde(default = "default_true")]
    wait: bool,
    #[serde(default = "default_wait_timeout")]
    timeout_ms: u64,
    #[serde(default = "default_wait_poll")]
    poll_interval_ms: u64,
    #[serde(default = "default_probe_timeout")]
    probe_timeout_ms: u64,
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

pub fn tool_names() -> &'static [&'static str] {
    &[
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
        "upload_file",
        "download_file",
        "remote_status",
        "set_remote",
        "remote_probe",
        "wait_remote",
        "reboot",
        "batch",
    ]
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        tool(
            "agent_info",
            "Agent information",
            "Show the RemoteAndroid agent version, capabilities, device model, runtime identity and supported operations. Use remote_probe to test connectivity.",
            props(&[]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "device_info",
            "Device information",
            "Show Android build, model, CPU ABI, kernel, screen size/density, battery, memory, /data storage, root/SELinux state and IPv4 addresses.",
            props(&[]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "screen_info",
            "Screen information",
            "Show display size, density, rotation, wakefulness, keyguard state and the currently focused package/activity.",
            props(&[]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "screen_capture",
            "Capture screen",
            "Capture the current display and return it as an MCP image. Defaults to a 720 px wide JPEG for token efficiency; use png for lossless pixels. Optionally save the same image on the device.",
            props(&[
                (
                    "format",
                    enum_prop(&["jpeg", "png"], "Image format", Some("jpeg")),
                ),
                (
                    "max_width",
                    int_prop_default(160, Some(2000), 720, "Maximum output width in pixels"),
                ),
                (
                    "max_height",
                    int_prop_default(0, Some(2000), 0, "Maximum output height (0 = no limit)"),
                ),
                (
                    "quality",
                    int_prop_default(30, Some(95), 80, "JPEG quality"),
                ),
                (
                    "inline",
                    bool_prop("Return image bytes inline (default true)", true),
                ),
                (
                    "save_path",
                    string_prop("Optional device path or directory to also save the image"),
                ),
            ]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "ui_dump",
            "Dump UI hierarchy",
            "Dump the accessible UI hierarchy with bounds and centers. By default only actionable/text-bearing controls and their ancestors are returned, which is much smaller than the raw tree. Uses the fast UiAutomation sidecar (source=uiautomation) and falls back to `uiautomator dump` (slow) if needed. A 2.5 s cache may be reused by find/click.",
            props(&[
                (
                    "max_nodes",
                    int_prop_default(1, Some(2000), 300, "Maximum nodes to return"),
                ),
                (
                    "max_depth",
                    int_prop_default(1, Some(200), 50, "Maximum tree depth"),
                ),
                (
                    "include_all",
                    bool_prop(
                        "Return every visible node instead of the pruned tree",
                        false,
                    ),
                ),
                (
                    "fresh",
                    bool_prop("Force a new uiautomator dump (default true)", true),
                ),
            ]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "ui_find",
            "Find controls",
            "Find controls by text, content description, resource id, class, package and boolean state. Returns matching nodes with bounds and centers. Selector strings are case-insensitive by default.",
            props(&[
                ("selector", selector_schema()),
                (
                    "limit",
                    int_prop_default(1, Some(200), 20, "Maximum matches"),
                ),
                (
                    "fresh",
                    bool_prop(
                        "Force a new dump (default false, reuses a recent dump)",
                        false,
                    ),
                ),
                (
                    "include_invisible",
                    bool_prop("Include zero-area/off-screen nodes", false),
                ),
            ]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "ui_wait",
            "Wait for control",
            "Poll the UI hierarchy until a selector appears (state=present) or disappears (state=absent). With the UiAutomation sidecar each poll is typically 15-60 ms.",
            props(&[
                ("selector", selector_schema()),
                (
                    "state",
                    enum_prop(&["present", "absent"], "State to wait for", Some("present")),
                ),
                (
                    "timeout_ms",
                    int_prop_default(100, Some(120000), 5000, "Total wait timeout"),
                ),
                (
                    "interval_ms",
                    int_prop_default(100, Some(5000), 500, "Delay between dumps"),
                ),
            ]),
            &["selector"],
            (true, false, true, false),
        ),
        tool(
            "ui_click",
            "Click control",
            "Tap the center of a matched control or explicit coordinates. Retries the hierarchy until find_timeout_ms. long=true performs a long press, double=true double taps. verify waits for a selector after the action.",
            props(&[
                ("selector", selector_schema()),
                ("x", int_prop(0, Some(20000), "Explicit tap X")),
                ("y", int_prop(0, Some(20000), "Explicit tap Y")),
                (
                    "index",
                    int_prop_default(0, Some(199), 0, "Index among matches"),
                ),
                ("long", bool_prop("Long press instead of tap", false)),
                ("double", bool_prop("Double tap", false)),
                (
                    "duration_ms",
                    int_prop_default(400, Some(20000), 700, "Long-press duration"),
                ),
                (
                    "wait_after_ms",
                    int_prop_default(0, Some(30000), 300, "Delay after the gesture"),
                ),
                (
                    "find_timeout_ms",
                    int_prop_default(
                        0,
                        Some(60000),
                        2000,
                        "Retry window while locating the control",
                    ),
                ),
                (
                    "fresh",
                    bool_prop("Force a new dump before locating", false),
                ),
                ("verify", selector_schema()),
                (
                    "verify_timeout_ms",
                    int_prop_default(
                        0,
                        Some(60000),
                        3000,
                        "Wait for verify selector after the action",
                    ),
                ),
            ]),
            &[],
            (false, false, false, false),
        ),
        tool(
            "ui_set_text",
            "Set text",
            "Write text into a control (or the currently focused field). clear=true replaces the existing value; submit=true presses Enter afterwards. Unicode/Chinese text is supported by the UiAutomation sidecar; if the sidecar is unavailable, ASCII falls back to `input text`.",
            props(&[
                ("selector", selector_schema()),
                ("x", int_prop(0, Some(20000), "Explicit focus X")),
                ("y", int_prop(0, Some(20000), "Explicit focus Y")),
                ("text", string_prop("Text to type (Unicode is supported)")),
                (
                    "clear",
                    bool_prop("Clear existing value first (default true)", true),
                ),
                ("submit", bool_prop("Press Enter after typing", false)),
                (
                    "wait_after_ms",
                    int_prop_default(0, Some(30000), 150, "Delay after typing"),
                ),
                (
                    "fresh",
                    bool_prop("Force a new dump before locating", false),
                ),
            ]),
            &["text"],
            (false, false, false, false),
        ),
        tool(
            "ui_scroll",
            "Scroll",
            "Swipe inside a scrollable control (or the whole screen). `direction` is the finger direction: up means swipe up, which scrolls content down. If `until` is given, scroll until the selector appears.",
            props(&[
                ("selector", selector_schema()),
                (
                    "direction",
                    enum_prop(
                        &["up", "down", "left", "right"],
                        "Finger swipe direction",
                        Some("up"),
                    ),
                ),
                (
                    "percent",
                    int_prop_default(10, Some(90), 60, "Swipe distance as percent of the region"),
                ),
                (
                    "duration_ms",
                    int_prop_default(10, Some(60000), 300, "Swipe duration"),
                ),
                ("until", selector_schema()),
                (
                    "max_swipes",
                    int_prop_default(1, Some(30), 5, "Maximum swipes when waiting for `until`"),
                ),
                (
                    "wait_after_ms",
                    int_prop_default(0, Some(30000), 250, "Delay after each swipe"),
                ),
                (
                    "fresh",
                    bool_prop("Force a new dump before locating", false),
                ),
            ]),
            &[],
            (false, false, false, false),
        ),
        tool(
            "ui_swipe",
            "Swipe gesture",
            "Perform a straight swipe between two display coordinates. Use ui_global for back/home/recents.",
            props(&[
                ("from", point_prop("Start point [x, y]")),
                ("to", point_prop("End point [x, y]")),
                (
                    "duration_ms",
                    int_prop_default(10, Some(60000), 300, "Gesture duration"),
                ),
                (
                    "wait_after_ms",
                    int_prop_default(0, Some(30000), 150, "Delay after the gesture"),
                ),
            ]),
            &["from", "to"],
            (false, false, false, false),
        ),
        tool(
            "ui_press",
            "Press key",
            "Send Android key events. `key` accepts names (back, home, recents, enter, delete, tab, escape, up/down/left/right, volume_up/down, power, wakeup, sleep, media_next, ...) or a numeric keycode.",
            props(&[
                ("key", string_prop("Key name or numeric keycode")),
                (
                    "repeat",
                    int_prop_default(1, Some(50), 1, "Number of repetitions"),
                ),
                (
                    "long_press",
                    bool_prop("Hold the key (keyevent --longpress)", false),
                ),
            ]),
            &["key"],
            (false, false, false, false),
        ),
        tool(
            "ui_global",
            "Global action",
            "Perform a global UI action: back, home, recents, notifications, quick_settings, collapse, wake, sleep, power, lock. (unlock only sends MENU and cannot bypass a secure lock.)",
            props(&[(
                "action",
                enum_prop(
                    &[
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
                    ],
                    "Global action",
                    None,
                ),
            )]),
            &["action"],
            (false, false, false, false),
        ),
        tool(
            "current_app",
            "Current app",
            "Show the currently focused package/activity, screen state, keyguard state and process pid.",
            props(&[]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "app_list",
            "List apps",
            "List installed packages (third-party by default), optionally filtered and with APK paths.",
            props(&[
                (
                    "scope",
                    enum_prop(
                        &["third_party", "system", "all"],
                        "Package scope",
                        Some("third_party"),
                    ),
                ),
                ("filter", string_prop("Case-insensitive package substring")),
                ("include_apk_path", bool_prop("Include APK paths", false)),
                (
                    "limit",
                    int_prop_default(1, Some(2000), 500, "Maximum packages"),
                ),
            ]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "app_info",
            "App information",
            "Show package version, SDK levels, uid, APK/code path, installer, ABI, flags and enabled state.",
            props(&[("package", string_prop("Android package name"))]),
            &["package"],
            (true, false, true, false),
        ),
        tool(
            "app_start",
            "Start app",
            "Launch an app by package (launcher activity is resolved automatically) or an explicit component/action. Extras may be strings, booleans or numbers.",
            props(&[
                ("package", string_prop("Android package name")),
                (
                    "activity",
                    string_prop("Activity class, optionally pkg/activity"),
                ),
                (
                    "action",
                    string_prop("Intent action, e.g. android.intent.action.MAIN"),
                ),
                ("data", string_prop("Intent data URI")),
                ("extras", object_prop("String/bool/number intent extras")),
                (
                    "wait_after_ms",
                    int_prop_default(0, Some(10000), 0, "Delay after launch"),
                ),
            ]),
            &[],
            (false, false, false, false),
        ),
        tool(
            "app_stop",
            "Force stop app",
            "Force-stop an app (am force-stop).",
            props(&[("package", string_prop("Android package name"))]),
            &["package"],
            (false, true, true, false),
        ),
        tool(
            "app_clear",
            "Clear app data",
            "DESTRUCTIVE: clear all data for a package (pm clear --user 0).",
            props(&[("package", string_prop("Android package name"))]),
            &["package"],
            (false, true, false, false),
        ),
        tool(
            "app_install",
            "Install APK",
            "Install an APK that already exists on the device (use upload_file first). Supports -r, -d, -g and --user.",
            props(&[
                ("apk_path", string_prop("Device path to the APK")),
                (
                    "replace",
                    bool_prop("Replace an existing installation (default true)", true),
                ),
                ("downgrade", bool_prop("Allow version downgrade", false)),
                (
                    "grant_permissions",
                    bool_prop("Grant runtime permissions (-g)", false),
                ),
                ("user", string_prop("Target user id")),
            ]),
            &["apk_path"],
            (false, false, false, false),
        ),
        tool(
            "app_uninstall",
            "Uninstall app",
            "DESTRUCTIVE: uninstall a package, optionally for one user or keeping data.",
            props(&[
                ("package", string_prop("Android package name")),
                ("user", string_prop("Target user id")),
                ("keep_data", bool_prop("Keep app data (-k)", false)),
            ]),
            &["package"],
            (false, true, true, false),
        ),
        tool(
            "app_set_enabled",
            "Enable/disable app",
            "Enable or disable a package for user 0 (pm enable / pm disable-user).",
            props(&[
                ("package", string_prop("Android package name")),
                ("enabled", bool_prop("Desired state", true)),
            ]),
            &["package", "enabled"],
            (false, true, true, false),
        ),
        tool(
            "open_url",
            "Open URL",
            "Open a URL/URI with an ACTION_VIEW intent, optionally restricted to a package.",
            props(&[
                ("url", string_prop("http(s) URL or another URI")),
                (
                    "package",
                    string_prop("Optional package to handle the intent"),
                ),
            ]),
            &["url"],
            (false, false, false, true),
        ),
        tool(
            "settings_get",
            "Get setting",
            "Read an Android setting from the system, secure or global namespace.",
            props(&[
                (
                    "namespace",
                    enum_prop(
                        &["system", "secure", "global"],
                        "Settings namespace",
                        Some("system"),
                    ),
                ),
                ("key", string_prop("Setting key")),
            ]),
            &["key"],
            (true, false, true, false),
        ),
        tool(
            "settings_put",
            "Set setting",
            "Write an Android setting (system/secure/global). Booleans are stored as 1/0.",
            props(&[
                (
                    "namespace",
                    enum_prop(
                        &["system", "secure", "global"],
                        "Settings namespace",
                        Some("system"),
                    ),
                ),
                ("key", string_prop("Setting key")),
                (
                    "value",
                    json!({"description":"String, number or boolean value","type":["string","number","boolean"]}),
                ),
            ]),
            &["key", "value"],
            (false, false, true, false),
        ),
        tool(
            "settings_list",
            "List settings",
            "List settings in a namespace, optionally filtered by key substring.",
            props(&[
                (
                    "namespace",
                    enum_prop(
                        &["system", "secure", "global"],
                        "Settings namespace",
                        Some("system"),
                    ),
                ),
                ("filter", string_prop("Key substring filter")),
                (
                    "limit",
                    int_prop_default(1, Some(1000), 200, "Maximum entries"),
                ),
            ]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "logcat",
            "Read logcat",
            "Read a bounded tail of the Android log. Filters are logcat specs such as ActivityManager:I or *:S.",
            props(&[
                (
                    "lines",
                    int_prop_default(1, Some(10000), 200, "Number of trailing lines"),
                ),
                (
                    "filters",
                    array_prop("Logcat filter specs", json!({"type":"string"}), Some(32)),
                ),
                ("pid", int_prop(1, None, "Only this pid")),
                (
                    "buffer",
                    enum_prop(
                        &["main", "system", "crash", "events", "all"],
                        "Log buffer",
                        None,
                    ),
                ),
                (
                    "clear_before",
                    bool_prop("Clear the selected buffer first", false),
                ),
            ]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "logcat_clear",
            "Clear logcat",
            "Clear all log buffers or one selected buffer.",
            props(&[(
                "buffer",
                enum_prop(
                    &["main", "system", "crash", "events", "all"],
                    "Log buffer",
                    None,
                ),
            )]),
            &[],
            (false, true, true, false),
        ),
        tool(
            "device_power",
            "Device power",
            "Wake, sleep, toggle power, lock, reboot or shut down the device. Reboot returns immediately; use reboot/wait_remote to wait for it to come back.",
            props(&[
                (
                    "action",
                    enum_prop(
                        &["wake", "sleep", "power", "lock", "reboot", "shutdown"],
                        "Power action",
                        None,
                    ),
                ),
                (
                    "delay_ms",
                    int_prop_default(0, Some(10000), 1000, "Delay before reboot/shutdown"),
                ),
            ]),
            &["action"],
            (false, true, false, false),
        ),
        tool(
            "volume",
            "Volume",
            "Get or change an audio stream volume (music, ring, alarm, notification, system, voice_call, dtmf, accessibility).",
            props(&[
                (
                    "action",
                    enum_prop(
                        &["get", "up", "down", "mute", "set"],
                        "Volume action",
                        Some("get"),
                    ),
                ),
                (
                    "stream",
                    enum_prop(
                        &[
                            "music",
                            "ring",
                            "alarm",
                            "notification",
                            "system",
                            "voice_call",
                            "dtmf",
                            "accessibility",
                        ],
                        "Audio stream",
                        Some("music"),
                    ),
                ),
                ("level", int_prop(0, Some(100), "Level for action=set")),
            ]),
            &[],
            (false, false, false, false),
        ),
        tool(
            "sh_exec",
            "Shell command",
            "Run a command through /system/bin/sh on the device. The agent may run as root; commands are powerful. Output is capped at 1 MiB.",
            props(&[
                ("command", string_prop("Shell command")),
                (
                    "timeout_ms",
                    int_prop_default(0, Some(300000), 10000, "Command timeout"),
                ),
            ]),
            &["command"],
            (false, true, false, true),
        ),
        tool(
            "exec",
            "Execute program",
            "Run a program directly on the device without a shell, with optional args, cwd and environment.",
            props(&[
                ("program", string_prop("Program path or name")),
                (
                    "args",
                    array_prop("Arguments", json!({"type":"string"}), Some(256)),
                ),
                ("cwd", string_prop("Working directory")),
                ("env", object_prop("Environment variables")),
                (
                    "timeout_ms",
                    int_prop_default(0, Some(300000), 10000, "Command timeout"),
                ),
            ]),
            &["program"],
            (false, true, false, true),
        ),
        tool(
            "process_start",
            "Start background process",
            "Start a long-running process on the device and return a job id. Use process_output/wait/signal/close to manage it.",
            props(&[
                ("program", string_prop("Program path or name")),
                (
                    "args",
                    array_prop("Arguments", json!({"type":"string"}), Some(256)),
                ),
                ("cwd", string_prop("Working directory")),
                ("env", object_prop("Environment variables")),
                (
                    "timeout_ms",
                    int_prop_default(
                        0,
                        Some(MAX_PROCESS_JOB_TIMEOUT_MS),
                        DEFAULT_PROCESS_JOB_TIMEOUT_MS,
                        "Job timeout",
                    ),
                ),
            ]),
            &["program"],
            (false, false, false, true),
        ),
        tool(
            "process_output",
            "Read background output",
            "Read incremental stdout/stderr from a background job using byte cursors.",
            props(&[
                ("job_id", int_prop(1, None, "Job id")),
                (
                    "stdout_cursor",
                    int_prop_default(0, None, 0, "Absolute stdout byte cursor"),
                ),
                (
                    "stderr_cursor",
                    int_prop_default(0, None, 0, "Absolute stderr byte cursor"),
                ),
                (
                    "max_bytes",
                    int_prop_default(
                        0,
                        Some(MAX_PROCESS_OUTPUT_BYTES as u64),
                        DEFAULT_PROCESS_OUTPUT_BYTES as u64,
                        "Maximum bytes per stream",
                    ),
                ),
            ]),
            &["job_id"],
            (true, false, true, false),
        ),
        tool(
            "process_wait",
            "Wait for background process",
            "Wait for a background job to finish for a bounded interval.",
            props(&[
                ("job_id", int_prop(1, None, "Job id")),
                (
                    "wait_ms",
                    int_prop_default(
                        0,
                        Some(MAX_PROCESS_WAIT_MS),
                        DEFAULT_PROCESS_WAIT_MS,
                        "Maximum wait",
                    ),
                ),
            ]),
            &["job_id"],
            (true, false, true, false),
        ),
        tool(
            "process_signal",
            "Signal background process",
            "Send a signal to a background job's process group.",
            props(&[
                ("job_id", int_prop(1, None, "Job id")),
                ("signal", int_prop_default(1, Some(64), 15, "Signal number")),
            ]),
            &["job_id"],
            (false, true, false, false),
        ),
        tool(
            "process_close",
            "Close background job",
            "Release a finished job and its retained output.",
            props(&[("job_id", int_prop(1, None, "Job id"))]),
            &["job_id"],
            (false, false, false, false),
        ),
        tool(
            "pids",
            "List processes",
            "List processes with pagination and optional name/cmdline filter.",
            props(&[
                ("filter", string_prop("Name/cmdline substring")),
                ("cursor", string_prop("Pagination cursor")),
                (
                    "limit",
                    int_prop_default(1, Some(1024), 1024, "Maximum processes"),
                ),
            ]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "process_info",
            "Process information",
            "Show details for one pid (cmdline, state, uid, memory, start time).",
            props(&[("pid", int_prop(1, None, "Process id"))]),
            &["pid"],
            (true, false, true, false),
        ),
        tool(
            "kill",
            "Kill process",
            "Send a signal to one pid.",
            props(&[
                ("pid", int_prop(1, None, "Process id")),
                ("signal", int_prop_default(1, Some(64), 15, "Signal number")),
            ]),
            &["pid"],
            (false, true, false, false),
        ),
        tool(
            "pkill",
            "Kill processes by name",
            "Send a signal to every process whose name exactly matches.",
            props(&[
                ("name", string_prop("Exact process name")),
                ("signal", int_prop_default(1, Some(64), 15, "Signal number")),
            ]),
            &["name"],
            (false, true, false, false),
        ),
        tool(
            "read_text",
            "Read text",
            "Read bounded UTF-8 text from a device file (max 1 MiB per call); truncation is reported in metadata.",
            props(&[
                ("path", string_prop("Device file path")),
                ("offset", int_prop_default(0, None, 0, "Byte offset")),
                (
                    "max_bytes",
                    int_prop_default(0, Some(1_048_576), 1_048_576, "Maximum bytes"),
                ),
            ]),
            &["path"],
            (true, false, true, false),
        ),
        tool(
            "read_file_lines",
            "Read file lines",
            "Read a 1-based inclusive line range from a UTF-8 file on the device.",
            props(&[
                ("path", string_prop("Device file path")),
                ("start_line", int_prop_default(1, None, 1, "First line")),
                ("end_line", int_prop(1, None, "Last line, inclusive")),
                (
                    "max_bytes",
                    int_prop_default(0, Some(1_048_576), 262144, "Maximum bytes"),
                ),
            ]),
            &["path"],
            (true, false, true, false),
        ),
        tool(
            "tail_text",
            "Tail text",
            "Read the tail of a device file (max 1 MiB).",
            props(&[
                ("path", string_prop("Device file path")),
                (
                    "lines",
                    int_prop_default(1, Some(10000), 100, "Number of lines"),
                ),
                (
                    "max_bytes",
                    int_prop_default(0, Some(1_048_576), 262144, "Maximum bytes"),
                ),
            ]),
            &["path"],
            (true, false, true, false),
        ),
        tool(
            "write_text",
            "Write text",
            "Atomically write UTF-8 text to a device file (creates or replaces it).",
            props(&[
                ("path", string_prop("Device file path")),
                ("content", string_prop("UTF-8 content")),
            ]),
            &["path", "content"],
            (false, true, true, false),
        ),
        tool(
            "apply_patch",
            "Apply patch",
            "Apply a context-checked @@ patch to one device text file.",
            props(&[
                ("path", string_prop("Device file path")),
                (
                    "patch",
                    string_prop("Patch in *** Begin Patch ... *** End Patch format"),
                ),
                (
                    "expected_sha256",
                    string_prop("Optional expected current file SHA-256"),
                ),
            ]),
            &["path", "patch"],
            (false, true, true, false),
        ),
        tool(
            "list_files",
            "List files",
            "List a device directory (optionally recursive) with glob filtering and cursor pagination.",
            props(&[
                ("path", string_prop("Device directory")),
                ("cursor", string_prop("Pagination cursor")),
                (
                    "limit",
                    int_prop_default(1, Some(1000), 200, "Maximum entries"),
                ),
                ("recursive", bool_prop("Recurse into subdirectories", false)),
                (
                    "pattern",
                    string_prop("Glob matched against relative paths"),
                ),
                (
                    "max_depth",
                    int_prop_default(1, Some(64), 16, "Recursion depth"),
                ),
            ]),
            &["path"],
            (true, false, true, false),
        ),
        tool(
            "grep",
            "Search files",
            "Search device files with a Rust regex, optionally restricted by glob.",
            props(&[
                ("path", string_prop("File or directory")),
                ("pattern", string_prop("Regular expression")),
                ("glob", string_prop("Glob filter")),
                ("case_sensitive", bool_prop("Case-sensitive match", true)),
                (
                    "max_results",
                    int_prop_default(1, Some(1000), 200, "Maximum matching lines"),
                ),
                (
                    "max_file_bytes",
                    int_prop_default(1, Some(16_777_216), 1_048_576, "Maximum bytes per file"),
                ),
            ]),
            &["path", "pattern"],
            (true, false, true, false),
        ),
        tool(
            "stat",
            "File metadata",
            "Show lstat metadata for one device path.",
            props(&[("path", string_prop("Device path"))]),
            &["path"],
            (true, false, true, false),
        ),
        tool(
            "file_hash",
            "File hash",
            "Compute SHA-256 for a regular file (bounded size).",
            props(&[
                ("path", string_prop("Device file")),
                (
                    "max_bytes",
                    int_prop_default(0, Some(67_108_864), 67_108_864, "Maximum bytes"),
                ),
            ]),
            &["path"],
            (true, false, true, false),
        ),
        tool(
            "mkdir",
            "Create directory",
            "Create a device directory, optionally recursive with a Unix mode.",
            props(&[
                ("path", string_prop("Device directory")),
                ("recursive", bool_prop("Create parents", false)),
                ("mode", int_prop(0, Some(4095), "Unix mode")),
            ]),
            &["path"],
            (false, false, true, false),
        ),
        tool(
            "remove",
            "Remove path",
            "Remove a device file, symlink or (with recursive=true) directory tree.",
            props(&[
                ("path", string_prop("Device path")),
                (
                    "recursive",
                    bool_prop("Recursively remove directories", false),
                ),
            ]),
            &["path"],
            (false, true, true, false),
        ),
        tool(
            "move",
            "Move path",
            "Move/rename one device path without crossing filesystems.",
            props(&[
                ("source", string_prop("Source path")),
                ("destination", string_prop("Destination path")),
                ("overwrite", bool_prop("Replace an existing file", false)),
            ]),
            &["source", "destination"],
            (false, true, false, false),
        ),
        tool(
            "copy",
            "Copy path",
            "Copy a device file or recursive directory.",
            props(&[
                ("source", string_prop("Source path")),
                ("destination", string_prop("Destination path")),
                ("overwrite", bool_prop("Replace an existing file", false)),
                (
                    "recursive",
                    bool_prop("Copy directories recursively", false),
                ),
            ]),
            &["source", "destination"],
            (false, false, false, false),
        ),
        tool(
            "chmod",
            "Change mode",
            "Set a Unix permission mode on a device file or directory.",
            props(&[
                ("path", string_prop("Device path")),
                ("mode", int_prop(0, Some(4095), "Unix mode")),
            ]),
            &["path", "mode"],
            (false, false, true, false),
        ),
        tool(
            "symlink",
            "Create symlink",
            "Create or atomically replace a symlink on the device.",
            props(&[
                ("target", string_prop("Stored link target")),
                ("link_path", string_prop("Link path")),
                ("overwrite", bool_prop("Replace an existing link", false)),
                (
                    "target_kind",
                    enum_prop(&["file", "dir"], "Windows-only target kind", None),
                ),
            ]),
            &["target", "link_path"],
            (false, false, true, false),
        ),
        tool(
            "upload_file",
            "Upload file",
            "Upload a file from the proxy machine to the device with SHA-256 verification and resumable transfer.",
            props(&[
                ("local_path", string_prop("File on the proxy machine")),
                ("remote_path", string_prop("Destination path on the device")),
                (
                    "overwrite",
                    bool_prop("Replace an existing destination", false),
                ),
                (
                    "resume",
                    bool_prop("Resume from a partial upload (default true)", true),
                ),
                (
                    "mode",
                    int_prop(0, Some(4095), "Unix mode for the destination"),
                ),
            ]),
            &["local_path", "remote_path"],
            (false, false, false, false),
        ),
        tool(
            "download_file",
            "Download file",
            "Download a device file to the proxy machine with SHA-256 verification and resumable transfer.",
            props(&[
                ("remote_path", string_prop("Device file")),
                (
                    "local_path",
                    string_prop("Destination on the proxy machine"),
                ),
                (
                    "overwrite",
                    bool_prop("Replace an existing local file", false),
                ),
                (
                    "resume",
                    bool_prop("Resume from a partial download (default true)", true),
                ),
            ]),
            &["remote_path", "local_path"],
            (false, false, false, false),
        ),
        tool(
            "remote_status",
            "Remote status",
            "Show the proxy's cached connection state, last probe/error and agent information.",
            props(&[]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "set_remote",
            "Set remote address",
            "Change the agent IPv4 address and/or port used by subsequent calls.",
            props(&[
                ("ip", string_prop("Agent IPv4 address")),
                ("port", int_prop(1, Some(65535), "Agent TCP port")),
            ]),
            &[],
            (false, false, true, false),
        ),
        tool(
            "remote_probe",
            "Probe remote",
            "Actively connect to the agent, perform a health check and return latency and agent information.",
            props(&[(
                "timeout_ms",
                int_prop_default(
                    MIN_REMOTE_PROBE_TIMEOUT_MS,
                    Some(MAX_REMOTE_PROBE_TIMEOUT_MS),
                    DEFAULT_REMOTE_PROBE_TIMEOUT_MS,
                    "Probe timeout",
                ),
            )]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "wait_remote",
            "Wait for remote",
            "Wait until the agent is online/offline or has rebooted (offline_then_online).",
            props(&[
                (
                    "wait_for",
                    enum_prop(
                        &["online", "offline", "offline_then_online"],
                        "Condition",
                        None,
                    ),
                ),
                (
                    "timeout_ms",
                    int_prop_default(
                        1,
                        Some(MAX_WAIT_REMOTE_TIMEOUT_MS),
                        DEFAULT_WAIT_REMOTE_TIMEOUT_MS,
                        "Overall timeout",
                    ),
                ),
                (
                    "poll_interval_ms",
                    int_prop_default(
                        MIN_WAIT_REMOTE_POLL_MS,
                        Some(MAX_WAIT_REMOTE_POLL_MS),
                        DEFAULT_WAIT_REMOTE_POLL_MS,
                        "Poll interval",
                    ),
                ),
                (
                    "probe_timeout_ms",
                    int_prop_default(
                        MIN_REMOTE_PROBE_TIMEOUT_MS,
                        Some(MAX_REMOTE_PROBE_TIMEOUT_MS),
                        DEFAULT_REMOTE_PROBE_TIMEOUT_MS,
                        "Per-probe timeout",
                    ),
                ),
            ]),
            &[],
            (true, false, true, false),
        ),
        tool(
            "reboot",
            "Reboot device",
            "Reboot the Android device and, by default, wait until the agent is reachable again.",
            props(&[
                (
                    "delay_ms",
                    int_prop_default(
                        MIN_REBOOT_DELAY_MS,
                        Some(MAX_REBOOT_DELAY_MS),
                        DEFAULT_REBOOT_DELAY_MS,
                        "Delay before reboot",
                    ),
                ),
                (
                    "wait",
                    bool_prop("Wait for the agent to come back (default true)", true),
                ),
                (
                    "timeout_ms",
                    int_prop_default(
                        1,
                        Some(MAX_WAIT_REMOTE_TIMEOUT_MS),
                        DEFAULT_WAIT_REMOTE_TIMEOUT_MS,
                        "Wait timeout",
                    ),
                ),
                (
                    "poll_interval_ms",
                    int_prop_default(
                        MIN_WAIT_REMOTE_POLL_MS,
                        Some(MAX_WAIT_REMOTE_POLL_MS),
                        DEFAULT_WAIT_REMOTE_POLL_MS,
                        "Poll interval",
                    ),
                ),
                (
                    "probe_timeout_ms",
                    int_prop_default(
                        MIN_REMOTE_PROBE_TIMEOUT_MS,
                        Some(MAX_REMOTE_PROBE_TIMEOUT_MS),
                        DEFAULT_REMOTE_PROBE_TIMEOUT_MS,
                        "Per-probe timeout",
                    ),
                ),
            ]),
            &[],
            (false, true, false, false),
        ),
        tool(
            "batch",
            "Batch read-only calls",
            "Run up to 16 read-only inspection tools in one round trip. Mutating actions are rejected.",
            props(&[(
                "calls",
                json!({
                    "type":"array",
                    "description":"Calls to execute in order",
                    "minItems":1,
                    "maxItems":BATCH_MAX_CALLS,
                    "items":{
                        "type":"object",
                        "properties":{
                            "tool":{"type":"string"},
                            "arguments":{"type":"object","default":{}}
                        },
                        "required":["tool"],
                        "additionalProperties":false
                    }
                }),
            )]),
            &["calls"],
            (true, false, true, false),
        ),
    ]
}

fn selector_schema() -> Value {
    json!({
        "type":"object",
        "description":"Control selector; all constraints are ANDed. Strings are case-insensitive unless case_sensitive=true.",
        "properties":{
            "text":{"type":"string","description":"Exact visible text"},
            "text_contains":{"type":"string","description":"Visible text substring"},
            "text_regex":{"type":"string","description":"Regex matched against visible text"},
            "desc":{"type":"string","description":"Exact content description"},
            "desc_contains":{"type":"string","description":"Content description substring"},
            "desc_regex":{"type":"string","description":"Regex matched against content description"},
            "rid":{"type":"string","description":"Resource id; full (pkg:id/name) or short (name)"},
            "rid_contains":{"type":"string","description":"Resource id substring"},
            "rid_regex":{"type":"string","description":"Regex matched against resource id"},
            "class":{"type":"string","description":"Widget class, full or short name"},
            "class_contains":{"type":"string","description":"Widget class substring"},
            "class_regex":{"type":"string","description":"Regex matched against widget class"},
            "package":{"type":"string","description":"Exact package name"},
            "package_contains":{"type":"string","description":"Package substring"},
            "clickable":{"type":"boolean"},
            "long_clickable":{"type":"boolean"},
            "scrollable":{"type":"boolean"},
            "checkable":{"type":"boolean"},
            "checked":{"type":"boolean"},
            "enabled":{"type":"boolean"},
            "focusable":{"type":"boolean"},
            "focused":{"type":"boolean"},
            "selected":{"type":"boolean"},
            "editable":{"type":"boolean"},
            "password":{"type":"boolean"},
            "visible":{"type":"boolean"},
            "case_sensitive":{"type":"boolean","default":false}
        },
        "additionalProperties":false
    })
}

fn tool(
    name: &str,
    title: &str,
    description: &str,
    properties: Map<String, Value>,
    required: &[&str],
    annotations: (bool, bool, bool, bool),
) -> Value {
    let (read_only, destructive, idempotent, open_world) = annotations;
    let input_schema = json!({
        "type":"object",
        "properties":properties,
        "required":required,
        "additionalProperties":false
    });
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": input_schema,
        "annotations": {
            "readOnlyHint": read_only,
            "destructiveHint": destructive,
            "idempotentHint": idempotent,
            "openWorldHint": open_world
        }
    })
}

fn props(values: &[(&'static str, Value)]) -> Map<String, Value> {
    values
        .iter()
        .map(|(name, value)| ((*name).to_string(), value.clone()))
        .collect()
}

fn string_prop(description: &str) -> Value {
    json!({"type":"string", "description":description})
}

fn int_prop(minimum: u64, maximum: Option<u64>, description: &str) -> Value {
    let mut value = json!({"type":"integer", "minimum":minimum, "description":description});
    if let Some(maximum) = maximum {
        value["maximum"] = json!(maximum);
    }
    value
}

fn int_prop_default(minimum: u64, maximum: Option<u64>, default: u64, description: &str) -> Value {
    let mut value = int_prop(minimum, maximum, description);
    value["default"] = json!(default);
    value
}

fn bool_prop(description: &str, default: bool) -> Value {
    json!({"type":"boolean", "description":description, "default":default})
}

fn enum_prop(values: &[&str], description: &str, default: Option<&str>) -> Value {
    let mut value = json!({"type":"string", "enum":values, "description":description});
    if let Some(default) = default {
        value["default"] = json!(default);
    }
    value
}

fn object_prop(description: &str) -> Value {
    json!({
        "type":"object",
        "description":description,
        "additionalProperties":{"type":["string","number","boolean"]}
    })
}

fn array_prop(description: &str, items: Value, max_items: Option<usize>) -> Value {
    let mut value = json!({
        "type":"array",
        "description":description,
        "items":items
    });
    if let Some(max_items) = max_items {
        value["maxItems"] = json!(max_items);
    }
    value
}

fn point_prop(description: &str) -> Value {
    json!({
        "type":"array",
        "description":description,
        "items":{"type":"integer","minimum":0,"maximum":20000},
        "minItems":2,
        "maxItems":2
    })
}
