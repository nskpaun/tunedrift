//! Poolside. The feed, search and touch targets share logical point coordinates.
use super::*;

const BG: u32 = 0xff081918;
const INK: u32 = 0xfff4fcf6;
const MINT: u32 = 0xffa1f5d7;
const DIM: u32 = 0xffa2b9b3;
const TILE: u32 = 0xff22453f;
const ALERT: u32 = 0xffffb799;
const SCALE: f32 = fp::SCALE;
pub const COVER: f32 = 49.;
pub const COVER_RADIUS: f32 = 7.;

fn style(size: f32, strong: bool) -> fp::Style {
    fp::Style { size, line: size + 5., weight: if strong { 500 } else { 400 },
        mono: false, tracking_em: if size >= 20. { -0.035 } else { -0.01 }, uppercase: false }
}

struct View<'a> {
    c: &'a mut Canvas,
    f: &'a Typography,
    held: Option<Action>,
}

impl View<'_> {
    fn text(&mut self, s: &str, x: f32, y: f32, w: f32, size: f32, color: u32, bold: bool) {
        fp::parts::clip(self.c, self.f, style(size, bold), s, x, y, w, color);
    }

    fn center(&mut self, s: &str, cx: f32, y: f32, w: f32, size: f32, color: u32) {
        fp::parts::one_line_mid(self.c, self.f, style(size, true), s, cx-w/2., cx+w/2., y, color);
    }

    fn tile(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        self.c.round_rect(st::rect(x,y,w,h),r*SCALE,color);
    }

    fn disk(&mut self, x: f32, y: f32, r: f32, color: u32) {
        self.c.circle(x*SCALE,y*SCALE,r*SCALE,color);
    }

    fn icon(&mut self, name: &str, x: f32, y: f32, side: f32, color: u32) {
        fp::icon(self.c,name,x-side/2.,y-side/2.,side,color);
    }

    fn wave(&mut self, x: f32, cy: f32, color: u32) {
        for (i,h) in [8.,18.,12.,21.,7.].into_iter().enumerate() {
            self.tile(x+i as f32*4.7,cy-h/2.,2.4,h,1.2,color);
        }
    }

    fn heart(&mut self, x: f32, y: f32, liked: bool) {
        if liked {
            // A filled heart built from two lobes and a tapered point.
            for side in [-1., 1.] { self.disk(x+side*4.05,y-3.,5.25,MINT); }
            let points = [[x-8.25,y],[x+8.25,y],[x,y+8.4]];
            self.c.triangle(points.map(|[a,b]| [a*SCALE,b*SCALE]),MINT);
        } else { self.icon("heart",x,y,20.,DIM); }
    }

    fn play(&mut self, x: f32, y: f32, r: f32, state: Option<State>, action: Action) {
        self.disk(x,y,r,if self.held == Some(action) { DIM } else { MINT });
        match state {
            Some(State::Playing) => {
                for k in [-1.,1.] {
                    self.tile(x + k*r*0.17 - r*0.08, y-r*0.32, r*0.16, r*0.64, 1., BG);
                }
            }
            Some(State::Loading) => self.tile(x-5.,y-5.,10.,10.,2.,BG),
            _ => self.c.triangle([[x-r*0.23,y-r*0.38],[x+r*0.42,y],[x-r*0.23,y+r*0.38]]
                .map(|[a,b]| [a*SCALE,b*SCALE]),BG),
        }
    }

    fn picture(&mut self, pic: Option<&stage::Photo>, x:f32, y:f32, size:f32, r:f32) {
        if let Some(pic) = pic { pic.draw(self.c,x,y,size,size,r); }
        else {
            self.tile(x,y,size,size,r,TILE);
            self.icon("music",x+size/2.,y+size/2.,size*0.48,MINT);
        }
    }

    fn button(&mut self, title:&str, y:f32, action:Action) {
        self.tile(20.,y,320.,49.,18.,if self.held==Some(action) { MINT } else { TILE });
        self.center(title,180.,y+14.,300.,15.,if self.held==Some(action) { BG } else { INK });
    }

    fn progress(&mut self, app:&App, track:&Track, x:f32, y:f32, w:f32) {
        self.tile(x,y,w,2.5,1.2,0xff42645c);
        if track.duration > 0 {
            let part = (app.elapsed_seconds as f32 * 1000. / track.duration as f32).min(1.);
            if part > 0. { self.tile(x,y,w*part,2.5,1.2,MINT); }
        }
    }

    fn mini(&mut self, app:&App, track:&Track) {
        let state=app.player.as_ref().map(|p|p.state);
        let (album, art)=stage::release(track);
        self.tile(11.,637.,338.,68.,15.,if self.held==Some(Action::Details) {0xff305a51} else {TILE});
        self.picture(app.cover.as_ref().or(art),21.,647.,47.,6.);
        self.text(&track.title,80.,650.,164.,15.,INK,true);
        let info=match state {
            Some(State::Loading) => "Opening audio…",
            Some(State::Failed) => "Playback failed · Retry",
            Some(State::Paused) => "Paused",
            Some(State::Ended) => "Replay",
            None => "Ready to play",
            _ if matches!(track.source,Source::Audius{..}) => "Swim Club",
            _ => album,
        };
        self.text(info,80.,672.,166.,12.,DIM,false);
        if state==Some(State::Playing) { self.wave(251.,671.,MINT); }
        self.play(314.,671.,20.,state,Action::Toggle);
        self.progress(app,track,27.,701.,306.);
    }

    fn header(&mut self, app:&App, y:f32, count:usize) {
        let shelf=app.shelf();
        if app.editing || !app.query.is_empty() {
            self.text(&format!("{count} {} in {}", if count==1 { "match" } else { "matches" }, TABS[app.panel as usize]),20.,y+10.,320.,14.,DIM,false);
            return;
        }
        if app.panel == Panel::Discover {
            if let Some(pic)=stage::banner() { pic.draw(self.c,0.,y,360.,120.,0.); }
            self.disk(54.,y+114.,37.,BG);
            self.picture(stage::profile(),21.,y+81.,66.,33.);
            self.text("Swim Club",20.,y+147.,245.,34.,INK,true);
            self.text(&format!("@swimclub   /   {count} tracks"),21.,y+188.,245.,13.,DIM,false);
            if let Some(first) = shelf.tracks.first() {
                let state = app.track().filter(|t| t.source == first.source)
                    .and_then(|_| app.player.as_ref().map(|p| p.state));
                self.play(310., y+166., 27., state, Action::Row(0));
            }
            let label = if app.loading.is_some() { "Loading releases…" }
                else if shelf.alphabetical { "Tracks A–Z" } else { "Latest releases" };
            if let Some(note) = app.note {
                self.text(note,20.,y+225.,320.,12.,ALERT,false);
            } else {
                self.text(label,20.,y+220.,280.,18.,INK,true);
                if count>1 { self.icon("list",326.,y+237.,20.,if shelf.alphabetical { MINT } else { DIM }); }
            }
        } else {
            self.text(TABS[app.panel as usize],20.,y+12.,270.,34.,INK,true);
            let line = match app.panel {
                Panel::Library if app.library_error => "Can’t open your downloads".to_string(),
                Panel::Library if app.download.is_some() => "Downloading audio…".to_string(),
                Panel::Library => app.download_note.map(str::to_owned).unwrap_or_else(|| format!("{count} saved on this phone")),
                _ => format!("{count} saved tracks"),
            };
            self.text(&line,21.,y+60.,315.,14.,DIM,false);
        }
    }

    fn feed(&mut self,app:&App,indices:&[usize]) {
        let shelf=app.shelf();
        let offset=shelf.scroll.shown();
        let top=ROW_TOP-offset;
        let height=app.list_height();
        let clip=self.c.clip();
        self.c.set_clip(clip.intersect(st::rect(0.,ROW_TOP,360.,height)));
        // Text is set on whole points at rest, then moves with its row by whole device pixels.
        // Without this it steps two pixels at a time beside artwork that moves by one.
        let shift=self.c.shift_by(-fp::px(offset));
        if top+app.header()>=ROW_TOP { self.header(app,top,indices.len()); }
        if indices.is_empty() && !app.editing && app.query.is_empty() && app.panel!=Panel::Discover {
            let (line,icon) = if app.panel==Panel::Library { ("Tap + to download a song from a link","download") }
                else { ("Tap a heart to save a song here","heart") };
            let shift=self.c.shift_y();
            self.c.set_shift_y(0);
            self.icon(icon,180.,315.,45.,MINT);
            self.center(line,180.,365.,328.,15.,DIM);
            self.c.set_shift_y(shift);
        }
        for slot in app.visible(indices.len()) {
            let index=indices[slot];
            let track=&shelf.tracks[index];
            let current=app.track().is_some_and(|t|t.source==track.source);
            let y=top+app.header()+slot as f32*ROW_HEIGHT;
            let (album,art)=stage::release(track);
            if self.held==Some(Action::Row(index)) { self.tile(10.,y-4.,340.,57.,12.,TILE); }
            self.picture(art,20.,y,COVER,COVER_RADIUS);
            let width=if track.duration>0 {164.} else {210.};
            self.text(&track.title,82.,y+4.,width,15.,if current { MINT } else { INK },true);
            self.text(album,82.,y+25.,width,12.,DIM,false);
            if track.duration>0 { self.f.label_end(self.c,style(12.,false),&time(track.duration/1000),291.,y+16.,DIM); }
            self.heart(324.,y+24.,app.is_favorite(track) ^ (self.held==Some(Action::Favorite(index))));
        }
        self.c.set_shift_y(shift);
        let limit=app.limit(indices.len());
        if limit>0. && (shelf.scroll.moving() || shelf.scroll.tracking()) {
            let h=(height*height/(height+limit)).max(25.);
            self.tile(354.,ROW_TOP+(height-h)*(offset/limit).clamp(0.,1.),2.,h,1.,DIM);
        }
        self.c.set_clip(clip);
    }

    fn home(&mut self, app:&App, key_fonts:&Fonts, rows:&[usize]) {
        if app.editing || !app.query.is_empty() {
            self.tile(14.,36.,332.,44.,16.,TILE);
            self.icon("search",36.,58.,18.,MINT);
            self.text(if app.query.is_empty() { "Search tracks or albums" } else { &app.query },55.,48.,235.,15.,INK,false);
            self.center("×",321.,42.,35.,24.,INK);
        } else {
            self.wave(20.,58.,MINT);
            self.text(TITLE,53.,44.,195.,22.,INK,true);
            match app.panel {
                Panel::Discover => self.icon("refresh",279.,58.,19.,DIM),
                Panel::Library => self.icon("plus",279.,58.,21.,MINT),
                Panel::Favorites => (),
            }
            self.icon("search",327.,58.,21.,INK);
        }
        self.feed(app,rows);
        if app.editing { app.keys.draw(self.c,key_fonts); return; }
        if let Some(track)=app.track() { self.mini(app,track); }
        if let Some(error)=app.favorite_error {
            self.tile(12.,587.,336.,43.,12.,TILE);
            self.center(error,180.,599.,318.,13.,ALERT);
        }
        for (i,name) in ["library","heart","compass"].iter().enumerate() {
            let x=62.+118.*i as f32;
            let color=if app.panel as usize==i { MINT } else { DIM };
            if i == 0 {
                for dx in [-9., -4., 1.] { self.tile(x+dx,728.,1.8,16.,0.9,color); }
                self.c.line((x+5.)*SCALE,728.*SCALE,(x+9.)*SCALE,744.*SCALE,1.8*SCALE,color);
            } else { self.icon(name,x,736.,22.,color); }
            self.center(TABS[i],x,751.,110.,11.,color);
        }
    }

    fn detail(&mut self,app:&App,key_fonts:&Fonts) {
        self.icon("chevron-left",32.,58.,20.,INK);
        if app.detail==Detail::Link {
            self.center("Download a link",180.,47.,230.,17.,INK);
            self.text("Direct MP3 or WAV link",21.,118.,315.,16.,MINT,true);
            self.tile(18.,154.,324.,58.,14.,TILE);
            self.text(&link_preview(self.f,&app.link),28.,172.,300.,14.,INK,false);
            self.text("Only save recordings you have permission to use.",20.,232.,320.,12.,DIM,false);
            if app.download.is_none() {
                self.button("Download audio",285.,Action::SubmitLink);
                app.keys.draw(self.c,key_fonts);
            }
            if let Some(note)=app.download_note.or(app.download.is_some().then_some("Downloading…")) {
                self.text(note,20.,355.,320.,13.,DIM,false);
            }
            return;
        }
        let Some(track)=app.track() else {return};
        let state=app.player.as_ref().map(|p|p.state);
        let (album,art)=stage::release(track);
        self.center("Now playing",180.,47.,230.,16.,INK);
        self.heart(324.,58.,app.is_favorite(track));
        self.picture(app.cover.as_ref().or(art),43.,95.,274.,18.);
        self.text(&track.title,24.,392.,312.,23.,INK,true);
        self.text(if album == track.title { "Swim Club" } else { album },24.,427.,312.,14.,DIM,false);
        if let Some(p)=&app.player {
            for (i,amp) in p.peaks().iter().enumerate() {
                let h=1.5+22.*(*amp as f32/32768.).sqrt();
                self.tile(26.+i as f32*8.,482.-h,4.,h*2.,2.,MINT);
            }
        }
        self.progress(app,track,24.,521.,312.);
        self.text(&time(app.elapsed_seconds),24.,531.,75.,12.,DIM,false);
        if track.duration>0 { self.f.label_end(self.c,style(12.,false),&time(track.duration/1000),336.,531.,DIM); }
        self.play(180.,587.,31.,state,Action::Toggle);
        let line=match state {
            Some(State::Loading) => "Opening audio…".to_owned(),
            Some(State::Failed) => "Couldn’t play this track · Tap to retry".to_owned(),
            _ if app.skipped.is_some() => format!("Skipped {}",app.skipped.as_deref().unwrap_or("")),
            _ => app.upcoming().map(|n|format!("Swipe left for {}",n.title)).unwrap_or_default(),
        };
        self.center(&line,180.,632.,316.,13.,DIM);
        match &track.source {
            Source::Audius{..} => {
                self.picture(stage::profile(),24.,692.,48.,24.);
                self.text("Swim Club",85.,695.,245.,16.,INK,true);
                self.text("@swimclub on Audius",85.,718.,244.,13.,DIM,false);
            }
            Source::Local(_) => self.button(if app.confirm_remove { "Confirm remove download" } else { "Remove download" },683.,Action::RemoveRecording),
            Source::Freesound{id,..} => {
                self.button("Save for offline",683.,Action::SaveRecording);
                self.center(&format!("CC0 · freesound.org/s/{id}"),180.,737.,315.,12.,DIM);
            }
        }
        if let Some(note)=app.favorite_error.or(app.remove_failed.then_some("Couldn’t remove this file."))
            .or_else(||if matches!(track.source,Source::Freesound{..}) {app.download_note} else {None}) {
            self.center(note,180.,660.,315.,12.,ALERT);
        }
    }
}

