//! 🏁 Driver's-eye frames approaching corner brake points on a real track, at the line's speed:
//! `cargo run --release --example approach_snap -- <dir> [track-key]` → approach_<corner>_<secs>.ppm
use drivesim::real_tracks;
use drivesim::{Sim, MODE_ARCADE, SEG_LEN};
use std::io::Write;
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let key = std::env::args().nth(2).unwrap_or_else(|| "real-ctmp-ddt".into());
    let i = real_tracks::by_key(&key).expect("track key");
    let mut s = Sim::new(640, 360);
    s.set_mode(MODE_ARCADE);
    s.set_real(Some(i));
    s.traffic.clear();
    s.show_cues = true;
    s.show_line = false;
    let n = s.segs.len();
    let brakes: Vec<_> = s.cues.iter().filter(|q| q.kind == drivesim::cues::CUE_BRAKE).take(3).copied().collect();
    for q in brakes {
        for secs in [3.0f32, 1.5] {
            // Where the car is `secs` before the brake point at the line's speed there.
            let v_seg = (s.line.p[q.seg] * 60.0).max(5.0); // segments per second
            let back = (v_seg * secs) as usize;
            let me = (q.seg + n - back) % n;
            s.position = (me as f32 * SEG_LEN - 840.0).rem_euclid(s.track_len);
            s.player_x = s.line.x[me];
            s.speed = s.line.p[me] * drivesim::MAX_SPEED;
            s.render();
            let path = format!("{out}/approach_T{}_{secs}s.ppm", q.corner);
            let mut f = std::fs::File::create(&path).unwrap();
            write!(f, "P6\n640 360\n255\n").unwrap();
            let rgb: Vec<u8> = s.fb.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            f.write_all(&rgb).unwrap();
        }
    }
}
