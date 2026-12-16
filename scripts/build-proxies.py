#!/usr/bin/env python3
"""Build the six desktop proxy binaries into Releases/v<version>."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import uuid


ROOT = Path(__file__).resolve().parents[1]
TARGETS = [
    {
        "triple": "x86_64-pc-windows-gnullvm",
        "filename": "remote-android-proxy-x64-win.exe",
        "format": "pe",
        "machine": 0x8664,
    },
    {
        "triple": "aarch64-pc-windows-gnullvm",
        "filename": "remote-android-proxy-arm64-win.exe",
        "format": "pe",
        "machine": 0xAA64,
    },
    {
        "triple": "x86_64-unknown-linux-musl",
        "filename": "remote-android-proxy-x64-linux",
        "format": "elf",
        "machine": 62,
    },
    {
        "triple": "aarch64-unknown-linux-musl",
        "filename": "remote-android-proxy-arm64-linux",
        "format": "elf",
        "machine": 183,
    },
    {
        "triple": "x86_64-apple-darwin",
        "filename": "remote-android-proxy-x64-mac",
        "format": "macho",
        "machine": 0x01000007,
    },
    {
        "triple": "aarch64-apple-darwin",
        "filename": "remote-android-proxy-arm64-mac",
        "format": "macho",
        "machine": 0x0100000C,
    },
]


class BuildError(Exception):
    pass


def run(command):
    print("+ " + " ".join(str(part) for part in command), flush=True)
    try:
        subprocess.run(command, cwd=ROOT, check=True)
    except FileNotFoundError as error:
        raise BuildError(f"command not found: {command[0]}") from error
    except subprocess.CalledProcessError as error:
        raise BuildError(f"command failed with exit code {error.returncode}: {command[0]}") from error


def workspace_info():
    try:
        result = subprocess.run(
            ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
            cwd=ROOT,
            check=True,
            capture_output=True,
            text=True,
            encoding="utf-8",
        )
    except FileNotFoundError as error:
        raise BuildError("cargo is required to build the proxy") from error
    except subprocess.CalledProcessError as error:
        raise BuildError(f"cargo metadata failed: {error.stderr.strip()}") from error

    metadata = json.loads(result.stdout)
    workspace_members = set(metadata["workspace_members"])
    package = next(
        item
        for item in metadata["packages"]
        if item["id"] in workspace_members and item["name"] == "remote-android-proxy"
    )
    return package["version"], Path(metadata["target_directory"])


def verify_binary(path, target):
    data = path.read_bytes()
    if target["format"] == "pe":
        valid = len(data) >= 0x40 and data[:2] == b"MZ"
        if valid:
            header = int.from_bytes(data[0x3C:0x40], "little")
            valid = data[header : header + 4] == b"PE\0\0"
            valid = valid and int.from_bytes(data[header + 4 : header + 6], "little") == target["machine"]
    elif target["format"] == "elf":
        valid = len(data) >= 20 and data[:4] == b"\x7fELF" and data[4] == 2 and data[5] == 1
        valid = valid and int.from_bytes(data[18:20], "little") == target["machine"]
    else:
        valid = len(data) >= 8 and data[:4] == b"\xcf\xfa\xed\xfe"
        valid = valid and int.from_bytes(data[4:8], "little") == target["machine"]

    if not valid:
        raise BuildError(f"binary format or architecture check failed: {path.name}")
    return data


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def publish_directory(staging, output, replace):
    if not output.exists():
        staging.rename(output)
        return
    if not replace:
        raise BuildError(f"output already exists, pass --replace to rebuild it: {output}")

    backup = output.with_name(f".{output.name}.backup-{uuid.uuid4().hex}")
    output.rename(backup)
    try:
        staging.rename(output)
    except OSError:
        backup.rename(output)
        raise
    shutil.rmtree(backup)


def build(output, replace):
    version, target_directory = workspace_info()
    if output is None:
        output = ROOT / "Releases" / f"v{version}"
    elif not output.is_absolute():
        output = ROOT / output
    output = output.absolute()

    if output.is_symlink():
        raise BuildError(f"output must not be a symlink: {output}")
    if output.exists() and not output.is_dir():
        raise BuildError(f"output exists and is not a directory: {output}")
    if output.exists() and not replace:
        raise BuildError(f"output already exists, pass --replace to rebuild it: {output}")

    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".remote-android-proxy-", dir=output.parent) as temp_dir:
        staging = Path(temp_dir) / output.name
        staging.mkdir()

        run(["rustup", "target", "add", *(target["triple"] for target in TARGETS)])
        artifacts = []
        for target in TARGETS:
            triple = target["triple"]
            run(["cargo", "zigbuild", "--locked", "--release", "--target", triple,
                 "-p", "remote-android-proxy"])
            suffix = ".exe" if target["format"] == "pe" else ""
            binary = target_directory / triple / "release" / f"remote-android-proxy{suffix}"
            if not binary.is_file():
                raise BuildError(f"Cargo did not produce the expected binary: {binary}")

            destination = staging / target["filename"]
            shutil.copy2(binary, destination)
            data = verify_binary(destination, target)
            if os.name != "nt":
                destination.chmod(destination.stat().st_mode | 0o111)
            artifacts.append({
                "name": destination.name,
                "target": triple,
                "size": len(data),
                "sha256": sha256(data),
            })
            print(f"Verified {triple} -> {destination.name}", flush=True)

        manifest = {
            "format_version": 1,
            "version": version,
            "created_at": datetime.now(timezone.utc).isoformat(),
            "artifacts": artifacts,
        }
        (staging / "manifest.json").write_text(
            json.dumps(manifest, ensure_ascii=True, indent=2) + "\n", encoding="utf-8"
        )
        sums = [
            (artifact["name"], artifact["sha256"])
            for artifact in artifacts
        ]
        sums.append(("manifest.json", sha256((staging / "manifest.json").read_bytes())))
        (staging / "SHA256SUMS").write_text(
            "".join(f"{digest}  {name}\n" for name, digest in sorted(sums)),
            encoding="ascii",
        )

        publish_directory(staging, output, replace)

    print(f"Release binaries written to {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, help="output directory, defaults to Releases/v<version>")
    parser.add_argument("--replace", action="store_true", help="atomically replace an existing output directory")
    args = parser.parse_args()
    build(args.output, args.replace)


if __name__ == "__main__":
    try:
        main()
    except (BuildError, OSError, ValueError, KeyError, StopIteration) as error:
        print(f"Proxy build failed: {error}", file=sys.stderr)
        sys.exit(1)
