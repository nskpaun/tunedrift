//! Violet Home uses a 16 × 16 dot grid. Bit zero is the left edge.
use violet::faceplate as fp;

const RECORD: [&str; 16] = [
    ".....######.....",
    "...##########...",
    "..###......###..",
    ".###..####..###.",
    ".##..##......##.",
    "##..##........##",
    "##..#..##.....##",
    "##....####....##",
    "##....####....##",
    "##.....##....###",
    ".##.......####..",
    ".##.....####....",
    "..########...###",
    "....####...####.",
    "........####....",
    "....######......",
];

fn rows() -> [u16; 16] {
    RECORD.map(|line| line.bytes().enumerate().fold(0, |row, (x, b)| {
        row | (u16::from(b == b'#') << x)
    }))
}

/// Use one available custom icon slot once, respecting subsequent changes in Pixels.
pub fn install() {
    let marker = std::path::Path::new("/data/tunedrift/home-icon-v1");
    if marker.exists() { return; }
    if fp::look().own_icon("tunedrift").is_none()
        && !fp::look::set_own_icon("tunedrift", Some(rows())) { return; }
    if fp::look().own_icon("tunedrift").is_some() {
        let _ = std::fs::create_dir_all("/data/tunedrift");
        let _ = std::fs::write(marker, b"1");
    }
}

#[test]
fn record_fits_both_home_grids() {
    assert!(RECORD.iter().all(|line| line.len() == 16));
    let small = fp::own_small(&rows());
    assert!(small.iter().all(|&row| row != 0));
}
