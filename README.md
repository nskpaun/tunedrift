# Tune Drift

A music player for VioletOS. Browse CC0 recordings from Freesound through Openverse, or bring a direct HTTPS link to an MP3 or WAV file you have permission to download.

## Install

Look for **tunedrift** by **nskpaun** in the Violet App Store on an AArch64 phone. You can also find the [latest release](https://github.com/nskpaun/tunedrift/releases/latest) here.

## Playback and favorites

- Tap a title to play the list in order. Tune Drift advances across pages and repeats the list when it reaches the end. A single track repeats. Pause stops automatic playback until you resume.
- **Up next** shows the song that both automatic playback and **Next** will play. Opening a list that shows the current song follows its order. Browsing a different category without that song keeps your queue. Loading a fresh batch in the playing category starts at the first result if the current song is absent.
- Tap a heart to add or remove a favorite without interrupting playback. Open **Favorites** to play those tracks together. Online favorites still need a connection. Use **Save for offline** to download a copy.
- In **Discover**, tap **Categories** for Mix, Ambient, Beats, AI search, Piano, Jazz, Guitar, Electronic, Classical, Hip hop, Rock, and Cinematic. These are search terms. Results depend on available CC0 recordings.
- The player skips unavailable recordings and stops if an entire list fails. Listening to online tracks uses data, including on repeats.

## Listen offline

1. Open **Discover** to browse recordings or choose **Download from a link**.
2. Select a track and choose **Save for offline**.
3. Open **Library** to play saved audio without a connection.

Tune Drift keeps downloads in its own library. It cannot browse files saved by other apps. Online discovery depends on Openverse and Freesound availability. Direct links must point to audio files. Web pages and streaming service links will not work.

## Permissions

Tune Drift needs network access for discovery and downloads, and audio output for playback. No recordings are bundled with the app.

## Build from source

Use a Violet Agent Rust workspace with the Violet SDK and the offline Symphonia MP3, WAV and PCM dependencies. Copy `Cargo.toml`, `app.txt`, `manifest.txt` and `src/` into `apps/tunedrift/` in that workspace. From the workspace root, run `./build tunedrift`. Install the resulting program through Violet Agent with the permission manifest intact.
