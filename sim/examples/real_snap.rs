//! 🏁 Real tracks (ADR-0016): print length / turns / lap time per track and write PPM images:
//! `<dir>/map_<key>.ppm` (OSM centreline in grey, our bird's-eye map in orange, corners numbered
//! as white dots at the apex) and `<dir>/view_<key>_<n>.ppm` (chase-camera frames at the biggest
//! bends). `cargo run --release --example real_snap -- <dir>`
use drivesim::real_tracks::TRACKS;
use drivesim::{build_map, corners, Sim, MAP_STEP, MODE_ARCADE, SEG_LEN};
use std::io::Write;

fn ppm(path: &str, w: usize, h: usize, rgb: &[u8]) {
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    f.write_all(rgb).unwrap();
}

fn dot(img: &mut [u8], w: usize, x: f32, y: f32, r: i32, c: [u8; 3]) {
    for dy in -r..=r {
        for dx in -r..=r {
            let (px, py) = (x as i32 + dx, y as i32 + dy);
            if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < w && dx * dx + dy * dy <= r * r {
                let k = (py as usize * w + px as usize) * 3;
                img[k..k + 3].copy_from_slice(&c);
            }
        }
    }
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    println!("{:34} {:>7} {:>7} {:>6} {:>5} {:>5} {:>8} {:>6} {:>6}", "track", "ours m", "off m", "len%", "turns", "off", "lap s", "maxC", "ele m");
    for (ti, t) in TRACKS.iter().enumerate() {
        let segs = t.build();
        let cs = corners::corners_real(&segs, corners::REAL_CORNERS);
        let mut s = Sim::new(640, 360);
        s.set_real(Some(ti));
        s.set_mode(MODE_ARCADE);
        let len = segs.len() as f32 * SEG_LEN / 180.0;
        let maxc = segs.iter().map(|g| g.curve.abs()).fold(0.0, f32::max);
        let (lo, hi) = segs.iter().fold((f32::MAX, f32::MIN), |(a, b), g| (a.min(g.y1), b.max(g.y1)));
        println!(
            "{:34} {:7.0} {:7.0} {:+5.1}% {:5} {:5} {:8.1} {:6.1} {:6.1}",
            t.name, len, t.official_m, (len / t.official_m - 1.0) * 100.0, cs.len(), t.official_turns, s.line.lap_time, maxc, (hi - lo) / 180.0
        );
        // Map: OSM (grey) vs ours (orange), both normalised into a square.
        let w = 600;
        let mut img = vec![18u8; w * w * 3];
        let mut f = std::fs::File::create(format!("{out}/curve_{}.csv", t.key)).unwrap();
        for (i, g) in segs.iter().enumerate() {
            let c = cs.iter().find(|c| i >= c.start && i < c.end).map_or(0, |c| c.id);
            writeln!(f, "{i},{},{c},{}", g.curve, s.line.p[i]).unwrap();
        }
        // Rotate OSM so the start heading points up, like the map.
        let raw = t.xy();
        let k = raw.iter().position(|p| p.0.hypot(p.1) > 15.0).unwrap_or(1);
        let th = raw[k].0.atan2(raw[k].1);
        let xy: Vec<(f64, f64)> = raw.iter().map(|&(x, y)| (x * th.cos() - y * th.sin(), x * th.sin() + y * th.cos())).collect();
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for &(x, y) in &xy {
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
        let span = (x1 - x0).max(y1 - y0);
        let (ox, oy) = ((span - (x1 - x0)) / 2.0, (span - (y1 - y0)) / 2.0);
        for i in 0..xy.len() {
            let (a, b) = (xy[i], xy[(i + 1) % xy.len()]);
            for k in 0..40 {
                let f = k as f64 / 40.0;
                let (x, y) = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
                let px = 20.0 + (x - x0 + ox) / span * (w as f64 - 40.0);
                let py = 20.0 + (y1 - y + oy) / span * (w as f64 - 40.0);
                dot(&mut img, w, px as f32, py as f32, 3, [90, 90, 90]);
            }
        }
        let m = build_map(&segs);
        for k in 0..m.len() / 3 {
            dot(&mut img, w, 20.0 + m[k * 3] * (w as f32 - 40.0), 20.0 + m[k * 3 + 1] * (w as f32 - 40.0), 1, [255, 85, 0]);
        }
        for c in &cs {
            let k = (c.apex / MAP_STEP).min(m.len() / 3 - 1);
            dot(&mut img, w, 20.0 + m[k * 3] * (w as f32 - 40.0), 20.0 + m[k * 3 + 1] * (w as f32 - 40.0), 5, [242, 242, 242]);
        }
        dot(&mut img, w, 20.0 + m[0] * (w as f32 - 40.0), 20.0 + m[1] * (w as f32 - 40.0), 7, [76, 196, 106]);
        ppm(&format!("{out}/map_{}.ppm", t.key), w, w, &img);
        // Views: 40 m before the three sharpest apexes.
        s.traffic.clear();
        s.show_line = true;
        let mut apexes: Vec<_> = cs.iter().map(|c| c.apex).collect();
        apexes.sort_by(|a, b| segs[*b].curve.abs().total_cmp(&segs[*a].curve.abs()));
        let n = segs.len();
        for (k, &a) in apexes.iter().take(3).enumerate() {
            s.position = ((a + n - 36) as f32 * SEG_LEN - 1080.0).rem_euclid(s.track_len);
            let me = s.player_seg();
            s.player_x = s.line.x[me];
            s.render();
            let rgb: Vec<u8> = s.fb.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            ppm(&format!("{out}/view_{}_{k}.ppm", t.key), 640, 360, &rgb);
        }
    }
}
