use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};

use crate::error::{AgentError, AgentResult};

use super::exec::{run, run_shell};
use super::{now_ms, screen};

const QUICK_TIMEOUT: Duration = Duration::from_secs(10);

pub fn device_info() -> AgentResult<Value> {
    let started = now_ms();
    let props = read_props()?;
    let screen = screen::screen_info().unwrap_or(Value::Null);
    let battery = battery_info();
    let memory = memory_info();
    let storage = storage_info();
    let kernel = std::fs::read_to_string("/proc/version")
        .unwrap_or_default()
        .trim()
        .to_string();
    let uptime_seconds = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|text| text.split_whitespace().next()?.parse::<f64>().ok());
    let selinux = run("/system/bin/getenforce", &[], QUICK_TIMEOUT)
        .ok()
        .map(|output| output.stdout.trim().to_string())
        .filter(|value| !value.is_empty());
    let uid = run("/system/bin/id", &["-u"], QUICK_TIMEOUT)
        .ok()
        .map(|output| output.stdout.trim().to_string())
        .unwrap_or_default();
    let user = run("/system/bin/id", &["-un"], QUICK_TIMEOUT)
        .ok()
        .map(|output| output.stdout.trim().to_string())
        .unwrap_or_default();
    let networks = network_addresses();

    Ok(json!({
        "device": {
            "manufacturer": prop(&props, "ro.product.manufacturer"),
            "brand": prop(&props, "ro.product.brand"),
            "model": prop(&props, "ro.product.model"),
            "device": prop(&props, "ro.product.device"),
            "product": prop(&props, "ro.product.name"),
            "hardware": prop(&props, "ro.hardware"),
            "serial": prop(&props, "ro.serialno"),
        },
        "android": {
            "release": prop(&props, "ro.build.version.release"),
            "sdk": prop(&props, "ro.build.version.sdk"),
            "codename": prop(&props, "ro.build.version.codename"),
            "security_patch": prop(&props, "ro.build.version.security_patch"),
            "build_id": prop(&props, "ro.build.id"),
            "build_type": prop(&props, "ro.build.type"),
            "build_tags": prop(&props, "ro.build.tags"),
            "fingerprint": prop(&props, "ro.build.fingerprint"),
            "miui_version": prop(&props, "ro.miui.ui.version.name"),
        },
        "cpu": {
            "abi": prop(&props, "ro.product.cpu.abi"),
            "abilist": prop(&props, "ro.product.cpu.abilist"),
            "cores": std::thread::available_parallelism().map(|value| value.get()).ok(),
        },
        "kernel": kernel,
        "uptime_seconds": uptime_seconds,
        "screen": screen,
        "battery": battery,
        "memory": memory,
        "storage_data": storage,
        "privileges": {
            "uid": uid,
            "user": user,
            "selinux": selinux,
            "root": uid == "0",
            "su_binary_present": std::path::Path::new("/system/bin/su").exists()
                || std::path::Path::new("/system/xbin/su").exists(),
        },
        "networks": networks,
        "captured_at_ms": now_ms(),
        "elapsed_ms": now_ms().saturating_sub(started),
    }))
}

pub fn read_props() -> AgentResult<BTreeMap<String, String>> {
    let output = run("/system/bin/getprop", &[], QUICK_TIMEOUT)?;
    if !output.ok() {
        return Err(AgentError::command(format!(
            "getprop failed: {}",
            output.diagnostic()
        )));
    }
    let mut props = BTreeMap::new();
    for line in output.stdout.lines() {
        let Some(rest) = line.strip_prefix('[') else {
            continue;
        };
        let Some((key, rest)) = rest.split_once("]: [") else {
            continue;
        };
        let value = rest.strip_suffix(']').unwrap_or(rest);
        props.insert(key.to_string(), value.to_string());
    }
    Ok(props)
}

fn prop<'a>(props: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    props.get(key).map(String::as_str).unwrap_or("")
}

