use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};

use crate::error::{AgentError, AgentResult};

use super::exec::{Output, require_success, run, run_ok};
use super::{now_ms, screen, ui, validate_package};

const QUICK: Duration = Duration::from_secs(15);
const LAUNCH: Duration = Duration::from_secs(30);
const INSTALL: Duration = Duration::from_secs(180);

pub fn app_list(
    scope: &str,
    filter: Option<&str>,
    include_apk_path: bool,
    limit: usize,
) -> AgentResult<Value> {
    if !(1..=2000).contains(&limit) {
        return Err(AgentError::invalid("limit must be in range 1..=2000"));
    }
    let mut args: Vec<&str> = vec!["list", "packages"];
    match scope {
        "third_party" | "user" => args.push("-3"),
        "system" => args.push("-s"),
        "all" => {}
        other => {
            return Err(AgentError::invalid(format!(
                "scope must be third_party, system or all (got {other:?})"
            )));
        }
    }
    if include_apk_path {
        args.push("-f");
    }
    args.extend(["--user", "0"]);
    let output = run_ok("/system/bin/pm", &args, QUICK, "pm list packages")?;
    let needle = filter.map(|value| value.to_lowercase());
    let mut packages = Vec::new();
    for line in output.stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (path, package) = if include_apk_path {
            let Some(rest) = line.strip_prefix("package:") else {
                continue;
            };
            match rest.rsplit_once('=') {
                Some((path, package)) => (Some(path.to_string()), package.to_string()),
                None => (None, rest.to_string()),
            }
        } else {
            match line.strip_prefix("package:") {
                Some(package) => (None, package.to_string()),
                None => continue,
            }
        };
        if let Some(needle) = &needle
            && !package.to_lowercase().contains(needle)
        {
            continue;
        }
        if packages.len() >= limit {
            break;
        }
        if include_apk_path {
            packages.push(json!({"package": package, "apk_path": path}));
        } else {
            packages.push(json!(package));
        }
    }
    Ok(json!({
        "scope": scope,
        "filter": filter,
        "count": packages.len(),
        "packages": packages,
        "captured_at_ms": now_ms(),
    }))
}

pub fn app_info(package: &str) -> AgentResult<Value> {
    validate_package(package)?;
    let output = run("/system/bin/dumpsys", &["package", package], QUICK)?;
    if !output.ok() {
        return Err(AgentError::command(format!(
            "dumpsys package failed: {}",
            output.diagnostic()
        )));
    }
    if output.stdout.contains("Unable to find package") {
        return Err(AgentError::command(format!(
            "package not installed: {package}"
        )));
    }
    let stdout = output.stdout;
    let version_name = find_value(&stdout, "versionName=");
    let version_line = stdout
        .lines()
        .find(|line| line.trim_start().starts_with("versionCode="))
        .map(str::trim)
        .unwrap_or("");
    let version_code = version_line
        .split_whitespace()
        .find_map(|token| token.strip_prefix("versionCode="))
        .and_then(|value| value.parse::<u64>().ok());
    let min_sdk = token_value(version_line, "minSdk=");
    let target_sdk = token_value(version_line, "targetSdk=");
    let user_id = find_value(&stdout, "userId=");
    let code_path = find_value(&stdout, "codePath=");
    let resource_path = find_value(&stdout, "resourcePath=");
    let installer = find_value(&stdout, "installerPackageName=");
    let primary_abi = find_value(&stdout, "primaryCpuAbi=");
    let first_install = find_value(&stdout, "firstInstallTime=");
    let last_update = find_value(&stdout, "lastUpdateTime=");
    let mut flags = Vec::new();
    if let Some(line) = stdout
        .lines()
        .find(|line| line.trim_start().starts_with("flags=["))
    {
        for flag in line
            .trim()
            .trim_start_matches("flags=[")
            .trim_end_matches(']')
            .split_whitespace()
        {
            if !flag.is_empty() {
                flags.push(flag.to_string());
            }
        }
    }
    let mut user_state = Value::Null;
    if let Some(line) = stdout
        .lines()
        .find(|line| line.trim_start().starts_with("User 0:"))
    {
        user_state = json!({
            "raw": line.trim(),
            "installed": attribute(line, "installed"),
            "hidden": attribute(line, "hidden"),
            "suspended": attribute(line, "suspended"),
            "stopped": attribute(line, "stopped"),
            "not_launched": attribute(line, "notLaunched"),
            "enabled": attribute(line, "enabled"),
        });
    }
    let apk_path = apk_path(package)?;
    Ok(json!({
        "package": package,
        "version_name": version_name,
        "version_code": version_code,
        "min_sdk": min_sdk,
        "target_sdk": target_sdk,
        "uid": user_id,
        "code_path": code_path,
        "resource_path": resource_path,
        "apk_path": apk_path,
        "installer": installer,
        "primary_abi": primary_abi,
        "first_install_time": first_install,
        "last_update_time": last_update,
        "flags": flags,
        "user_state": user_state,
        "captured_at_ms": now_ms(),
    }))
}

