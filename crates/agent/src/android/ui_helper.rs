//! Persistent UiAutomation sidecar.
//!
//! The sidecar is a tiny Java program (compiled to dex and embedded in the
//! agent binary) launched with `app_process`.  It connects a `UiAutomation`
//! directly, which gives us a fast accessibility hierarchy, touch/key
//! injection and Unicode text input without the 2-20 s startup cost of the
//! legacy `uiautomator` command.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;

use crate::error::{AgentError, AgentResult};

use super::exec::run;
use super::{SYSTEM_PATH, TMP_DIR};

const PORT: u16 = 18023;
const JAR_PATH: &str = "/data/local/tmp/remote-android-ui.jar";
const LOG_PATH: &str = "/data/local/tmp/remote-android-ui.log";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(400);
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const START_TIMEOUT: Duration = Duration::from_secs(6);

const JAR: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/ra-ui.jar"
));

static TOKEN: OnceLock<String> = OnceLock::new();
static START_LOCK: Mutex<()> = Mutex::new(());

fn token() -> &'static str {
    TOKEN.get_or_init(|| {
        let mut bytes = [0u8; 16];
        let _ = getrandom::fill(&mut bytes);
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    })
}

fn base64_encode(value: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(value.as_bytes())
}

fn connect() -> std::io::Result<TcpStream> {
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT);
    let stream = TcpStream::connect_timeout(&address.into(), CONNECT_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

fn command_on(mut stream: TcpStream, command: &str) -> AgentResult<String> {
    stream
        .write_all(format!("AUTH {}\n", token()).as_bytes())
        .map_err(|error| AgentError::io("write UI helper auth", error))?;
    let mut line = String::new();
    read_line(&mut stream, &mut line)?;
    if line.trim() != "OK authenticated" {
        return Err(AgentError::command(format!(
            "UI helper rejected authentication: {}",
            line.trim()
        )));
    }
    stream
        .write_all(format!("{command}\n").as_bytes())
        .map_err(|error| AgentError::io("write UI helper command", error))?;
    let mut response = String::new();
    read_line(&mut stream, &mut response)?;
    let response = response.trim().to_string();
    if let Some(error) = response.strip_prefix("ERR ") {
        return Err(AgentError::command(format!("UI helper: {error}")));
    }
    if response.is_empty() {
        return Err(AgentError::command("UI helper returned an empty response"));
    }
    Ok(response)
}

fn read_line(stream: &mut TcpStream, output: &mut String) -> AgentResult<()> {
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => {
                return Err(AgentError::command(
                    "UI helper closed the connection unexpectedly",
                ));
            }
            Ok(_) => {
                if byte[0] == b'\n' {
                    return Ok(());
                }
                output.push(byte[0] as char);
                if output.len() > 1024 * 1024 {
                    return Err(AgentError::command("UI helper response too large"));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(AgentError::io("read UI helper response", error)),
        }
    }
}

fn try_ping() -> bool {
    match connect() {
        Ok(stream) => command_on(stream, "ping").is_ok(),
        Err(_) => false,
    }
}

fn send(command: &str) -> AgentResult<String> {
    ensure_started()?;
    let stream = connect().map_err(|error| AgentError::io("connect UI helper", error))?;
    match command_on(stream, command) {
        Ok(response) => Ok(response),
        Err(first_error) => {
            // The sidecar may have died between the health check and the
            // command.  Restart it once and retry.
            if try_ping() {
                return Err(first_error);
            }
            restart()?;
            let stream = connect().map_err(|error| AgentError::io("connect UI helper", error))?;
            command_on(stream, command)
        }
    }
}

fn restart() -> AgentResult<()> {
    let _guard = START_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if try_ping() {
        return Ok(());
    }
    kill_stale();
    write_jar()?;
    spawn_helper()
}

pub fn ensure_started() -> AgentResult<()> {
    if try_ping() {
        return Ok(());
    }
    restart()
}

fn kill_stale() {
    // Match the Java main class rather than a jar name: older builds used
    // /data/local/tmp/ra-ui.jar and both names can be present on the device.
    // `pgrep` excludes itself, and the agent's own command line does not
    // contain the class name, so this cannot kill the agent.
    let output = run(
        "/system/bin/pgrep",
        &["-f", "com.remoteandroid.UiServer"],
        Duration::from_secs(3),
    );
    if let Ok(output) = output {
        for pid in output.stdout.split_whitespace() {
            if pid.bytes().all(|byte| byte.is_ascii_digit()) {
                let _ = run("/system/bin/kill", &["-9", pid], Duration::from_secs(3));
            }
        }
    }
    // Give the accessibility manager a moment to release the UiAutomation
    // service owned by the old process, and wait until the port is free.
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT).into();
    for _ in 0..40 {
        if TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn write_jar() -> AgentResult<()> {
    if let Ok(existing) = std::fs::read(JAR_PATH)
        && existing == JAR
    {
        return Ok(());
    }
    let temporary = format!("{JAR_PATH}.tmp");
    std::fs::write(&temporary, JAR)
        .map_err(|error| AgentError::io(format!("write {temporary}"), error))?;
    std::fs::rename(&temporary, JAR_PATH)
        .map_err(|error| AgentError::io(format!("install {JAR_PATH}"), error))?;
    Ok(())
}

fn spawn_helper() -> AgentResult<()> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(LOG_PATH)
        .map_err(|error| AgentError::io(format!("open {LOG_PATH}"), error))?;
    let log_err = log
        .try_clone()
        .map_err(|error| AgentError::io("clone UI helper log handle", error))?;
    let mut child = Command::new("/system/bin/app_process")
        .arg(format!("-Djava.class.path={JAR_PATH}"))
        .arg("/system/bin")
        .arg("com.remoteandroid.UiServer")
        .arg(token())
        .env("ANDROID_ROOT", "/system")
        .env("ANDROID_DATA", "/data")
        .env("PATH", SYSTEM_PATH)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .spawn()
        .map_err(|error| AgentError::io("spawn UI helper", error))?;
    let started = Instant::now();
    loop {
        if try_ping() {
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            let detail = log_tail();
            return Err(AgentError::command(format!(
                "UI helper exited during startup ({status}): {detail}"
            )));
        }
        if started.elapsed() >= START_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AgentError::command(format!(
                "UI helper did not become ready within {} ms: {}",
                START_TIMEOUT.as_millis(),
                log_tail()
            )));
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}

fn log_tail() -> String {
    std::fs::read(LOG_PATH)
        .map(|bytes| {
            let text = String::from_utf8_lossy(&bytes);
            let start = text
                .char_indices()
                .rev()
                .nth(2048)
                .map(|(index, _)| index)
                .unwrap_or(0);
            text[start..].trim().to_string()
        })
        .unwrap_or_default()
}

pub fn dump_xml() -> AgentResult<String> {
    let temp = tempfile::Builder::new()
        .prefix("remote-android-uidump-")
        .suffix(".xml")
        .tempfile_in(TMP_DIR)
        .map_err(|error| AgentError::io("create UI dump temporary file", error))?;
    let path = temp.path().to_string_lossy().to_string();
    send(&format!("dump {}", base64_encode(&path)))?;
    std::fs::read_to_string(temp.path())
        .map_err(|error| AgentError::io("read UI helper dump", error))
}

pub fn click(x: i32, y: i32) -> AgentResult<()> {
    send(&format!("click {x} {y}"))?;
    Ok(())
}

pub fn long_press(x: i32, y: i32, duration_ms: u64) -> AgentResult<()> {
    send(&format!("longpress {x} {y} {duration_ms}"))?;
    Ok(())
}

pub fn swipe(x1: i32, y1: i32, x2: i32, y2: i32, duration_ms: u64) -> AgentResult<()> {
    send(&format!("swipe {x1} {y1} {x2} {y2} {duration_ms}"))?;
    Ok(())
}

pub fn key(code: i32) -> AgentResult<()> {
    send(&format!("key {code}"))?;
    Ok(())
}

pub fn set_text(text: &str, rid: &str, exact: &str) -> AgentResult<()> {
    let response = send(&format!(
        "settext {} {} {}",
        base64_encode(text),
        base64_encode(rid),
        base64_encode(exact)
    ))?;
    if response == "OK" || response.starts_with("OK ") {
        Ok(())
    } else {
        Err(AgentError::command(format!(
            "UI helper settext failed: {response}"
        )))
    }
}

pub fn available() -> bool {
    try_ping()
}

pub fn log_path() -> &'static str {
    LOG_PATH
}
