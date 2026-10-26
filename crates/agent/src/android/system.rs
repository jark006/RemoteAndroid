use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

use crate::error::{AgentError, AgentResult};

use super::exec::{require_success, run, run_ok};
use super::now_ms;
use super::ui;

const TIMEOUT: Duration = Duration::from_secs(15);

pub fn power(action: &str, delay_ms: u64) -> AgentResult<Value> {
    let delay = delay_ms.min(10_000);
    match action {
        "wake" => {
            run_ok("/system/bin/input", &["keyevent", "224"], TIMEOUT, "wake")?;
            ui::invalidate_cache();
            Ok(json!({"action": "wake", "ok": true}))
        }
        "sleep" => {
            run_ok("/system/bin/input", &["keyevent", "223"], TIMEOUT, "sleep")?;
            ui::invalidate_cache();
            Ok(json!({"action": "sleep", "ok": true}))
        }
        "power" => {
            run_ok("/system/bin/input", &["keyevent", "26"], TIMEOUT, "power")?;
            ui::invalidate_cache();
            Ok(json!({"action": "power", "ok": true}))
        }
        "lock" => {
            run_ok("/system/bin/input", &["keyevent", "26"], TIMEOUT, "lock")?;
            ui::invalidate_cache();
            Ok(json!({"action": "lock", "ok": true}))
        }
        "reboot" | "shutdown" => {
            let suffix = if action == "shutdown" { " -p" } else { "" };
            let command = if delay == 0 {
                format!("/system/bin/reboot{suffix}")
            } else {
                format!(
                    "sleep {}.{:03}; /system/bin/reboot{suffix}",
                    delay / 1000,
                    delay % 1000
                )
            };
            spawn_detached(&command)?;
            Ok(json!({
                "action": action,
                "accepted": true,
                "delay_ms": delay,
                "requested_at_ms": now_ms(),
            }))
        }
        other => Err(AgentError::invalid(format!(
            "action must be wake, sleep, power, lock, reboot or shutdown (got {other:?})"
        ))),
    }
}

fn spawn_detached(script: &str) -> AgentResult<()> {
    let mut child = Command::new("/system/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| AgentError::io("spawn power command", error))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn volume(action: &str, stream: &str, level: Option<u32>) -> AgentResult<Value> {
    let stream_id = match stream {
        "voice_call" => 0,
        "system" => 1,
        "ring" => 2,
        "music" => 3,
        "alarm" => 4,
        "notification" => 5,
        "dtmf" => 8,
        "accessibility" => 10,
        other => {
            return Err(AgentError::invalid(format!(
                "unknown audio stream {other:?}"
            )));
        }
    };
    let get_volume = || -> AgentResult<Value> {
        let output = run(
            "/system/bin/cmd",
            &[
                "media_session",
                "volume",
                "--show",
                "--stream",
                &stream_id.to_string(),
                "--get",
            ],
            TIMEOUT,
        )?;
        require_success(output.clone(), "get volume")?;
        let text = output.stdout;
        let tokens: Vec<&str> = text.split_whitespace().collect();
        let current = tokens
            .iter()
            .rposition(|token| *token == "volume")
            .and_then(|index| {
                tokens[index + 1..]
                    .iter()
                    .take(4)
                    .find_map(|token| token.parse::<u32>().ok())
            });
        let range = tokens
            .iter()
            .position(|token| *token == "range")
            .and_then(|index| {
                let value = tokens
                    .get(index + 1)?
                    .trim_matches(|character| character == '[' || character == ']');
                let (minimum, maximum) = value.split_once("..")?;
                Some((minimum.parse::<u32>().ok()?, maximum.parse::<u32>().ok()?))
            });
        Ok(json!({
            "current": current,
            "range": range.map(|(minimum, maximum)| json!({"min": minimum, "max": maximum})),
            "raw": text.trim()
        }))
    };
    match action {
        "get" => {
            let mut value = get_volume()?;
            value["stream"] = json!(stream);
            value["stream_id"] = json!(stream_id);
            Ok(value)
        }
        "up" | "down" | "mute" => {
            let mut args = vec![
                "media_session".to_string(),
                "volume".to_string(),
                "--stream".to_string(),
                stream_id.to_string(),
            ];
            match action {
                "up" => args.extend(["--adj".to_string(), "raise".to_string()]),
                "down" => args.extend(["--adj".to_string(), "lower".to_string()]),
                _ => args.extend(["--adj".to_string(), "mute".to_string()]),
            }
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let output = run("/system/bin/cmd", &refs, TIMEOUT)?;
            require_success(output.clone(), "set volume")?;
            let mut value = get_volume()?;
            value["action"] = json!(action);
            value["stream"] = json!(stream);
            value["stream_id"] = json!(stream_id);
            Ok(value)
        }
        "set" => {
            let level = level.ok_or_else(|| AgentError::invalid("level is required for set"))?;
            if level > 100 {
                return Err(AgentError::invalid("level must be in range 0..=100"));
            }
            let output = run(
                "/system/bin/cmd",
                &[
                    "media_session",
                    "volume",
                    "--stream",
                    &stream_id.to_string(),
                    "--set",
                    &level.to_string(),
                ],
                TIMEOUT,
            )?;
            require_success(output.clone(), "set volume")?;
            let mut value = get_volume()?;
            value["action"] = json!("set");
            value["requested_level"] = json!(level);
            value["stream"] = json!(stream);
            value["stream_id"] = json!(stream_id);
            Ok(value)
        }
        other => Err(AgentError::invalid(format!(
            "action must be get, up, down, mute or set (got {other:?})"
        ))),
    }
}