fn battery_info() -> Value {
    let output = match run("/system/bin/dumpsys", &["battery"], QUICK_TIMEOUT) {
        Ok(output) if output.ok() => output,
        _ => return Value::Null,
    };
    let values = parse_colon_values(&output.stdout);
    let level = values
        .get("level")
        .and_then(|value| value.parse::<i64>().ok());
    let status = values
        .get("status")
        .and_then(|value| value.parse::<i64>().ok());
    let health = values
        .get("health")
        .and_then(|value| value.parse::<i64>().ok());
    let temperature = values
        .get("temperature")
        .and_then(|value| value.parse::<f64>().ok())
        .map(|value| (value / 10.0 * 10.0).round() / 10.0);
    let voltage = values
        .get("voltage")
        .and_then(|value| value.parse::<i64>().ok());
    json!({
        "level_percent": level,
        "status_code": status,
        "status": status.map(status_name),
        "health_code": health,
        "health": health.map(health_name),
        "temperature_c": temperature,
        "voltage_mv": voltage,
        "ac_powered": values.get("AC powered").map(|value| value == "true"),
        "usb_powered": values.get("USB powered").map(|value| value == "true"),
        "wireless_powered": values.get("Wireless powered").map(|value| value == "true"),
        "present": values.get("present").map(|value| value == "true"),
    })
}

fn status_name(value: i64) -> &'static str {
    match value {
        2 => "charging",
        3 => "discharging",
        4 => "not_charging",
        5 => "full",
        _ => "unknown",
    }
}

fn health_name(value: i64) -> &'static str {
    match value {
        2 => "good",
        3 => "overheat",
        4 => "dead",
        5 => "over_voltage",
        6 => "failure",
        7 => "cold",
        _ => "unknown",
    }
}

fn memory_info() -> Value {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mut values = BTreeMap::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let value = rest
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        values.insert(key.trim().to_string(), value);
    }
    let total = values.get("MemTotal").copied().unwrap_or(0);
    let available = values.get("MemAvailable").copied().unwrap_or(0);
    json!({
        "total_kb": total,
        "available_kb": available,
        "used_kb": total.saturating_sub(available),
    })
}

fn storage_info() -> Value {
    let output = match run("/system/bin/df", &["-k", "/data"], QUICK_TIMEOUT) {
        Ok(output) if output.ok() => output,
        _ => return Value::Null,
    };
    let line = output
        .stdout
        .lines()
        .rev()
        .find(|line| line.split_whitespace().count() >= 6);
    let Some(line) = line else {
        return Value::Null;
    };
    let fields: Vec<&str> = line.split_whitespace().collect();
    let total_kb = fields.get(1).and_then(|value| value.parse::<u64>().ok());
    let used_kb = fields.get(2).and_then(|value| value.parse::<u64>().ok());
    let available_kb = fields.get(3).and_then(|value| value.parse::<u64>().ok());
    json!({
        "total_kb": total_kb,
        "used_kb": used_kb,
        "available_kb": available_kb,
        "filesystem": fields.first(),
        "mount": fields.last(),
    })
}

fn network_addresses() -> Vec<Value> {
    let output = match run(
        "/system/bin/ip",
        &["-o", "-4", "addr", "show"],
        QUICK_TIMEOUT,
    ) {
        Ok(output) if output.ok() => output,
        _ => return Vec::new(),
    };
    let mut addresses = Vec::new();
    for line in output.stdout.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // 2: lo    inet 127.0.0.1/8 scope host lo\       valid_lft forever ...
        let interface = fields.get(1).copied().unwrap_or("");
        let Some(index) = fields.iter().position(|field| *field == "inet") else {
            continue;
        };
        let Some(address) = fields.get(index + 1) else {
            continue;
        };
        addresses.push(json!({
            "interface": interface,
            "address": address,
            "loopback": interface == "lo",
        }));
    }
    addresses
}

pub fn parse_colon_values(text: &str) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.trim().split_once(':') {
            values.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    values
}

/// Run a set of shell commands delimited by markers and return a map of
/// section name to raw output.  This keeps the number of shell spawns low
/// while remaining easy to parse.
pub fn run_sections(
    script: &str,
    timeout: Duration,
) -> AgentResult<std::collections::HashMap<String, String>> {
    let output = run_shell(script, timeout)?;
    if output.timed_out {
        return Err(AgentError::command("device query timed out"));
    }
    let mut sections = std::collections::HashMap::new();
    let mut current = String::new();
    let mut buffer = String::new();
    for line in output.stdout.lines() {
        if let Some(name) = line
            .strip_prefix("__RA_")
            .and_then(|rest| rest.strip_suffix("__"))
        {
            if !current.is_empty() {
                sections.insert(current.clone(), buffer.trim_end().to_string());
            }
            current = name.to_string();
            buffer.clear();
        } else {
            buffer.push_str(line);
            buffer.push('\n');
        }
    }
    if !current.is_empty() {
        sections.insert(current, buffer.trim_end().to_string());
    }
    Ok(sections)
}
