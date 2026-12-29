//! Tune Drift keeps downloaded songs ready to play when the owner is offline.
//! The Library leads with locally saved tracks, with playback controls within reach.
//! Like a downloaded-albums view or a file player's audio list, its rows play directly.
//! Discover keeps CC0 recordings from Openverse and offers a save action on the credits screen.
//! Download link accepts a direct URL the owner has permission to save and validates the audio.
//! Downloads live in Tune Drift's private storage and are listed from disk at launch.

mod catalog;
mod library;
mod playback;

use catalog::{Batch, CatalogError, Source, Track, MODES};
use playback::{Playback, State};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use violet::device::{FOCUS_LOST, LIFECYCLE, TOUCH_DOWN, TOUCH_MOVE, TOUCH_UP};
use violet::faceplate::{self as fp, studio as st, Typography};
use violet::keyboard::{self, Key, Keyboard};
use violet::{Canvas, Fonts, Screen};

const TITLE: &str = "Tune Drift";
const PAGE_SIZE: usize = 4;
const ROW_TOP: f32 = 274.0;
const ROW_HEIGHT: f32 = 64.0;
const MORE_TOP: f32 = 544.0;
const TABS: [&str; 3] = ["Library", "Favorites", "Discover"];
const MAX_LINK: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Panel { #[default] Library, Favorites, Discover }

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Detail { #[default] None, Recording, Link, Categories }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Panel(Panel), Categories, Favorite(usize), LikeCurrent, Mode(usize), Discover, Row(usize), Details, Back, Toggle,
    Next, More, Previous, Link, SubmitLink, SaveRecording, RemoveRecording,
}

#[derive(Default)]
struct Shelf {
    tracks: Vec<Track>,
    next_page: u32,
    offset: usize,
    starter: bool,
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
    keys: Keyboard,
    download: Option<Receiver<Result<(), library::DownloadError>>>,
    download_note: Option<&'static str>,
    library_error: bool,
    confirm_remove: bool,
    remove_failed: bool,
    mode: usize,
    shelves: [Shelf; MODES.len()],
    loading: Option<Receiver<Result<Batch, CatalogError>>>,
    retry_after: Option<Instant>,
    note: Option<&'static str>,
    queue_mode: usize,
    current: Option<Track>,
    successor: Option<Source>,
    skipped: Option<String>,
    player: Option<Playback>,
    elapsed_seconds: u64,
}

impl App {
    fn shelf(&self) -> &Shelf {
        self.list(self.panel, self.mode)
    }

    fn list(&self, panel: Panel, mode: usize) -> &Shelf {
        match panel {
            Panel::Library => &self.local,
            Panel::Favorites => &self.favorites,
            Panel::Discover => &self.shelves[mode],
        }
    }

    fn saved(&mut self) -> &mut Shelf {
        if self.panel == Panel::Favorites { &mut self.favorites } else { &mut self.local }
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
        if self.favorites.offset >= self.favorites.tracks.len() {
            self.favorites.offset = self.favorites.offset.saturating_sub(PAGE_SIZE);
        }
        if self.panel == Panel::Favorites { self.follow_visible_track(); }
    }

    fn refresh_library(&mut self) {
        match library::tracks() {
            Ok(tracks) => {
                self.library_error = false;
                if self.local.offset >= tracks.len() { self.local.offset = 0; }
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
        if self.detail != Detail::Link || self.download.is_some() { return; }
        if key == Key::Go {
            self.action(Action::SubmitLink);
        } else if self.keys.press(key, &mut self.link, MAX_LINK) {
            self.download_note = None;
        }
    }

    fn keep_discovery_available(&mut self, message: &'static str) {
        if self.shelves[self.mode].tracks.is_empty() {
            let tracks = catalog::starter(self.mode);
            self.shelves[self.mode] = Shelf { starter: !tracks.is_empty(), tracks, ..Shelf::default() };
        }
        self.note = Some(message);
    }

    fn discover(&mut self, page: u32) {
        if self.loading.is_some() { return; }
        if self.retry_after.is_some_and(|until| Instant::now() < until) {
            self.keep_discovery_available("Openverse is temporarily limiting searches.");
            return;
        }
        let (send, result) = mpsc::channel();
        let mode = self.mode;
        self.loading = Some(result);
        self.note = None;
        thread::spawn(move || {
            let _ = send.send(catalog::discover(mode, page, catalog::seed()));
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
                        self.note = batch.tracks.is_empty().then_some("No CC0 tracks in this batch. Try another.");
                        if !batch.tracks.is_empty() {
                            self.shelves[self.mode] = Shelf { tracks: batch.tracks, next_page: batch.next_page, ..Shelf::default() };
                            self.follow_visible_track();
                        }
                    }
                    Err(CatalogError::Permission) => self.note = Some("Allow internet access in VioletOS to discover music."),
                    Err(CatalogError::Offline) => self.note = Some("Couldn’t connect. Check Wi-Fi and try again."),
                    Err(CatalogError::Busy(retry)) => {
                        self.retry_after = Some(Instant::now() + retry);
                        self.keep_discovery_available("Openverse is temporarily limiting searches.");
                    }
                    Err(CatalogError::Unavailable) => self.keep_discovery_available("Openverse is temporarily unavailable."),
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
                            self.local.offset = 0;
                            self.link.clear();
                        }
                    }
                    Err(error) => self.download_note = Some(error.message()),
                }
            }
        }
        if let Some(player) = self.player.as_mut() {
            let changed = player.update();
            dirty |= changed;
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
        &self.list(self.queue_panel, self.queue_mode).tracks
    }

    fn select_list(&mut self) {
        self.queue_panel = self.panel;
        self.queue_mode = self.mode;
        self.successor = None;
        self.failures = 0;
        self.skipped = None;
    }

    fn follow_visible_track(&mut self) {
        if let Some(current) = self.track() {
            let shelf = self.shelf();
            if shelf.tracks.iter().skip(shelf.offset).take(PAGE_SIZE).any(|t| t.source == current.source) {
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
        let offset = index / PAGE_SIZE * PAGE_SIZE;
        match self.queue_panel {
            Panel::Discover => self.shelves[self.queue_mode].offset = offset,
            Panel::Library => self.local.offset = offset,
            Panel::Favorites => self.favorites.offset = offset,
        }
        self.restart();
    }

    fn restart(&mut self) {
        self.player = None;
        self.confirm_remove = false;
        self.remove_failed = false;
        self.elapsed_seconds = 0;
        self.player = self.track().cloned().map(Playback::start);
    }

    fn action(&mut self, action: Action) {
        match action {
            Action::Categories => self.detail = Detail::Categories,
            Action::Favorite(index) => {
                if let Some(t) = self.shelf().tracks.get(index).cloned() { self.favorite(t); }
            }
            Action::LikeCurrent => {
                if let Some(t) = self.track().cloned() { self.favorite(t); }
            }
            Action::Panel(panel) => {
                self.panel = panel;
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
            Action::Mode(mode) if self.loading.is_none() => {
                self.detail = Detail::None;
                self.mode = mode;
                self.note = None;
                if self.shelf().tracks.is_empty() { self.discover(self.shelf().next_page.max(1)); }
            }
            Action::Discover => self.discover(self.shelf().next_page.max(1)),
            Action::Row(index) if index < self.shelf().tracks.len() => {
                self.select_list();
                if self.track().is_some_and(|track| track.source == self.shelf().tracks[index].source) {
                    self.action(Action::Toggle);
                } else {
                    self.play(index);
                }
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
            Action::Previous => self.saved().offset = self.shelf().offset.saturating_sub(PAGE_SIZE),
            Action::More if self.panel != Panel::Discover => self.saved().offset += PAGE_SIZE,
            Action::More if self.shelf().offset + PAGE_SIZE < self.shelf().tracks.len() => self.shelves[self.mode].offset += PAGE_SIZE,
            Action::More => self.discover(self.shelf().next_page.max(1)),
            Action::Next if self.upcoming().is_some() => {
                self.detail = Detail::None;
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
        if matches!(action, Action::Panel(_) | Action::Mode(_) | Action::More | Action::Previous) {
            self.follow_visible_track();
        }
    }

    fn hit(&self, pos_x: i32, pos_y: i32) -> Option<Action> {
        let x = pos_x as f32 / fp::SCALE;
        let y = pos_y as f32 / fp::SCALE;
        if self.detail != Detail::None && (8.0..72.0).contains(&x) && (30.0..90.0).contains(&y) {
            return Some(Action::Back);
        }
        if self.detail == Detail::Categories {
            return (0..MODES.len()).find(|&i| {
                let [left, top, w, h] = category_rect(i);
                (left..left+w).contains(&x) && (top..top+h).contains(&y)
            }).map(Action::Mode);
        }
        if self.detail == Detail::Link {
            return (self.download.is_none() && (12.0..348.0).contains(&x) && (324.0..387.0).contains(&y))
                .then_some(Action::SubmitLink);
        }
        if self.track().is_some() {
            if (680.0..743.0).contains(&y) && (12.0..348.0).contains(&x) {
                return if x < 230.0 { Some(Action::Toggle) }
                    else if x >= 234.0 && self.upcoming().is_some() { Some(Action::Next) }
                    else { None };
            }
            if self.detail == Detail::None && (602.0..668.0).contains(&y) && (8.0..352.0).contains(&x) {
                return Some(Action::Details);
            }
        }
        if self.detail == Detail::Recording {
            if (12.0..348.0).contains(&x) && (90.0..146.0).contains(&y) { return Some(Action::LikeCurrent); }
            if (12.0..348.0).contains(&x) && (454.0..517.0).contains(&y) {
                return match &self.track()?.source {
                    Source::Freesound { .. } if self.download.is_none() => Some(Action::SaveRecording),
                    Source::Local(_) => Some(Action::RemoveRecording),
                    _ => None,
                };
            }
            return None;
        }
        if (102.0..158.0).contains(&y) && (12.0..348.0).contains(&x) {
            let panel = [Panel::Library, Panel::Favorites, Panel::Discover][st::place_at(x, TABS.len()).min(2)];
            return Some(Action::Panel(panel));
        }
        if (174.0..237.0).contains(&y) && (12.0..348.0).contains(&x) {
            return match self.panel {
                Panel::Library => Some(Action::Link),
                Panel::Discover if self.loading.is_none() => Some(Action::Categories),
                _ => None,
            };
        }
        let shelf = self.shelf();
        if self.panel == Panel::Discover && self.loading.is_some() { return None; }
        if self.panel == Panel::Discover && shelf.tracks.is_empty()
            && (414.0..477.0).contains(&y) && (16.0..344.0).contains(&x)
        {
            return Some(Action::Discover);
        }
        if (8.0..352.0).contains(&x) {
            let stride = ROW_HEIGHT + st::gap();
            for slot in 0..PAGE_SIZE {
                let row_y = ROW_TOP + slot as f32 * stride;
                if shelf.offset + slot < shelf.tracks.len() && (row_y..row_y + ROW_HEIGHT).contains(&y) {
                    return Some(if x >= 298.0 { Action::Favorite(shelf.offset + slot) } else { Action::Row(shelf.offset + slot) });
                }
            }
            if (MORE_TOP..MORE_TOP + 52.0).contains(&y) {
                match self.panel {
                    Panel::Library | Panel::Favorites if (12.0..176.0).contains(&x) && shelf.offset > 0 => return Some(Action::Previous),
                    Panel::Library | Panel::Favorites if (184.0..348.0).contains(&x) && shelf.offset + PAGE_SIZE < shelf.tracks.len() => return Some(Action::More),
                    Panel::Discover if !shelf.tracks.is_empty() => return Some(Action::More),
                    _ => {}
                }
            }
        }
        None
    }
}

fn category_rect(index: usize) -> [f32; 4] {
    [12.0 + 172.0 * (index % 2) as f32, 115.0 + 92.0 * (index / 2) as f32, 164.0, 78.0]
}

fn key(canvas: &mut Canvas, fonts: &Typography, rect: [f32; 4], label: &str, dark: bool, held: bool) {
    let [x, y, width, height] = rect;
    st::key(canvas, fonts, x, y, width, height, label, dark, if held { 1.0 } else { 0.0 }, 0.0, |_, _, _, _, _| {});
}

fn time(seconds: u64) -> String { format!("{}:{:02}", seconds / 60, seconds % 60) }

fn draw(canvas: &mut Canvas, fonts: &Typography, key_fonts: &Fonts, app: &App, held: Option<Action>) {
    st::page(canvas);
    let title = match app.detail {
        Detail::None => TITLE,
        Detail::Recording => "Recording",
        Detail::Link => "Download link",
        Detail::Categories => "Categories",
    };
    st::name(canvas, fonts, title, st::NAME_TOP);
    let pressed = |action| held == Some(action);
    if app.detail != Detail::None {
        let bg = if pressed(Action::Back) { st::PRESSED } else { st::TILE };
        canvas.round_rect(st::rect(12.0, 38.0, 44.0, 44.0), st::KEY_RADIUS * fp::SCALE, bg);
        fp::icon(canvas, "chevron-left", 26.0, 52.0, 16.0, st::INK);
    }
    if app.detail == Detail::Categories {
        for (i, name) in MODES.iter().enumerate() {
            key(canvas, fonts, category_rect(i), name, i == app.mode, pressed(Action::Mode(i)));
        }
        fp::home_indicator(canvas);
        return;
    }
    if app.detail == Detail::Link {
        st::row(canvas, fonts, 126.0, 86.0, "Direct MP3 or WAV link", &link_preview(fonts, &app.link), st::TILE_INK, 0.0, 0.0);
        st::words(canvas, fonts, "Download only audio you have", 26.0, 238.0, 306.0, st::TILE_INK);
        st::words(canvas, fonts, "permission to save.", 26.0, 261.0, 306.0, st::TILE_INK);
        if app.download.is_none() {
            key(canvas, fonts, [12.0, 324.0, 336.0, 63.0], "Download audio", true, pressed(Action::SubmitLink));
            app.keys.draw(canvas, key_fonts);
        }
        download_status(canvas, fonts, app, 404.0);
        fp::home_indicator(canvas);
        return;
    }
    if app.detail == Detail::Recording {
        if let Some(track) = app.track() {
            let liked = app.is_favorite(track);
            key(canvas, fonts, [12., 90., 336., 56.], if liked { "Remove from favorites" } else { "Add to favorites" }, liked, pressed(Action::LikeCurrent));
            st::row(canvas, fonts, 152.0, 86.0, &track.title, &track.creator, st::TILE_INK, 0.0, 0.0);
            if let Source::Freesound { id, .. } = &track.source {
                st::row(canvas, fonts, 244.0, 86.0, "CC0 1.0", "Shared under a public domain dedication", st::TILE_INK, 0.0, 0.0);
                st::row(canvas, fonts, 336.0, 86.0, "Freesound via Openverse", &format!("freesound.org/s/{id}"), st::TILE_INK, 0.0, 0.0);
                if app.download.is_none() {
                    key(canvas, fonts, [12.0, 454.0, 336.0, 63.0], "Save for offline", false, pressed(Action::SaveRecording));
                }
                download_status(canvas, fonts, app, 530.0);
            } else {
                let word = if app.confirm_remove { "Confirm remove download" } else { "Remove download" };
                key(canvas, fonts, [12.0, 454.0, 336.0, 63.0], word, false, pressed(Action::RemoveRecording));
                if app.remove_failed {
                    st::words(canvas, fonts, "Couldn’t remove this file.", 26.0, 530.0, 308.0, st::TILE_INK);
                }
            }
        }
    } else {
        let shelf = app.shelf();
        let tab = app.panel as usize;
        st::places(canvas, fonts, 102.0, &TABS, tab as f32, tab);
        if app.panel != Panel::Discover {
            if app.panel == Panel::Favorites {
                let count = shelf.tracks.len();
                let text = match count { 0 => "Tap a heart to save a track".into(), 1 => "1 favorite".into(), _ => format!("{count} favorites") };
                st::row(canvas, fonts, 174., 63., &text, "Plays in order, then repeats", st::TILE_INK, 0., 0.);
            } else {
                key(canvas, fonts, [12.0, 174.0, 336.0, 63.0], "Download from a link", app.track().is_none(), pressed(Action::Link));
                download_status(canvas, fonts, app, 246.0);
                if shelf.tracks.is_empty() {
                    st::row(canvas, fonts, ROW_TOP, 86.0,
                        if app.library_error { "Can’t open the library" } else { "No downloads yet" },
                        if app.library_error { "Tap Library to try again" } else { "Save audio to listen offline" },
                        st::TILE_INK, 0.0, 0.0);
                }
            }
            if shelf.offset > 0 {
                key(canvas, fonts, [12.0, MORE_TOP, 164.0, 52.0], "Previous page", false, pressed(Action::Previous));
            }
            if shelf.offset + PAGE_SIZE < shelf.tracks.len() {
                key(canvas, fonts, [184.0, MORE_TOP, 164.0, 52.0], "Next page", false, pressed(Action::More));
            }
        } else {
            key(canvas, fonts, [12., 174., 336., 63.], &format!("Categories · {}", MODES[app.mode]), false, pressed(Action::Categories));
            let caption = if shelf.starter && app.note.is_some() { "Starter picks · Live search paused" }
                else if shelf.starter { "Starter picks · Freesound" }
                else if app.mode == 3 { "AI search · Matches may vary" }
                else { "Freesound via Openverse" };
            let caption = app.note.filter(|_| !shelf.starter && !shelf.tracks.is_empty()).unwrap_or(caption);
            st::words(canvas, fonts, caption, st::EDGE + st::IN, 246.0, 306.0, st::TILE_INK);
            if shelf.tracks.is_empty() {
                let line = if app.loading.is_some() { "Looking for music…" } else { "Discover new music" };
                st::row(canvas, fonts, ROW_TOP, 86.0, line, "CC0 recordings · No account needed", st::TILE_INK, 0.0, 0.0);
                if app.loading.is_none() {
                    key(canvas, fonts, [16.0, 414.0, 328.0, 63.0], "Discover music", app.track().is_none(), pressed(Action::Discover));
                }
                if let Some(note) = app.note {
                    st::words(canvas, fonts, note, st::EDGE + st::IN, 496.0, 306.0, st::TILE_INK);
                }
            } else {
                let label = if app.loading.is_some() { "Finding more…" }
                    else if shelf.starter && shelf.offset + PAGE_SIZE >= shelf.tracks.len() { "Try live search" }
                    else { "More discoveries" };
                key(canvas, fonts, [12.0, MORE_TOP, 336.0, 52.0], label, false, pressed(Action::More));
            }
        }
        for (slot, track) in shelf.tracks.iter().skip(shelf.offset).take(PAGE_SIZE).enumerate() {
            let index = shelf.offset + slot;
            let current = app.track().is_some_and(|active| active.source == track.source);
            let y = ROW_TOP + (ROW_HEIGHT + st::gap()) * slot as f32;
            let trail = if current || track.duration > 0 { 105.0 } else { 52.0 };
            st::row(canvas, fonts, y, ROW_HEIGHT, &track.title, &track.creator, st::TILE_INK, trail,
                if pressed(Action::Row(index)) { 1.0 } else { 0.0 });
            let liked = app.is_favorite(track);
            if liked || pressed(Action::Favorite(index)) {
                canvas.round_rect(st::rect(304., y + 13., 38., 38.), 19. * fp::SCALE, st::INK);
            }
            fp::icon(canvas, "heart", 313., y + 22., 20., if liked || pressed(Action::Favorite(index)) { 0xffffffff } else { st::INK });
            if current {
                st::words(canvas, fonts, "Now", 252.0, y + 22.0, 44.0, st::INK);
            } else if track.duration > 0 {
                st::words(canvas, fonts, &time(track.duration / 1000), 248.0, y + 22.0, 48.0, st::TILE_INK);
            }
        }
    }
    if let Some(error) = app.favorite_error {
        st::words(canvas, fonts, error, 20., 749., 320., st::INK);
    }
    if let Some(track) = app.track() {
        let state = app.player.as_ref().map(|player| player.state);
        let (status, button) = match state {
            Some(State::Loading) => ("Opening audio…".to_owned(), "Cancel"),
            Some(State::Playing) => (time(app.elapsed_seconds), "Pause"),
            Some(State::Paused) => (format!("Paused · {}", time(app.elapsed_seconds)), "Resume"),
            Some(State::Ended) => (format!("Finished · {}", time(app.elapsed_seconds)), "Replay"),
            Some(State::Failed) => ("Couldn’t play this recording".to_owned(), "Try again"),
            None => ("Ready to play".to_owned(), "Play"),
        };
        st::row(canvas, fonts, 602.0, 66.0, &track.title, &status, st::TILE_INK,
            if app.detail == Detail::Recording { 0.0 } else { 35.0 }, if pressed(Action::Details) { 1.0 } else { 0.0 });
        if app.detail == Detail::None { fp::icon(canvas, "chevron-right", 316.0, 626.0, 15.0, st::INK); }
        key(canvas, fonts, [12.0, 680.0, 218.0, st::KEY_H], button, true, pressed(Action::Toggle));
        if let Some(next) = app.upcoming() {
            if app.favorite_error.is_none() && app.detail == Detail::None {
                let line = match &app.skipped {
                    Some(title) => format!("Unavailable · Skipped {title}"),
                    None => format!("Up next · {}", next.title),
                };
                st::words(canvas, fonts, &line, 20., 749., 320., st::INK);
            }
            key(canvas, fonts, [234.0, 680.0, 114.0, st::KEY_H], "Next", false, pressed(Action::Next));
        }
    }
    fp::home_indicator(canvas);
}

fn download_status(canvas: &mut Canvas, fonts: &Typography, app: &App, y: f32) {
    let status = if app.download.is_some() { Some("Downloading audio…") } else { app.download_note };
    if let Some(status) = status {
        st::words(canvas, fonts, status, st::EDGE + st::IN, y, 306.0, st::TILE_INK);
    }
}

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
    let mut held = None;
    let mut on_keys = false;
    let mut focused = true;
    let mut dirty = true;
    loop {
        dirty |= app.update();
        let entering_link = app.detail == Detail::Link && app.download.is_none();
        if focused && entering_link {
            let (keys, changed) = app.keys.tick();
            dirty |= changed || !keys.is_empty();
            for key in keys { app.key_input(key); }
        }
        if focused && dirty {
            draw(&mut canvas, &fonts, &key_fonts, &app, held);
            screen.show_all(&canvas);
            dirty = false;
        }
        let timeout = if entering_link {
            Duration::from_millis(35)
        } else if app.download.is_some() || app.loading.is_some() || app.player.as_ref().is_some_and(|player| matches!(player.state, State::Loading | State::Playing)) {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(60)
        };
        match events.recv_timeout(timeout) {
            Ok(event) if event.focus_gained() => { focused = true; app.refresh_library(); dirty = true; }
            Ok(event) if event.kind == LIFECYCLE && event.value == FOCUS_LOST => {
                focused = false;
                held = None;
                on_keys = false;
                app.keys.cancel();
            }
            Ok(event) if event.config_changed() => { fp::refresh(); dirty = true; }
            Ok(event) if focused => {
                if entering_link {
                    if let Some(key) = keyboard::from_event(&event) {
                        app.key_input(key);
                        dirty = true;
                        continue;
                    }
                    if event.kind == TOUCH_DOWN { on_keys = event.y >= keyboard::TOP; }
                    if on_keys && matches!(event.kind, TOUCH_DOWN | TOUCH_MOVE | TOUCH_UP) {
                        let keys = app.keys.touch(event.kind, event.x, event.y, &app.link);
                        for key in keys { app.key_input(key); }
                        if event.kind == TOUCH_UP { on_keys = false; }
                        dirty = true;
                        continue;
                    }
                }
                match event.kind {
                    TOUCH_DOWN => {
                        held = app.hit(event.x, event.y);
                        dirty = true;
                    }
                    TOUCH_MOVE if held.is_some() && app.hit(event.x, event.y) != held => {
                        held = None;
                        dirty = true;
                    }
                    TOUCH_UP => {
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
        assert_eq!(app.local.offset, 4);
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
        app.shelves[0].tracks = rows("ABC");
        app.shelves[1].tracks = rows("DBE");
        app.action(Action::Row(1));
        app.action(Action::Mode(1));
        assert_eq!(app.upcoming().unwrap().title, "E");
        app.action(Action::Next);
        assert_eq!(title(&app), "E");
        app.shelves[1].tracks = rows("FGH");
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
    fn category_buttons_and_hearts_are_distinct() {
        let mut app = App { panel: Panel::Discover, detail: Detail::Categories, ..App::default() };
        for i in 0..MODES.len() {
            let [x, y, w, h] = category_rect(i);
            assert!(app.hit(((x+w/2.)*fp::SCALE) as i32, ((y+h/2.)*fp::SCALE) as i32) == Some(Action::Mode(i)));
        }
        app.detail = Detail::None;
        app.shelves[0].tracks = catalog::starter(0);
        assert!(app.hit(640, 600) == Some(Action::Favorite(0)));
        assert!(app.hit(180, 600) == Some(Action::Row(0)));
        let data = serde_json::to_vec(&app.shelves[0].tracks).unwrap();
        app.favorites.tracks = serde_json::from_slice(&data).unwrap();
        assert!(app.is_favorite(&app.shelves[0].tracks[0]));
    }
}
