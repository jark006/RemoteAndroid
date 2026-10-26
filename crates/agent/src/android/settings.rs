use std::time::Duration;

use serde_json::{Value, json};

use crate::error::{AgentError, AgentResult};

use super::exec::{require_success, run};
use super::now_ms;
use super::ui;

const TIMEOUT: Duration = Duration::from_secs(10);

fn validate_namespace(namespace: &str) -> AgentResult<()> {
    match namespace {
        "system" | "secure" | "global" => Ok(()),
        other => Err(AgentError::invalid(format!(
            "namespace must be system, secure or global (got {other:?})"
        ))),
    }
}

fn validate_key(key: &str) -> AgentResult<()> {
    let valid = !key.is_empty()
        && key.len() <= 256
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'/'));
    if valid {
        Ok(())
    } else {
        Err(AgentError::invalid(
            "setting key contains unsupported characters",
        ))
    }
}

pub fn get(namespace: &str, key: &str) -> AgentResult<Value> {
    validate_namespace(namespace)?;
    validate_key(key)?;
    let output = run("/system/bin/settings", &["get", namespace, key], TIMEOUT)?;
    require_success(output.clone(), "settings get")?;
    let raw = output.stdout.trim();
    let value = if raw == "null" || raw.is_empty() {
        None
    } else {
        Some(raw)
    };
    Ok(json!({
        "namespace": namespace,
        "key": key,
        "value": value,
        "exists": value.is_some(),
        "captured_at_ms": now_ms(),
    }))
}

pub fn put(namespace: &str, key: &str, value: &str) -> AgentResult<Value> {
    validate_namespace(namespace)?;
    validate_key(key)?;
    if value.contains('\0') {
        return Err(AgentError::invalid("value must not contain NUL bytes"));
    }
    if value.len() > 4096 {
        return Err(AgentError::invalid("value must not exceed 4096 bytes"));
    }
    let previous = get(namespace, key).ok();
    let output = run(
        "/system/bin/settings",
        &["put", namespace, key, value],
        TIMEOUT,
    )?;
    require_success(output.clone(), "settings put")?;
    ui::invalidate_cache();
    Ok(json!({
        "ok": true,
        "namespace": namespace,
        "key": key,
        "value": value,
        "previous": previous.and_then(|value| value.get("value").cloned()),
        "captured_at_ms": now_ms(),
    }))
}

pub fn list(namespace: &str, filter: Option<&str>, limit: usize) -> AgentResult<Value> {
    validate_namespace(namespace)?;
    if !(1..=1000).contains(&limit) {
        return Err(AgentError::invalid("limit must be in range 1..=1000"));
    }
    let output = run("/system/bin/settings", &["list", namespace], TIMEOUT)?;
    require_success(output.clone(), "settings list")?;
    let needle = filter.map(|value| value.to_lowercase());
    let mut entries = Vec::new();
    let mut complete = true;
    for line in output.stdout.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if let Some(needle) = &needle
            && !key.to_lowercase().contains(needle)
        {
            continue;
        }
        if entries.len() >= limit {
            complete = false;
            break;
        }
        entries.push(json!({"key": key, "value": value}));
    }
    Ok(json!({
        "namespace": namespace,
        "filter": filter,
        "count": entries.len(),
        "entries": entries,
        "truncated": !complete,
        "captured_at_ms": now_ms(),
    }))
}

pub fn set_bool(namespace: &str, key: &str, enabled: bool) -> AgentResult<Value> {
    put(namespace, key, if enabled { "1" } else { "0" })
}
