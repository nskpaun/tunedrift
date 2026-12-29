use super::catalog::{self, Source, Track, AGENT};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_MP3};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const MAX_BYTES: u64 = 18 << 20;
const RATE: u64 = 48_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State { Loading, Playing, Paused, Ended, Failed }

enum Update { Ready, Done(bool) }

#[derive(Default)]
struct Control {
    stop: AtomicBool,
    pause: AtomicBool,
    frames: AtomicU64,
    peaks: Mutex<std::collections::VecDeque<u16>>,
}

pub struct Playback {
    control: Arc<Control>,
    updates: mpsc::Receiver<Update>,
    pub state: State,
}

impl Playback {
    pub fn start(track: Track) -> Self {
        let control = Arc::new(Control::default());
        let worker = Arc::clone(&control);
        let (send, updates) = mpsc::channel();
        thread::spawn(move || {
            let result = play(&track.source, &worker, &send);
            if !worker.stop.load(Relaxed) {
                if let Err(error) = &result {
                    eprintln!("tunedrift: playback: {error}");
                }
                let _ = send.send(Update::Done(result.is_ok()));
            }
        });
        Self { control, updates, state: State::Loading }
    }

    pub fn update(&mut self) -> bool {
        let previous = self.state;
        for update in self.updates.try_iter() {
            self.state = match update {
                Update::Ready => State::Playing,
                Update::Done(true) => State::Ended,
                Update::Done(false) => State::Failed,
            };
        }
        self.state != previous
    }

    pub fn toggle(&mut self) {
        match self.state {
            State::Playing => {
                self.control.pause.store(true, Relaxed);
                self.state = State::Paused;
            }
            State::Paused => {
                self.control.pause.store(false, Relaxed);
                self.state = State::Playing;
            }
            _ => {}
        }
    }

    pub fn peaks(&self) -> [u16; 39] {
        let mut values = [0; 39];
        let history = self.control.peaks.lock().unwrap();
        let offset = values.len() - history.len();
        for (i, &peak) in history.iter().enumerate() { values[offset + i] = peak; }
        values
    }

    pub fn elapsed(&self) -> u64 {
        self.control.frames.load(Relaxed) * 1000 / RATE
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.control.stop.store(true, Relaxed);
    }
}

struct LimitedStream {
    reader: Mutex<Box<dyn Read + Send>>,
    remaining: u64,
    length: Option<u64>,
}

impl Read for LimitedStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 { return Err(io::Error::other("audio limit reached")); }
        let limit = buffer.len().min(self.remaining as usize);
        let count = self.reader.get_mut().map_err(|_| io::Error::other("audio reader unavailable"))?
            .read(&mut buffer[..limit])?;
        self.remaining -= count as u64;
        Ok(count)
    }
}

impl Seek for LimitedStream {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "live stream"))
    }
}

impl MediaSource for LimitedStream {
    fn is_seekable(&self) -> bool { false }
    fn byte_len(&self) -> Option<u64> { self.length }
}

struct Recording {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    id: u32,
    extension: &'static str,
}

impl Recording {
    fn open(source: Box<dyn MediaSource>, extension: Option<&str>) -> Result<Self, Error> {
        let input = MediaSourceStream::new(source, Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = extension {
            hint.with_extension(extension);
        }
        let format = symphonia::default::get_probe().format(
            &hint, input, &FormatOptions::default(), &MetadataOptions::default(),
        )?.format;
        let track = format.default_track().ok_or_else(|| io::Error::other("no audio track"))?;
        let id = track.id;
        let extension = if track.codec_params.codec == CODEC_TYPE_MP3 { "mp3" } else { "wav" };
        let decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
        Ok(Self { format, decoder, id, extension })
    }
}

pub fn validate_download(path: &Path) -> Result<&'static str, Error> {
    let mut recording = Recording::open(Box::new(File::open(path)?), None)?;
    for _ in 0..64 {
        let packet = recording.format.next_packet()?;
        if packet.track_id() == recording.id
            && recording.decoder.decode(&packet).is_ok_and(|buffer| buffer.frames() > 0)
        {
            return Ok(recording.extension);
        }
    }
    Err(io::Error::other("no playable audio").into())
}

