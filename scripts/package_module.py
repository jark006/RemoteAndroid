#!/usr/bin/env python3
"""Package an Android arm64 agent for the Magisk and KernelSU managers."""

import argparse
import hashlib
from pathlib import Path
import re
import stat
import struct
import tempfile
import tomllib
import zipfile


ROOT = Path(__file__).resolve().parent.parent
MODULE_FILES = (
    ("META-INF/com/google/android/update-binary", 0o755),
    ("META-INF/com/google/android/updater-script", 0o644),
    ("module.prop", 0o644),
    ("customize.sh", 0o644),
    ("service.sh", 0o755),
    ("skip_mount", 0o644),
)


def android_min_api(agent: bytes) -> int:
    # ELF64 little-endian, ET_DYN (PIE), EM_AARCH64.
    if (
        len(agent) < 64
        or agent[:7] != b"\x7fELF\x02\x01\x01"
        or struct.unpack_from("<HH", agent, 16) != (3, 183)
    ):
        raise ValueError("agent must be an Android arm64 ELF executable")

    headers_offset = struct.unpack_from("<Q", agent, 32)[0]
    header_size, header_count = struct.unpack_from("<HH", agent, 54)
    if header_size != 56 or headers_offset + header_size * header_count > len(agent):
        raise ValueError("agent has an invalid ELF program header table")

    interpreter = None
    min_api = None
    for index in range(header_count):
        offset = headers_offset + index * header_size
        segment_type, _, start, _, _, size = struct.unpack_from("<IIQQQQ", agent, offset)
        if segment_type == 3:  # PT_INTERP
            interpreter = agent[start : start + size]
        if segment_type == 4:  # PT_NOTE
            end = min(start + size, len(agent))
            while start + 12 <= end:
                name_size, desc_size, note_type = struct.unpack_from("<III", agent, start)
                name_start = start + 12
                desc_start = name_start + ((name_size + 3) & ~3)
                if desc_start + desc_size > end:
                    break
                if note_type == 1 and name_size == 8 and desc_size >= 4:
                    if agent[name_start : name_start + name_size] == b"Android\0":
                        min_api = struct.unpack_from("<I", agent, desc_start)[0]
                start = desc_start + ((desc_size + 3) & ~3)

    if interpreter != b"/system/bin/linker64\0" or min_api is None or min_api < 28:
        raise ValueError("agent must use the Android arm64 linker and include an NDK API >= 28")
    return min_api


def write_zip_entry(archive: zipfile.ZipFile, name: str, mode: int, content: bytes) -> None:
    # Use fixed ZIP timestamps and Unix permissions on every build host.
    entry = zipfile.ZipInfo(name)
    entry.create_system = 3
    entry.external_attr = (stat.S_IFREG | mode) << 16
    archive.writestr(entry, content, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)


def package(agent_path: Path, output_dir: Path) -> None:
    agent = agent_path.read_bytes()
    min_api = android_min_api(agent)
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    version = manifest["workspace"]["package"]["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:[-+][A-Za-z0-9.+-]+)?", version):
        raise ValueError(f"invalid workspace version {version!r}")

    output_dir.mkdir(parents=True, exist_ok=True)
    output = output_dir / f"remote-android-module-v{version}.zip"
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=output_dir, suffix=".part", delete=False) as stream:
            temporary = Path(stream.name)
            with zipfile.ZipFile(stream, "w") as archive:
                for name, mode in MODULE_FILES:
                    text = (ROOT / "module" / name).read_text(encoding="utf-8")
                    text = text.replace("@VERSION@", version).replace("@MIN_API@", str(min_api))
                    write_zip_entry(archive, name, mode, text.encode("utf-8"))
                write_zip_entry(archive, "remote-android-agent", 0o755, agent)
                license_text = (ROOT / "LICENSE").read_text(encoding="utf-8")
                write_zip_entry(archive, "LICENSE", 0o644, license_text.encode("utf-8"))
            stream.seek(0)
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        temporary.replace(output)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)

    print(f"Built {output} (Android arm64, API {min_api}+)")
    print(f"SHA-256: {digest}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", type=Path, default=ROOT / "dist/remote-android-agent-arm64")
    parser.add_argument("--output-dir", type=Path, default=ROOT / "dist")
    args = parser.parse_args()

    try:
        package(args.agent, args.output_dir)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Unable to package {args.agent}: {error}\n")


if __name__ == "__main__":
    main()
