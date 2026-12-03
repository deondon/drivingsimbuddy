//! Render regression scan: drive whole laps on the racing line and check frames for
//! "see-through road" — the bug where background showed where the road should be
//! (camera below the road on steep hills, unfilled ground behind crests).

use drivesim::track_gen::TrackSpec;
use drivesim::env::{self, ENV_COUNT, ENV_NAMES};
use drivesim::{Sim, CAM_CHASE, CAM_CLOSE, CAM_COCKPIT, DASH, MAX_SPEED, MODE_ARCADE};

const W: usize = 160;
const H: usize = 90;

fn is_asphalt_or_kerb(p: &[u8]) -> bool {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    // Any neutral grey from night asphalt (and start-line tiles) to white lines: every
    // weather preset (ADR-0008) dims or lights the road, but it stays neutral.
    let grey = (r - g).abs() < 12 && (g - b).abs() < 12 && r >= 16;
    // The orange kerb at any light level (hue kept: green about a third of red, no blue).
    let orange = r >= 90 && g * 10 >= r * 2 && g * 10 <= r * 5 && b * 4 <= g + 8;
    // Asphalt under a lamp or the headlights picks up a warm tint (red ≥ green ≥ blue).
    let warm = r >= 16 && r >= g && g >= b && r - b <= 70;
    grey || orange || warm
}

/// Fraction of the bottom row that is road (asphalt, lines or kerb).
fn road_on_bottom_row(s: &Sim) -> f32 {
    let y = H - 1;
    let n = (0..W).filter(|&x| is_asphalt_or_kerb(&s.fb[(y * W + x) * 4..(y * W + x) * 4 + 3])).count();
    n as f32 / W as f32
}

/// Cockpit (ADR-0012): best road fraction over the rows between the horizon and the dash
/// (centre 60% of the width). Over a crest the road shrinks to a thin band, but never vanishes.
fn road_above_dash(s: &Sim) -> f32 {
    let (x0, x1) = (W / 5, W * 4 / 5);
    let rows = (H as f32 * 0.46) as usize..(H as f32 * 0.72) as usize;
    rows.map(|y| (x0..x1).filter(|&x| is_asphalt_or_kerb(&s.fb[(y * W + x) * 4..(y * W + x) * 4 + 3])).count() as f32 / (x1 - x0) as f32)
        .fold(0.0, f32::max)
}

/// Cockpit: the dashboard band covers the bottom corners (outside the wheel).
fn dash_drawn(s: &Sim) -> bool {
    [(W / 10, H - 3), (W * 9 / 10, H - 3), (W / 10, H * 9 / 10)].iter().all(|&(x, y)| s.fb[(y * W + x) * 4..(y * W + x) * 4 + 3] == DASH)
}

/// Below the horizon there must be no pure top-of-sky colour (the env's sky[0]).
fn sky_below_horizon(s: &Sim) -> bool {
    let top: &[u8] = &env::get(s.env).sky[0];
    (H / 2 + 3..H).any(|y| (0..W).step_by(8).any(|x| &s.fb[(y * W + x) * 4..(y * W + x) * 4 + 3] == top))
}

/// Every weather / time-of-day preset (ADR-0008) must pass the same checks.
fn scan(name: &str, spec: Option<TrackSpec>) {
    scan_cam(name, spec, CAM_CHASE);
}

fn scan_cam(name: &str, spec: Option<TrackSpec>, camera: u32) {
    for e in 0..ENV_COUNT {
        scan_env(&format!("{name} [{}]", ENV_NAMES[e as usize]), spec, camera, e);
    }
}

fn scan_env(name: &str, spec: Option<TrackSpec>, camera: u32, env: u32) {
    let mut s = Sim::new(W, H);
    s.camera = camera;
    s.set_env(env);
    s.set_mode(MODE_ARCADE);
    s.set_track(spec);
    drive_and_check(name, s, camera);
}

