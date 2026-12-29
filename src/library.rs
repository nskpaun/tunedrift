use crate::catalog::{self, Source, Track, AGENT};
use crate::playback::{self, MAX_BYTES};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const DOWNLOADS: &str = "/data/tunedrift/downloads";
const PARTIAL: &str = "/data/tunedrift/downloads/incoming.part";

pub fn tracks() -> io::Result<Vec<Track>> {
    let entries = match fs::read_dir(DOWNLOADS) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut tracks = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let kind = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
        if !["mp3", "wav"].iter().any(|ext| kind.eq_ignore_ascii_case(ext))
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let orchard = ["01 Glass Orchard", "02 Neon Koi", "03 Velvet Static", "04 Paper Lanterns",
            "05 Hyperbloom", "06 Sugar Circuit", "07 Moth Logic", "08 Kintsugi", "09 Afterglow Arcade", "10 Halcyon Drift"];
        let creator = if orchard.contains(&title.as_str()) && path.with_extension("jpg").is_file() {
            "Swim Club · Glass Orchard".to_owned()
        } else { format!("On this phone · {}", kind.to_ascii_uppercase()) };
        tracks.push(Track {
            title,
            creator,
            duration: 0,
            source: Source::Local(path),
        });
    }
    tracks.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(tracks)
}

#[derive(Clone, Copy)]
pub enum DownloadError {
    Link,
    Permission,
    Connection,
    Unavailable,
    TooLarge,
    Format,
    Storage,
    Full,
}

impl DownloadError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Link => "Enter a direct HTTPS audio link.",
            Self::Permission => "Allow internet access to download.",
            Self::Connection => "Connection interrupted. Try again.",
            Self::Unavailable => "This link did not provide a download.",
            Self::TooLarge => "This file is over the 18 MB limit.",
            Self::Format => "Use a playable MP3 or PCM WAV file.",
            Self::Storage => "Couldn’t save this download. Try again.",
            Self::Full => "Download storage is full. Free space and retry.",
        }
    }
}

pub fn link_title(url: &str) -> Result<String, DownloadError> {
    let rest = url.strip_prefix("https://").ok_or(DownloadError::Link)?;
    let (host, path) = rest.split_once('/').ok_or(DownloadError::Link)?;
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        || path.is_empty() || url.bytes().any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(DownloadError::Link);
    }
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let filename = path.rsplit('/').next().unwrap_or_default().replace("%20", " ");
    let stem = match filename.rsplit_once('.') {
        Some((stem, extension)) if ["mp3", "wav"].iter().any(|ext| extension.eq_ignore_ascii_case(ext)) => stem,
        _ => &filename,
    };
    Ok(safe_name(stem))
}

fn safe_name(title: &str) -> String {
    let mut name = String::new();
    for c in title.chars().filter(|c| !c.is_control()) {
        if name.len() + c.len_utf8() > 96 { break; }
        name.push(if matches!(c, '/' | '\\' | ':' | '?' | '*' | '"' | '<' | '>' | '|') { ' ' } else { c });
    }
    let name = name.trim_matches(|c: char| c.is_whitespace() || c == '.');
    if name.is_empty() { "Audio download".to_owned() } else { name.to_owned() }
}

fn storage_error(operation: &'static str) -> impl FnOnce(io::Error) -> DownloadError {
    move |error| {
        eprintln!("tunedrift: {operation}: {error}");
        match error.raw_os_error() {
            Some(28 | 122) => DownloadError::Full,
            _ => DownloadError::Storage,
        }
    }
}

pub fn download(url: &str, title: &str) -> Result<(), DownloadError> {
    catalog::allow_network().map_err(|_| DownloadError::Permission)?;
    let url = url.split('#').next().unwrap_or(url);
    let headers = [("User-Agent", AGENT), ("Accept", "audio/*, application/octet-stream")];
    let (status, length, mut reader) = violet::http::get_stream_follow(url, &headers, &headers, 4)
        .map_err(|_| DownloadError::Connection)?;
    if status != 200 || length == Some(0) { return Err(DownloadError::Unavailable); }
    if length.is_some_and(|bytes| bytes > MAX_BYTES) { return Err(DownloadError::TooLarge); }
    fs::create_dir_all(DOWNLOADS).map_err(storage_error("creating downloads folder"))?;

    // Keep incomplete and unplayable responses out of the library.
    let result = (|| {
        let mut file = File::create(PARTIAL).map_err(storage_error("opening partial file"))?;
        let mut buffer = [0; 16 * 1024];
        let deadline = Instant::now() + Duration::from_secs(180);
        let mut size = 0;
        loop {
            let count = reader.read(&mut buffer).map_err(|_| DownloadError::Connection)?;
            if count == 0 { break; }
            size += count as u64;
            if size > MAX_BYTES { return Err(DownloadError::TooLarge); }
            if Instant::now() >= deadline { return Err(DownloadError::Connection); }
            file.write_all(&buffer[..count]).map_err(storage_error("writing partial file"))?;
        }
        if length.is_some_and(|expected| size != expected) { return Err(DownloadError::Connection); }
        let extension = playback::validate_download(Path::new(PARTIAL)).map_err(|_| DownloadError::Format)?;
        let title = safe_name(title);
        let mut dest = Path::new(DOWNLOADS).join(format!("{title}.{extension}"));
        let mut copy = 2;
        while dest.try_exists().map_err(storage_error("checking destination"))? {
            dest.set_file_name(format!("{title} ({copy}).{extension}"));
            copy += 1;
        }
        drop(file);
        fs::rename(PARTIAL, &dest).map_err(storage_error("renaming download"))?;
        let saved = File::open(&dest).map_err(storage_error("opening saved download"))?;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match saved.sync_all() {
                Err(error) if error.kind() == io::ErrorKind::Interrupted && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Ok(()) => return Ok(()),
                Err(error) => {
                    let _ = fs::remove_file(&dest);
                    return Err(storage_error("committing download")(error));
                }
            }
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(PARTIAL);
    }
    result
}

const FAVORITES: &str = "/data/tunedrift/favorites.json";

pub fn favorites() -> io::Result<Vec<Track>> {
    let bytes = match fs::read(FAVORITES) {
        Ok(data) => data,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut list: Vec<Track> = serde_json::from_slice(&bytes)?;
    list.retain(|track| match &track.source {
        Source::Local(path) => path.parent() == Some(Path::new(DOWNLOADS)) && path.is_file(),
        Source::Audius { id } => catalog::valid_id(id),
        Source::Freesound { url, .. } => url.starts_with("https://cdn.freesound.org/previews/"),
    });
    Ok(list)
}

pub fn save_favorites(tracks: &[Track]) -> io::Result<()> {
    fs::create_dir_all("/data/tunedrift")?;
    let temp = "/data/tunedrift/favorites.tmp";
    let mut file = File::create(temp)?;
    file.write_all(&serde_json::to_vec(tracks)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, FAVORITES)
}
