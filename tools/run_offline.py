"""Run deterministic media checks and a timed Windows MF + mock HID soak offline."""
import argparse
import csv
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

import video_fixture

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "target/runtime"
EXAMPLES = BUILD / "release/examples"


def check_soak(log, duration):
    with log.open(encoding="utf-8") as f:
        rows = list(csv.DictReader(f))
    if not rows or int(rows[-1]["second"]) != duration:
        raise ValueError("Incomplete soak")
    prev = -1
    for row in rows:
        submitted, sent, dropped, outstanding = (
            int(row[k]) for k in ("submitted", "sent", "dropped", "outstanding"))
        if (int(row["second"]) <= prev or dropped or outstanding > 2
                or submitted != sent + outstanding or float(row["private_mib"]) <= 0):
            raise ValueError(f"Transport or resource sampling failed: {row}")
        prev = int(row["second"])
    if outstanding or sent < 0.99 * 30 * duration:
        raise ValueError(f"Missed throughput or unfinished frames: {rows[-1]}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seconds", type=int, default=10, help="per video frame rate")
    parser.add_argument("--soak", type=int, default=120, help="mixed playback seconds")
    args = parser.parse_args()
    if not (2 <= args.seconds <= 3600 and 20 <= args.soak <= 86400):
        parser.error("--seconds 2..3600, --soak 20..86400")
    BUILD.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="offline-", dir=BUILD))
    print(f"Reports: {out.relative_to(ROOT)}", flush=True)
    env = dict(os.environ, APPDATA=str(out / "profile"), CARGO_NET_OFFLINE="true")
    subprocess.run(["powershell", "-ExecutionPolicy", "Bypass", "-File", "./build.ps1",
                    "build", "--locked", "--release", "-p", "aigo-rs", "--examples",
                    "--target-dir", BUILD], env=env, cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory(dir=out) as scratch:
        tmp = Path(scratch)
        video = tmp / "markers.mp4"
        ffmpeg = Path(video_fixture.find_ffmpeg()).resolve(strict=True)
        video_fixture.main(video)
        # Bundled imageio executables can have a version in their filename.
        if ffmpeg.name.lower() != "ffmpeg.exe":
            ffmpeg = Path(shutil.copyfile(ffmpeg, tmp / "ffmpeg.exe"))
        env["PATH"] = str(ffmpeg.parent) + os.pathsep + env["PATH"]

        def probe(name, report, timeout, *params):
            with (out / report).open("x", encoding="utf-8") as stream:
                subprocess.run([EXAMPLES / (name + ".exe"), video, *map(str, params)],
                               env=env, cwd=ROOT, stdout=stream, timeout=timeout, check=True)
            print((out / report).read_text("utf-8"), flush=True)

        probe("media_checks", "media.log", 90, tmp / "large.gif")
        probe("scene_probe", "scene.log", 40)
        probe("video_probe", "video.log", args.seconds * 5 + 60, args.seconds)
        probe("media_soak", "soak.csv", args.soak + 60, args.soak)
        check_soak(out / "soak.csv", args.soak)


if __name__ == "__main__":
    main()
