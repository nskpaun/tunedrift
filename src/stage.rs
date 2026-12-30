//! Cover art and a rolling window of actual stereo output peaks.
use super::{Canvas, Source};
use std::sync::{Arc, Mutex, OnceLock};

pub struct Photo {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
    /// The sizes it was drawn in, kept: a list draws the same few in every frame.
    cuts: Mutex<Vec<Arc<Cut>>>,
}

/// Larger than the banner (the cover of Now Playing, over a megabyte each) is not kept.
const KEEP_PIXELS: usize = 720 * 240;

/// A photo scaled to one size in device pixels, with rounded corners.
struct Cut {
    size: (i32, i32, i32),
    pixels: Vec<u32>,
    /// How many pixels each row leaves out at either end, for the corners.
    insets: Vec<i32>,
}

impl Cut {
    fn draw(&self, c: &mut Canvas, x: i32, y: i32) {
        let (w, h, _) = self.size;
        let clip = c.clip();
        for j in (clip.y0 - y).max(0)..(clip.y1 - y).min(h) {
            let inset = self.insets[j as usize];
            let from = inset.max(clip.x0 - x);
            let to = (w - inset).min(clip.x1 - x);
            if from >= to { continue; }
            let source = (j * w) as usize;
            let target = (y + j) as usize * c.w;
            c.px[target + (x + from) as usize..target + (x + to) as usize]
                .copy_from_slice(&self.pixels[source + from as usize..source + to as usize]);
        }
    }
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
        Some(Self { width: info.width as usize, height: info.height as usize, pixels, cuts: Mutex::default() })
    }

    /// All images respect the list viewport, even while rows bounce past the top.
    pub fn draw(&self, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, radius: f32) {
        let bounds = super::st::rect(x, y, w, h);
        if bounds.intersect(c.clip()).is_empty() { return; }
        self.cut(bounds.width(), bounds.height(), (radius * super::fp::SCALE).round() as i32)
            .draw(c, bounds.x0, bounds.y0);
    }

    fn cut(&self, w: i32, h: i32, r: i32) -> Arc<Cut> {
        let mut cuts = self.cuts.lock().unwrap();
        if let Some(cut) = cuts.iter().find(|cut| cut.size == (w, h, r)) { return Arc::clone(cut); }
        let cut = Arc::new(self.scale(w, h, r));
        if cut.pixels.len() <= KEEP_PIXELS { cuts.push(Arc::clone(&cut)); }
        cut
    }

    fn scale(&self, w: i32, h: i32, r: i32) -> Cut {
        let columns: Vec<usize> = (0..w as usize).map(|i| i * self.width / w as usize).collect();
        let mut pixels = Vec::with_capacity((w * h) as usize);
        for j in 0..h as usize {
            let row = &self.pixels[j * self.height / h as usize * self.width..][..self.width];
            pixels.extend(columns.iter().map(|&i| row[i]));
        }
        let insets = (0..h).map(|j| {
            let dy = (r - j.min(h - 1 - j)).max(0);
            (0..r).find(|i| (r - i).pow(2) + dy * dy <= r * r).unwrap_or(r)
        }).collect();
        Cut { size: (w, h, r), pixels, insets }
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
    packaged(id)
}

fn packaged(id: &str) -> (&'static str, Option<&'static Photo>) {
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

/// Decode and scale the packaged artwork beside the first frames. Otherwise each cover
/// is decoded in the frame that first scrolls it into view.
pub fn warm() {
    std::thread::spawn(|| {
        for id in ["jY4BvWa", "EWW0lyo", "6RO9XVM", "rGmvN4N", "b92ZdZM", "jZr2ygG", "VPx7lRB", "ZERJXO4", ""] {
            if let Some(art) = packaged(id).1 {
                let side = (super::pool::COVER * super::fp::SCALE) as i32;
                art.cut(side, side, (super::pool::COVER_RADIUS * super::fp::SCALE) as i32);
            }
        }
    });
}

pub fn local(source: &Source) -> Option<Photo> {
    let Source::Local(path) = source else { return None };
    let file = path.with_extension("jpg");
    if std::fs::metadata(&file).ok()?.len() > 2 << 20 { return None; }
    Photo::decode(&std::fs::read(file).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_artist_images_decode() {
        assert!(Photo::decode(include_bytes!("swim.jpg")).is_some());
        assert!(Photo::decode(include_bytes!("profile.jpg")).is_some());
    }

    /// What v0.5.0 drew, pixel by pixel, in every frame.
    fn sampled(photo: &Photo, c: &mut Canvas, [x, y, w, h, radius]: [f32; 5]) {
        let bounds = crate::st::rect(x, y, w, h);
        let area = bounds.intersect(c.clip());
        let (w, h) = (bounds.width(), bounds.height());
        let r = (radius * crate::fp::SCALE).round() as i32;
        for py in area.y0..area.y1 {
            for px in area.x0..area.x1 {
                let (i, j) = (px - bounds.x0, py - bounds.y0);
                let (dx, dy) = ((r - i.min(w - 1 - i)).max(0), (r - j.min(h - 1 - j)).max(0));
                if dx * dx + dy * dy <= r * r {
                    let row = j as usize * photo.height / h as usize * photo.width;
                    c.px[py as usize * c.w + px as usize] = photo.pixels[row + i as usize * photo.width / w as usize];
                }
            }
        }
    }

    #[test]
    fn kept_sizes_draw_the_same_pixels_and_are_scaled_once() {
        let photo = Photo::decode(include_bytes!("swim.jpg")).unwrap();
        // The banner, a row's cover, the mini player, the round portrait and Now Playing;
        // whole, across each edge of the list, and off the screen.
        for [w, h, r] in [[360., 120., 0.], [49., 49., 7.], [47., 47., 6.], [66., 66., 33.], [274., 274., 18.]] {
            for [x, y] in [[0., 90.], [20., 60.5], [21., 600.], [-10., 200.], [340., 300.], [20., 700.]] {
                let (mut kept, mut expected) = (Canvas::new(720, 1600), Canvas::new(720, 1600));
                for c in [&mut kept, &mut expected] { c.set_clip(crate::st::rect(0., 86., 360., 549.)); }
                photo.draw(&mut kept, x, y, w, h, r);
                sampled(&photo, &mut expected, [x, y, w, h, r]);
                assert!(kept.px[..] == expected.px[..], "{w}x{h} at {x},{y}");
            }
        }
        // One of each, without the large cover of Now Playing.
        assert_eq!(photo.cuts.lock().unwrap().len(), 4);
    }
}
