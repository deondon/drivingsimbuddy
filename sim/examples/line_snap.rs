//! Racing-line patterns: frames approaching a braking zone. `cargo run --release --example line_snap -- <dir>`
use drivesim::{Sim, MODE_ARCADE, SEG_LEN};
use std::io::Write;
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let mut s = Sim::new(640, 360);
    s.set_mode(MODE_ARCADE);
    s.traffic.clear();
    s.show_line = true;
    let n = s.segs.len();
    let b = (0..n).find(|&i| s.line.pedal[i] == drivesim::racing_line::PEDAL_BRAKE && i > 300).unwrap();
    for (k, back) in [150usize, 90, 40].iter().enumerate() {
        s.position = ((b + n - back) as f32 * SEG_LEN - 840.0).rem_euclid(s.track_len);
        let me = ((s.position + 840.0) / SEG_LEN) as usize % n;
        s.player_x = s.line.x[me];
        s.render();
        let mut f = std::fs::File::create(format!("{out}/line_{k}.ppm")).unwrap();
        write!(f, "P6\n640 360\n255\n").unwrap();
        let rgb: Vec<u8> = s.fb.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        f.write_all(&rgb).unwrap();
    }
}
