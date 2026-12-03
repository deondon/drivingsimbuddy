//! Weather and time of day (ADR-0008).
//!
//! An `Env` is a preset of physics multipliers and a render palette:
//! - `grip` multiplies tyre grip, so `Sim::k_lat()` (and with it the racing line, the
//!   ideal speeds, the cues and the corner windows) follows the road surface.
//! - `brake` multiplies the braking deceleration (Arcade brake, Clutch School brake force
//!   and the racing-line solver's braking limit), so braking points move earlier.
//! - The rest is render-only: sky, fog, lights, rain streaks and the wet sheen.
//!
//! Sunset is the original look with multipliers of exactly 1.0, so its physics are
//! byte-for-byte what they were before this module existed.

pub type Rgb = [u8; 3];

pub const ENV_SUNSET: u32 = 0;
pub const ENV_NIGHT: u32 = 1;
pub const ENV_RAIN: u32 = 2;
pub const ENV_FOG: u32 = 3;
pub const ENV_COUNT: u32 = 4;
pub const ENV_NAMES: [&str; ENV_COUNT as usize] = ["sunset", "night", "rain", "fog"];

/// Wet grip (fraction of dry) and wet braking (fraction of dry deceleration).
pub const WET_GRIP: f32 = 0.7;
pub const WET_BRAKE: f32 = 0.75;

#[derive(Clone, Copy, Debug)]
pub struct Env {
    /// Tyre grip multiplier (1 = dry).
    pub grip: f32,
    /// Braking deceleration multiplier (1 = dry).
    pub brake: f32,
    /// Fog density: visibility at depth d (fraction of the draw distance) is exp(-d²·density).
    pub fog_density: f32,
    /// Sky gradient: top, middle, horizon.
    pub sky: [Rgb; 3],
    /// Colour everything fades into with distance.
    pub fog: Rgb,
    /// Striped sunset sun (colour), or none.
    pub sun: Option<Rgb>,
    pub moon: bool,
    /// Star brightness (0 = none) and count.
    pub stars: f32,
    pub star_n: u32,
    /// Cloud colours (upper, lower), alpha and count.
    pub cloud: [Rgb; 2],
    pub cloud_a: f32,
    pub cloud_n: u32,
    /// Mountain layers: haze, far, near; plus the rim light alpha on the far ridge.
    pub mtn: [Rgb; 3],
    pub rim: f32,
    pub grass: [Rgb; 2],
    pub road: [Rgb; 2],
    /// Ambient light on props and cars (1 = daylight colours as drawn).
    pub light: f32,
    /// Street lamps: extra glow and light pools on the road (0 = off).
    pub lamps: f32,
    /// Headlight cone in front of the player's car (0 = off).
    pub headlights: f32,
    /// Rain streaks on screen and spray behind cars (0 = dry).
    pub rain: f32,
    /// Wet road: sky sheen and streaky reflections of lamps and tail lights (0 = dry).
    pub wet: f32,
}

