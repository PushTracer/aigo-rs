"""Generate a two-second 30 Hz H.264 clip with six binary frame markers."""
import shutil
import subprocess
import sys
from pathlib import Path


def find_ffmpeg():
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        from imageio_ffmpeg import get_ffmpeg_exe
        ffmpeg = get_ffmpeg_exe()
    return ffmpeg


def main(output):
    ffmpeg = find_ffmpeg()
    output.parent.mkdir(parents=True, exist_ok=True)
    frames = bytearray()
    for i in range(60):
        bars = b"".join(bytes([235 if i & (1 << bit) else 16]) * 40 for bit in range(6))
        for y in range(320):
            row = bytes((x + y + i * 5) % 256 for x in range(320))
            frames.extend(row[:40] + bars + row[280:] if 140 <= y < 180 else row)
    subprocess.run([ffmpeg, "-v", "error", "-n", "-f", "rawvideo", "-pix_fmt", "gray",
                    "-s", "320x320", "-r", "30", "-i", "-", "-c:v", "libx264",
                    "-pix_fmt", "yuv420p", "-g", "30", str(output)], input=frames, check=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