fn apk_path(package: &str) -> AgentResult<Option<String>> {
    let output = run(
        "/system/bin/pm",
        &["list", "packages", "-f", "--user", "0", package],
        QUICK,
    )?;
    if !output.ok() {
        return Ok(None);
    }
    for line in output.stdout.lines() {
        let Some(rest) = line.trim().strip_prefix("package:") else {
            continue;
        };
        if let Some((path, name)) = rest.rsplit_once('=') {
            if name == package {
                return Ok(Some(path.to_string()));
            }
        }
    }
    Ok(None)
}

fn find_value(text: &str, marker: &str) -> Option<String> {
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix(marker)
            .map(|value| value.trim().to_string())
    })
}

fn token_value(text: &str, marker: &str) -> Option<u64> {
    text.split_whitespace()
        .find_map(|token| token.strip_prefix(marker))
        .and_then(|value| value.parse::<u64>().ok())
}

fn attribute(text: &str, name: &str) -> Option<bool> {
    let marker = format!("{name}=");
    text.split_whitespace().find_map(|token| {
        token
            .strip_prefix(marker.as_str())
            .map(|value| value == "true")
    })
}

pub struct AppStart {
    pub package: Option<String>,
    pub activity: Option<String>,
    pub action: Option<String>,
    pub data: Option<String>,
    pub extras: BTreeMap<String, Value>,
    pub wait_after_ms: u64,
}

