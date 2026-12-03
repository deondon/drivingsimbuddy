//! ADR-0017: the 3D view is render-only. Skipping the software frame must not change physics,
//! and every road the 3D view draws must be a closed loop in metres.
use drivesim::world3d::{centre_line, world, WORLD_STRIDE};
use drivesim::{real_tracks, Sim, MODE_ARCADE, MODE_TRAINER, SEG_LEN};

fn drive(mode: u32, render: bool) -> Vec<f32> {
    let mut s = Sim::new(160, 90);
    s.set_mode(mode);
    // 🕹️ The Arcade-only build (ADR-0050) drives every mode as Arcade.
    let mut trace = Vec::new();
    for i in 0..600 {
        let t = i as f32 / 60.0;
        let clutch = if mode == MODE_TRAINER { (1.0 - t / 2.0).clamp(0.0, 1.0) } else { 0.0 };
        s.step(1.0 / 60.0, (t * 0.9).sin() * 0.5, 0.8, if i % 200 > 170 { 0.6 } else { 0.0 }, clutch);
        if render {
            s.render();
        }
        trace.extend([s.position, s.speed, s.player_x, s.lap_time, s.car.rpm(), s.car.gear as f32]);
    }
    trace.extend(s.lap_stats.to_array());
    trace
}

#[test]
fn skipping_the_software_frame_does_not_change_physics() {
    for mode in [MODE_TRAINER, MODE_ARCADE] {
        assert_eq!(drive(mode, true), drive(mode, false), "mode {mode}");
    }
}

#[test]
fn every_real_track_is_a_closed_loop_of_the_right_length() {
    let seg_m = SEG_LEN / (drivesim::MAX_SPEED / (240.0 / 3.6));
    for i in 0..real_tracks::TRACKS.len() {
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        s.set_real(Some(i));
        let pts = centre_line(&s.segs);
        let (a, b) = (pts[pts.len() - 1], pts[0]);
        let gap = ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        assert!(gap < seg_m * 3.0, "track {i}: end is {gap:.1} m from the start");
        let w = world(&s.segs, &s.marks, &s.boards);
        assert_eq!(w.len(), s.segs.len() * WORLD_STRIDE);
        assert!(w.iter().all(|v| v.is_finite()), "track {i}: non-finite value");
    }
}