pub const ENVS: [Env; ENV_COUNT as usize] = [
    // 🌅 Sunset: the original palette (see lib.rs before ADR-0008).
    Env {
        grip: 1.0,
        brake: 1.0,
        fog_density: 5.0,
        sky: [[0x0d, 0x08, 0x20], [0x3a, 0x16, 0x40], [0xff, 0x6a, 0x1a]],
        fog: [0x4a, 0x22, 0x2a],
        sun: Some([0xff, 0xc2, 0x5c]),
        moon: false,
        stars: 1.0,
        star_n: 70,
        cloud: [[0x3a, 0x16, 0x40], [0xff, 0x9a, 0x5c]],
        cloud_a: 0.22,
        cloud_n: 6,
        mtn: [[0x5a, 0x24, 0x3c], [0x2a, 0x15, 0x30], [0x1a, 0x0e, 0x1f]],
        rim: 0.5,
        grass: [[0x1f, 0x40, 0x1f], [0x19, 0x36, 0x19]],
        road: [[0x3c, 0x3c, 0x40], [0x37, 0x37, 0x3b]],
        light: 1.0,
        lamps: 0.0,
        headlights: 0.0,
        rain: 0.0,
        wet: 0.0,
    },
    // 🌙 Night: dark sky, moon, lamps light the road, headlights show the next ~50 m.
    Env {
        grip: 1.0,
        brake: 1.0,
        fog_density: 6.5,
        sky: [[0x02, 0x03, 0x0a], [0x06, 0x0b, 0x1e], [0x16, 0x20, 0x3a]],
        fog: [0x08, 0x0b, 0x14],
        sun: None,
        moon: true,
        stars: 1.6,
        star_n: 160,
        cloud: [[0x0c, 0x12, 0x24], [0x1c, 0x24, 0x3c]],
        cloud_a: 0.25,
        cloud_n: 4,
        mtn: [[0x10, 0x16, 0x2a], [0x09, 0x0d, 0x1b], [0x04, 0x06, 0x0d]],
        rim: 0.3,
        grass: [[0x0b, 0x17, 0x0d], [0x09, 0x13, 0x0b]],
        road: [[0x22, 0x22, 0x28], [0x1f, 0x1f, 0x25]],
        light: 0.38,
        lamps: 1.0,
        headlights: 1.0,
        rain: 0.0,
        wet: 0.0,
    },
    // 🌧️ Rain: grey sky, wet road, 70% grip and 75% braking.
    Env {
        grip: WET_GRIP,
        brake: WET_BRAKE,
        fog_density: 9.0,
        sky: [[0x2a, 0x2f, 0x36], [0x45, 0x4b, 0x53], [0x6a, 0x70, 0x77]],
        fog: [0x58, 0x5e, 0x65],
        sun: None,
        moon: false,
        stars: 0.0,
        star_n: 0,
        cloud: [[0x33, 0x38, 0x40], [0x5a, 0x60, 0x68]],
        cloud_a: 0.45,
        cloud_n: 12,
        mtn: [[0x55, 0x5b, 0x62], [0x45, 0x4b, 0x52], [0x34, 0x39, 0x3f]],
        rim: 0.0,
        grass: [[0x1a, 0x33, 0x1d], [0x16, 0x2c, 0x19]],
        road: [[0x2e, 0x2f, 0x33], [0x2a, 0x2b, 0x2f]],
        light: 0.78,
        lamps: 0.55,
        headlights: 0.35,
        rain: 1.0,
        wet: 1.0,
    },
    // 🌫️ Fog: pale and flat, you see ~120 m.
    Env {
        grip: 1.0,
        brake: 1.0,
        fog_density: 30.0,
        sky: [[0x8e, 0x94, 0x9a], [0xa6, 0xab, 0xb0], [0xb6, 0xba, 0xbe]],
        fog: [0xb0, 0xb4, 0xb8],
        sun: None,
        moon: false,
        stars: 0.0,
        star_n: 0,
        cloud: [[0x9c, 0xa1, 0xa6], [0xb4, 0xb8, 0xbc]],
        cloud_a: 0.3,
        cloud_n: 5,
        mtn: [[0xb3, 0xb7, 0xbb], [0xaf, 0xb3, 0xb7], [0xab, 0xaf, 0xb4]],
        rim: 0.0,
        grass: [[0x2a, 0x45, 0x2d], [0x25, 0x3e, 0x28]],
        road: [[0x40, 0x40, 0x44], [0x3b, 0x3b, 0x3f]],
        light: 0.92,
        lamps: 0.45,
        headlights: 0.25,
        rain: 0.0,
        wet: 0.0,
    },
];

/// Preset by id (out-of-range ids fall back to Sunset).
pub fn get(id: u32) -> &'static Env {
    &ENVS[if id < ENV_COUNT { id as usize } else { 0 }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sunset_is_dry_and_only_rain_changes_grip() {
        let s = get(ENV_SUNSET);
        assert_eq!((s.grip, s.brake), (1.0, 1.0));
        for id in [ENV_NIGHT, ENV_FOG] {
            assert_eq!((get(id).grip, get(id).brake), (1.0, 1.0));
        }
        assert_eq!((get(ENV_RAIN).grip, get(ENV_RAIN).brake), (WET_GRIP, WET_BRAKE));
        assert_eq!(get(99).fog_density, s.fog_density);
    }

    #[test]
    fn sky_top_never_matches_the_ground_colours() {
        for e in ENVS {
            assert_ne!(e.sky[0], e.fog);
            assert!(!e.grass.contains(&e.sky[0]) && !e.road.contains(&e.sky[0]));
        }
    }
}