pub fn app_start(args: AppStart) -> AgentResult<Value> {
    let component = match (&args.package, &args.activity) {
        (Some(package), Some(activity)) => {
            validate_package(package)?;
            Some(if activity.contains('/') {
                activity.clone()
            } else if activity.starts_with('.') {
                format!("{package}/{activity}")
            } else {
                format!("{package}/{activity}")
            })
        }
        (Some(package), None) => {
            validate_package(package)?;
            Some(resolve_launcher(package)?)
        }
        (None, Some(_)) => {
            return Err(AgentError::invalid(
                "activity requires package to be specified",
            ));
        }
        (None, None) => None,
    };
    if component.is_none() && args.action.is_none() {
        return Err(AgentError::invalid(
            "package (with optional activity) or action must be provided",
        ));
    }
    let mut command: Vec<String> = vec!["start".to_string(), "-W".to_string()];
    if let Some(component) = &component {
        command.push("-n".to_string());
        command.push(component.clone());
    }
    if let Some(action) = &args.action {
        command.push("-a".to_string());
        command.push(action.clone());
    }
    if let Some(data) = &args.data {
        command.push("-d".to_string());
        command.push(data.clone());
    }
    if component.is_none()
        && let Some(package) = &args.package
    {
        command.push("-p".to_string());
        command.push(package.clone());
    }
    for (key, value) in &args.extras {
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Err(AgentError::invalid(
                "extra keys must be non-empty without whitespace",
            ));
        }
        match value {
            Value::String(text) => {
                command.extend(["--es".to_string(), key.clone(), text.clone()]);
            }
            Value::Bool(flag) => {
                command.extend(["--ez".to_string(), key.clone(), flag.to_string()]);
            }
            Value::Number(number) => {
                if let Some(integer) = number.as_i64() {
                    if i32::try_from(integer).is_ok() {
                        command.extend(["--ei".to_string(), key.clone(), integer.to_string()]);
                    } else {
                        command.extend(["--el".to_string(), key.clone(), integer.to_string()]);
                    }
                } else if let Some(float) = number.as_f64() {
                    command.extend(["--ef".to_string(), key.clone(), float.to_string()]);
                }
            }
            _ => {
                return Err(AgentError::invalid(format!(
                    "extra {key:?} must be a string, boolean or number"
                )));
            }
        }
    }
    let args_ref: Vec<&str> = command.iter().map(String::as_str).collect();
    let output = run("/system/bin/am", &args_ref, LAUNCH)?;
    let status = output
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("Status: ").map(str::trim))
        .map(str::to_string);
    let activity = output
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("Activity: ").map(str::trim))
        .map(str::to_string);
    let total_time = output
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("TotalTime: ").map(str::trim))
        .and_then(|value| value.parse::<u64>().ok());
    let error = output
        .stdout
        .lines()
        .find(|line| line.starts_with("Error") || line.contains("Error type"))
        .map(str::to_string);
    let ok = !output.timed_out
        && (status.as_deref() == Some("ok")
            || (status.is_none() && error.is_none() && output.exit_code == Some(0)));
    ui::invalidate_cache();
    if args.wait_after_ms > 0 {
        std::thread::sleep(Duration::from_millis(args.wait_after_ms.min(10_000)));
    }
    Ok(json!({
        "ok": ok,
        "component": component,
        "action": args.action,
        "data": args.data,
        "status": status,
        "resumed_activity": activity,
        "total_time_ms": total_time,
        "error": error,
        "stdout": output.stdout.trim(),
        "stderr": output.stderr.trim(),
        "exit_code": output.exit_code,
        "timed_out": output.timed_out,
    }))
}

pub fn resolve_launcher(package: &str) -> AgentResult<String> {
    let output = run_ok(
        "/system/bin/cmd",
        &[
            "package",
            "resolve-activity",
            "--brief",
            "-c",
            "android.intent.category.LAUNCHER",
            package,
        ],
        QUICK,
        "resolve launcher activity",
    )?;
    let component = output
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| line.contains('/') && !line.starts_with("priority"))
        .last()
        .map(str::to_string);
    component.ok_or_else(|| {
        AgentError::command(format!(
            "no launcher activity found for {package}: {}",
            output.stdout.trim()
        ))
    })
}

pub fn app_stop(package: &str) -> AgentResult<Value> {
    validate_package(package)?;
    let output = run("/system/bin/am", &["force-stop", package], QUICK)?;
    require_success(output.clone(), "am force-stop")?;
    ui::invalidate_cache();
    Ok(json!({"ok": true, "package": package, "stdout": output.stdout.trim()}))
}

pub fn app_clear(package: &str) -> AgentResult<Value> {
    validate_package(package)?;
    let output = run(
        "/system/bin/pm",
        &["clear", "--user", "0", package],
        Duration::from_secs(60),
    )?;
    require_success(output.clone(), "pm clear")?;
    ui::invalidate_cache();
    Ok(json!({
        "ok": output.stdout.contains("Success"),
        "package": package,
        "stdout": output.stdout.trim(),
    }))
}

pub struct InstallArgs {
    pub apk_path: String,
    pub replace: bool,
    pub downgrade: bool,
    pub grant_permissions: bool,
    pub user: Option<String>,
}

