//! 🏁 Real tracks from OpenStreetMap (ADR-0016). Geometry © OpenStreetMap contributors, ODbL.
//!
//! Official numbers (length, turns) and where they come from:
//! - CTMP Driver Development Track: 2.88 km — https://canadiantiremotorsportpark.com/blogs/faq/faq-2
//!   (turn count 20: the Driver Development Centre advanced course, en.wikipedia.org/wiki/Canadian_Tire_Motorsport_Park)
//! - Toronto Exhibition Place street circuit: 2.874 km, 11 turns — https://www.indycar.com/Schedule/2024/Toronto
//!   (approximate: not mapped as a raceway; our loop follows the streets from published descriptions)
//! - Shannonville Nelson 1.80 km / 7 turns, Pro 2.47 km / 9 turns — https://www.shannonville.com/the-track/
//!   (approximate: the OSM network there does not give a clean Nelson / Pro layout)
//! - Brands Hatch Indy: 1.944 km, 7 corners (5 right, 2 left) — https://www.brandshatch.co.uk/about/circuit-map
//! - Lime Rock Park (classic): ~1.5 mi = 2.414 km, 7 turns — https://limerock.com/
//! - Toronto Motorsports Park: 3 km, 14 turns — https://torontomotorsportspark.com/road-course-rentals/
//!   (approximate: OSM has a 2.36 km loop only)
//! - CTMP Grand Prix: 3.957 km, 10 numbered turns with 5a/5b = 11 corners — https://canadiantiremotorsportpark.com/blogs/faq/faq-2
//! - Calabogie Motorsports Park: 5.05 km, 20 turns — https://calabogiemotorsports.com/about

use drivesim::corners::{corners_real, REAL_CORNERS};
use drivesim::real_tracks::{RealTrack, TRACKS};
use drivesim::{build_map, PropKind, Sim, MAP_STEP, MAX_SPEED, MODE_ARCADE, SEG_LEN};

const SEG_M: f32 = 200.0 / 180.0;

fn length_ok(t: &RealTrack) -> bool {
    let ours = t.build().len() as f32 * SEG_M;
    (ours / t.official_m - 1.0).abs() <= 0.03
}

fn turns(t: &RealTrack) -> usize {
    corners_real(&t.build(), REAL_CORNERS).len()
}

fn turns_ok(t: &RealTrack) -> bool {
    (turns(t) as i32 - t.official_turns as i32).abs() <= 1
}

#[test]
fn lengths_and_turns_match_the_official_numbers_or_say_approximate() {
    for t in TRACKS {
        let (l, c) = (length_ok(t), turns_ok(t));
        let ours = t.build().len() as f32 * SEG_M;
        if t.approximate {
            assert!(!(l && c), "{}: matches ({ours:.0} m, {} turns) but is labelled approximate", t.name, turns(t));
        } else {
            assert!(l, "{}: {ours:.0} m vs official {} m", t.name, t.official_m);
            assert!(c, "{}: {} corners vs official {}", t.name, turns(t), t.official_turns);
        }
    }
}

#[test]
fn osm_length_is_kept_by_the_resampling() {
    for t in TRACKS {
        let ours = t.build().len() as f64 * SEG_M as f64;
        let osm = t.length_m();
        // The spline rounds the OSM polygon's corners: a little longer, never much.
        assert!((ours / osm - 1.0).abs() < 0.01, "{}: {ours:.0} m vs OSM {osm:.0} m", t.name);
    }
}

#[test]
fn every_lap_closes() {
    for t in TRACKS {
        let segs = t.build();
        let turn: f32 = segs.iter().map(|s| s.curve).sum::<f32>() * 0.0035;
        assert!((turn.abs() - std::f32::consts::TAU).abs() < 1e-3, "{}: lap turns {turn} rad", t.name);
        // Integrate the curves: the end of the lap comes back to the start.
        let (mut a, mut x, mut y) = (0.0f32, 0.0f32, 0.0f32);
        for s in &segs {
            a += s.curve * 0.0035;
            x += a.sin() * SEG_M;
            y += a.cos() * SEG_M;
        }
        let gap = x.hypot(y);
        let len = segs.len() as f32 * SEG_M;
        assert!(gap < 0.01 * len, "{}: gap {gap:.0} m on a {len:.0} m lap", t.name);
        // Height closes too.
        let dy = (segs[segs.len() - 1].y2 - segs[0].y1).abs();
        assert!(dy < 1.0, "{}: height gap {dy}", t.name);
        assert!(segs.iter().all(|s| s.curve.is_finite() && s.y1.is_finite()), "{}: NaN", t.name);
    }
}