/// `rows` is `app.results()`, worked out once for the frame.
pub fn draw(c:&mut Canvas, f:&Typography, key_fonts:&Fonts, app:&App, rows:&[usize], held:Option<Action>) {
    c.fill(c.bounds(),BG);
    let mut v=View{ c,f,held };
    if app.detail==Detail::None {v.home(app,key_fonts,rows)} else {v.detail(app,key_fonts)}
    fp::home_indicator(v.c);
}

pub fn hit(app:&App,x:f32,y:f32)->Option<Action> {
    if app.detail!=Detail::None {
        if x<64. && (30. ..86.).contains(&y) { return Some(Action::Back); }
        if app.detail==Detail::Link {
            return (app.download.is_none() && (285. ..334.).contains(&y) && (20. ..340.).contains(&x)).then_some(Action::SubmitLink);
        }
        if x>292. && (30. ..86.).contains(&y) {return Some(Action::LikeCurrent);}
        if (548. ..626.).contains(&y) && (139. ..221.).contains(&x) {return Some(Action::Toggle);}
        if (683. ..732.).contains(&y) && (20. ..340.).contains(&x) {
            return match app.track()?.source {
                Source::Local(_) => Some(Action::RemoveRecording),
                Source::Freesound{..} if app.download.is_none() => Some(Action::SaveRecording),
                _=>None,
            };
        }
        return None;
    }
    let searching=app.editing || !app.query.is_empty();
    if (30. ..ROW_TOP).contains(&y) {
        if searching {return Some(if x>294. {Action::ClearSearch} else {Action::Search});}
        if x>=304. {return Some(Action::Search);}
        if x>=254. {
            return match app.panel {
                Panel::Library=>Some(Action::Link),
                Panel::Discover if app.loading.is_none()=>Some(Action::Discover),
                _=>None,
            };
        }
    }
    if !app.editing {
        if (713. ..779.).contains(&y) {return Some(Action::Panel(if x<120. {Panel::Library} else if x<240. {Panel::Favorites} else {Panel::Discover}));}
        if app.current.is_some() && (PLAYER_TOP..706.).contains(&y) {
            return Some(if x>282. {Action::Toggle} else {Action::Details});
        }
    }
    if !(ROW_TOP..ROW_TOP+app.list_height()).contains(&y) {return None;}
    let pos=y-ROW_TOP+app.shelf().scroll.shown();
    if app.panel==Panel::Discover && !searching {
        if app.loading.is_some() && app.loading_page==1 {return None;}
        if x>=276. && (134. ..200.).contains(&pos) && !app.releases.tracks.is_empty() {return Some(Action::Row(0));}
        if x>=297. && (214. ..259.).contains(&pos) && app.releases.tracks.len()>1 && app.note.is_none() {return Some(Action::Sort);}
    }
    if pos<app.header() || !(8. ..352.).contains(&x) {return None;}
    let row=((pos-app.header())/ROW_HEIGHT) as usize;
    let index=if app.query.is_empty() {
        (row<app.shelf().tracks.len()).then_some(row)?
    } else { *app.results().get(row)? };
    Some(if x>=300. {Action::Favorite(index)} else {Action::Row(index)})
}
