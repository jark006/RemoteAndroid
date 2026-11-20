//! Prepare every argument before any I/O; execute only a prepared operation.
use serde_json::Value;

use super::catalog::Tool;
use super::parameters::*;
use crate::client::{ClientError, RemoteClient};
use remote_android_protocol::arguments::{
    HashArgs, KillArgs, PathArgs, PidArgs, PidsArgs, ReadFileLinesArgs, ReadTextArgs, TailTextArgs,
    WriteTextArgs,
};
use remote_android_protocol::execution::{ExecArgs, ShExecArgs};

pub(super) struct PreparedCall {
    tool: Tool,
    action: Action,
}

enum Action {
    Remote(Value),
    Upload(UploadArgs),
    Download(DownloadArgs),
    Status,
    SetRemote(SetRemoteArgs),
    Probe(ProbeArgs),
    Wait(WaitRemoteArgs),
    Reboot(RebootArgs),
}

pub(super) fn prepare(tool: Tool, arguments: Value) -> Result<PreparedCall, ClientError> {
    let action = match tool {
        Tool::ReadText => return remote(validated_read_text, tool, arguments),
        Tool::ReadFileLines => return remote(validated_read_file_lines, tool, arguments),
        Tool::TailText => return remote(validated_tail_text, tool, arguments),
        Tool::WriteText => return remote(validated_write_text, tool, arguments),
        Tool::Stat => return remote(validated_stat, tool, arguments),
        Tool::FileHash => return remote(validated_file_hash, tool, arguments),
        Tool::Pids => return remote(validated_pids, tool, arguments),
        Tool::ProcessInfo => return remote(validated_process_info, tool, arguments),
        Tool::Kill => return remote(validated_kill, tool, arguments),
        Tool::Exec => return remote(validated_exec, tool, arguments),
        Tool::ShExec => return remote(validated_sh_exec, tool, arguments),
        Tool::ScreenCapture => {
            validate_screen_capture(&arguments)?;
            Action::Remote(arguments)
        }
        Tool::AgentInfo
        | Tool::DeviceInfo
        | Tool::ScreenInfo
        | Tool::UiDump
        | Tool::UiFind
        | Tool::UiWait
        | Tool::UiClick
        | Tool::UiSetText
        | Tool::UiScroll
        | Tool::UiSwipe
        | Tool::UiPress
        | Tool::UiGlobal
        | Tool::CurrentApp
        | Tool::AppList
        | Tool::AppInfo
        | Tool::AppStart
        | Tool::AppStop
        | Tool::AppClear
        | Tool::AppInstall
        | Tool::AppUninstall
        | Tool::AppSetEnabled
        | Tool::OpenUrl
        | Tool::SettingsGet
        | Tool::SettingsPut
        | Tool::SettingsList
        | Tool::Logcat
        | Tool::LogcatClear
        | Tool::DevicePower
        | Tool::Volume
        | Tool::ProcessStart
        | Tool::ProcessOutput
        | Tool::ProcessWait
        | Tool::ProcessSignal
        | Tool::ProcessClose
        | Tool::Pkill
        | Tool::ApplyPatch
        | Tool::ListFiles
        | Tool::Grep
        | Tool::Mkdir
        | Tool::Remove
        | Tool::Move
        | Tool::Copy
        | Tool::Chmod
        | Tool::Symlink => {
            validate_android_arguments(tool, &arguments)?;
            Action::Remote(arguments)
        }
        Tool::UploadFile => Action::Upload(validate_upload_args(decode_transfer(&arguments)?)?),
        Tool::DownloadFile => {
            Action::Download(validate_download_args(decode_transfer(&arguments)?)?)
        }
        Tool::RemoteStatus => {
            decode_empty(&arguments)?;
            Action::Status
        }
        Tool::SetRemote => {
            Action::SetRemote(validate_set_remote_args(decode_transfer(&arguments)?)?)
        }
        Tool::RemoteProbe => Action::Probe(validate_probe_args(decode_transfer(&arguments)?)?),
        Tool::WaitRemote => Action::Wait(validate_wait_remote_args(decode_transfer(&arguments)?)?),
        Tool::Reboot => Action::Reboot(validate_reboot_args(decode_transfer(&arguments)?)?),
        Tool::Batch => return invalid_params("batch must be prepared as a complete batch"),
    };
    Ok(PreparedCall { tool, action })
}

fn remote<A: for<'de> serde::Deserialize<'de>>(
    validate: fn(&Value) -> Result<A, ClientError>,
    tool: Tool,
    arguments: Value,
) -> Result<PreparedCall, ClientError> {
    validate(&arguments)?;
    Ok(PreparedCall {
        tool,
        action: Action::Remote(arguments),
    })
}

fn validated_read_text(arguments: &Value) -> Result<ReadTextArgs, ClientError> {
    validate_read_text(arguments)
}
fn validated_read_file_lines(arguments: &Value) -> Result<ReadFileLinesArgs, ClientError> {
    validate_read_file_lines(arguments)
}
fn validated_tail_text(arguments: &Value) -> Result<TailTextArgs, ClientError> {
    validate_tail_text(arguments)
}
fn validated_write_text(arguments: &Value) -> Result<WriteTextArgs, ClientError> {
    validate_write_text(arguments)
}
fn validated_stat(arguments: &Value) -> Result<PathArgs, ClientError> {
    validate_stat(arguments)
}
fn validated_file_hash(arguments: &Value) -> Result<HashArgs, ClientError> {
    validate_file_hash(arguments)
}
fn validated_pids(arguments: &Value) -> Result<PidsArgs, ClientError> {
    validate_pids(arguments)
}
fn validated_process_info(arguments: &Value) -> Result<PidArgs, ClientError> {
    validate_process_info(arguments)
}
fn validated_kill(arguments: &Value) -> Result<KillArgs, ClientError> {
    validate_kill(arguments)
}
fn validated_exec(arguments: &Value) -> Result<ExecArgs, ClientError> {
    validate_exec(arguments)
}
fn validated_sh_exec(arguments: &Value) -> Result<ShExecArgs, ClientError> {
    validate_sh_exec(arguments)
}

