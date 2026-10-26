"""Locate this host's proxy independently of the caller's working directory."""
import os
import platform
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def proxy_path():
    if os.environ.get("PROXY"):
        return os.environ["PROXY"]
    arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(
        platform.machine().lower(), platform.machine().lower()
    )
    windows = os.name == "nt"
    suffix = ".exe" if windows else ""
    system = platform.system().lower()
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    if not target_dir.is_absolute():
        target_dir = ROOT / target_dir
    candidates = [ROOT / "dist" / f"remote-android-proxy-{system}-{arch}{suffix}"]
    triples = ([f"{arch}-pc-windows-msvc", f"{arch}-pc-windows-gnullvm"] if windows
               else [f"{arch}-unknown-linux-musl", f"{arch}-unknown-linux-gnu"])
    for profile in ("release", "debug"):
        candidates.append(target_dir / profile / f"remote-android-proxy{suffix}")
        candidates.extend(target_dir / triple / profile / f"remote-android-proxy{suffix}"
                          for triple in triples)
    for candidate in candidates:
        if candidate.is_file():
            return str(candidate)
    raise SystemExit("Proxy not found. Run ./buildAll.ps1 (Windows) or scripts/build.sh (Linux), or set PROXY.")
