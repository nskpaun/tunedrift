# Tune Drift

Tune Drift for VioletOS plays public [Swim Club releases](https://audius.co/swimclub). Tune Drift Studio is a separate Apple silicon Mac app for making the songs.

## Create a song

Run `./studio/build.sh` with Xcode installed on macOS 14 or newer. Open `studio/build/Tune Drift Studio.app`. The app expects a local [ACE-Step 1.5](https://github.com/ace-step/ACE-Step-1.5) checkout at `~/ACE-Step-1.5` with its synced Python environment in `.venv`, ffmpeg on PATH, and these checkpoints installed under `checkpoints/`:

- `acestep-v15-xl-turbo`
- `acestep-5Hz-lm-1.7B`
- `Qwen3-Embedding-0.6B`
- `vae`

The instrumental preset follows [RoseOS PR 906](https://github.com/Immortal-Protocols/RoseOS-1/pull/906). Each render starts a fresh process with MLX, thinking enabled, eight diffusion steps, guidance 1.0, fixed seed, 4/4 time and no CPU offload. Close other memory-intensive models before rendering. Try 30 seconds before attempting a long arrangement.

Enter a title and describe the sound, then choose tempo, key, duration and seed. For vocals, select English vocals and add your own lyrics. Click **Generate song**. Each successful render saves an MP3 and a JSON settings file under `~/Music/Tune Drift`. Select a recording to listen or reuse its settings. The model revision and parameters are recorded for reference. Results can vary between machines.

## Publish

Choose **Upload on Audius**. Studio opens the Audius upload page in Chrome (or the default browser if Chrome is unavailable) and selects the MP3 in Finder. Drag it onto the page. Verify the signed-in profile is **@swimclub**, review the title, artwork and permissions, and publish publicly with free streaming enabled. Only publish material you have permission to share. Studio stores no Audius credentials. Share the resulting Audius track link.

## Listen on VioletOS

Open **Discover** or tap **Refresh** after Audius finishes processing and indexing. The catalog uses Audius's public profile endpoint and excludes private, gated and non-streamable results. Tap a song for playback or a heart to save a favorite. Next and autoplay follow the current batch. Use **More releases** to browse further. Audius favorites require a connection. This player supports MP3 streams under 64 MiB.

**Library** retains previous downloads and accepts direct HTTPS MP3 or WAV links you have permission to save. Audius page links are for sharing, not direct downloads. Existing Freesound favorites remain available.

## Build the phone app

Copy `Cargo.toml`, `app.txt`, `manifest.txt` and `src/` into `apps/tunedrift/` in a Violet Agent Rust workspace. Run `./build tunedrift` there, or use Violet Agent's Rust app builder. Install through Violet Agent with the net and audio-out permissions intact. Run `cargo test -p tunedrift` from the workspace with a host Rust compiler. The phone package does not include the Mac app, models, profile artwork or recordings.

## Albums in Studio

Album mode starts with an editable six-track example. Enter the album title, shared sound, key and length, then add one line per song in the form `Title | Arrangement notes | BPM`. You can leave off the tempo or both optional fields. For English vocals, separate each song's lyrics with a line containing just `---`.

**Generate album** saves the track plan to `album.json` and renders up to 30 songs sequentially, with distinct seeds. Reusing a title creates a new folder. Stopping or encountering an error leaves completed tracks intact. Use **Single** to make one song. The Recordings menu switches between albums and Singles. Command-click individual songs or use **Select all** before opening Audius. Finder selects just the MP3s, leaving the adjacent artwork available to add manually.

For an existing local PR 906 project, `python3 studio/import_orchard.py` copies the ten tracks and matching covers from `~/rose-music-songs` into the Glass Orchard album. It verifies the originals against the copies. The music and per-track artwork stay outside Git.

On Violet, tap a recording to open Now Playing. The bars show recent PCM peaks and freeze when paused. Local MP3s can have a matching JPEG with the same filename stem. The Swim Club banner and profile picture are packaged with the player.

To test the queue without loading model weights, run these commands in `studio/` after building the app. The test uses the ACE-Step Python environment and a temporary renderer.

```sh
xcrun swiftc -D STUDIO_TEST -parse-as-library Studio.swift QueueTests.swift -o build/queue-tests
build/queue-tests
```