/// Procrustes: best rotation of b onto a (both centred, unit RMS), then the RMS distance.
fn shape_error(a: &[(f32, f32)], b: &[(f32, f32)]) -> f32 {
    let norm = |p: &[(f32, f32)]| {
        let n = p.len() as f32;
        let (cx, cy) = p.iter().fold((0.0, 0.0), |s, q| (s.0 + q.0 / n, s.1 + q.1 / n));
        let r = (p.iter().map(|q| (q.0 - cx).powi(2) + (q.1 - cy).powi(2)).sum::<f32>() / n).sqrt();
        p.iter().map(|q| ((q.0 - cx) / r, (q.1 - cy) / r)).collect::<Vec<_>>()
    };
    let (a, b) = (norm(a), norm(b));
    let (mut sxx, mut sxy) = (0.0, 0.0);
    for (p, q) in a.iter().zip(&b) {
        sxx += p.0 * q.0 + p.1 * q.1;
        sxy += p.1 * q.0 - p.0 * q.1;
    }
    let th = sxy.atan2(sxx);
    let (c, s) = (th.cos(), th.sin());
    (a.iter().zip(&b).map(|(p, q)| (p.0 - (c * q.0 - s * q.1)).powi(2) + (p.1 - (s * q.0 + c * q.1)).powi(2)).sum::<f32>() / a.len() as f32).sqrt()
}

/// Resample a closed polyline to k points by arc length.
fn resample(p: &[(f32, f32)], k: usize) -> Vec<(f32, f32)> {
    let n = p.len();
    let mut cum = vec![0.0f32];
    for i in 0..n {
        let (a, b) = (p[i], p[(i + 1) % n]);
        cum.push(cum[i] + (b.0 - a.0).hypot(b.1 - a.1));
    }
    (0..k)
        .map(|j| {
            let s = j as f32 * cum[n] / k as f32;
            let i = cum.partition_point(|&c| c <= s).clamp(1, n) - 1;
            let (a, b) = (p[i], p[(i + 1) % n]);
            let t = (s - cum[i]) / (cum[i + 1] - cum[i]).max(1e-6);
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        })
        .collect()
}

#[test]
fn birdseye_map_reproduces_the_osm_shape() {
    for t in TRACKS {
        let m = build_map(&t.build());
        // Map y grows downwards; OSM y is north.
        let ours: Vec<(f32, f32)> = m.chunks(3).map(|c| (c[0], -c[1])).collect();
        let osm: Vec<(f32, f32)> = t.xy().iter().map(|&(x, y)| (x as f32, y as f32)).collect();
        let k = 400;
        let ours = resample(&ours[..ours.len() - 1], k);
        let err = shape_error(&resample(&osm, k), &ours);
        // RMS error under 5% of the track's own size.
        assert!(err < 0.05, "{}: map differs from OSM by {:.1}% of its size", t.name, err * 100.0);
    }
    let _ = MAP_STEP;
}

/// 📏 ADR-0040: every segment of every track has a sane road (3–25 m full width).
#[test]
fn width_is_positive_and_sane() {
    for t in TRACKS {
        for (i, g) in t.build().iter().enumerate() {
            let w = 2.0 * g.half_w;
            assert!(w.is_finite() && (3.0..=25.0).contains(&w), "{}: segment {i} is {w} m wide", t.name);
        }
    }
}

/// A bot that drives the racing line (same controller as the render scan).
fn bot_lap(i: usize) -> Sim {
    let mut s = Sim::new(64, 36);
    s.set_mode(MODE_ARCADE);
    s.set_real(Some(i));
    s.traffic.clear();
    let n = s.segs.len();
    let mut t = 0.0;
    while s.laps == 0 && t < 600.0 {
        let k = s.player_seg();
        let pct = s.speed / MAX_SPEED;
        let steer = ((s.line.x[(k + 3) % n] - s.player_x) * 8.0 + s.k_lat() * pct * pct * s.segs[k].curve).clamp(-1.0, 1.0);
        let target = s.line.p[(k + 1) % n];
        let (g, b) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
        s.step(1.0 / 60.0, steer, g, b, 0.0);
        t += 1.0 / 60.0;
    }
    s
}

#[test]
fn racing_line_solves_and_a_bot_laps_every_track_inside_the_limits() {
    for (i, t) in TRACKS.iter().enumerate() {
        let s = bot_lap(i);
        let len_km = s.track_len / 180.0 / 1000.0;
        let avg = len_km / (s.line.lap_time / 3600.0);
        // Sane Arcade pace: 70–200 km/h average on the optimal line.
        assert!(avg > 70.0 && avg < 200.0, "{}: optimal line averages {avg:.0} km/h", t.name);
        assert_eq!(s.laps, 1, "{}: bot did not finish a lap", t.name);
        assert!(s.last_valid, "{}: bot lap broke the track limits ({})", t.name, s.last_invalid);
        assert!(s.last_lap >= s.line.lap_time - 0.5 && s.last_lap < s.line.lap_time * 1.2, "{}: bot {:.1} s vs line {:.1} s", t.name, s.last_lap, s.line.lap_time);
        let sec: f32 = s.last_sectors.iter().sum();
        assert!((sec - s.last_lap).abs() < 1e-3, "{}: sectors {sec} ≠ lap {}", t.name, s.last_lap);
        assert!(s.last_sectors.iter().all(|&x| x > 1.0), "{}: sectors {:?}", t.name, s.last_sectors);
    }
}

