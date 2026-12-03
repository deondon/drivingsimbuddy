//! 🏁 Drive a real track on the racing line and write the frame at a lap fraction (PPM):
//! `cargo run --release --example real_at -- <track index> <lap fraction> <out.ppm> [camera]`
use drivesim::{Sim, MAX_SPEED, MODE_ARCADE};
use std::io::Write;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (i, frac, out) = (a[1].parse().unwrap(), a[2].parse::<f32>().unwrap(), a[3].clone());
    let mut s = Sim::new(640, 360);
    s.camera = a.get(4).map_or(0, |c| c.parse().unwrap());
    s.set_mode(MODE_ARCADE);
    s.set_real(Some(i));
    s.traffic.clear();
    s.show_line = true;
    let n = s.segs.len();
    while s.position / s.track_len < frac && s.laps == 0 {
        let k = s.player_seg();
        let pct = s.speed / MAX_SPEED;
        let steer = ((s.line.x[(k + 3) % n] - s.player_x) * 8.0 + s.k_lat() * pct * pct * s.segs[k].curve).clamp(-1.0, 1.0);
        let target = s.line.p[(k + 1) % n];
        let (g, b) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
        s.step(1.0 / 60.0, steer, g, b, 0.0);
    }
    s.render();
    let mut f = std::fs::File::create(out).unwrap();
    write!(f, "P6\n640 360\n255\n").unwrap();
    let rgb: Vec<u8> = s.fb.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    f.write_all(&rgb).unwrap();
    println!("x {:.2} curve {:.1} seg {} kmh {:.0}", s.player_x, s.segs[s.player_seg()].curve, s.player_seg(), s.speed / MAX_SPEED * 240.0);
}