/// 🏁 Real tracks (ADR-0016): every OSM circuit, chase and cockpit, every weather.
fn scan_real(i: usize, camera: u32) {
    for e in 0..ENV_COUNT {
        let mut s = Sim::new(W, H);
        s.camera = camera;
        s.set_env(e);
        s.set_mode(MODE_ARCADE);
        s.set_real(Some(i));
        let name = format!("{} cam {camera} [{}]", drivesim::real_tracks::TRACKS[i].name, ENV_NAMES[e as usize]);
        drive_and_check(&name, s, camera);
    }
}

#[test]
fn real_tracks_never_show_through() {
    for i in 0..drivesim::real_tracks::TRACKS.len() {
        scan_real(i, CAM_CHASE);
        scan_real(i, CAM_COCKPIT);
    }
}

fn drive_and_check(name: &str, mut s: Sim, camera: u32) {
    s.traffic.clear();
    let n = s.segs.len();
    let laps = s.laps;
    let (mut t, mut frame, mut checked) = (0.0f32, 0u32, 0u32);
    while s.laps == laps && t < 400.0 {
        let i = s.player_seg();
        let pct = s.speed / MAX_SPEED;
        let steer = ((s.line.x[(i + 3) % n] - s.player_x) * 8.0 + s.k_lat() * pct * pct * s.segs[i].curve).clamp(-1.0, 1.0);
        let target = s.line.p[(i + 1) % n];
        let (g, b) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
        s.step(1.0 / 60.0, steer, g, b, 0.0);
        t += 1.0 / 60.0;
        frame += 1;
        if frame % 10 == 0 {
            s.render();
            checked += 1;
            if camera == CAM_COCKPIT {
                let road = road_above_dash(&s);
                assert!(road > 0.3, "{name}: road missing above the dash at lap {:.3} (only {:.0}%)", s.position / s.track_len, road * 100.0);
                assert!(dash_drawn(&s), "{name}: dashboard missing at lap {:.3}", s.position / s.track_len);
            } else if s.player_x.abs() < 1.0 {
                // (A bot that slid onto the grass in the wet legitimately sees grass under the car.)
                let road = road_on_bottom_row(&s);
                assert!(road > 0.15, "{name}: road missing under the car at lap {:.3} (only {:.0}% of bottom row)", s.position / s.track_len, road * 100.0);
            }
            assert!(!sky_below_horizon(&s), "{name}: sky visible below the horizon at lap {:.3}", s.position / s.track_len);
        }
    }
    assert!(s.laps > laps, "{name}: lap not finished");
    assert!(checked > 100, "{name}: only {checked} frames checked");
}

#[test]
fn default_lap_never_shows_through() {
    scan("default", None);
}

#[test]
fn hilly_lap_never_shows_through() {
    scan("elevation hard", Some(TrackSpec { focus: 6, difficulty: 1.0, seed: 3 }));
}

#[test]
fn hairpin_lap_never_shows_through() {
    scan("braking hard", Some(TrackSpec { focus: 4, difficulty: 1.0, seed: 3 }));
}

#[test]
fn chicane_and_mixed_laps_never_show_through() {
    scan("combos hard", Some(TrackSpec { focus: 7, difficulty: 1.0, seed: 5 }));
    scan("assessment", Some(TrackSpec { focus: 0, difficulty: 0.7, seed: 9 }));
}

#[test]
fn close_chase_lap_never_shows_through() {
    scan_cam("close default", None, CAM_CLOSE);
    scan_cam("close elevation hard", Some(TrackSpec { focus: 6, difficulty: 1.0, seed: 3 }), CAM_CLOSE);
}

#[test]
fn cockpit_lap_shows_road_above_the_dash() {
    scan_cam("cockpit default", None, CAM_COCKPIT);
    scan_cam("cockpit elevation hard", Some(TrackSpec { focus: 6, difficulty: 1.0, seed: 3 }), CAM_COCKPIT);
    scan_cam("cockpit braking hard", Some(TrackSpec { focus: 4, difficulty: 1.0, seed: 3 }), CAM_COCKPIT);
    scan_cam("cockpit combos hard", Some(TrackSpec { focus: 7, difficulty: 1.0, seed: 5 }), CAM_COCKPIT);
}
