use std::env;
use std::io::{self, BufRead, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use remote_android_protocol::{BUILTIN_PSK, DEFAULT_MAX_TRANSFER_BYTES, PROTOCOL_VERSION};
use remote_android_proxy::client::RemoteClient;
use remote_android_proxy::mcp::{MCP_PROTOCOL_VERSION, handle_message};

struct Config {
    remote: SocketAddrV4,
    timeout: Duration,
    max_transfer_bytes: u64,
    psk: Vec<u8>,
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    if arguments
        .iter()
        .any(|argument| argument == "--version" || argument == "-v")
    {
        println!(
            "remote-android-proxy v{} (MCP {}, protocol v{})",
            env!("CARGO_PKG_VERSION"),
            MCP_PROTOCOL_VERSION,
            PROTOCOL_VERSION
        );
        return;
    }
    if arguments
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        println!(
            "usage: remote-android-proxy [--remote IPv4:PORT] [--timeout-ms 310000] [--max-transfer-bytes 4294967296] [--psk SECRET]\n\
             \n\
             MCP stdio server. Configure it in the MCP client, e.g.:\n\
             {{\"mcpServers\":{{\"remote-android\":{{\"command\":\"remote-android-proxy\",\"args\":[\"--remote\",\"192.168.1.23:18022\"]}}}}}}"
        );
        return;
    }
    let config = parse_args(arguments).unwrap_or_else(|message| {
        eprintln!("{message}");
        std::process::exit(2);
    });
    let mut client = RemoteClient::new(
        config.remote,
        config.timeout,
        config.max_transfer_bytes,
        config.psk,
    );
    eprintln!(
        "remote-android-proxy v{} MCP {} protocol v{} -> {}",
        env!("CARGO_PKG_VERSION"),
        MCP_PROTOCOL_VERSION,
        PROTOCOL_VERSION,
        config.remote
    );
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                eprintln!("stdin read failed: {error}");
                break;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let message: serde_json::Value = match serde_json::from_str(&line) {
            Ok(message) => message,
            Err(error) => {
                let response = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": serde_json::Value::Null,
                    "error": {"code": -32700, "message": format!("parse error: {error}")}
                });
                write_message(&mut stdout, &response);
                continue;
            }
        };
        if let Some(response) = handle_message(message, &mut client) {
            write_message(&mut stdout, &response);
        }
    }
}

fn write_message(stdout: &mut io::Stdout, response: &serde_json::Value) {
    match serde_json::to_string(response) {
        Ok(encoded) => {
            if writeln!(stdout, "{encoded}")
                .and_then(|_| stdout.flush())
                .is_err()
            {
                std::process::exit(0);
            }
        }
        Err(error) => eprintln!("failed to encode MCP response: {error}"),
    }
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Config, String> {
    let mut remote = default_remote();
    let mut timeout = Duration::from_millis(310_000);
    let mut max_transfer_bytes = DEFAULT_MAX_TRANSFER_BYTES;
    let mut psk = env::var("REMOTE_ANDROID_PSK")
        .ok()
        .map(String::into_bytes)
        .unwrap_or_else(|| BUILTIN_PSK.to_vec());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--remote" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--remote requires IPv4:PORT".to_string())?;
                remote = parse_remote(&value)?;
            }
            "--timeout-ms" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--timeout-ms requires a value".to_string())?;
                let millis = value
                    .parse::<u64>()
                    .map_err(|_| "--timeout-ms requires a positive integer".to_string())?;
                if millis == 0 {
                    return Err("--timeout-ms must be greater than zero".to_string());
                }
                timeout = Duration::from_millis(millis);
            }
            "--max-transfer-bytes" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--max-transfer-bytes requires a value".to_string())?;
                max_transfer_bytes = value
                    .parse::<u64>()
                    .map_err(|_| "--max-transfer-bytes requires a positive integer".to_string())?;
            }
            "--psk" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--psk requires a value".to_string())?;
                if value.is_empty() {
                    return Err("PSK must not be empty".to_string());
                }
                psk = value.into_bytes();
            }
            "--version" | "-v" | "--help" | "-h" => {}
            _ => return Err(format!("unknown argument: {arg}")),
        }
    }
    if max_transfer_bytes == 0 {
        return Err("transfer limit must be greater than zero".to_string());
    }
    if psk.is_empty() {
        return Err("PSK must not be empty".to_string());
    }
    Ok(Config {
        remote,
        timeout,
        max_transfer_bytes,
        psk,
    })
}

fn default_remote() -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 1), 18022)
}

fn parse_remote(value: &str) -> Result<SocketAddrV4, String> {
    match value.parse::<SocketAddr>() {
        Ok(SocketAddr::V4(address)) => Ok(address),
        Ok(SocketAddr::V6(_)) => Err("only IPv4 addresses are supported".to_string()),
        Err(_) => Err(format!(
            "invalid remote address {value:?}; expected IPv4:PORT"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_remote_matches_agent_default_port() {
        assert_eq!(default_remote().port(), 18022);
    }

    #[test]
    fn parse_remote_accepts_ipv4() {
        assert_eq!(
            parse_remote("192.168.1.5:18022").unwrap(),
            SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 5), 18022)
        );
        assert!(parse_remote("example.com:18022").is_err());
    }

    #[test]
    fn zero_timeout_is_rejected() {
        assert!(parse_args(["--timeout-ms".to_string(), "0".to_string()]).is_err());
    }
}