fn play(source: &Source, control: &Control, send: &mpsc::Sender<Update>) -> Result<(), Error> {
    let Recording { mut format, mut decoder, id, .. } = match source {
        Source::Local(path) => Recording::open(Box::new(File::open(path)?), path.extension().and_then(|ext| ext.to_str()))?,
        Source::Freesound { .. } | Source::Audius { .. } => {
            let url = match source {
                Source::Audius { id } if catalog::valid_id(id) => catalog::stream_url(id),
                Source::Freesound { url, .. } => url.clone(),
                _ => return Err(io::Error::other("invalid source").into()),
            };
            catalog::allow_network().map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "internet permission"))?;
            if control.stop.load(Relaxed) { return Ok(()); }
            let (status, length, reader) = violet::http::get_stream_follow(&url, &[("User-Agent", AGENT)], &[], 5)?;
            let limit = if matches!(source, Source::Audius { .. }) { 64 << 20 } else { MAX_BYTES };
            if !matches!(status, 200 | 206) || length.is_some_and(|value| value == 0 || value >= limit) {
                return Err(io::Error::other("recording unavailable").into());
            }
            let source = LimitedStream { reader: Mutex::new(reader), remaining: limit, length };
            Recording::open(Box::new(source), Some("mp3"))?
        }
    };
    if control.stop.load(Relaxed) { return Ok(()); }
    let sink = if cfg!(test) { "/dev/null" } else { "/dev/violet/audio" };
    let mut audio = File::options().write(true).custom_flags(0o4000).open(sink)?;
    let mut converter = Pcm::default();
    let mut samples = Vec::with_capacity(9600);
    let mut ready = false;
    while wait_until_active(control) {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof && ready => {
                let deadline = Instant::now() + Duration::from_millis(280);
                while !control.stop.load(Relaxed) && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(10));
                }
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if packet.track_id() != id { continue; }
        let decoded = decoder.decode(&packet)?;
        let spec = *decoded.spec();
        let channels = spec.channels.count();
        if channels == 0 || spec.rate == 0 { return Err(io::Error::other("invalid audio").into()); }
        let mut interleaved = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        interleaved.copy_interleaved_ref(decoded);
        samples.clear();
        converter.convert(interleaved.samples(), channels, spec.rate, &mut samples);
        if !samples.is_empty() {
            if !ready {
                let _ = send.send(Update::Ready);
                ready = true;
            }
            if !write_pcm(&mut audio, &samples, control)? { break; }
            let peak = samples.chunks_exact(2)
                .map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs()).max().unwrap_or(0);
            let mut history = control.peaks.lock().unwrap();
            if history.len() == 39 { history.pop_front(); }
            history.push_back(peak);
        }
    }
    Ok(())
}

fn wait_until_active(control: &Control) -> bool {
    while control.pause.load(Relaxed) && !control.stop.load(Relaxed) {
        thread::sleep(Duration::from_millis(15));
    }
    !control.stop.load(Relaxed)
}

fn write_pcm(audio: &mut File, mut bytes: &[u8], control: &Control) -> io::Result<bool> {
    let mut stalled_since = None;
    while !bytes.is_empty() {
        if control.pause.load(Relaxed) { stalled_since = None; }
        if !wait_until_active(control) { return Ok(false); }
        match audio.write(bytes) {
            Ok(0) => thread::sleep(Duration::from_millis(8)),
            Ok(written) => {
                control.frames.fetch_add((written / 4) as u64, Relaxed);
                bytes = &bytes[written..];
                stalled_since = None;
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(8)),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
        if stalled_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(4) {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "audio output stalled"));
        }
    }
    Ok(true)
}

#[derive(Default)]
struct Pcm { phase: u64, rate: u32, previous: Option<[f32; 2]> }

impl Pcm {
    fn convert(&mut self, samples: &[f32], channels: usize, rate: u32, output: &mut Vec<u8>) {
        if self.rate != rate {
            *self = Self { rate, ..Self::default() };
        }
        for frame in samples.chunks_exact(channels) {
            let next = [frame[0], frame.get(1).copied().unwrap_or(frame[0])];
            let Some(previous) = self.previous.replace(next) else { continue; };
            while self.phase < RATE {
                let share = self.phase as f32 / RATE as f32;
                for channel in 0..2 {
                    let value = previous[channel] + (next[channel] - previous[channel]) * share;
                    output.extend_from_slice(&((value.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
                }
                self.phase += u64::from(rate);
            }
            self.phase -= RATE;
        }
    }
}
