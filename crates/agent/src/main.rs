use std::net::{IpAddr, SocketAddr, TcpListener, UdpSocket};
use std::sync::Arc;

use remote_android_agent::info;
use remote_android_agent::service::serve;
use remote_android_protocol::{BUILTIN_PSK, DEFAULT_MAX_TRANSFER_BYTES, PROTOCOL_VERSION};

const DEFAULT_LISTEN: &str = "0.0.0.0:18022";

struct Config {
    listen: String,
    max_transfer_bytes: u64,
    psk: Vec<u8>,
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments
        .iter()
        .any(|argument| argument == "--version" || argument == "-v")
    {
        println!(
            "remote-android-agent v{} (protocol v{}) {}-linux-android",
            env!("CARGO_PKG_VERSION"),
            PROTOCOL_VERSION,
            std::env::consts::ARCH
        );
        return;
    }
    if arguments
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        println!(
            "usage: remote-android-agent [--listen 0.0.0.0:18022] [--max-transfer-bytes 4294967296] [--psk SECRET] [--self-check] [--version]"
        );
        return;
    }
    let self_check = arguments.iter().any(|argument| argument == "--self-check");
    let config = parse_args_from(arguments).unwrap_or_else(|message| {
        eprintln!("{message}");
        std::process::exit(2);
    });
    info::init_runtime_identity();
    if self_check {
        println!(
            "{}",
            serde_json::to_string_pretty(&info::self_check_info()).unwrap_or_default()
        );
        return;
    }
    let _ = std::fs::create_dir_all("/data/local/tmp");
    let listener = TcpListener::bind(&config.listen).unwrap_or_else(|error| {
        eprintln!("failed to listen on {}: {error}", config.listen);
        std::process::exit(1);
    });
    let local_addr = listener.local_addr().unwrap_or_else(|error| {
        eprintln!("failed to determine listening address: {error}");
        std::process::exit(1);
    });
    print_listening_addresses(local_addr);
    if config.psk == BUILTIN_PSK
        && config
            .listen
            .parse::<SocketAddr>()
            .map(|address| !address.ip().is_loopback())
            .unwrap_or(true)
    {
        eprintln!(
            "WARNING: using the built-in PSK on a non-loopback listener; pass --psk SECRET to both agent and proxy"
        );
    }
    #[cfg(unix)]
    eprintln!(
        "remote-android-agent v{} protocol v{} uid={} transfer_limit={} root={}",
        env!("CARGO_PKG_VERSION"),
        PROTOCOL_VERSION,
        unsafe { libc::geteuid() },
        config.max_transfer_bytes,
        unsafe { libc::geteuid() } == 0
    );
    let psk = Arc::new(config.psk);
    if let Err(error) = serve(listener, config.max_transfer_bytes, psk) {
        eprintln!("agent service failed: {error}");
        std::process::exit(1);
    }
}

fn print_listening_addresses(bind_addr: SocketAddr) {
    eprintln!("remote-android-agent listening on {bind_addr}");
    if bind_addr.ip().is_unspecified()
        && let Some(ip) = discover_local_ip()
    {
        eprintln!(
            "remote-android-agent reachable on {}",
            SocketAddr::new(ip, bind_addr.port())
        );
    }
}

fn discover_local_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let address = socket.local_addr().ok()?;
    let ip = address.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

fn parse_args_from(args: impl IntoIterator<Item = String>) -> Result<Config, String> {
    let mut listen = DEFAULT_LISTEN.to_string();
    let mut max_transfer_bytes = DEFAULT_MAX_TRANSFER_BYTES;
    let mut psk = std::env::var("REMOTE_ANDROID_PSK")
        .ok()
        .map(String::into_bytes)
        .unwrap_or_else(|| BUILTIN_PSK.to_vec());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => {
                listen = args
                    .next()
                    .ok_or_else(|| "--listen requires a value".to_string())?;
            }
            "--max-transfer-bytes" => {
                max_transfer_bytes = parse_u64(
                    &args
                        .next()
                        .ok_or_else(|| "--max-transfer-bytes requires a value".to_string())?,
                    "--max-transfer-bytes",
                )?;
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
            "--self-check" => {}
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
        listen,
        max_transfer_bytes,
        psk,
    })
}

fn parse_u64(value: &str, name: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|_| format!("{name} requires a positive integer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Result<Config, String> {
        parse_args_from(values.iter().map(|value| value.to_string()))
    }

    #[test]
    fn defaults_are_android_friendly() {
        let config = args(&[]).unwrap();
        assert_eq!(config.listen, "0.0.0.0:18022");
        assert_eq!(config.max_transfer_bytes, DEFAULT_MAX_TRANSFER_BYTES);
        assert_eq!(config.psk, BUILTIN_PSK);
    }

    #[test]
    fn explicit_psk_is_used() {
        let config = args(&["--psk", "hello"]).unwrap();
        assert_eq!(config.psk, b"hello");
        assert!(args(&["--psk", ""]).is_err());
    }

    #[test]
    fn zero_transfer_limit_is_rejected() {
        assert!(args(&["--max-transfer-bytes", "0"]).is_err());
    }
}
