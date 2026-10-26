use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use remote_android_protocol::{
    DEFAULT_MAX_CONTROL_BYTES, DEFAULT_MAX_TRANSFER_BYTES, PROTOCOL_VERSION,
};

use crate::android::device;
use crate::android::now_ms;

static STARTED_AT_MS: OnceLock<u64> = OnceLock::new();
static INSTANCE_ID: OnceLock<String> = OnceLock::new();
static DEVICE_SUMMARY: OnceLock<Value> = OnceLock::new();
static STARTED_INSTANT: OnceLock<Instant> = OnceLock::new();

pub fn init_runtime_identity() {
    let _ = STARTED_AT_MS.set(unix_time_ms());
    let _ = STARTED_INSTANT.set(Instant::now());
    let _ = INSTANCE_ID.set(make_instance_id());
}

pub fn started_at_ms() -> u64 {
    *STARTED_AT_MS.get().unwrap_or(&0)
}

pub fn instance_id() -> &'static str {
    INSTANCE_ID.get().map(String::as_str).unwrap_or("unknown")
}

fn unix_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

fn make_instance_id() -> String {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    let random = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{}-{random}", std::process::id())
}

pub fn agent_info(max_transfer_bytes: u64) -> Value {
    if STARTED_AT_MS.get().is_none() {
        init_runtime_identity();
    }
    let device = device_summary();
    #[cfg(unix)]
    let uid = Some(unsafe { libc::geteuid() });
    #[cfg(not(unix))]
    let uid: Option<u32> = None;
    let executable = std::env::current_exe()
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    json!({
        "name": "remote-android-agent",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol_version": PROTOCOL_VERSION,
        "build": {
            "target": format!("{}-linux-android", std::env::consts::ARCH),
            "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        },
        "platform": {
            "os": "android",
            "family": "unix",
            "arch": std::env::consts::ARCH,
            "android_release": device["android_release"],
            "sdk": device["sdk"],
            "model": device["model"],
            "manufacturer": device["manufacturer"],
            "device": device["device"],
        },
        "runtime": {
            "pid": std::process::id(),
            "instance_id": instance_id(),
            "started_at_ms": started_at_ms(),
            "now_ms": now_ms(),
            "uptime_ms": STARTED_INSTANT.get().map(|instant| instant.elapsed().as_millis() as u64).unwrap_or(0),
            "executable": executable,
            "euid": uid,
            "root": uid == Some(0),
        },
        "capabilities": {
            "screenshot": true,
            "ui_automation": true,
            "ui_hierarchy": true,
            "touch_injection": true,
            "key_injection": true,
            "ascii_text_input": true,
            "unicode_text_input": true,
            "fast_ui_sidecar": true,
            "accessibility_hierarchy": true,
            "app_management": true,
            "system_settings": true,
            "shell": true,
            "file_transfer": true,
            "process_jobs": true,
            "reboot": true,
        },
        "limits": {
            "max_control_bytes": DEFAULT_MAX_CONTROL_BYTES,
            "max_transfer_bytes": max_transfer_bytes,
            "default_max_transfer_bytes": DEFAULT_MAX_TRANSFER_BYTES,
            "uiautomator_dump_timeout_ms": 25000,
            "ui_cache_ttl_ms": 2500,
            "ui_helper_port": 18023,
            "ui_helper_log": "/data/local/tmp/remote-android-ui.log",
        },
        "supported_operations": crate::SUPPORTED_OPERATIONS,
    })
}

fn device_summary() -> &'static Value {
    DEVICE_SUMMARY.get_or_init(|| {
        let props = device::read_props().unwrap_or_default();
        let get = |key: &str| props.get(key).cloned().unwrap_or_default();
        json!({
            "manufacturer": get("ro.product.manufacturer"),
            "model": get("ro.product.model"),
            "device": get("ro.product.device"),
            "android_release": get("ro.build.version.release"),
            "sdk": get("ro.build.version.sdk"),
            "build_id": get("ro.build.id"),
            "fingerprint": get("ro.build.fingerprint"),
        })
    })
}

pub fn self_check_info() -> Value {
    init_runtime_identity();
    agent_info(DEFAULT_MAX_TRANSFER_BYTES)
}
