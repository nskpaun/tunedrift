"""Import the existing PR 906 sessions from the owner's local music library."""
import hashlib
import json
from pathlib import Path
import shutil

source = Path.home() / "rose-music-songs"
album = Path.home() / "Music/Tune Drift/Glass Orchard"
record = json.loads((source / "generation.json").read_text())
album.mkdir(parents=True, exist_ok=True)
for number in range(1, 11):
    track = record["tracks"][str(number)]
    stem = f'{number:02d} {track["title"]}'
    for original in [source / track["file"], source / "covers" / f"{number:02d}.jpg"]:
        destination = album / (stem + original.suffix)
        if not destination.exists():
            shutil.copy2(original, destination)
        assert hashlib.sha256(original.read_bytes()).digest() == hashlib.sha256(destination.read_bytes()).digest()
    settings = dict(track, album=album.name, number=number, prompt=track["caption"], lyrics="",
                    duration=track["duration_s"], file=stem + ".mp3",
                    model=record["model"], lm=record["lm"], acestep_commit=record["acestep_commit"])
    sidecar = album / (stem + ".json")
    if not sidecar.exists():
        sidecar.write_text(json.dumps(settings, indent=2))
    print(stem)
