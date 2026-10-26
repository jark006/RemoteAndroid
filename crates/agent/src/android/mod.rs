//! Android platform backend.
//!
//! The agent runs directly on the device (root or shell UID) and drives the
//! platform through its own command-line interfaces (`input`, `screencap`,
//! `uiautomator`, `am`, `pm`, `cmd`, `settings`, ...).  Keeping the backend on
//! the Android command surface avoids shipping a second APK and works on every
//! Android 9+ device without a media-projection consent dialog.

pub mod apps;
pub mod device;
pub mod exec;
pub mod logcat;
pub mod screen;
pub mod settings;
pub mod system;
pub mod ui;
pub mod ui_helper;

pub use exec::{Output, quote, require_success, run, run_ok, run_shell};

/// Standard binary directories used by the platform commands.
pub const SYSTEM_PATH: &str =
    "/system/bin:/system/xbin:/vendor/bin:/product/bin:/data/adb/ksu/bin:/data/adb/magisk";

/// Shared temporary directory on Android.  `/data/local/tmp` is reachable by
/// both `adb shell` and root and permits creating executable files.
pub const TMP_DIR: &str = "/data/local/tmp";

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

pub fn validate_package(package: &str) -> crate::error::AgentResult<()> {
    let valid = !package.is_empty()
        && package.len() <= 255
        && package
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':'));
    if valid {
        Ok(())
    } else {
        Err(crate::error::AgentError::invalid(
            "package must be a valid Android package name",
        ))
    }
}

pub fn validate_no_shell_chars(value: &str, name: &str) -> crate::error::AgentResult<()> {
    if value.contains('\0') {
        return Err(crate::error::AgentError::invalid(format!(
            "{name} must not contain NUL bytes"
        )));
    }
    Ok(())
}
