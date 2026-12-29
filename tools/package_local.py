"""Assemble and smoke-test a Windows release locally. Python 3.11+, no upload."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
RELEASE = ROOT / "target/runtime/release"
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]["version"]
NAME = f"aigo-rs-v{VERSION}-windows-x64.zip"
FILES = (
    "README.md", "README.en.md", "CHANGELOG.md", "CHANGELOG.en.md",
    "AGENTS.md", "LICENSE-MIT", "LICENSE-APACHE", "protocol.zh-CN.md", "protocol.en.md",
    "docs/AI_DEV_GUIDE.md", "docs/AI_DEV_GUIDE.en.md", "docs/VALIDATION_0.65.md",
    "docs/THEME_SDK.md", "docs/UPDATE_CHECK.md", "docs/ROADMAP.md",
    "assets/icon.png", "assets/live_telemetry_preview.jpg",
    "themes/clean_clock.json", "themes/cyber_telemetry.json", "themes/minimal_ring.json",
    "themes/mirx/aigo_vm_telemetry.mirx", "themes/mirx_telemetry/README.md",
)
PROGRAMS = ("aigo-rs.exe", "aigo-cli.exe")


def check_build(folder):
    env = dict(os.environ, APPDATA=str(folder / "isolated"))
    for program in PROGRAMS:
        output = subprocess.check_output([folder / program, "--version"], cwd=folder,
                                         env=env, timeout=15)
        if output.strip() != f"{Path(program).stem} {VERSION}".encode():
            raise ValueError(f"{program} version mismatch: {output!r}")
    for n, theme in enumerate(("cyber", "minimal", "clock", "themes/mirx/aigo_vm_telemetry.mirx",
                               "themes/clean_clock.json", "themes/cyber_telemetry.json",
                               "themes/minimal_ring.json")):
        dest = folder / f"test-{n}.jpg"
        subprocess.run([folder / PROGRAMS[0], "--sample-preview", "--theme", theme,
                        "--export-preview", dest], cwd=folder, env=env,
                       stdout=subprocess.DEVNULL, check=True, timeout=20)
        data = dest.read_bytes()
        if not (data.startswith(b"\xff\xd8") and data.endswith(b"\xff\xd9")
                and b"\xff\xc0\x00\x11\x08\x01\x40\x01\x40" in data):
            raise ValueError(f"Invalid 320x320 JPEG for {theme}")


def package():
    dist = ROOT / "dist"
    dist.mkdir(exist_ok=True)
    output = dist / NAME
    sums = dist / (NAME + ".sha256")
    if output.exists() or sums.exists():
        raise FileExistsError("Existing release artifacts are protected")
    files = {name: ROOT / name for name in FILES}
    files.update({name: RELEASE / name for name in PROGRAMS})
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        archive = Path(tmp) / NAME
        unpacked = Path(tmp) / "unpacked"
        with zipfile.ZipFile(archive, "x", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for name, source in files.items():
                if not source.resolve().is_relative_to(ROOT) or not source.is_file():
                    raise ValueError(name)
                z.write(source, name)
        with zipfile.ZipFile(archive) as z:
            if z.namelist() != list(files) or z.testzip() is not None:
                raise ValueError("Archive failed integrity checks")
            z.extractall(unpacked)
        for name, source in files.items():
            if source.read_bytes() != (unpacked / name).read_bytes():
                raise ValueError(f"Content mismatch for {name}")
        check_build(unpacked)
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        line = f"{digest}  {NAME}"
        archive.rename(output)
        with sums.open("x", encoding="ascii", newline="\n") as f:
            print(line, file=f)
        print(f"{len(files)} files verified, seven offline previews passed")
        print(line)


if __name__ == "__main__":
    package()
