//! 🎛️ Force feedback torque (`Sim::ffb_torque` → `sim_ffb_torque` → static/ffb.js) is live in
//! every mode: finite, opposite to the steering (the wheel wants to come back to centre), and
//! big enough to feel. Guards the 2026-11-27 "FFB doesn't work anymore" check: the Rust side
//! was fine, the page side (ffb.js) was not — see js_test/ffb.test.cjs.
use drivesim::{Sim, MODE_ARCADE, MODE_DAILY, MODE_TRAINER};

fn torque_after(mode: u32, steer: f32) -> (f32, f32) {
    let mut s = Sim::new(64, 36);
    s.set_mode(mode);
    // 🕹️ The Arcade-only build (ADR-0050) drives every mode as Arcade.
    for i in 0..360 {
        // Trainer: let the clutch up gently in 1st so it rolls without stalling.
        let clutch = if mode == MODE_TRAINER { (1.0 - i as f32 / 120.0).max(0.0) } else { 0.0 };
        s.step(1.0 / 60.0, if i < 240 { 0.0 } else { steer }, 0.5, 0.0, clutch);
    }
    (s.ffb_torque(), s.speed_kmh())
}

#[test]
fn every_mode_sends_a_centring_torque() {
    for (name, mode) in [("trainer", MODE_TRAINER), ("arcade", MODE_ARCADE), ("daily", MODE_DAILY)] {
        for steer in [0.3_f32, -0.3] {
            let (t, kmh) = torque_after(mode, steer);
            assert!(t.is_finite(), "{name}: torque {t}");
            assert!(kmh > 3.0, "{name}: car should be rolling, {kmh} km/h");
            assert!(t * steer < 0.0, "{name}: steer {steer} → torque {t} should pull back to centre");
            assert!(t.abs() >= 0.1, "{name}: steer {steer} → torque {t} too weak to feel");
        }
    }
}

#[test]
fn straight_ahead_is_calm() {
    for mode in [MODE_TRAINER, MODE_ARCADE, MODE_DAILY] {
        let (t, _) = torque_after(mode, 0.0);
        assert!(t.abs() < 0.2, "mode {mode}: straight-ahead torque {t}");
    }
}

/// 2026-11-28 (playtest: "way too much vibration" over 100 km/h in Daily Drive): near centre the
/// tyre torque took its direction from `steer.signum()` while its size came from the road's
/// grip use, so steering jitter of ±0.001 around straight ahead flipped a large force left/right
/// every frame. The torque must be continuous through centre at every speed and grip use.
#[test]
fn steering_torque_is_continuous_through_centre_at_speed() {
    for &kmh in &[0.0f32, 30.0, 80.0, 100.0, 120.0, 160.0, 240.0] {
        for &g in &[0.0f32, 0.2, 0.5, 0.9, 1.2] {
            for &mass in &[900.0f32, 1160.0, 1600.0] {
                let a = drivesim::steering_torque(0.001, 0.0, kmh, mass, g);
                let b = drivesim::steering_torque(-0.001, 0.0, kmh, mass, g);
                let z = drivesim::steering_torque(0.0, 0.0, kmh, mass, g);
                assert!((a - b).abs() < 0.05, "jump {:.3} at {kmh} km/h grip {g} mass {mass}", a - b);
                assert!(z.abs() < 0.03, "straight ahead pulls {z:.3} at {kmh} km/h grip {g}");
            }
        }
    }
}
