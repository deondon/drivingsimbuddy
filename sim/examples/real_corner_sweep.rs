use drivesim::corners::{corners_real, RealCorners};
use drivesim::real_tracks::TRACKS;
fn main() {
    let segs: Vec<_> = TRACKS.iter().map(|t| t.build()).collect();
    let mut best = Vec::new();
    for avg in [3usize, 5, 7, 9, 14] {
        for min_curve in [0.6f32, 0.8, 0.9, 1.0, 1.1, 1.3] {
            for join in [5usize, 10, 15, 20, 30] {
                for min_deg in [5.0f32, 8.0, 10.0, 12.0, 18.0] {
                    let p = RealCorners { avg, min_curve, join, min_deg };
                    let c: Vec<usize> = segs.iter().map(|s| corners_real(s, p).len()).collect();
                    let err: i32 = TRACKS.iter().zip(&c).filter(|(t, _)| !t.approximate).map(|(t, &k)| ((k as i32 - t.official_turns as i32).abs() - 1).max(0)).sum();
                    let exact = TRACKS.iter().zip(&c).filter(|(t, &k)| k == t.official_turns).count();
                    best.push((err, -(exact as i32), format!("{p:?} {c:?}")));
                }
            }
        }
    }
    best.sort();
    println!("official {:?}", TRACKS.iter().map(|t| t.official_turns).collect::<Vec<_>>());
    for b in best.iter().take(15) {
        println!("{} {} {}", b.0, -b.1, b.2);
    }
}
