//! ADR-0012: camera presets are render-only. Switching camera must not change physics,
//! lap timing or stats; the cockpit wheel follows the real wheel angle.
use drivesim::{Sim, CAM_CHASE, CAM_CLOSE, CAM_COCKPIT, CAM_COUNT, MODE_ARCADE, MODE_TRAINER};

/// Scripted 10 s drive, rendering every frame; `cam(frame)` picks the camera.
fn drive(mode: u32, cam: impl Fn(usize) -> u32) -> Vec<f32> {
    let mut s = Sim::new(160, 90);
    s.set_mode(mode);
    // 🕹️ The Arcade-only build (ADR-0050) drives every mode as Arcade.
    let mut trace = Vec::new();
    for i in 0..600 {
        s.camera = cam(i);
        s.wheel_deg = Some((i as f32 * 0.1).sin() * 200.0);
        let t = i as f32 / 60.0;
        let steer = (t * 0.9).sin() * 0.5;
        let clutch = if mode == MODE_TRAINER { (1.0 - t / 2.0).clamp(0.0, 1.0) } else { 0.0 };
        s.step(1.0 / 60.0, steer, 0.8, if i % 200 > 170 { 0.6 } else { 0.0 }, clutch);
        s.render();
        trace.extend([s.position, s.speed, s.player_x, s.lap_time, s.car.rpm(), s.car.gear as f32, s.overtakes as f32]);
    }
    trace.push(s.laps as f32);
    trace.extend(s.lap_stats.to_array());
    trace.extend(s.last_vec);
    trace
}

#[test]
fn switching_camera_does_not_change_physics() {
    for mode in [MODE_TRAINER, MODE_ARCADE] {
        let base = drive(mode, |_| CAM_CHASE);
        for c in [CAM_CLOSE, CAM_COCKPIT] {
            assert_eq!(base, drive(mode, |_| c), "mode {mode} camera {c}");
        }
        assert_eq!(base, drive(mode, |i| (i / 37) as u32 % CAM_COUNT), "mode {mode}: cycling cameras");
    }
}

#[test]
fn reset_keeps_the_camera() {
    let mut s = Sim::new(160, 90);
    s.camera = CAM_COCKPIT;
    s.reset();
    s.set_mode(MODE_ARCADE);
    assert_eq!(s.camera, CAM_COCKPIT);
}

#[test]
fn cockpit_wheel_turns_with_the_real_wheel() {
    let frame = |deg: f32| {
        let mut s = Sim::new(320, 180);
        s.camera = CAM_COCKPIT;
        s.wheel_deg = Some(deg);
        s.render();
        s.fb.clone()
    };
    let (straight, right, left) = (frame(0.0), frame(90.0), frame(-90.0));
    assert_ne!(straight, right);
    assert_ne!(right, left);
    // The orange 12 o'clock stripe: top-centre at 0°, on the right side at +90°.
    let orange = |fb: &[u8], x0: usize, x1: usize| (x0..x1).flat_map(|x| (100..180).map(move |y| (x, y))).filter(|&(x, y)| fb[(y * 320 + x) * 4..(y * 320 + x) * 4 + 3] == [0xff, 0x55, 0x00]).count();
    assert!(orange(&right, 200, 320) > orange(&right, 0, 120), "stripe should sit right at +90°");
    assert!(orange(&left, 0, 120) > orange(&left, 200, 320), "stripe should sit left at -90°");
}