pub fn app_install(args: InstallArgs) -> AgentResult<Value> {
    if args.apk_path.is_empty() {
        return Err(AgentError::invalid("apk_path must not be empty"));
    }
    let metadata = std::fs::metadata(&args.apk_path)
        .map_err(|error| AgentError::io(format!("stat {}", args.apk_path), error))?;
    if !metadata.is_file() {
        return Err(AgentError::invalid("apk_path must be a regular file"));
    }
    let mut command: Vec<String> = vec!["install".to_string()];
    if args.replace {
        command.push("-r".to_string());
    }
    if args.downgrade {
        command.push("-d".to_string());
    }
    if args.grant_permissions {
        command.push("-g".to_string());
    }
    if let Some(user) = &args.user {
        command.push("--user".to_string());
        command.push(user.clone());
    }
    command.push(args.apk_path.clone());
    let args_ref: Vec<&str> = command.iter().map(String::as_str).collect();
    let output = run("/system/bin/pm", &args_ref, INSTALL)?;
    let stdout = output.stdout.trim().to_string();
    Ok(json!({
        "ok": !output.timed_out && (stdout.contains("Success") || output.exit_code == Some(0) && !stdout.contains("Failure")),
        "apk_path": args.apk_path,
        "stdout": stdout,
        "stderr": output.stderr.trim(),
        "exit_code": output.exit_code,
        "timed_out": output.timed_out,
        "duration_ms": output.duration_ms,
    }))
}

pub struct UninstallArgs {
    pub package: String,
    pub user: Option<String>,
    pub keep_data: bool,
}

pub fn app_uninstall(args: UninstallArgs) -> AgentResult<Value> {
    validate_package(&args.package)?;
    let mut command: Vec<String> = vec!["uninstall".to_string()];
    if let Some(user) = &args.user {
        command.push("--user".to_string());
        command.push(user.clone());
    }
    if args.keep_data {
        command.push("-k".to_string());
    }
    command.push(args.package.clone());
    let args_ref: Vec<&str> = command.iter().map(String::as_str).collect();
    let output = run("/system/bin/pm", &args_ref, Duration::from_secs(90))?;
    let stdout = output.stdout.trim().to_string();
    Ok(json!({
        "ok": stdout.contains("Success"),
        "package": args.package,
        "keep_data": args.keep_data,
        "stdout": stdout,
        "stderr": output.stderr.trim(),
        "exit_code": output.exit_code,
    }))
}

pub fn app_set_enabled(package: &str, enabled: bool) -> AgentResult<Value> {
    validate_package(package)?;
    let command = if enabled {
        vec!["enable", "--user", "0", package]
    } else {
        vec!["disable-user", "--user", "0", package]
    };
    let output = run("/system/bin/pm", &command, QUICK)?;
    require_success(output.clone(), "pm enable/disable")?;
    Ok(json!({
        "ok": true,
        "package": package,
        "enabled": enabled,
        "stdout": output.stdout.trim(),
    }))
}

pub fn current_app() -> AgentResult<Value> {
    let screen = screen::screen_info()?;
    let pid = screen
        .get("current_package")
        .and_then(Value::as_str)
        .and_then(|package| {
            run("/system/bin/pidof", &[package], Duration::from_secs(5))
                .ok()
                .filter(Output::ok)
                .and_then(|output| {
                    output
                        .stdout
                        .split_whitespace()
                        .next()
                        .and_then(|value| value.parse::<u32>().ok())
                })
        });
    let mut result = screen;
    result["pid"] = json!(pid);
    result["captured_at_ms"] = json!(now_ms());
    Ok(result)
}

pub fn open_url(url: &str, package: Option<&str>) -> AgentResult<Value> {
    if url.is_empty() || url.contains('\0') {
        return Err(AgentError::invalid("url must not be empty"));
    }
    if let Some(package) = package {
        validate_package(package)?;
    }
    let mut command: Vec<String> = vec![
        "start".to_string(),
        "-W".to_string(),
        "-a".to_string(),
        "android.intent.action.VIEW".to_string(),
        "-d".to_string(),
        url.to_string(),
    ];
    if let Some(package) = package {
        command.push("-p".to_string());
        command.push(package.to_string());
    }
    let args_ref: Vec<&str> = command.iter().map(String::as_str).collect();
    let output = run("/system/bin/am", &args_ref, LAUNCH)?;
    ui::invalidate_cache();
    Ok(json!({
        "ok": output.ok() && !output.stdout.contains("Error"),
        "url": url,
        "package": package,
        "stdout": output.stdout.trim(),
        "stderr": output.stderr.trim(),
        "exit_code": output.exit_code,
    }))
}
