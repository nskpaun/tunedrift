//! Tune Drift keeps downloaded songs ready to play when the owner is offline.
//! The Library leads with locally saved tracks, with playback controls within reach.
//! Like a downloaded-albums view or a file player's audio list, its rows play directly.
//! Discover lists public releases from the Swim Club Audius profile.
//! Download link accepts a direct URL the owner has permission to save and validates the audio.
//! Downloads live in Tune Drift's private storage and are listed from disk at launch.

mod stage;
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
const ROW_TOP: f32 = 274.0;
const ROW_HEIGHT: f32 = 64.0;
const PLAYER_TOP: f32 = 596.0;
const LIST_BOTTOM: f32 = 746.0;
const TABS: [&str; 3] = ["Library", "Favorites", "Discover"];
const MAX_LINK: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Panel { #[default] Library, Favorites, Discover }

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Detail { #[default] None, Recording, Link }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Panel(Panel), Favorite(usize), LikeCurrent, Discover, Row(usize), Details, Back, Toggle,
    Next, Link, SubmitLink, SaveRecording, RemoveRecording,
}

struct Shelf {
    tracks: Vec<Track>,
    next_page: u32,
    scroll: fp::scroll::Scroller,
}

impl Default for Shelf {
    fn default() -> Self {
        Self { tracks: Vec::new(), next_page: 1, scroll: fp::scroll::Scroller::new(1., 0.) }
    }
}

impl Shelf {
    fn stride() -> f32 { ROW_HEIGHT + st::gap() }

    fn limit(&self, height: f32) -> f32 {
        (self.tracks.len() as f32 * Self::stride() - st::gap() - height).max(0.)
    }

    fn visible(&self, height: f32) -> std::ops::Range<usize> {
        let y = self.scroll.shown();
        let start = (y / Self::stride()).floor() as usize;
        let end = ((y + height) / Self::stride()).ceil() as usize;
        start.min(self.tracks.len())..end.min(self.tracks.len())
    }

    fn append(&mut self, batch: Batch) {
        for track in batch.tracks {
            if !self.tracks.iter().any(|old| old.source == track.source) {
                self.tracks.push(track);
            }
        }
        self.next_page = batch.next_page;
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
        (if self.current.is_some() { PLAYER_TOP } else { LIST_BOTTOM }) - ROW_TOP
    }

    fn list_frame(&mut self, now: Instant) -> bool {
        if self.detail != Detail::None { return false; }
        let height = self.list_height();
        let limit = self.shelf().limit(height);
        let scroll = &mut self.shelf_mut().scroll;
        scroll.resize(height, limit);
        let changed = scroll.step(now);
        let near_end = scroll.offset() >= limit - 2. * Shelf::stride();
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
            if shelf.tracks[shelf.visible(self.list_height())].iter().any(|t| t.source == current.source) {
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
            Action::Panel(panel) => {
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
                self.detail = Detail::Recording;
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
        let x = pos_x as f32 / fp::SCALE;
        let y = pos_y as f32 / fp::SCALE;
        if self.detail != Detail::None && (8.0..72.0).contains(&x) && (30.0..90.0).contains(&y) {
            return Some(Action::Back);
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
            if (12.0..348.0).contains(&x) && (512.0..570.0).contains(&y) {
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
                Panel::Discover if self.loading.is_none() => Some(Action::Discover),
                _ => None,
            };
        }
        let shelf = self.shelf();
        if self.panel == Panel::Discover && self.loading.is_some() && self.loading_page == 1 { return None; }
        if self.panel == Panel::Discover && shelf.tracks.is_empty()
            && (414.0..477.0).contains(&y) && (16.0..344.0).contains(&x)
        {
            return Some(Action::Discover);
        }
        if (8.0..352.0).contains(&x) && (ROW_TOP..ROW_TOP + self.list_height()).contains(&y) {
            let at = y - ROW_TOP + shelf.scroll.shown();
            let index = (at / Shelf::stride()) as usize;
            if at >= 0. && index < shelf.tracks.len() && at % Shelf::stride() < ROW_HEIGHT {
                return Some(if x >= 298.0 { Action::Favorite(index) } else { Action::Row(index) });
            }
        }
        None
    }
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
        Detail::Recording => "Now playing",
        Detail::Link => "Download link",
    };
    st::name(canvas, fonts, title, st::NAME_TOP);
    let pressed = |action| held == Some(action);
    if app.detail != Detail::None {
        let bg = if pressed(Action::Back) { st::PRESSED } else { st::TILE };
        canvas.round_rect(st::rect(12.0, 38.0, 44.0, 44.0), st::KEY_RADIUS * fp::SCALE, bg);
        fp::icon(canvas, "chevron-left", 26.0, 52.0, 16.0, st::INK);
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
            let club = matches!(track.source, Source::Audius { .. }) || track.creator == "Swim Club · Glass Orchard";
            stage::show(canvas, app.cover.as_ref(), app.player.as_ref(), club);
            if let Source::Freesound { id, .. } = &track.source {
                st::words(canvas, fonts, &format!("CC0 · freesound.org/s/{id}"), 20., 569., 320., st::INK);
                if app.download.is_none() {
                    key(canvas, fonts, [12.0, 512.0, 336.0, 54.0], "Save for offline", false, pressed(Action::SaveRecording));
                }
                download_status(canvas, fonts, app, 569.0);
            } else if let Source::Audius { .. } = &track.source {
                st::row(canvas, fonts, 508.0, 82.0, "Swim Club on Audius", "audius.co/swimclub", st::TILE_INK, 0.0, 0.0);
            } else {
                if club && !app.remove_failed {
                    st::words(canvas, fonts, "Swim Club  /  Glass Orchard", 24., 569., 312., st::INK);
                }
                let word = if app.confirm_remove { "Confirm remove download" } else { "Remove download" };
                key(canvas, fonts, [12.0, 512.0, 336.0, 54.0], word, false, pressed(Action::RemoveRecording));
                if app.remove_failed {
                    st::words(canvas, fonts, "Couldn’t remove this file.", 26.0, 569.0, 308.0, st::TILE_INK);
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
        } else {
            key(canvas, fonts, [12., 174., 336., 63.], "Refresh · @swimclub", false, pressed(Action::Discover));
            let caption = if app.loading.is_some() { "Loading releases…" }
                else { app.note.unwrap_or("Swim Club on Audius") };
            st::words(canvas, fonts, caption, st::EDGE + st::IN, 246.0, 306.0, st::TILE_INK);
            if shelf.tracks.is_empty() {
                stage::banner(canvas, 277);
                if app.loading.is_none() {
                    key(canvas, fonts, [16.0, 414.0, 328.0, 63.0], "Check for releases", app.track().is_none(), pressed(Action::Discover));
                }
            }
        }
        let clip = canvas.clip();
        let height = app.list_height();
        canvas.set_clip(clip.intersect(st::rect(0., ROW_TOP, 360., height)));
        for index in shelf.visible(height) {
            let track = &shelf.tracks[index];
            let current = app.track().is_some_and(|active| active.source == track.source);
            let y = ROW_TOP + Shelf::stride() * index as f32 - shelf.scroll.shown();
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
        let limit = shelf.limit(height);
        if limit > 0. {
            let size = (height * height / (height + limit)).max(24.);
            let top = ROW_TOP + (height - size) * (shelf.scroll.shown() / limit).clamp(0., 1.);
            canvas.round_rect(st::rect(352., top, 3., size), 1.5 * fp::SCALE, st::TILE_INK);
        }
        canvas.set_clip(clip);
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
    let mut held = None;
    let mut list_down = None;
    let mut on_keys = false;
    let mut focused = true;
    let mut dirty = true;
    loop {
        dirty |= app.update();
        if focused { dirty |= app.list_frame(Instant::now()); }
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
        let timeout = if focused && app.detail == Detail::None && app.shelf().scroll.moving() {
            Duration::from_millis(16)
        } else if entering_link {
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
                list_down = None;
                app.shelf_mut().scroll.cancel(Instant::now());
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
                let now = Instant::now();
                let stamp = fp::scroll::stamp(event.t_us, now);
                let y = event.y as f32 / fp::SCALE;
                match event.kind {
                    TOUCH_DOWN => {
                        held = app.hit(event.x, event.y);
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
        app.releases.scroll.set(5. * Shelf::stride() + 10.);
        assert!(app.hit(180, 600) == Some(Action::Row(5)));
        assert!(app.hit(640, 600) == Some(Action::Favorite(5)));
        assert!(app.hit(180, 540).is_none());
        assert!(app.hit(180, 1500).is_none());
        app.action(Action::Panel(Panel::Favorites));
        assert_eq!(app.shelf().scroll.offset(), 0.);
        app.action(Action::Panel(Panel::Discover));
        assert!(app.loading.is_none());
        assert!(app.hit(180, 600) == Some(Action::Row(5)));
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
    fn heart_and_row_are_distinct() {
        let mut app = App { panel: Panel::Discover, ..App::default() };
        app.releases.tracks = rows("ABC");
        assert!(app.hit(640, 600) == Some(Action::Favorite(0)));
        assert!(app.hit(180, 600) == Some(Action::Row(0)));
        let data = serde_json::to_vec(&app.releases.tracks).unwrap();
        app.favorites.tracks = serde_json::from_slice(&data).unwrap();
        assert!(app.is_favorite(&app.releases.tracks[0]));
    }
}
