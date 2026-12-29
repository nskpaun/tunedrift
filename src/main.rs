//! Tune Drift keeps downloaded songs ready to play when the owner is offline.
//! The Library leads with locally saved tracks, with playback controls within reach.
//! Like a downloaded-albums view or a file player's audio list, its rows play directly.
//! Discover lists public releases from the Swim Club Audius profile.
//! Download link accepts a direct URL the owner has permission to save and validates the audio.
//! Downloads live in Tune Drift's private storage and are listed from disk at launch.

mod stage;
mod pool;
mod icon;
mod catalog;
mod library;
mod playback;

use catalog::{Batch, CatalogError, Source, Track};
use playback::{Playback, State};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use violet::device::{FOCUS_LOST, LIFECYCLE, TOUCH_DOWN, TOUCH_MOVE, TOUCH_UP};
use violet::faceplate::{self as fp, studio as st, Typography};
use violet::keyboard::{self, Key, Keyboard};
use violet::{Canvas, Fonts, Screen};

const TITLE: &str = "Tune Drift";
const ROW_TOP: f32 = 86.;
const ROW_HEIGHT: f32 = 59.;
const PLAYER_TOP: f32 = 635.;
const LIST_BOTTOM: f32 = 695.;
const TABS: [&str; 3] = ["Library", "Favorites", "Discover"];
const MAX_LINK: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Panel { #[default] Library, Favorites, Discover }

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Detail { #[default] None, Recording, Link }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Panel(Panel), Favorite(usize), LikeCurrent, Discover, Row(usize), Details, Back, Toggle,
    Next, Search, ClearSearch, Sort, Link, SubmitLink, SaveRecording, RemoveRecording,
}

struct Shelf {
    tracks: Vec<Track>,
    next_page: u32,
    latest: Vec<Source>,
    alphabetical: bool,
    scroll: fp::scroll::Scroller,
}

impl Default for Shelf {
    fn default() -> Self {
        Self { tracks: Vec::new(), latest: Vec::new(), alphabetical: false, next_page: 1, scroll: fp::scroll::Scroller::new(1., 0.) }
    }
}

impl Shelf {
    fn sort(&mut self) {
        if self.alphabetical {
            self.tracks.sort_by_cached_key(|t| t.title.to_lowercase());
        } else {
            self.tracks.sort_by_cached_key(|t| self.latest.iter().position(|id| id == &t.source));
        }
    }

    fn append(&mut self, batch: Batch) {
        for track in batch.tracks {
            if !self.tracks.iter().any(|old| old.source == track.source) {
                self.latest.push(track.source.clone());
                self.tracks.push(track);
            }
        }
        self.next_page = batch.next_page;
        if self.alphabetical { self.sort(); }
    }
}

#[derive(Default)]
struct App {
    panel: Panel,
    local: Shelf,
    favorites: Shelf,
    favorites_unreadable: bool,
    favorite_error: Option<&'static str>,
    queue_panel: Panel,
    failures: usize,
    detail: Detail,
    link: String,
    query: String,
    editing: bool,
    keys: Keyboard,
    download: Option<Receiver<Result<(), library::DownloadError>>>,
    download_note: Option<&'static str>,
    library_error: bool,
    confirm_remove: bool,
    remove_failed: bool,
    releases: Shelf,
    loading: Option<Receiver<Result<Batch, CatalogError>>>,
    loading_page: u32,
    retry_after: Option<Instant>,
    note: Option<&'static str>,
    current: Option<Track>,
    cover: Option<stage::Photo>,
    successor: Option<Source>,
    skipped: Option<String>,
    player: Option<Playback>,
    elapsed_seconds: u64,
}

impl App {
    fn shelf(&self) -> &Shelf {
        self.list(self.panel)
    }

    fn list(&self, panel: Panel) -> &Shelf {
        match panel {
            Panel::Library => &self.local,
            Panel::Favorites => &self.favorites,
            Panel::Discover => &self.releases,
        }
    }

    fn shelf_mut(&mut self) -> &mut Shelf {
        match self.panel {
            Panel::Library => &mut self.local,
            Panel::Favorites => &mut self.favorites,
            Panel::Discover => &mut self.releases,
        }
    }

    fn list_height(&self) -> f32 {
        let bottom = if self.editing { keyboard::TOP as f32 / fp::SCALE }
            else if self.current.is_some() { PLAYER_TOP } else { LIST_BOTTOM };
        bottom - ROW_TOP
    }

    fn header(&self) -> f32 {
        if self.editing || !self.query.is_empty() { 48. }
        else if self.panel == Panel::Discover { 259. }
        else { 108. }
    }

    fn results(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        self.shelf().tracks.iter().enumerate().filter_map(|(i,t)| {
            (q.is_empty() || t.title.to_lowercase().contains(&q)
                || t.creator.to_lowercase().contains(&q)
                || stage::release(t).0.to_lowercase().contains(&q)).then_some(i)
        }).collect()
    }

    fn limit(&self) -> f32 {
        let count = if self.query.is_empty() { self.shelf().tracks.len() } else { self.results().len() };
        (self.header() + count as f32 * ROW_HEIGHT - self.list_height()).max(0.)
    }

    fn visible(&self, count: usize) -> std::ops::Range<usize> {
        let offset = self.shelf().scroll.shown() - self.header();
        let start = (offset / ROW_HEIGHT).floor() as usize;
        let end = ((offset + self.list_height()) / ROW_HEIGHT).ceil() as usize;
        start.min(count)..end.min(count)
    }

    fn list_frame(&mut self, now: Instant) -> bool {
        if self.detail != Detail::None { return false; }
        let height = self.list_height();
        let limit = self.limit();
        let scroll = &mut self.shelf_mut().scroll;
        scroll.resize(height, limit);
        let changed = scroll.step(now);
        let near_end = scroll.offset() >= limit - 2. * ROW_HEIGHT;
        if self.panel == Panel::Discover && near_end && self.releases.next_page > 1
            && self.loading.is_none() && self.note.is_none()
        {
            self.discover(self.releases.next_page);
            return true;
        }
        changed
    }

    fn is_favorite(&self, track: &Track) -> bool {
        self.favorites.tracks.iter().any(|other| other.source == track.source)
    }

    fn favorite(&mut self, track: Track) {
        if self.favorites_unreadable { return; }
        let mut tracks = self.favorites.tracks.clone();
        if self.is_favorite(&track) {
            tracks.retain(|t| t.source != track.source);
        } else {
            tracks.insert(0, track);
        }
        if library::save_favorites(&tracks).is_err() {
            self.favorite_error = Some("Couldn’t save favorites. Try again.");
            return;
        }
        self.favorite_error = None;
        self.replace_favorites(tracks);
    }

    fn replace_favorites(&mut self, tracks: Vec<Track>) {
        // Keep the following song even if the playing row is removed.
        if self.queue_panel == Panel::Favorites {
            let old = &self.favorites.tracks;
            self.successor = self.next_index().and_then(|next| {
                old[next..].iter().chain(&old[..next])
                    .find(|t| tracks.iter().any(|other| other.source == t.source))
                    .map(|t| t.source.clone())
            });
        }
        self.favorites.tracks = tracks;
        if self.panel == Panel::Favorites { self.follow_visible_track(); }
    }

    fn refresh_library(&mut self) {
        match library::tracks() {
            Ok(tracks) => {
                self.library_error = false;
                self.local.tracks = tracks;
                if self.panel == Panel::Library { self.follow_visible_track(); }
            }
            Err(error) => {
                self.library_error = true;
                eprintln!("tunedrift: reading library: {error}");
            }
        }
    }

    fn download(&mut self, url: String, title: String) {
        if self.download.is_some() { return; }
        self.download_note = None;
        let (send, result) = mpsc::channel();
        self.download = Some(result);
        thread::spawn(move || {
            let _ = send.send(library::download(&url, &title));
        });
    }

    fn key_input(&mut self, key: Key) {
        if self.editing {
            if key == Key::Go { self.editing = false; }
            else if self.keys.press(key, &mut self.query, 60) { self.shelf_mut().scroll.set(0.); }
            return;
        }
        if self.detail != Detail::Link || self.download.is_some() { return; }
        if key == Key::Go {
            self.action(Action::SubmitLink);
        } else if self.keys.press(key, &mut self.link, MAX_LINK) {
            self.download_note = None;
        }
    }

    fn discover(&mut self, page: u32) {
        if self.loading.is_some() { return; }
        if self.retry_after.is_some_and(|until| Instant::now() < until) {
            self.note = Some("Audius is busy. Try again shortly.");
            return;
        }
        let (send, result) = mpsc::channel();
        self.loading_page = page;
        self.loading = Some(result);
        self.note = None;
        thread::spawn(move || {
            let _ = send.send(catalog::discover(page));
        });
    }

    fn update(&mut self) -> bool {
        let mut dirty = false;
        if let Some(result) = self.loading.as_ref() {
            let batch = match result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(CatalogError::Unavailable)),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(batch) = batch {
                self.loading = None;
                dirty = true;
                match batch {
                    Ok(batch) => {
                        if self.loading_page == 1 { self.releases = Shelf::default(); }
                        self.releases.append(batch);
                        self.note = (self.releases.tracks.is_empty() && self.releases.next_page == 1)
                            .then_some("No public releases yet.");
                        if self.panel == Panel::Discover { self.follow_visible_track(); }
                    }
                    Err(CatalogError::Permission) => self.note = Some("Allow internet access in VioletOS to discover music."),
                    Err(CatalogError::Offline) => self.note = Some("Couldn’t connect. Check Wi-Fi and try again."),
                    Err(CatalogError::Busy(retry)) => {
                        self.retry_after = Some(Instant::now() + retry);
                        self.note = Some("Audius is busy. Try again shortly.");
                    }
                    Err(CatalogError::Unavailable) => self.note = Some("Audius is temporarily unavailable."),
                }
            }
        }
        if let Some(result) = self.download.as_ref() {
            let result = match result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(library::DownloadError::Connection)),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.download = None;
                dirty = true;
                match result {
                    Ok(()) => {
                        self.refresh_library();
                        self.download_note = Some("Saved to your library.");
                        if self.detail == Detail::Link {
                            self.detail = Detail::None;
                            self.panel = Panel::Library;
                            self.local.scroll.set(0.);
                            self.link.clear();
                        }
                    }
                    Err(error) => self.download_note = Some(error.message()),
                }
            }
        }
        if let Some(player) = self.player.as_mut() {
            let changed = player.update();
            dirty |= changed || (self.detail == Detail::Recording && player.state == State::Playing);
            let elapsed = player.elapsed() / 1000;
            if elapsed != self.elapsed_seconds {
                self.elapsed_seconds = elapsed;
                dirty = true;
            }
            if changed {
                let state = player.state;
                self.finish(state);
            }
        }
        dirty
    }

    fn track(&self) -> Option<&Track> { self.current.as_ref() }

    fn queue(&self) -> &[Track] {
        &self.list(self.queue_panel).tracks
    }

    fn select_list(&mut self) {
        self.queue_panel = self.panel;
        self.successor = None;
        self.failures = 0;
        self.skipped = None;
    }

    fn follow_visible_track(&mut self) {
        if let Some(current) = self.track() {
            let shelf = self.shelf();
            let indices = self.results();
            if indices[self.visible(indices.len())].iter().any(|&i| shelf.tracks[i].source == current.source) {
                self.select_list();
            }
        }
    }

    // Resolve at transition time. A download, a new Discover batch, or a heart
    // edit can change the rows while the decoder is playing the current song.
    fn next_index(&self) -> Option<usize> {
        let current = self.track()?;
        let tracks = self.queue();
        if tracks.is_empty() { return None; }
        if let Some(index) = tracks.iter().position(|t| t.source == current.source) {
            return Some((index + 1) % tracks.len());
        }
        Some(tracks.iter().position(|t| Some(&t.source) == self.successor.as_ref()).unwrap_or(0))
    }

    fn upcoming(&self) -> Option<&Track> {
        let next = &self.queue()[self.next_index()?];
        (next.source != self.track()?.source).then_some(next)
    }

    fn finish(&mut self, state: State) {
        let Some(index) = self.next_index() else { return; };
        match state {
            State::Ended => {
                self.failures = 0;
                self.skipped = None;
            }
            State::Failed => {
                self.failures += 1;
                if self.failures >= self.queue().len() { return; }
                self.skipped = self.track().map(|t| t.title.clone());
            }
            _ => return,
        }
        self.play(index);
    }

    fn play(&mut self, index: usize) {
        self.current = Some(self.queue()[index].clone());
        self.successor = None;
        self.restart();
    }

    fn restart(&mut self) {
        self.player = None;
        self.confirm_remove = false;
        self.remove_failed = false;
        self.elapsed_seconds = 0;
        self.cover = self.track().and_then(|t| stage::local(&t.source));
        self.player = self.track().cloned().map(Playback::start);
    }

    fn action(&mut self, action: Action) {
        match action {
            Action::Favorite(index) => {
                if let Some(t) = self.shelf().tracks.get(index).cloned() { self.favorite(t); }
            }
            Action::LikeCurrent => {
                if let Some(t) = self.track().cloned() { self.favorite(t); }
            }
            Action::Search => {
                self.editing = true;
                self.shelf_mut().scroll.set(0.);
                self.keys = Keyboard::default();
                self.keys.stand();
            }
            Action::ClearSearch => {
                self.query.clear();
                self.editing = false;
                self.shelf_mut().scroll.set(0.);
            }
            Action::Sort => {
                self.releases.alphabetical = !self.releases.alphabetical;
                self.releases.sort();
            }
            Action::Panel(panel) => {
                self.editing = false;
                self.query.clear();
                self.panel = panel;
                if panel == Panel::Discover && self.releases.tracks.is_empty() { self.discover(1); }
                if panel == Panel::Library { self.refresh_library(); }
            }
            Action::Link => {
                self.detail = Detail::Link;
                self.keys = Keyboard::address();
                self.keys.stand();
                if self.download.is_none() { self.download_note = None; }
            }
            Action::SubmitLink if self.download.is_none() => {
                let url = self.link.trim();
                match library::link_title(url) {
                    Ok(title) => self.download(url.to_owned(), title),
                    Err(error) => self.download_note = Some(error.message()),
                }
            }
            Action::SaveRecording if self.download.is_none() => {
                if let Some(track) = self.track() {
                    if let Source::Freesound { url, .. } = &track.source {
                        let offline_url = url.strip_suffix("-hq.mp3")
                            .map_or_else(|| url.clone(), |path| format!("{path}-lq.mp3"));
                        self.download(offline_url, format!("{} – {}", track.title, track.creator));
                    }
                }
            }
            Action::Discover => self.discover(1),
            Action::Row(index) if index < self.shelf().tracks.len() => {
                self.select_list();
                if self.track().is_some_and(|track| track.source == self.shelf().tracks[index].source) {
                    self.action(Action::Toggle);
                } else {
                    self.play(index);
                }
                self.editing = false;
            }
            Action::Details if self.track().is_some() => self.detail = Detail::Recording,
            Action::Back => {
                self.confirm_remove = false;
                self.detail = Detail::None;
            }
            Action::RemoveRecording if !self.confirm_remove => self.confirm_remove = true,
            Action::RemoveRecording => {
                self.confirm_remove = false;
                let Some(Source::Local(path)) = self.track().map(|track| &track.source) else { return; };
                match std::fs::remove_file(path) {
                    Ok(()) => {
                        if let Some(track) = self.track().cloned().filter(|t| self.is_favorite(t)) { self.favorite(track); }
                        self.player = None;
                        self.current = None;
                        self.detail = Detail::None;
                        self.refresh_library();
                    }
                    Err(error) => {
                        eprintln!("tunedrift: removing download: {error}");
                        self.remove_failed = true;
                    }
                }
            }
            Action::Next if self.upcoming().is_some() => {
                self.failures = 0;
                self.skipped = None;
                if let Some(index) = self.next_index() { self.play(index); }
            }
            Action::Toggle => match self.player.as_mut() {
                Some(player) if matches!(player.state, State::Playing | State::Paused) => player.toggle(),
                Some(player) if player.state == State::Loading => self.player = None,
                _ if self.current.is_some() => { self.failures = 0; self.skipped = None; self.restart(); }
                _ => {}
            },
            _ => {}
        }
        if matches!(action, Action::Panel(_)) {
            self.follow_visible_track();
        }
    }

    fn hit(&self, pos_x: i32, pos_y: i32) -> Option<Action> {
        pool::hit(self, pos_x as f32 / fp::SCALE, pos_y as f32 / fp::SCALE)
    }
}