#[test]
fn a_scripted_lap_is_deterministic() {
    let (a, b) = (bot_lap(0), bot_lap(0));
    assert_eq!(a.last_lap.to_bits(), b.last_lap.to_bits());
    assert_eq!(a.last_sectors.map(f32::to_bits), b.last_sectors.map(f32::to_bits));
}

/// Track 0 in Arcade, parked on the line.
fn parked() -> Sim {
    let mut s = Sim::new(64, 36);
    s.set_mode(MODE_ARCADE);
    s.set_real(Some(0));
    s.traffic.clear();
    s
}

#[test]
fn no_lap_before_the_first_crossing() {
    let mut s = parked();
    for _ in 0..120 {
        s.step(1.0 / 60.0, 0.0, 1.0, 0.0, 0.0);
    }
    assert_eq!(s.laps, 0);
    assert!(!s.last_valid, "no lap yet must not read as a valid lap");
    assert!(s.take_lap() < 0.0);
}

// Clutch School reverse gear: the Arcade-only build (ADR-0050) cannot reverse.

#[test]
fn leaving_the_track_for_long_voids_the_lap() {
    // "Cutting the infield": all four wheels off the road for more than LIMITS_S.
    let i = 4; // Lime Rock: short, gentle
    let mut s = Sim::new(64, 36);
    s.set_mode(MODE_ARCADE);
    s.set_real(Some(i));
    s.traffic.clear();
    let n = s.segs.len();
    let mut t = 0.0;
    while s.laps == 0 && t < 600.0 {
        let k = s.player_seg();
        let pct = s.speed / MAX_SPEED;
        // Drive the line, but on the second straight run wide onto the grass for a second.
        let off = s.position / s.track_len > 0.5 && s.position / s.track_len < 0.52;
        let aim = if off { 1.6 } else { s.line.x[(k + 3) % n] };
        let steer = ((aim - s.player_x) * 8.0 + s.k_lat() * pct * pct * s.segs[k].curve).clamp(-1.0, 1.0);
        let target = s.line.p[(k + 1) % n].min(0.5);
        let (g, b) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
        s.step(1.0 / 60.0, steer, g, b, 0.0);
        t += 1.0 / 60.0;
    }
    assert_eq!(s.laps, 1);
    assert!(!s.last_valid && s.last_invalid == 2, "off-track lap counted (reason {})", s.last_invalid);
}

#[test]
fn exactly_one_lap_then_a_second() {
    let mut s = bot_lap(2);
    assert_eq!(s.laps, 1);
    let first = s.last_lap;
    assert!(s.take_lap() > 0.0);
    // Second (flying) lap is faster than the standing start.
    let n = s.segs.len();
    let mut t = 0.0;
    while s.laps == 1 && t < 600.0 {
        let k = s.player_seg();
        let pct = s.speed / MAX_SPEED;
        let steer = ((s.line.x[(k + 3) % n] - s.player_x) * 8.0 + s.k_lat() * pct * pct * s.segs[k].curve).clamp(-1.0, 1.0);
        let target = s.line.p[(k + 1) % n];
        let (g, b) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
        s.step(1.0 / 60.0, steer, g, b, 0.0);
        t += 1.0 / 60.0;
    }
    assert_eq!(s.laps, 2);
    assert!(s.last_valid);
    assert!(s.last_lap < first, "flying lap {:.2} not faster than standing {:.2}", s.last_lap, first);
}

#[test]
fn every_corner_has_a_sign_a_landmark_and_boards() {
    for (i, t) in TRACKS.iter().enumerate() {
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        s.set_real(Some(i));
        let signs: Vec<u8> = s.marks.iter().filter_map(|p| if let PropKind::TurnSign(k) = p.kind { Some(k) } else { None }).collect();
        assert_eq!(signs.len(), s.corners.len(), "{}: turn signs", t.name);
        let marks = s.marks.iter().filter(|p| matches!(p.kind, PropKind::Landmark(_))).count();
        assert_eq!(marks, s.corners.len(), "{}: landmarks", t.name);
        let boards = s.marks.iter().filter(|p| matches!(p.kind, PropKind::Board(_))).count();
        assert!(boards >= 2, "{}: only {boards} brake boards", t.name);
        assert_eq!(s.marks.iter().filter(|p| matches!(p.kind, PropKind::SectorSign(_))).count(), 2, "{}: sector boards", t.name);
        // Landmarks differ from one corner to the next.
        let styles: Vec<u8> = s.marks.iter().filter_map(|p| if let PropKind::Landmark(k) = p.kind { Some(k) } else { None }).collect();
        assert!(styles.windows(2).all(|w| w[0] != w[1]), "{}: two corners in a row look the same", t.name);
    }
}

