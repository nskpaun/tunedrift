//! Cover art and a rolling window of actual stereo output peaks.
use super::{Canvas, Source};
use std::sync::OnceLock;

pub struct Photo {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

impl Photo {
    fn decode(data: &[u8]) -> Option<Self> {
        let mut decoder = jpeg_decoder::Decoder::new(data);
        decoder.set_max_decoding_buffer_size(8 << 20);
        decoder.read_info().ok()?;
        let size = decoder.info()?;
        if size.width > 4096 || size.height > 4096 { return None; }
        decoder.scale(400, 400).ok()?;
        let raw = decoder.decode().ok()?;
        let info = decoder.info()?;
        if info.pixel_format != jpeg_decoder::PixelFormat::RGB24 { return None; }
        let pixels = raw.chunks_exact(3).map(|rgb| u32::from_be_bytes([255,rgb[0],rgb[1],rgb[2]])).collect();
        Some(Self { width: info.width as usize, height: info.height as usize, pixels })
    }

    /// All images respect the list viewport, even while rows bounce past the top.
    pub fn draw(&self, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, radius: f32) {
        let bounds = super::st::rect(x, y, w, h);
        let area = bounds.intersect(c.clip());
        let w = bounds.x1 - bounds.x0;
        let h = bounds.y1 - bounds.y0;
        let r = (radius * super::fp::SCALE).round() as i32;
        for py in area.y0..area.y1 {
            let j = py - bounds.y0;
            let dy = (r - j.min(h-1-j)).max(0);
            let row = j as usize * self.height / h as usize * self.width;
            for px in area.x0..area.x1 {
                let i = px - bounds.x0;
                let dx = (r - i.min(w-1-i)).max(0);
                if dx*dx + dy*dy <= r*r {
                    c.px[py as usize*c.w + px as usize] = self.pixels[row + i as usize*self.width/w as usize];
                }
            }
        }
    }
}

macro_rules! photo {
    ($file:literal) => {{
        static PHOTO: OnceLock<Option<Photo>> = OnceLock::new();
        PHOTO.get_or_init(|| Photo::decode(include_bytes!($file))).as_ref()
    }};
}

pub fn profile() -> Option<&'static Photo> { photo!("profile.jpg") }
pub fn banner() -> Option<&'static Photo> { photo!("swim.jpg") }

// Audius singles have no album field. Key the published artwork by stable ID,
// never by a title that can be shared by more than one recording.
pub fn release(track: &super::Track) -> (&str, Option<&'static Photo>) {
    let id = match &track.source {
        Source::Audius { id } => id.as_str(),
        Source::Local(_) if track.creator.ends_with("· Glass Orchard") => match track.title.as_str() {
            "03 Velvet Static" => "VPx7lRB",
            "08 Kintsugi" => "jZr2ygG",
            _ => "ZERJXO4",
        },
        _ => return (&track.creator, None),
    };
    match id {
        "jY4BvWa" | "YR9wgaJ" | "WNw07Gj" => ("After the Amen", photo!("amen.jpg")),
        "EWW0lyo" | "EWAAQlR" | "P9r4aB5" | "oam7Gwv" => ("Pocket Change", photo!("pocket.jpg")),
        "6RO9XVM" => ("In Front of Everyone · Piano", photo!("piano.jpg")),
        "rGmvN4N" | "7MER4av" | "aaolalg" | "5244YGY" => ("In Front of Everyone", photo!("reprise.jpg")),
        "b92ZdZM" | "WVG1Ybv" | "x6MkWB2" | "wz4AOZ2" => ("Private Function", photo!("private.jpg")),
        "jZr2ygG" => ("Glass Orchard", photo!("kintsugi.jpg")),
        "VPx7lRB" => ("Glass Orchard", photo!("velvet.jpg")),
        "ZERJXO4" => ("Glass Orchard", photo!("orchard.jpg")),
        _ => ("Swim Club", profile()),
    }
}

pub fn local(source: &Source) -> Option<Photo> {
    let Source::Local(path) = source else { return None };
    let file = path.with_extension("jpg");
    if std::fs::metadata(&file).ok()?.len() > 2 << 20 { return None; }
    Photo::decode(&std::fs::read(file).ok()?)
}

#[test]
fn packaged_artist_images_decode() {
    assert!(Photo::decode(include_bytes!("swim.jpg")).is_some());
    assert!(Photo::decode(include_bytes!("profile.jpg")).is_some());
}
