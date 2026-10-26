use std::time::Duration;

use serde_json::{Value, json};

use crate::error::{AgentError, AgentResult};

use super::exec::{require_success, run};
use super::now_ms;

const OUTPUT_BYTES: usize = 512 * 1024;

pub struct LogcatArgs {
    pub lines: usize,
    pub filters: Vec<String>,
    pub pid: Option<u32>,
    pub buffer: Option<String>,
    pub clear_before: bool,
}

pub fn logcat(args: LogcatArgs) -> AgentResult<Value> {
    if !(1..=10_000).contains(&args.lines) {
        return Err(AgentError::invalid("lines must be in range 1..=10000"));
    }
    let mut filters = Vec::new();
    for filter in &args.filters {
        if filter.len() > 256 {
            return Err(AgentError::invalid(
                "logcat filters must be at most 256 bytes",
            ));
        }
        for part in filter.split_whitespace() {
            filters.push(part.to_string());
        }
    }
    let buffer = match args.buffer.as_deref() {
        None => None,
        Some("main" | "system" | "crash" | "events" | "all") => args.buffer.clone(),
        Some(other) => {
            return Err(AgentError::invalid(format!(
                "unsupported logcat buffer {other:?}"
            )));
        }
    };
    if args.clear_before {
        let _ = run("/system/bin/logcat", &["-c"], Duration::from_secs(10));
    }
    let mut command: Vec<String> = vec![
        "-d".to_string(),
        "-v".to_string(),
        "threadtime".to_string(),
        "-t".to_string(),
        args.lines.to_string(),
    ];
    if let Some(buffer) = &buffer {
        command.push("-b".to_string());
        command.push(buffer.clone());
    }
    if let Some(pid) = args.pid {
        command.push("--pid".to_string());
        command.push(pid.to_string());
    }
    command.extend(filters.iter().cloned());
    let args_ref: Vec<&str> = command.iter().map(String::as_str).collect();
    let output = run("/system/bin/logcat", &args_ref, Duration::from_secs(30))?;
    require_success(output.clone(), "logcat")?;
    let mut text = output.stdout;
    let original_bytes = text.len();
    let truncated = original_bytes > OUTPUT_BYTES;
    if truncated {
        let mut start = original_bytes - OUTPUT_BYTES;
        while !text.is_char_boundary(start) {
            start += 1;
        }
        text = format!(
            "[truncated to last {OUTPUT_BYTES} bytes]\n{}",
            &text[start..]
        );
    }
    Ok(json!({
        "text": text,
        "bytes": original_bytes,
        "truncated": truncated,
        "lines": args.lines,
        "filters": filters,
        "pid": args.pid,
        "buffer": buffer,
        "captured_at_ms": now_ms(),
    }))
}

pub fn clear(buffer: Option<&str>) -> AgentResult<Value> {
    let mut args: Vec<&str> = Vec::new();
    if let Some(buffer) = buffer {
        match buffer {
            "main" | "system" | "crash" | "events" | "all" => {
                args.extend(["-b", buffer]);
            }
            other => {
                return Err(AgentError::invalid(format!(
                    "unsupported logcat buffer {other:?}"
                )));
            }
        }
    }
    args.push("-c");
    let output = run("/system/bin/logcat", &args, Duration::from_secs(10))?;
    require_success(output.clone(), "logcat -c")?;
    Ok(json!({"ok": true, "buffer": buffer, "stdout": output.stdout.trim()}))
}
