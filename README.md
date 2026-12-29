# Tune Drift

Tune Drift for VioletOS plays public [Swim Club releases](https://audius.co/swimclub). Tune Drift Studio is a separate Apple silicon Mac app for making the songs.

## Create a song

Run `./studio/build.sh` with Xcode installed on macOS 14 or newer. Open `studio/build/Tune Drift Studio.app`. New projects default to [ACE Music V1 Flash](https://acemusic.ai). Install the [Apple silicon CLI](https://github.com/ACE-Music/ACE-Music-V1-Flash/releases/tag/v0.4.3) at `~/.local/bin/acemusic` and install uv and ffmpeg. Prepare the runtime and weights once:

```sh
~/.local/bin/acemusic setup --model flash
~/.local/bin/acemusic download --model flash
```

Studio starts an isolated, local MLX service for each take and releases it afterwards. Startup includes model warmup. The Flash plan uses your arrangement, tempo, key, 4/4 time, target duration and vocal language. Studio requests an MP3 directly from the CLI with the optional hiss filter disabled. It saves the exact returned file and records the Flash plan and actual length in the settings file. See the [model license](https://huggingface.co/ACE-Music/ACE-Music-V1-Flash/blob/main/LICENSE) before distributing an integration.

Choose **ACE-Step 1.5 XL Turbo** in the Engine menu to use the original renderer. Old settings and saved album plans without an engine field still use ACE-Step. That option expects a local [ACE-Step 1.5](https://github.com/ace-step/ACE-Step-1.5) checkout at `~/ACE-Step-1.5` with its synced Python environment in `.venv`, ffmpeg on PATH, and these checkpoints installed under `checkpoints/`:

- `acestep-v15-xl-turbo`
- `acestep-5Hz-lm-1.7B`
- `Qwen3-Embedding-0.6B`
- `vae`

The ACE-Step preset follows [RoseOS PR 906](https://github.com/Immortal-Protocols/RoseOS-1/pull/906). Each render starts a fresh process with MLX, thinking enabled, eight diffusion steps, guidance 1.0, fixed seed, 4/4 time and no CPU offload. Close other memory-intensive models before rendering. Try 30 seconds before attempting a long arrangement.

Enter a title and describe the sound, then choose tempo, key, duration and seed. For vocals, select English or Spanish vocals and add your own lyrics. Click **Generate song**. Each successful render saves an MP3 and a JSON settings file under `~/Music/Tune Drift`. Select a recording to listen or reuse its settings. The engine and parameters are recorded for reference. Results can vary between machines.

## Publish

Choose **Upload on Audius**. Studio opens the Audius upload page in Chrome (or the default browser if Chrome is unavailable) and selects the MP3 in Finder. Drag it onto the page. Verify the signed-in profile is **@swimclub**, review the title, artwork and permissions, and publish publicly with free streaming enabled. Only publish material you have permission to share. Studio stores no Audius credentials. Share the resulting Audius track link.

## Listen on VioletOS

Tune Drift opens on the Poolside **Discover** screen. Allow network access to see Swim Club’s public releases on Audius. Tap the refresh arrow for new releases or the list icon to switch between release order and A–Z. Scroll for older tracks. Each tab remembers its position. Search filters the current list by title, artist or known album. Poolside includes artwork for the first 19 releases and uses the artist portrait for new singles.

Tap a track to play it or a heart to save a favorite. The mini player stays pinned above the tabs. Tap it for the cover and live waveform. Swipe left on the player to skip. Playback continues through the loaded list and loops. Audius favorites require a connection. The catalog excludes private, gated and non-streamable tracks.

In **Library**, tap **+** for direct HTTPS MP3 or WAV links you have permission to save. Audius page links are for sharing. Existing downloads and Freesound favorites remain available.

## Build the phone app

Copy `Cargo.toml`, `app.txt`, `manifest.txt` and `src/` into `apps/tunedrift/` in a Violet Agent Rust workspace. Run `./build tunedrift` there, or use Violet Agent's Rust app builder. Install through Violet Agent with the net and audio-out permissions intact. Run `cargo test -p tunedrift` from the workspace with a host Rust compiler. The phone package includes artist artwork and cover thumbnails. The Mac app, models and recordings stay separate.

## Albums in Studio

Album mode starts with an editable six-track example. Enter the album title, shared sound, key, base tempo and base length. **Vary tempo and length** is on by default. Studio plans faster and slower songs of different lengths. **Track times** previews the plan before rendering. The same seed and settings reproduce the same timing.

Use one line per song. Only the title is required. The full format is `Title | Arrangement notes | BPM | m:ss | Key | Language`.

```text
Rattle | Short punk opener | 170 | 1:43 | E minor
Static | Blues shuffle
Porch Light | Slow build | 78 | 3:40 | G major
Curtain Call | Full band ending | | 245
```

Specified fields override the variation. Lengths accept seconds or minutes and seconds, from 30 to 300 seconds. Tempos range from 40 to 220 BPM. Disable variation for tracks to inherit the base values. Timing and tempo are model targets. Use `cover.jpg` in the album folder for a shared cover.
For vocals, separate each song's lyrics with a line containing just `---`.

**Generate album** saves the track plan to `album.json` and renders up to 30 songs sequentially, with distinct seeds. Reusing a title creates a new folder. Stopping or encountering an error leaves completed tracks intact. Use **Single** to make one song. The Recordings menu switches between albums and Singles. Command-click individual songs or use **Select all** before opening Audius. Finder selects just the MP3s, leaving the adjacent artwork available to add manually.

For an existing local PR 906 project, `python3 studio/import_orchard.py` copies the ten tracks and matching covers from `~/rose-music-songs` into the Glass Orchard album. It verifies the originals against the copies. The music and per-track artwork stay outside Git.

On Violet, tap a recording to open Now Playing. The bars show recent PCM peaks and freeze when paused. Local MP3s can have a matching JPEG with the same filename stem. The Swim Club banner and profile picture are packaged with the player.

To test the queue without loading model weights, run these commands in `studio/` after building the app. The test uses the system Python and a temporary renderer.

```sh
xcrun swiftc -D STUDIO_TEST -parse-as-library Studio.swift QueueTests.swift -o build/queue-tests
build/queue-tests
```

Tune Drift uses one available Violet custom icon slot for its record and wave on first launch. It leaves existing custom icons alone and respects later changes made in Pixels.

## Keeping original takes

The optional sixth tracklist field accepts `en` or `es` to override the project vocal language. Old vocal jobs default to English. In ACE-Step mode, Studio requests 320 kbps MP3 directly from ACE-Step with caption rewriting and language inference disabled. Each new sidecar records a SHA-256 digest of the generated audio. Scrub the preview timeline or use **Good** and **Bad** to rate just the previewed file. Click the same button to clear it. Ratings stay in local preferences and follow the file path.

Run these commands from the repository root with ffmpeg and ffprobe on PATH. Replace the example paths with your own.

```sh
album="$HOME/Music/Tune Drift/Example"
python3 studio/album.py "$album"
python3 studio/album.py "$album" --resume
python3 studio/album.py "$album" --pack "$album/Export.zip"
"$HOME/ACE-Step-1.5/.venv/bin/python" studio/inspect_takes.py "$album"/*.mp3
(cd studio && python3 -m unittest test_album test_flash)
```

The default check reads the Studio album plan and verifies each recording against its sidecar, duration and decoder. For older recordings without stored hashes, verification starts with the current file. Use `--resume` after stopping the Studio queue to generate only missing entries. Use `--take "/path/to/alternate.mp3"` once per alternate to override the matching title for the current check or export. ZIP export requires a new filename. It checks the audio bytes and keeps the tracklist, vocal cues and optional cover separate.

The read-only inspector uses NumPy and ffmpeg. It estimates tempo, compares non-overlapping passages, and reports overall and high-frequency levels near the end. Use those estimates to guide listening. They cannot determine whether a performance is compelling or comfortable.
