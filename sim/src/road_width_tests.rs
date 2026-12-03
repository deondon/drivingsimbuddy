//! 📏 ADR-0040: real road width and kerbs per segment. Crate tests (they read private timing state).

use crate::racing_line::{bends, edge, solve};
use crate::*;

const DT: f32 = 1.0 / 60.0;

/// Lime Rock in Arcade, empty road, parked on the line.
fn lime_rock() -> Sim {
    let mut s = Sim::new(64, 36);
    s.set_mode(MODE_ARCADE);
    s.set_real(real_tracks::by_key("real-lime-rock"));
    s.traffic.clear();
    s
}

/// Hold the car at `x` (half-widths) for `secs` at walking pace from segment `k`; returns the
/// seconds the track-limits clock ran.
fn hold(s: &mut Sim, k: usize, x: f32, secs: f32) -> f32 {
    s.position = (k as f32 * SEG_LEN - s.player_z).rem_euclid(s.track_len);
    s.started = true;
    s.limits_t = 0.0;
    let mut t = 0.0;
    while t < secs {
        s.speed = 4.0 * UNITS_PER_M; // 4 m/s: 3 s = 12 m, well inside one kerb
        s.player_x = x;
        s.lat_v = 0.0;
        s.step(DT, 0.0, 0.0, 0.0, 0.0);
        t += DT;
    }
    s.limits_t
}

#[test]
fn default_lap_keeps_the_fixed_width_and_no_kerbs() {
    let s = Sim::new(64, 36);
    assert!(s.segs.iter().all(|g| g.half_w == ROAD_HALF_M && g.kerb == 0 && g.ws() == 1.0));
    let g = s.segs[0];
    // Exactly the old track-limits line.
    assert_eq!(g.limit_x(1.0), 1.0 + CAR_W / ROAD_W / 2.0);
    assert_eq!(g.kerb_rel(-1.0), 0.0);
    // The racing line's usable width is the old EDGE.
    assert_eq!(edge(1.0), 0.8);
}

#[test]
fn real_tracks_have_kerbs_on_corners_and_plain_edges_on_straights() {
    for (i, t) in real_tracks::TRACKS.iter().enumerate().take(real_tracks::BUILT_IN) {
        let segs = t.build();
        assert!(segs.iter().all(|g| g.kerb & KERB_KNOWN != 0), "{}", t.name);
        let kerbed = segs.iter().filter(|g| g.kerb & (KERB_L | KERB_R) != 0).count();
        let frac = kerbed as f32 / segs.len() as f32;
        assert!(frac > 0.05 && frac < 0.8, "{} (#{i}): kerbs on {:.0}% of the lap", t.name, frac * 100.0);
        // Each corner: a kerb on the inside at the apex.
        for c in corners::corners_real(&segs, corners::REAL_CORNERS) {
            let inside = if c.sign > 0.0 { KERB_R } else { KERB_L };
            assert!(segs[c.apex].kerb & inside != 0, "{}: corner {} has no inside kerb at the apex", t.name, c.id);
        }
    }
}

#[test]
fn published_widths_are_used_and_others_keep_the_sim_width() {
    let gp = &real_tracks::TRACKS[real_tracks::by_key("real-ctmp-gp").unwrap()];
    assert!(gp.build().iter().all(|g| (g.half_w - 6.0).abs() < 1e-4), "CTMP GP is 12 m wide");
    let bh = &real_tracks::TRACKS[real_tracks::by_key("real-brands-indy").unwrap()];
    assert!(bh.build().iter().all(|g| g.half_w == ROAD_HALF_M), "no published width: the sim's 12.2 m");
}

