use serde::{Serialize, Deserialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const AGENT: &str = "TuneDrift/0.2 (VioletOS)";
const ENDPOINT: &str = "https://api.openverse.org/v1/audio/";
const CDN: &str = "https://cdn.freesound.org/previews/";
const TERMS: [&str; 4] = ["ambient music", "instrumental music", "lofi music", "synth music"];
pub const MODES: [&str; 12] = [
    "Mix", "Ambient", "Beats", "AI search", "Piano", "Jazz",
    "Guitar", "Electronic", "Classical", "Hip hop", "Rock", "Cinematic",
];

fn query(mode: usize, seed: u64) -> &'static str {
    const QUERIES: [&str; MODES.len()] = [
        "", "ambient music", "lofi music", "AI generated music", "piano music", "jazz music",
        "guitar music", "electronic music", "classical music", "hip hop music", "rock music", "cinematic music",
    ];
    if mode == 0 { TERMS[seed as usize % TERMS.len()] } else { QUERIES[mode] }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Freesound { id: u64, url: String },
    Local(PathBuf),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Track {
    pub title: String,
    pub creator: String,
    pub duration: u64,
    pub source: Source,
}

#[derive(Deserialize)]
struct Catalog {
    results: Vec<Recording>,
    page_count: Option<u32>,
}

#[derive(Deserialize)]
struct Recording {
    title: Option<String>,
    creator: Option<String>,
    duration: Option<u64>,
    license: Option<String>,
    license_url: Option<String>,
    provider: Option<String>,
    source: Option<String>,
    url: Option<String>,
    foreign_landing_url: Option<String>,
}

impl Recording {
    fn into_track(self) -> Option<Track> {
        if self.license.as_deref() != Some("cc0")
            || self.license_url.as_deref()?.trim_end_matches('/')
                != "https://creativecommons.org/publicdomain/zero/1.0"
            || self.provider.as_deref() != Some("freesound")
            || self.source.as_deref() != Some("freesound")
        {
            return None;
        }
        let source = self.foreign_landing_url.as_deref()?.trim_end_matches('/');
        let (creator_slug, sound_id) = source.strip_prefix("https://freesound.org/people/")?.split_once("/sounds/")?;
        if creator_slug.is_empty() || creator_slug.contains('/') {
            return None;
        }
        let source_id = sound_id.parse::<u64>().ok()?;
        let stream = self.url?;
        let (bucket, file) = stream.strip_prefix(CDN)?.split_once('/')?;
        let (stream_id, account) = file.strip_suffix("-hq.mp3")?.split_once('_')?;
        if stream_id != sound_id || bucket != (source_id / 1000).to_string()
            || account.is_empty() || !account.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let duration = self.duration?;
        if !(20_000..=480_000).contains(&duration) {
            return None;
        }
        let title = display_text(&self.title?);
        let creator = display_text(&self.creator?);
        if title.is_empty() || creator.is_empty() {
            return None;
        }
        Some(Track { title, creator, duration, source: Source::Freesound { id: source_id, url: stream } })
    }
}

fn display_text(value: &str) -> String {
    let text: String = value.chars().filter(|character| !character.is_control()).take(200).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub struct Batch {
    pub tracks: Vec<Track>,
    pub next_page: u32,
}

#[derive(Clone, Copy)]
pub enum CatalogError {
    Permission,
    Offline,
    Busy(Duration),
    Unavailable,
}

pub fn allow_network() -> Result<(), CatalogError> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match violet::sys("consent net").as_str() {
            "allow" => break,
            "pending" if Instant::now() < deadline => thread::sleep(Duration::from_millis(220)),
            _ => return Err(CatalogError::Permission),
        }
    }
    Ok(())
}

pub fn discover(mode: usize, page: u32, seed: u64) -> Result<Batch, CatalogError> {
    allow_network()?;
    let query = query(mode, seed);
    let url = format!("{ENDPOINT}?q={}&license=cc0&source=freesound&page_size=20&page={page}", query.replace(' ', "%20"));
    let response = violet::http::request_with_limit(
        "GET", &url, &[("Accept", "application/json"), ("User-Agent", AGENT)], &[], 1 << 20,
    ).map_err(|error| {
        eprintln!("tunedrift: catalog connection: {error}");
        CatalogError::Offline
    })?;
    match response.status {
        200 => {}
        429 => {
            let seconds = response.header("Retry-After").and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(60).clamp(5, 86_400);
            return Err(CatalogError::Busy(Duration::from_secs(seconds)));
        }
        _ => return Err(CatalogError::Unavailable),
    }
    let catalog: Catalog = serde_json::from_slice(&response.body).map_err(|_| CatalogError::Unavailable)?;
    let mut sources = HashSet::new();
    let mut tracks = catalog.results.into_iter().filter_map(Recording::into_track)
        .filter(|track| match &track.source {
            Source::Freesound { id, .. } => sources.insert(*id),
            Source::Local(_) => false,
        }).collect::<Vec<_>>();
    shuffle(&mut tracks, seed);
    Ok(Batch { tracks, next_page: if page < catalog.page_count.unwrap_or(1) { page + 1 } else { 1 } })
}

pub fn starter(mode: usize) -> Vec<Track> {
    const PICKS: &[(usize, &str, &str, u64, u64, u64)] = &[
        (1, "Space Organ Ambient Music", "unfa", 470_276, 209315, 1038806),
        (1, "Electronic Minute No. 258", "gis_sweden", 192_460, 465555, 1391542),
        (1, "Piano improvisation 2", "unfa", 158_918, 213242, 1038806),
        (0, "Sinister Instrumental Music", "Antenalosmusic", 29_036, 731713, 15403889),
        (0, "Ukulele jingle", "buzbe20", 32_613, 389758, 5111994),
        (3, "AI, FS drums and sequence 3", "gis_sweden", 44_364, 701699, 1391542),
        (3, "AI and sequence 1", "gis_sweden", 66_461, 701697, 1391542),
    ];
    let mut tracks = PICKS.iter().filter(|&&(category, title, ..)| match mode {
        1 => category == 1,
        2 => category == 3,
        3 => category == 3,
        4 => title.contains("Piano"),
        7 => title.contains("Electronic"),
        _ => mode == 0,
    }).map(|&(_, title, creator, duration, source_id, account)| Track {
        title: title.to_owned(),
        creator: creator.to_owned(),
        duration,
        source: Source::Freesound {
            id: source_id,
            url: format!("{CDN}{}/{source_id}_{account}-hq.mp3", source_id / 1000),
        },
    }).collect::<Vec<_>>();
    shuffle(&mut tracks, seed());
    tracks
}

pub fn seed() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64
}

fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut state = seed.max(1);
    for index in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        items.swap(index, (state % (index as u64 + 1)) as usize);
    }
}