fn time(seconds: u64) -> String { format!("{}:{:02}", seconds / 60, seconds % 60) }

fn link_preview(fonts: &Typography, link: &str) -> String {
    if link.is_empty() { return "https://…".to_owned(); }
    let style = st::text_style();
    let suffix: String = link.chars().rev().take(48).collect::<Vec<_>>().into_iter().rev().collect();
    let mut start = 0;
    let shortened = suffix.len() < link.len();
    for (i, c) in suffix.char_indices() {
        if fonts.width(style, &suffix[i..]) <= 293.0 { break; }
        start = i + c.len_utf8();
    }
    if shortened || start > 0 { format!("…{}", &suffix[start..]) } else { suffix }
}

fn main() {
    fp::refresh();
    icon::install();
    let Ok(mut screen) = Screen::open() else { return; };
    let Ok(events) = violet::events() else { return; };
    let fonts = Typography::load();
    let key_fonts = Fonts::faceplate();
    let mut canvas = screen.canvas();
    let mut app = App::default();
    app.refresh_library();
    match library::favorites() {
        Ok(tracks) => app.favorites.tracks = tracks,
        Err(_) => {
            app.favorites_unreadable = true;
            app.favorite_error = Some("Couldn’t load favorites.");
        }
    }
    app.action(Action::Panel(Panel::Discover));
    let mut held = None;
    let mut swipe_start = None;
    let mut list_down = None;
    let mut on_keys = false;
    let mut focused = true;
    let mut dirty = true;
    loop {
        dirty |= app.update();
        if focused { dirty |= app.list_frame(Instant::now()); }
        let typing = app.editing || (app.detail == Detail::Link && app.download.is_none());
        if focused && typing {
            let (keys, changed) = app.keys.tick();
            dirty |= changed || !keys.is_empty();
            for key in keys { app.key_input(key); }
        }
        if focused && dirty {
            pool::draw(&mut canvas, &fonts, &key_fonts, &app, held);
            screen.show_all(&canvas);
            dirty = false;
        }
        let timeout = if focused && app.detail == Detail::None && app.shelf().scroll.moving() {
            Duration::from_millis(16)
        } else if typing {
            Duration::from_millis(35)
        } else if focused && app.detail == Detail::Recording && app.player.as_ref().is_some_and(|p| p.state == State::Playing) {
            Duration::from_millis(55)
        } else if app.download.is_some() || app.loading.is_some() || app.player.as_ref().is_some_and(|player| matches!(player.state, State::Loading | State::Playing)) {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(60)
        };
        match events.recv_timeout(timeout) {
            Ok(event) if event.focus_gained() => { focused = true; app.refresh_library(); dirty = true; }
            Ok(event) if event.kind == LIFECYCLE && event.value == FOCUS_LOST => {
                focused = false;
                swipe_start = None;
                list_down = None;
                app.shelf_mut().scroll.cancel(Instant::now());
                held = None;
                on_keys = false;
                app.keys.cancel();
            }
            Ok(event) if event.config_changed() => { fp::refresh(); dirty = true; }
            Ok(event) if focused => {
                if typing {
                    if let Some(key) = keyboard::from_event(&event) {
                        app.key_input(key);
                        dirty = true;
                        continue;
                    }
                    if event.kind == TOUCH_DOWN { on_keys = event.y >= keyboard::TOP; }
                    if on_keys && matches!(event.kind, TOUCH_DOWN | TOUCH_MOVE | TOUCH_UP) {
                        let keys = app.keys.touch(event.kind, event.x, event.y, if app.editing { &app.query } else { &app.link });
                        for key in keys { app.key_input(key); }
                        if event.kind == TOUCH_UP { on_keys = false; }
                        dirty = true;
                        continue;
                    }
                }
                let now = Instant::now();
                let stamp = fp::scroll::stamp(event.t_us, now);
                let y = event.y as f32 / fp::SCALE;
                match event.kind {
                    TOUCH_DOWN => {
                        held = app.hit(event.x, event.y);
                        swipe_start = (app.current.is_some() && (app.detail == Detail::Recording
                            || matches!(held, Some(Action::Details | Action::Toggle))))
                            .then_some((event.x, event.y));
                        list_down = None;
                        if app.detail == Detail::None && !app.shelf().tracks.is_empty()
                            && (ROW_TOP..ROW_TOP + app.list_height()).contains(&y)
                        {
                            list_down = Some(y);
                            if app.shelf_mut().scroll.down(y, stamp, now) { held = None; }
                        }
                        dirty = true;
                    }
                    TOUCH_MOVE | TOUCH_UP if list_down.is_some() => {
                        let scroll = &mut app.shelf_mut().scroll;
                        if scroll.tracking() || (y - list_down.unwrap()).abs() > fp::tokens::gesture::SLOP {
                            held = None;
                            scroll.moved(y, stamp);
                        } else {
                            scroll.sample(y, stamp);
                        }
                        if event.kind == TOUCH_UP {
                            list_down = None;
                            scroll.up(stamp, now);
                            if let Some(action) = held.take() {
                                if app.hit(event.x, event.y) == Some(action) { app.action(action); }
                            }
                        } else if held != app.hit(event.x, event.y) {
                            held = None;
                        }
                        dirty = true;
                    }
                    TOUCH_MOVE if held.is_some() && app.hit(event.x, event.y) != held => {
                        held = None;
                        dirty = true;
                    }
                    TOUCH_UP => {
                        if let Some((x0,y0)) = swipe_start.take() {
                            if x0 - event.x > (60. * fp::SCALE) as i32 && (event.y-y0).abs() < (38. * fp::SCALE) as i32 {
                                held = None;
                                app.action(Action::Next);
                                dirty = true;
                            }
                        }
                        if let Some(action) = held.take() {
                            if app.hit(event.x, event.y) == Some(action) { app.action(action); }
                            dirty = true;
                        }
                    }
                    _ => {}
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_cycles_without_spinning_on_bad_files() {
        let mut app = App::default();
        app.local.tracks = rows("ABCDEF");
        app.action(Action::Row(3));
        app.finish(State::Ended);
        assert_eq!(title(&app), "E");
        assert_eq!(app.local.scroll.offset(), 0.);
        app.action(Action::Next);
        assert_eq!(title(&app), "F");
        app.finish(State::Ended);
        assert_eq!(title(&app), "A");
        app.finish(State::Paused);
        assert_eq!(title(&app), "A");
        for _ in 0..6 { app.finish(State::Failed); }
        assert_eq!(title(&app), "F");
        assert_eq!(app.failures, 6);
        app.local.tracks = rows("F");
        app.finish(State::Ended);
        assert_eq!(title(&app), "F");
        assert_eq!(app.failures, 0);
    }

    fn rows(names: &str) -> Vec<Track> {
        names.chars().map(|name| Track {
            title: name.to_string(), creator: String::new(), duration: 100,
            source: Source::Local(format!("/nonexistent/{name}.wav").into()),
        }).collect()
    }

    fn title(app: &App) -> &str { &app.track().unwrap().title }

    #[test]
    fn follow_visible_order_after_switch_or_replacement() {
        let mut app = App { panel: Panel::Discover, ..App::default() };
        app.releases.tracks = rows("ABC");
        app.action(Action::Row(1));
        app.releases.tracks = rows("DBE");
        app.follow_visible_track();
        assert_eq!(app.upcoming().unwrap().title, "E");
        app.action(Action::Next);
        assert_eq!(title(&app), "E");
        app.releases.tracks = rows("FGH");
        app.finish(State::Ended);
        assert_eq!(title(&app), "F");
        app.favorites.tracks = rows("IFJ");
        app.action(Action::Panel(Panel::Favorites));
        app.finish(State::Ended);
        assert_eq!(title(&app), "J");
    }

    #[test]
    fn removing_current_keeps_its_successor() {
        let mut app = App { panel: Panel::Favorites, ..App::default() };
        app.replace_favorites(rows("ABCD"));
        app.action(Action::Row(1));
        app.replace_favorites(rows("ACD"));
        app.replace_favorites(rows("XACD"));
        app.finish(State::Ended);
        assert_eq!(title(&app), "C");
        app.action(Action::Next);
        assert_eq!(title(&app), "D");
    }

    #[test]
    fn decoder_advances_twice_without_taps() {
        let dir = std::env::temp_dir().join(format!("tunedrift-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mut app = App::default();
        // Three short silent 8 kHz mono WAVs. Exercise actual decoder, worker and event handling.
        let mut wav = b"RIFF\x64\x06\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x40\x06\0\0".to_vec();
        wav.resize(1644, 0);
        for name in ["first", "second", "third"] {
            let path = dir.join(format!("{name}.wav"));
            std::fs::write(&path, &wav).unwrap();
            app.local.tracks.push(Track { title: name.into(), creator: String::new(), duration: 100, source: Source::Local(path) });
        }
        app.action(Action::Row(0));
        // Reorder while the first worker is active. The old snapshot played
        // second here, even when the list on screen put third directly below first.
        app.local.tracks.swap(1, 2);
        for expected in ["third", "second", "first"] {
            assert_eq!(app.upcoming().unwrap().title, expected);
            let start = Instant::now();
            while title(&app) != expected {
                app.update();
                assert!(start.elapsed() < Duration::from_secs(4));
                thread::sleep(Duration::from_millis(5));
            }
        }
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scrolled_rows_match_touch_and_remember_each_tab() {
        let mut app = App { panel: Panel::Discover, ..App::default() };
        app.releases.tracks = rows("ABCDEFGHIJKLMNO");
        app.list_frame(Instant::now());
        app.releases.scroll.set(app.header() + 5. * ROW_HEIGHT + 10.);
        assert!(app.hit(180, 201) == Some(Action::Row(5)));
        assert!(app.hit(640, 201) == Some(Action::Favorite(5)));
        assert!(app.hit(180, 172) == Some(Action::Row(5)));
        assert!(app.hit(180, 1413).is_none());
        app.action(Action::Panel(Panel::Favorites));
        assert_eq!(app.shelf().scroll.offset(), 0.);
        app.action(Action::Panel(Panel::Discover));
        assert!(app.loading.is_none());
        assert!(app.hit(180, 201) == Some(Action::Row(5)));
        app.releases.tracks.truncate(2);
        app.list_frame(Instant::now());
        assert_eq!(app.shelf().scroll.offset(), 0.);
    }

    #[test]
    fn append_keeps_order_position_and_unique_releases() {
        let mut shelf = Shelf::default();
        shelf.append(Batch { tracks: rows("ABCDEFGHI"), next_page: 2 });
        shelf.scroll.set(55.);
        shelf.append(Batch { tracks: rows("IJK"), next_page: 1 });
        assert_eq!(shelf.next_page, 1);
        assert_eq!(shelf.scroll.offset(), 55.);
        assert_eq!(shelf.tracks.len(), 11);
        assert_eq!(shelf.tracks[9].title, "J");
    }

    #[test]
    fn poolside_filters_and_sorts_without_changing_the_playing_track() {
        let mut app = App { panel: Panel::Discover, ..App::default() };
        let mut tracks = rows("CAB");
        tracks[2].source = Source::Audius { id: "EWW0lyo".into() };
        app.releases.append(Batch { tracks, next_page: 1 });
        app.current = Some(app.releases.tracks[0].clone());
        app.queue_panel = Panel::Discover;
        app.action(Action::Sort);
        assert_eq!(app.releases.tracks[0].title, "A");
        assert_eq!(app.track().unwrap().title, "C");
        app.query = "pOcKeT".into();
        assert_eq!(app.results(), vec![1]);
        assert!(app.hit(166, 300) == Some(Action::Row(1)));
        assert!(app.hit(642, 300) == Some(Action::Favorite(1)));
        app.action(Action::ClearSearch);
        app.action(Action::Sort);
        assert_eq!(app.releases.tracks[0].title, "C");
        assert!(app.hit(620, 500) == Some(Action::Row(0)));
        assert!(app.hit(635, 1340) == Some(Action::Toggle));
        assert!(app.hit(100, 1340) == Some(Action::Details));
        assert!(app.hit(110, 1470) == Some(Action::Panel(Panel::Library)));
    }

    #[test]
    fn heart_and_row_are_distinct() {
        let mut app = App { panel: Panel::Discover, ..App::default() };
        app.releases.tracks = rows("ABC");
        assert!(app.hit(640, 722) == Some(Action::Favorite(0)));
        assert!(app.hit(180, 722) == Some(Action::Row(0)));
        let data = serde_json::to_vec(&app.releases.tracks).unwrap();
        app.favorites.tracks = serde_json::from_slice(&data).unwrap();
        assert!(app.is_favorite(&app.releases.tracks[0]));
    }
}
