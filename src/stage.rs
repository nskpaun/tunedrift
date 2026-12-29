//! Cover art and a rolling window of actual stereo output peaks.
use super::{Canvas, Playback, Source};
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

    fn draw(&self, c: &mut Canvas, x: usize, y: usize, w: usize, h: usize, round: usize) {
        let (x,y,w,h,r) = (2*x,2*y,2*w,2*h,2*round);
        if x+w > c.w || y+h > c.h { return; }
        for j in 0..h {
            let dy = r.saturating_sub(j.min(h-1-j));
            let row = j*self.height/h*self.width;
            let dest = (y+j)*c.w+x;
            for i in 0..w {
                let dx = r.saturating_sub(i.min(w-1-i));
                if dx*dx+dy*dy <= r*r {
                    c.px[dest+i] = self.pixels[row + i*self.width/w];
                }
            }
        }
    }
}

pub fn local(source: &Source) -> Option<Photo> {
    let Source::Local(path) = source else { return None };
    let file = path.with_extension("jpg");
    if std::fs::metadata(&file).ok()?.len() > 2 << 20 { return None; }
    Photo::decode(&std::fs::read(file).ok()?)
}

pub fn banner(c: &mut Canvas, y: usize) {
    static ART: OnceLock<Option<Photo>> = OnceLock::new();
    if let Some(pic) = ART.get_or_init(|| Photo::decode(include_bytes!("swim.jpg"))) {
        pic.draw(c,12,y,336,112,14);
    }
}

pub fn show(c: &mut Canvas, art: Option<&Photo>, player: Option<&Playback>, club: bool) {
    static DOG: OnceLock<Option<Photo>> = OnceLock::new();
    let dog = DOG.get_or_init(|| Photo::decode(include_bytes!("profile.jpg")));
    c.round_rect(super::st::rect(12.,154.,336.,348.), 34., 0xff092331);
    if club { banner(c,154); }
    if let Some(pic) = art {
        pic.draw(c,83,242,194,194,14);
    } else if club {
        if let Some(pic) = dog { pic.draw(c,98,254,164,164,82); }
    } else {
        for i in 0..16 {
            c.ring(360.,527.,40.+i as f32*8.,3.,0xff16747b);
        }
        c.circle(360.,527.,40.,0xffff8751);
    }
    if let Some(play) = player {
        let peaks = play.peaks();
        for (i, v) in peaks.iter().enumerate() {
            let h = 2. + 26.*(*v as f32/32768.).sqrt();
            let x = 27.+i as f32*8.;
            c.round_rect(super::st::rect(x,467.-h,5.,2.*h),5.,
                         if *v > 23000 { 0xffff935c } else { 0xff61eee1 });
        }
    }
}

#[test]
fn packaged_artist_images_decode() {
    assert!(Photo::decode(include_bytes!("swim.jpg")).is_some());
    assert!(Photo::decode(include_bytes!("profile.jpg")).is_some());
}