#[test]
fn corner_labels_use_the_real_names() {
    let i = TRACKS.iter().position(|t| t.key == "real-brands-indy").unwrap();
    let mut s = Sim::new(64, 36);
    s.set_real(Some(i));
    let labels: Vec<String> = s.corners.iter().map(|c| s.corner_label(c.id)).collect();
    assert!(labels.iter().any(|l| l.contains("Druids")), "{labels:?}");
    assert!(labels.iter().any(|l| l.contains("Paddock Hill")), "{labels:?}");
    assert!(labels[0].starts_with("Turn 1"), "{labels:?}");
    // Off a real track the label is just the number.
    s.set_real(None);
    assert_eq!(s.corner_label(1), "Turn 1");
}

#[test]
fn coach_laps_and_the_default_lap_have_no_real_marks() {
    let mut s = Sim::new(64, 36);
    s.set_mode(MODE_ARCADE);
    s.set_real(Some(1));
    assert!(!s.marks.is_empty());
    s.set_track(Some(drivesim::track_gen::TrackSpec { focus: 10, difficulty: 0.3, seed: 1 }));
    assert!(s.real.is_none() && s.marks.is_empty(), "the coach's lap must drop the real track");
    s.set_real(Some(1));
    s.set_real(None);
    assert!(s.marks.is_empty() && s.spec.is_none());
}

/// Landmarks must be readable in time (playtest: "too small / too late"): 3 s before the car reaches
/// each brake board (and each turn sign) at the racing line's speed there, the panel is at least
/// 24 px tall on a 1080p screen (the 640×360 frame is shown ≥ 3× on his monitor).
#[test]
fn brake_boards_and_turn_signs_readable_three_seconds_out() {
    use drivesim::{mark_panel_px, BOARD_H, MAX_SPEED, SIGN_SCALE};
    let to_ms = |p: f32| p * MAX_SPEED / (MAX_SPEED / (240.0 / 3.6));
    for (i, t) in drivesim::real_tracks::TRACKS.iter().enumerate() {
        let mut s = drivesim::Sim::new(64, 36);
        s.set_mode(drivesim::MODE_ARCADE);
        s.set_real(Some(i));
        let n = s.segs.len();
        let mut worst = f32::MAX;
        for q in s.cues.iter().filter(|q| q.kind == drivesim::cues::CUE_BRAKE) {
            // Fastest point of the approach: ~300 m before the brake point.
            let back = (300.0 / (drivesim::SEG_LEN / (MAX_SPEED / (240.0 / 3.6)))) as usize;
            let v = to_ms(s.line.p[(q.seg + n - back.min(n - 1)) % n]);
            let board = mark_panel_px(BOARD_H * 0.6, v * 3.0, 640.0) * 3.0;
            let sign = mark_panel_px(1000.0 * 0.55 * SIGN_SCALE, v * 3.0, 640.0) * 3.0;
            worst = worst.min(board).min(sign);
        }
        assert!(worst >= 24.0, "{}: smallest board/sign 3 s out = {worst:.1} px at 1080p (want ≥ 24)", t.name);
    }
}

/// Every braking zone with at least 50 m of straight before it gets its 3 · 2 · 1 boards (zones
/// straight out of the previous corner have no room; the turn sign + next-turn chip cover them).
#[test]
fn every_braking_zone_has_its_boards() {
    for (i, t) in TRACKS.iter().enumerate() {
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        s.set_real(Some(i));
        let n = s.segs.len();
        let marks = s.real_marks_for_test();
        let (mut zones, mut with) = (0, 0);
        let seg_m = SEG_LEN * drivesim::cues::M_PER_UNIT;
        for q in s.cues.iter().filter(|q| q.kind == drivesim::cues::CUE_BRAKE) {
            let k = s.corners.iter().position(|c| c.id == q.corner).unwrap();
            let prev = &s.corners[(k + s.corners.len() - 1) % s.corners.len()];
            let room_m = ((q.seg + n - prev.end % n) % n) as f32 * seg_m;
            if room_m < 50.0 {
                continue;
            }
            zones += 1;
            let found = (1..400).any(|b| matches!(marks[(q.seg + n - b) % n].kind, PropKind::Board(1)));
            if found {
                with += 1;
            }
        }
        assert_eq!(with, zones, "{}: only {with} of {zones} braking zones (≥ 50 m straight) have a 100 board", t.name);
    }
}
