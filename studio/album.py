"""Resume a local Studio album or package a verified selection of untouched takes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

from render import track_name


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verify(path, job):
    metadata = json.loads(path.with_suffix(".json").read_text())
    if (metadata["seed"] != job["seed"] or metadata["title"] != job["title"]
            or metadata.get("engine", "step") != job.get("engine", "step")):
        raise ValueError(f"Wrong take: {path}")
    checksum = digest(path)
    if metadata.get("sha256", checksum) != checksum:
        raise ValueError(f"Changed since generation: {path}")
    probe = subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "a:0", "-show_entries",
        "stream=channels,codec_name:format=duration", "-of", "json", path,
    ])
    info = json.loads(probe)
    stream = info["streams"][0]
    seconds = float(info["format"]["duration"])
    expected = metadata["actual_duration"] if metadata.get("engine") == "flash" else job["duration"]
    if stream["channels"] != 2 or stream["codec_name"] != "mp3" or abs(seconds - expected) > 0.15:
        raise ValueError(f"Unexpected format or duration: {path}")
    subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-nostdin", "-i", path,
                    "-f", "null", "-"], check=True)
    return checksum


def generate(job, folder):
    root = Path.home() / "ACE-Step-1.5"
    flash = job.get("engine") == "flash"
    python = sys.executable if flash else root / ".venv/bin/python"
    with tempfile.TemporaryDirectory() as scratch:
        source = Path(scratch) / "song.json"
        source.write_text(json.dumps(job))
        subprocess.run([python, Path(__file__).resolve().with_name("render.py"),
                        source, folder.resolve()], cwd=None if flash else root, check=True,
                       env=dict(os.environ, HF_HUB_OFFLINE="1"))


def collect(folder, resume=False, takes=()):
    jobs = json.loads((folder / "album.json").read_text())
    if not jobs:
        raise ValueError("Empty album plan")
    # An alternate can be auditioned in a ZIP without moving files or invalidating ratings.
    choices = {}
    for take in takes:
        metadata = json.loads(take.with_suffix(".json").read_text())
        title = metadata["title"]
        if take.suffix != ".mp3" or title in choices or sum(j["title"] == title for j in jobs) != 1:
            raise ValueError(f"Ambiguous or unmatched take: {take}")
        choices[title] = (take, metadata)
    results = []
    for job in jobs:
        path = folder / (track_name(job) + ".mp3")
        if job["title"] in choices:
            path, job = choices[job["title"]]
        elif not path.exists() and resume:
            if path.with_suffix(".json").exists():
                raise ValueError(f"Settings without audio: {path}")
            generate(job, folder)
        checksum = verify(path, job)
        if job.get("engine") == "flash":
            metadata = json.loads(path.with_suffix(".json").read_text())
            job = dict(job, actual_duration=metadata["actual_duration"])
        print(path.name, checksum)
        results.append((path, checksum, job))
    return results


def pack(folder, tracks, target):
    listing, cues = [], []
    # Exclusive creation leaves any existing export or source file alone.
    with target.open("xb") as output:
        try:
            with zipfile.ZipFile(output, "w", zipfile.ZIP_STORED) as archive:
                for path, checksum, job in tracks:
                    title = job["title"]
                    if "/" in title or "\\" in title or not title.strip():
                        raise ValueError(f"Invalid track name: {title}")
                    name = title + ".mp3"
                    if name in archive.namelist():
                        raise ValueError(f"Duplicate title: {title}")
                    archive.write(path, name)
                    minutes, seconds = divmod(round(job.get("actual_duration", job["duration"])), 60)
                    listing.append(f"{title}    {minutes}:{seconds:02}")
                    if job.get("lyrics"):
                        cues.append(title + "\n\n" + job["lyrics"].strip())
                archive.writestr("Tracklist.txt", "\n".join(listing) + "\n")
                if cues:
                    archive.writestr("Vocal Cues.txt", "\n\n\n".join(cues) + "\n")
                if (folder / "cover.jpg").is_file():
                    archive.write(folder / "cover.jpg", "cover.jpg")
            output.flush()
            with zipfile.ZipFile(target) as archive:
                if archive.testzip() is not None:
                    raise ValueError("ZIP integrity check failed")
                for path, checksum, job in tracks:
                    data = archive.read(job["title"] + ".mp3")
                    if hashlib.sha256(data).hexdigest() != checksum or digest(path) != checksum:
                        raise ValueError(f"Changed during export: {path}")
        except BaseException:
            target.unlink()
            raise


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--resume", action="store_true", help="Render missing plan entries")
    parser.add_argument("--pack", type=Path, help="Create a new ZIP with separate art and text")
    parser.add_argument("--take", type=Path, action="append", default=[],
                        help="Select an alternate MP3 by its sidecar title without moving it")
    args = parser.parse_args()
    selected = collect(args.folder, args.resume, args.take)
    if args.pack:
        pack(args.folder, selected, args.pack)
