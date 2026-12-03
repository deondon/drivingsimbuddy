//! 🕹️ Car state for the Arcade-only build (ADR-0050 E0, `--no-default-features --features arcade`).
//!
//! Arcade physics lives in `Sim::arcade_step`: no clutch, automatic gears, it cannot stall. It
//! only writes the car's speed, acceleration, engine speed (for the sound), gear, throttle and
//! events here, so the HUD, the sound and the 3D view read the same values in every build.

use crate::car::CarSpec;
use std::f32::consts::PI;

pub fn rpm_to_rad(rpm: f32) -> f32 {
    rpm * 2.0 * PI / 60.0
}

pub fn rad_to_rpm(w: f32) -> f32 {
    w * 60.0 / (2.0 * PI)
}

/// What the page reads about the player's car (same field names as the full build's car).
#[derive(Default)]
pub struct CarState {
    /// The car's data (mass for the steering feel; gears and redline for the HUD).
    pub spec: CarSpec,
    /// Engine speed, rad/s.
    pub w_e: f32,
    /// Car speed along the road, m/s.
    pub v: f32,
    /// Automatic gear 1..=6.
    pub gear: i32,
    pub engine_on: bool,
    /// m/s².
    pub accel: f32,
    /// Event bits since the last `take_events` (only `EV_CRASH` in Arcade).
    pub events: u32,
    pub throttle: f32,
}

impl CarState {
    pub fn rpm(&self) -> f32 {
        rad_to_rpm(self.w_e)
    }

    pub fn take_events(&mut self) -> u32 {
        let e = self.events;
        self.events = 0;
        e
    }
}
