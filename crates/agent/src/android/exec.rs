use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{AgentError, AgentResult};

use super::{SYSTEM_PATH, TMP_DIR};

pub const OUTPUT_LIMIT: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
}

impl Output {
    pub fn ok(&self) -> bool {
        !self.timed_out && self.exit_code == Some(0)
    }

    /// Best-effort diagnostic text for an error message.
    pub fn diagnostic(&self) -> String {
        let stderr = self.stderr.trim();
        let stdout = self.stdout.trim();
        if !stderr.is_empty() {
            stderr.to_string()
        } else if !stdout.is_empty() {
            stdout.to_string()
        } else if self.timed_out {
            "command timed out".to_string()
        } else {
            format!("command exited with {:?}", self.exit_code)
        }
    }
}

/// Run an Android platform command without a shell.
pub fn run(program: &str, args: &[&str], timeout: Duration) -> AgentResult<Output> {
    if program.is_empty() {
        return Err(AgentError::invalid("program must not be empty"));
    }
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_environment(&mut command);
    run_command(command, timeout)
}

/// Run a command through `/system/bin/sh -c`.
///
/// Only use this for fixed command lines or values that were explicitely
/// quoted with [`quote`].  Prefer [`run`] whenever arguments are dynamic.
pub fn run_shell(command: &str, timeout: Duration) -> AgentResult<Output> {
    let mut process = Command::new("/system/bin/sh");
    process
        .arg("-c")
        .arg(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_environment(&mut process);
    run_command(process, timeout)
}

pub fn run_ok(
    program: &str,
    args: &[&str],
    timeout: Duration,
    context: &str,
) -> AgentResult<Output> {
    let output = run(program, args, timeout)?;
    require_success(output, context)
}

pub fn require_success(output: Output, context: &str) -> AgentResult<Output> {
    if output.ok() {
        Ok(output)
    } else if output.timed_out {
        Err(AgentError::command(format!("{context}: timed out")))
    } else {
        Err(AgentError::command(format!(
            "{context}: {}",
            output.diagnostic()
        )))
    }
}

fn configure_environment(command: &mut Command) {
    let path = std::env::var("PATH").unwrap_or_default();
    let merged = if path.is_empty() {
        SYSTEM_PATH.to_string()
    } else {
        format!("{SYSTEM_PATH}:{path}")
    };
    command.env("PATH", merged);
    if std::env::var_os("HOME").is_none() {
        command.env("HOME", TMP_DIR);
    }
    if std::env::var_os("TMPDIR").is_none() {
        command.env("TMPDIR", TMP_DIR);
    }
    if std::env::var_os("ANDROID_ROOT").is_none() {
        command.env("ANDROID_ROOT", "/system");
    }
    if std::env::var_os("ANDROID_DATA").is_none() {
        command.env("ANDROID_DATA", "/data");
    }
}

fn run_command(mut command: Command, timeout: Duration) -> AgentResult<Output> {
    let started = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|error| AgentError::io("spawn Android command", error))?;
    let stdout = child.stdout.take().expect("stdout piped");
    let stderr = child.stderr.take().expect("stderr piped");
    let stdout_reader = thread::spawn(move || read_bounded(stdout));
    let stderr_reader = thread::spawn(move || read_bounded(stderr));
    let deadline = started + timeout;
    let mut timed_out = false;
    let mut status = None;
    loop {
        if status.is_none() {
            status = child
                .try_wait()
                .map_err(|error| AgentError::io("wait for Android command", error))?;
        }
        let finished =
            status.is_some() && stdout_reader.is_finished() && stderr_reader.is_finished();
        if finished {
            break;
        }
        if Instant::now() >= deadline {
            timed_out = true;
            let _ = child.kill();
            if status.is_none() {
                status =
                    Some(child.wait().map_err(|error| {
                        AgentError::io("wait for killed Android command", error)
                    })?);
            }
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let (stdout, stdout_truncated) = stdout_reader
        .join()
        .map_err(|_| AgentError::command("stdout reader panicked"))?;
    let (stderr, stderr_truncated) = stderr_reader
        .join()
        .map_err(|_| AgentError::command("stderr reader panicked"))?;
    let status = status.unwrap_or_default();
    let mut stdout = String::from_utf8_lossy(&stdout).into_owned();
    let mut stderr = String::from_utf8_lossy(&stderr).into_owned();
    if stdout_truncated {
        stdout.push_str("\n[stdout truncated]\n");
    }
    if stderr_truncated {
        stderr.push_str("\n[stderr truncated]\n");
    }
    Ok(Output {
        stdout,
        stderr,
        exit_code: status.code(),
        timed_out,
        duration_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
    })
}

fn read_bounded(mut reader: impl Read) -> (Vec<u8>, bool) {
    let mut output = Vec::with_capacity(8192);
    let mut buffer = [0u8; 8192];
    let mut truncated = false;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let remaining = OUTPUT_LIMIT.saturating_sub(output.len());
                output.extend_from_slice(&buffer[..read.min(remaining)]);
                if read > remaining {
                    truncated = true;
                }
            }
        }
    }
    (output, truncated)
}

/// Quote one value for `/system/bin/sh`.
pub fn quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    if value.bytes().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'/' | b'.' | b'_' | b'-' | b':' | b'@' | b'+' | b'=' | b','
            )
    }) {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}