/// Decode and range-check Android-specific arguments. The forwarded arguments
/// remain untouched so the agent still applies its own decoding.
fn validate_android_arguments(tool: Tool, arguments: &Value) -> Result<(), ClientError> {
    match tool {
        Tool::AgentInfo | Tool::DeviceInfo | Tool::ScreenInfo | Tool::CurrentApp => {
            decode_empty(arguments)
        }
        Tool::ScreenCapture => validate_screen_capture(arguments).map(|_| ()),
        Tool::UiDump => validate_ui_dump(arguments).map(|_| ()),
        Tool::UiFind => validate_ui_find(arguments).map(|_| ()),
        Tool::UiWait => validate_ui_wait(arguments).map(|_| ()),
        Tool::UiClick => validate_ui_click(arguments).map(|_| ()),
        Tool::UiSetText => validate_ui_set_text(arguments).map(|_| ()),
        Tool::UiScroll => validate_ui_scroll(arguments).map(|_| ()),
        Tool::UiSwipe => validate_ui_swipe(arguments).map(|_| ()),
        Tool::UiPress => validate_ui_press(arguments).map(|_| ()),
        Tool::UiGlobal => validate_ui_global(arguments).map(|_| ()),
        Tool::AppList => validate_app_list(arguments).map(|_| ()),
        Tool::AppInfo | Tool::AppStop | Tool::AppClear | Tool::AppUninstall => {
            validate_package(arguments).map(|_| ())
        }
        Tool::AppStart => validate_app_start(arguments).map(|_| ()),
        Tool::AppInstall => validate_app_install(arguments).map(|_| ()),
        Tool::AppSetEnabled => validate_app_set_enabled(arguments).map(|_| ()),
        Tool::OpenUrl => validate_open_url(arguments).map(|_| ()),
        Tool::SettingsGet => validate_settings_get(arguments).map(|_| ()),
        Tool::SettingsPut => validate_settings_put(arguments).map(|_| ()),
        Tool::SettingsList => validate_settings_list(arguments).map(|_| ()),
        Tool::Logcat => validate_logcat(arguments).map(|_| ()),
        Tool::LogcatClear => validate_logcat_clear(arguments).map(|_| ()),
        Tool::DevicePower => validate_device_power(arguments).map(|_| ()),
        Tool::Volume => validate_volume(arguments).map(|_| ()),
        Tool::ProcessStart => validate_process_start(arguments).map(|_| ()),
        Tool::ProcessOutput => validate_process_output(arguments).map(|_| ()),
        Tool::ProcessWait => validate_process_wait(arguments).map(|_| ()),
        Tool::ProcessSignal => validate_job_signal(arguments).map(|_| ()),
        Tool::ProcessClose => validate_job_id(arguments).map(|_| ()),
        Tool::Pkill => validate_pkill(arguments).map(|_| ()),
        Tool::ApplyPatch => validate_apply_patch(arguments).map(|_| ()),
        Tool::ListFiles => validate_list_files(arguments).map(|_| ()),
        Tool::Grep => validate_grep(arguments).map(|_| ()),
        Tool::Mkdir => validate_mkdir(arguments).map(|_| ()),
        Tool::Remove => validate_remove(arguments).map(|_| ()),
        Tool::Move => validate_move(arguments).map(|_| ()),
        Tool::Copy => validate_copy(arguments).map(|_| ()),
        Tool::Chmod => validate_chmod(arguments).map(|_| ()),
        Tool::Symlink => validate_symlink(arguments).map(|_| ()),
        _ => invalid_params("tool has no Android argument validator"),
    }
}

impl PreparedCall {
    pub(super) fn execute(self, client: &mut RemoteClient) -> Result<Value, ClientError> {
        let before = client.operation_attempts();
        let result = match self.action {
            Action::Remote(arguments) => client.call(self.tool.name(), arguments),
            Action::Upload(args) => client.upload(
                &args.local_path,
                &args.remote_path,
                args.overwrite,
                args.mode,
                args.resume,
            ),
            Action::Download(args) => client.download(
                &args.remote_path,
                &args.local_path,
                args.overwrite,
                args.resume,
            ),
            Action::Status => Ok(client.remote_status()),
            Action::SetRemote(args) => client.set_remote(
                args.ip
                    .as_deref()
                    .and_then(|ip| ip.parse::<std::net::Ipv4Addr>().ok()),
                args.port,
            ),
            Action::Probe(args) => Ok(client.remote_probe(args.timeout_ms)),
            Action::Wait(args) => Ok(client.wait_remote(
                args.wait_for.as_deref(),
                args.timeout_ms,
                args.poll_interval_ms,
                args.probe_timeout_ms,
            )),
            Action::Reboot(args) => client.reboot(
                args.delay_ms,
                args.wait,
                args.timeout_ms,
                args.poll_interval_ms,
                args.probe_timeout_ms,
            ),
        };
        result.map_err(|error| {
            error.workflow_context(client.operation_attempts().saturating_sub(before))
        })
    }
}
