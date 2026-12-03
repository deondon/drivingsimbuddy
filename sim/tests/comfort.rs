//! ADR-0048 👓 Calm camera: render-only. It must not change physics, lap timing or stats;
//! it narrows the field of view by 10°, removes shake/rumble/bob, and survives a reset.
use drivesim::{Sim, CALM_FOV_CUT, CAM_CHASE, CAM_COCKPIT, MODE_ARCADE, MODE_TRAINER};

/// Scripted 10 s drive with a render every frame.
fn drive(mode: u32, cam: u32, calm: bool) -> Vec<f32> {
    let mut s = Sim::new(160, 90);
    s.set_mode(mode);
    // 🕹️ The Arcade-only build (ADR-0050) drives every mode as Arcade.
    s.set_calm(calm);
    s.camera = cam;
    let mut trace = Vec::new();
    for i in 0..600 {
        let t = i as f32 / 60.0;
        let steer = (t * 0.9).sin() * 0.5;
        let clutch = if mode == MODE_TRAINER { (1.0 - t / 2.0).clamp(0.0, 1.0) } else { 0.0 };
        s.step(1.0 / 60.0, steer, 0.8, if i % 200 > 170 { 0.6 } else { 0.0 }, clutch);
        s.render();
        trace.extend([s.position, s.speed, s.player_x, s.lap_time, s.car.rpm(), s.car.gear as f32]);
    }
    trace.extend(s.lap_stats.to_array());
    trace
}

#[test]
fn calm_camera_does_not_change_physics() {
    for mode in [MODE_TRAINER, MODE_ARCADE] {
        for cam in [CAM_CHASE, CAM_COCKPIT] {
            assert_eq!(drive(mode, cam, false), drive(mode, cam, true), "mode {mode} camera {cam}");
        }
    }
}

#[test]
fn calm_camera_narrows_the_view_and_survives_reset() {
    let mut s = Sim::new(160, 90);
    let wide = s.fov_deg();
    s.set_calm(true);
    assert_eq!(s.fov_deg(), wide - CALM_FOV_CUT);
    s.reset();
    assert!(s.calm, "reset keeps calm");
    assert_eq!(s.fov_deg(), wide - CALM_FOV_CUT);
    s.set_calm(false);
    assert_eq!(s.fov_deg(), wide);
}

#[test]
fn calm_camera_changes_the_picture() {
    let frame = |calm: bool| {
        let mut s = Sim::new(320, 180);
        s.set_calm(calm);
        s.render();
        s.fb.clone()
    };
    assert_ne!(frame(false), frame(true), "a 10° narrower view draws a different frame");
}
