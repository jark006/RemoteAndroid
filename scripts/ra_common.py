"""Locate this host's proxy independently of the caller's working directory."""
import os
import platform
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def release_version_key(directory):
    version = directory.name.removeprefix("v").split("+", 1)[0]
    core, separator, prerelease = version.partition("-")
    numbers = tuple(int(part) for part in core.split("."))
    return numbers, not bool(separator), prerelease


def proxy_path():
    if os.environ.get("PROXY"):
        return os.environ["PROXY"]
    machine = {"amd64": "x86_64", "arm64": "aarch64"}.get(
        platform.machine().lower(), platform.machine().lower()
    )
    release_arch = {"x86_64": "x64", "aarch64": "arm64"}.get(machine, machine)
    windows = os.name == "nt"
    suffix = ".exe" if windows else ""
    system = platform.system().lower()
    release_system = {"windows": "win", "darwin": "mac"}.get(system, system)
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    if not target_dir.is_absolute():
        target_dir = ROOT / target_dir
    candidates = [ROOT / "dist" / f"remote-android-proxy-{system}-{machine}{suffix}"]
    release_dirs = sorted(
        (ROOT / "Releases").glob("v*"), key=release_version_key, reverse=True
    )
    candidates.extend(
        directory / f"remote-android-proxy-{release_arch}-{release_system}{suffix}"
        for directory in release_dirs
    )
    if windows:
        triples = [f"{machine}-pc-windows-msvc", f"{machine}-pc-windows-gnullvm"]
    elif system == "darwin":
        triples = [f"{machine}-apple-darwin"]
    else:
        triples = [f"{machine}-unknown-linux-musl", f"{machine}-unknown-linux-gnu"]
    for profile in ("release", "debug"):
        candidates.append(target_dir / profile / f"remote-android-proxy{suffix}")
        candidates.extend(target_dir / triple / profile / f"remote-android-proxy{suffix}"
                          for triple in triples)
    for candidate in candidates:
        if candidate.is_file():
            return str(candidate)
    raise SystemExit("Proxy not found. Download it from GitHub Releases, run scripts/build-proxies.py, or set PROXY.")