#[test]
fn kerb_is_legal_and_past_it_is_not() {
    let mut s = lime_rock();
    let n = s.segs.len();
    // A segment in the middle of a right-hand kerb, so 3 s at 4 m/s stays on it.
    let k = (0..n).find(|&i| (0..20).all(|d| s.segs[(i + d) % n].kerb & KERB_R != 0)).expect("a right kerb");
    let g = s.segs[k];
    let car_half = CAR_W / 2.0 / UNITS_PER_M / g.half_w;
    // All four wheels past the asphalt, the inner ones on the kerb: legal.
    let on_kerb = 1.0 + car_half + 0.5 * g.kerb_rel(1.0);
    assert!(on_kerb > 1.0 + car_half, "the car must be fully off the asphalt");
    assert_eq!(hold(&mut s, k, on_kerb, 3.0), 0.0, "on the kerb counts as off");
    // Centre on the kerb: paved grip, not the grass.
    s.player_x = 1.0 + 0.5 * g.kerb_rel(1.0);
    assert!(!s.offroad(), "a kerb is paved");
    s.player_x = 1.0 + 1.5 * g.kerb_rel(1.0);
    assert!(s.offroad(), "past the kerb is grass");
    // Four wheels 1 m past the kerb for 0.6 s: over LIMITS_S, the lap would not count.
    let past = 1.0 + g.kerb_rel(1.0) + car_half + 1.0 / g.half_w;
    let off = hold(&mut s, k, past, 0.6);
    assert!(off > LIMITS_S, "only {off:.2} s off");
    // The same spot on a straight with no kerb: on the grass.
    let plain = (0..n).find(|&i| s.segs[i].kerb & KERB_R == 0 && s.segs[i].curve == 0.0).unwrap();
    assert!(hold(&mut s, plain, on_kerb, 0.6) > LIMITS_S, "no kerb there: off");
}

#[test]
fn a_narrow_neck_slows_the_line_and_the_car_stays_on_the_road() {
    let wide = build_track();
    let mut neck = wide.clone();
    // The default lap's sharpest bend (curve 6) becomes a 6 m wide neck.
    let (a, b, _) = *bends(&wide).iter().max_by(|x, y| {
        let m = |r: &(usize, usize, f32)| wide[r.0..r.1].iter().map(|g| g.curve.abs()).fold(0.0, f32::max);
        m(x).total_cmp(&m(y))
    }).unwrap();
    let len = neck.len();
    for g in &mut neck[a.saturating_sub(40)..(b + 40).min(len)] {
        g.half_w = 3.0;
    }
    let k = LAT_G_PER_CURVE / GRIP_ARCADE;
    let (lw, ln) = (solve(&wide, k), solve(&neck, k));
    let min = |l: &racing_line::RacingLine| l.p[a..b].iter().cloned().fold(1.0, f32::min);
    assert!(min(&ln) < min(&lw) - 0.01, "neck {:.0} km/h vs wide {:.0} km/h", min(&ln) * 240.0, min(&lw) * 240.0);
    assert!(ln.lap_time > lw.lap_time);
    assert!(ln.x.iter().zip(&neck).all(|(x, g)| x.abs() <= edge(g.ws()) + 1e-4));
    // Drive it: Arcade physics on the neck lap, following its line.
    let mut s = Sim::new(64, 36);
    s.track_len = neck.len() as f32 * SEG_LEN;
    s.segs = neck;
    s.set_mode(MODE_ARCADE);
    s.traffic.clear();
    let n = s.segs.len();
    s.speed = s.line.p[s.player_seg()] * MAX_SPEED;
    let mut worst = 0.0f32;
    let mut t = 0.0;
    while s.laps == 0 && t < 300.0 {
        let i = s.player_seg();
        let pct = s.speed / MAX_SPEED;
        // Lateral speed per unit steer is larger in a narrow part: gain by width.
        let steer = ((s.line.x[(i + 3) % n] - s.player_x) * 8.0 * s.segs[i].ws() + s.k_lat() * pct * pct * s.segs[i].curve).clamp(-1.0, 1.0);
        let target = s.line.p[(i + 1) % n];
        let (thr, brk) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
        s.step(DT, steer, thr, brk, 0.0);
        worst = worst.max(s.player_x.abs());
        t += DT;
    }
    assert_eq!(s.laps, 1);
    assert!(worst <= 1.0, "left the road: |x| reached {worst}");
}

