//! `cargo run --release --example walls -- <out_dir>`: barriers on, traffic off (visual check).
use drivesim::{Sim, MODE_ARCADE};
use std::io::Write;
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let mut s = Sim::new(640, 360);
    s.set_mode(MODE_ARCADE);
    s.set_traffic(false);
    s.barriers = true;
    for i in 0..(10.0 * 60.0) as usize {
        s.step(1.0 / 60.0, if i % 200 < 100 { 0.12 } else { -0.12 }, 1.0, 0.0, 0.0);
    }
    s.render();
    let mut f = std::fs::File::create(format!("{out}/walls.ppm")).unwrap();
    write!(f, "P6\n{} {}\n255\n", s.w, s.h).unwrap();
    let rgb: Vec<u8> = s.fb.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    f.write_all(&rgb).unwrap();
    println!("x={:.2} traffic={}", s.player_x, s.traffic.len());
}
