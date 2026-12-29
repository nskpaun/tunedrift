use serde::{Serialize, Deserialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

pub const AGENT: &str = "TuneDrift/0.5 (VioletOS)";
const API: &str = "https://api.audius.co/v1";
pub const HANDLE: &str = "swimclub";
const LIMIT: usize = 20;

pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn stream_url(id: &str) -> String {
    format!("{API}/tracks/{id}/stream?app_name=TuneDrift")
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Freesound { id: u64, url: String },
    Audius { id: String },
    Local(PathBuf),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Track {
    pub title: String,
    pub creator: String,
    pub duration: u64,
    pub source: Source,
}

fn parse(bytes: &[u8], page: u32) -> Result<Batch, CatalogError> {
    #[derive(Deserialize)]
    struct Response { data: Vec<serde_json::Value> }
    let response: Response = serde_json::from_slice(bytes).map_err(|_| CatalogError::Unavailable)?;
    let next_page = if response.data.len() >= LIMIT { page.saturating_add(1) } else { 1 };
    let mut seen = HashSet::new();
    let tracks = response.data.into_iter().filter_map(|row| {
        let id = row["id"].as_str()?;
        let title = display_text(row["title"].as_str()?);
        let user = &row["user"];
        if !valid_id(id) || title.is_empty() || !user["handle"].as_str()?.eq_ignore_ascii_case(HANDLE)
            || row["is_streamable"] != true || row["is_stream_gated"] != false
            || row["is_unlisted"] != false || row["is_delete"] == true || !seen.insert(id.to_owned())
        { return None; }
        Some(Track {
            title,
            creator: format!("@{HANDLE}"),
            duration: row["duration"].as_u64().unwrap_or(0).saturating_mul(1000),
            source: Source::Audius { id: id.to_owned() },
        })
    }).collect();
    Ok(Batch { tracks, next_page })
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

pub fn discover(page: u32) -> Result<Batch, CatalogError> {
    allow_network()?;
    let offset = u64::from(page.saturating_sub(1)) * LIMIT as u64;
    let url = format!("{API}/users/handle/{HANDLE}/tracks?limit={LIMIT}&offset={offset}&sort=date&app_name=TuneDrift");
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
    parse(&response.body, page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_public_creator_tracks() {
        let good = json!({"id":"aB3","user":{"handle":"SwimClub"},"title":"  Tide  ",
            "duration":91,"is_streamable":true,"is_stream_gated":false,"is_unlisted":false});
        let mut data = vec![good.clone(),good.clone()];
        for (key,value) in [("user", json!({"handle":"other"})), ("is_stream_gated",json!(true)),
            ("is_unlisted",json!(true)), ("is_streamable",json!(false)), ("id",json!("../"))] {
            let mut row = good.clone();
            row["id"] = json!("extra");
            row[key] = value;
            data.push(row);
        }
        let batch = parse(json!({"data":data}).to_string().as_bytes(),1).ok().unwrap();
        assert_eq!(batch.tracks.len(),1);
        assert_eq!(batch.tracks[0].title,"Tide");
        assert_eq!(batch.tracks[0].duration,91000);
        assert_eq!(batch.next_page,1);
        assert!(parse(br#"{"data":[]}"#,1).ok().unwrap().tracks.is_empty());
    }
}
