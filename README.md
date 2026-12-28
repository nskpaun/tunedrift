# Tune Drift

A music player for VioletOS. Browse CC0 recordings from Freesound through Openverse, or bring a direct HTTPS link to an MP3 or WAV file you have permission to download.

## Install

Look for **tunedrift** by **nskpaun** in the Violet App Store on an AArch64 phone. You can also find the [latest release](https://github.com/nskpaun/tunedrift/releases/latest) here.

## Listen offline

1. Open **Discover** to browse recordings or choose **Download from a link**.
2. Select a track and choose **Save for offline**.
3. Open **Library** to play saved audio without a connection.

Tune Drift keeps downloads in its own library. It cannot browse files saved by other apps. Online discovery depends on Openverse and Freesound availability. Direct links must point to audio files. Web pages and streaming service links will not work.

## Permissions

Tune Drift needs network access for discovery and downloads, and audio output for playback. No recordings are bundled with the app.

## Build from source

Use a Violet Agent Rust workspace with the Violet SDK and the offline Symphonia MP3, WAV and PCM dependencies. Copy `Cargo.toml`, `app.txt`, `manifest.txt` and `src/` into `apps/tunedrift/` in that workspace. From the workspace root, run `./build tunedrift`. Install the resulting program through Violet Agent with the permission manifest intact.
