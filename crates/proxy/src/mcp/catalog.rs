//! Canonical tool identities and execution policy. Adding a tool also requires
//! exhaustive input schema and argument preparation match arms.
use serde_json::{Value, json};

macro_rules! registry {
    ($( $id:ident => ($name:literal, $batch:literal, ($read:literal,$destructive:literal,$idempotent:literal), $open:literal), )*) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub(crate) enum Tool { $( $id, )* }
        const NAMES: &[&str] = &[$($name,)*];
        impl Tool {
            pub(crate) const ALL: &'static [Self] = &[$(Self::$id,)*];
            pub(crate) fn parse(name: &str) -> Option<Self> { match name { $($name => Some(Self::$id),)* _ => None } }
            pub(crate) fn name(self) -> &'static str { match self { $( Self::$id => $name, )* } }
            pub(crate) fn batch_allowed(self) -> bool { match self { $( Self::$id => $batch, )* } }
            pub(crate) fn annotations(self) -> Value { match self { $( Self::$id => json!({"readOnlyHint":$read,"destructiveHint":$destructive,"idempotentHint":$idempotent,"openWorldHint":$open}), )* } }
        }
    }
}

// name, batch eligibility (read-only inspection plus sh_exec/exec), (read-only,
// destructive, idempotent), open world.
registry! {
    AgentInfo => ("agent_info", true, (true,false,true), false),
    DeviceInfo => ("device_info", true, (true,false,true), false),
    ScreenInfo => ("screen_info", true, (true,false,true), false),
    ScreenCapture => ("screen_capture", false, (true,false,true), false),
    UiDump => ("ui_dump", true, (true,false,true), false),
    UiFind => ("ui_find", true, (true,false,true), false),
    UiWait => ("ui_wait", false, (true,false,true), false),
    UiClick => ("ui_click", false, (false,false,false), false),
    UiSetText => ("ui_set_text", false, (false,false,false), false),
    UiScroll => ("ui_scroll", false, (false,false,false), false),
    UiSwipe => ("ui_swipe", false, (false,false,false), false),
    UiPress => ("ui_press", false, (false,false,false), false),
    UiGlobal => ("ui_global", false, (false,false,false), false),
    CurrentApp => ("current_app", true, (true,false,true), false),
    AppList => ("app_list", true, (true,false,true), false),
    AppInfo => ("app_info", true, (true,false,true), false),
    AppStart => ("app_start", false, (false,false,false), false),
    AppStop => ("app_stop", false, (false,true,true), false),
    AppClear => ("app_clear", false, (false,true,false), false),
    AppInstall => ("app_install", false, (false,false,false), false),
    AppUninstall => ("app_uninstall", false, (false,true,true), false),
    AppSetEnabled => ("app_set_enabled", false, (false,true,true), false),
    OpenUrl => ("open_url", false, (false,false,false), true),
    SettingsGet => ("settings_get", true, (true,false,true), false),
    SettingsPut => ("settings_put", false, (false,false,true), false),
    SettingsList => ("settings_list", true, (true,false,true), false),
    Logcat => ("logcat", true, (true,false,true), false),
    LogcatClear => ("logcat_clear", false, (false,true,true), false),
    DevicePower => ("device_power", false, (false,true,false), false),
    Volume => ("volume", false, (false,false,false), false),
    Reboot => ("reboot", false, (false,true,false), true),
    ShExec => ("sh_exec", true, (false,true,false), true),
    Exec => ("exec", true, (false,true,false), true),
    ProcessStart => ("process_start", false, (false,false,false), true),
    ProcessOutput => ("process_output", false, (true,false,true), false),
    ProcessWait => ("process_wait", false, (true,false,true), false),
    ProcessSignal => ("process_signal", false, (false,true,false), false),
    ProcessClose => ("process_close", false, (false,false,false), false),
    Pids => ("pids", true, (true,false,true), false),
    ProcessInfo => ("process_info", true, (true,false,true), false),
    Kill => ("kill", false, (false,true,false), false),
    Pkill => ("pkill", false, (false,true,false), false),
    ReadText => ("read_text", true, (true,false,true), false),
    ReadFileLines => ("read_file_lines", true, (true,false,true), false),
    TailText => ("tail_text", true, (true,false,true), false),
    WriteText => ("write_text", false, (false,true,true), false),
    ApplyPatch => ("apply_patch", false, (false,true,true), false),
    ListFiles => ("list_files", true, (true,false,true), false),
    Grep => ("grep", true, (true,false,true), false),
    Stat => ("stat", true, (true,false,true), false),
    FileHash => ("file_hash", true, (true,false,true), false),
    Mkdir => ("mkdir", false, (false,false,true), false),
    Remove => ("remove", false, (false,true,true), false),
    Move => ("move", false, (false,true,false), false),
    Copy => ("copy", false, (false,false,false), false),
    Chmod => ("chmod", false, (false,false,true), false),
    Symlink => ("symlink", false, (false,false,true), false),
    UploadFile => ("upload_file", false, (false,false,false), false),
    DownloadFile => ("download_file", false, (false,false,false), false),
    RemoteStatus => ("remote_status", true, (true,false,true), false),
    SetRemote => ("set_remote", false, (false,false,true), false),
    RemoteProbe => ("remote_probe", false, (true,false,true), false),
    WaitRemote => ("wait_remote", false, (true,false,true), false),
    Batch => ("batch", false, (false,true,false), true),
}

pub fn tool_names() -> &'static [&'static str] {
    NAMES
}

pub fn tool_definitions() -> Vec<Value> {
    Tool::ALL
        .iter()
        .copied()
        .map(crate::mcp::input::definition)
        .collect()
}
