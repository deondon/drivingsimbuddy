//! 🏁 Line-following bot on each real track: where does the car leave the road?
//! `cargo run --release --example real_trace`
use drivesim::real_tracks::TRACKS;
use drivesim::{Sim, MAX_SPEED, MODE_ARCADE};
fn main() {
    for i in 0..TRACKS.len() {
        let mut s = Sim::new(160, 90);
        s.set_mode(MODE_ARCADE);
        s.set_real(Some(i));
        s.traffic.clear();
        let n = s.segs.len();
        let mut worst = (0.0f32, 0usize, 0.0f32, 0.0f32);
        let mut t = 0.0;
        while s.laps == 0 && t < 600.0 {
            let k = s.player_seg();
            let pct = s.speed / MAX_SPEED;
            let steer = ((s.line.x[(k + 3) % n] - s.player_x) * 8.0 + s.k_lat() * pct * pct * s.segs[k].curve).clamp(-1.0, 1.0);
            let target = s.line.p[(k + 1) % n];
            let (g, b) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
            s.step(1.0 / 60.0, steer, g, b, 0.0);
            t += 1.0 / 60.0;
            if std::env::var("TRACE").ok().and_then(|v| v.parse::<usize>().ok()) == Some(i) && k % 4 == 0 && k > 1380 && k < 1520 {
                println!("seg {k} curve {:5.2} line x {:5.2} p {:.3} pedal {} | car x {:5.2} p {:.3} steer {:5.2}", s.segs[k].curve, s.line.x[k], s.line.p[k], s.line.pedal[k], s.player_x, pct, steer);
            }
            let d = (s.player_x - s.line.x[k]).abs();
            if d > worst.0 {
                worst = (d, k, s.segs[k].curve, pct * 240.0);
            }
        }
        println!("{:40} lap {:6.1}s line {:6.1}s  worst dev {:.2} at seg {} (curve {:.1}, {:.0} km/h) valid {} ({})", TRACKS[i].name, s.last_lap, s.line.lap_time, worst.0, worst.1, worst.2, worst.3, s.last_valid, s.last_invalid);
    }
}
