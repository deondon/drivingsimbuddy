//! Weather and time of day (ADR-0008): physics follow the road surface, Sunset stays
//! byte-for-byte the same, and each preset looks the way it should.
use drivesim::env::{self, ENV_COUNT, ENV_FOG, ENV_NIGHT, ENV_RAIN, ENV_SUNSET};
use drivesim::racing_line::PEDAL_BRAKE;
use drivesim::track_gen::TrackSpec;
use drivesim::{Sim, MAX_SPEED, MODE_ARCADE, MODE_TRAINER};

fn sim(mode: u32, spec: Option<TrackSpec>, env: u32) -> Sim {
    let mut s = Sim::new(320, 180);
    s.set_mode(mode);
    s.set_track(spec);
    s.set_env(env);
    s.traffic.clear();
    s
}

fn brake_segs(s: &Sim) -> usize {
    s.line.pedal.iter().filter(|&&q| q == PEDAL_BRAKE).count()
}

const DYN: Option<TrackSpec> = Some(TrackSpec { focus: 4, difficulty: 0.8, seed: 7 });


#[test]
fn night_and_fog_keep_dry_physics() {
    for e in [ENV_NIGHT, ENV_FOG] {
        let (a, b) = (sim(MODE_ARCADE, None, ENV_SUNSET), sim(MODE_ARCADE, None, e));
        assert_eq!(a.line.lap_time.to_bits(), b.line.lap_time.to_bits());
        assert_eq!(a.k_lat(), b.k_lat());
    }
}

#[test]
fn rain_line_is_slower_and_brakes_earlier() {
    for (mode, spec) in [(MODE_ARCADE, None), (MODE_ARCADE, DYN), (MODE_TRAINER, None), (MODE_ARCADE, Some(TrackSpec { focus: 7, difficulty: 1.0, seed: 5 }))] {
        let (dry, wet) = (sim(mode, spec, ENV_SUNSET), sim(mode, spec, ENV_RAIN));
        assert!(wet.line.lap_time > dry.line.lap_time * 1.05, "{spec:?}: wet {} vs dry {}", wet.line.lap_time, dry.line.lap_time);
        assert!(brake_segs(&wet) > brake_segs(&dry), "{spec:?}: wet brakes on {} segs, dry {}", brake_segs(&wet), brake_segs(&dry));
        assert!((wet.k_lat() - dry.k_lat() / env::WET_GRIP).abs() < 1e-5);
        // Every ideal speed is at or below the dry one.
        assert!(wet.line.p.iter().zip(&dry.line.p).all(|(w, d)| *w <= *d + 1e-5));
        // The lap's stats see the wet optimal.
        assert_eq!(wet.lap_stats.optimal, wet.line.lap_time);
    }
}

#[test]
fn rain_brakes_softer_in_arcade() {
    let stop = |e: u32| {
        let mut s = sim(MODE_ARCADE, None, e);
        s.speed = MAX_SPEED * 0.8;
        let mut d = 0.0;
        while s.speed > MAX_SPEED * 0.2 {
            let p = s.position;
            s.step(1.0 / 60.0, 0.0, 0.0, 1.0, 0.0);
            d += (s.position - p).rem_euclid(s.track_len);
        }
        d
    };
    let (dry, wet) = (stop(ENV_SUNSET), stop(ENV_RAIN));
    assert!(wet > dry * 1.15, "wet stop {wet} vs dry {dry}");
}

#[test]
fn reset_and_set_track_keep_the_weather() {
    let mut s = sim(MODE_ARCADE, None, ENV_RAIN);
    s.reset();
    assert_eq!(s.env, ENV_RAIN);
    s.set_track(DYN);
    assert_eq!(s.env, ENV_RAIN);
    assert_eq!(s.line.lap_time, sim(MODE_ARCADE, DYN, ENV_RAIN).line.lap_time);
    s.set_env(99);
    assert_eq!(s.env, ENV_SUNSET);
}


fn luma(s: &Sim) -> f32 {
    s.fb.chunks(4).map(|p| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32).sum::<f32>() / (s.w * s.h) as f32
}

/// Average luminance over a few spots round the lap.
fn mean_luma(env: u32) -> f32 {
    let mut s = sim(MODE_ARCADE, None, env);
    s.speed = MAX_SPEED * 0.5;
    (0..8)
        .map(|k| {
            s.position = s.track_len * k as f32 / 8.0;
            s.render();
            luma(&s)
        })
        .sum::<f32>()
        / 8.0
}

#[test]
fn night_is_darker_and_fog_is_paler_than_sunset() {
    let (sun, night, fog) = (mean_luma(ENV_SUNSET), mean_luma(ENV_NIGHT), mean_luma(ENV_FOG));
    assert!(night < sun * 0.7, "night {night} vs sunset {sun}");
    assert!(fog > sun, "fog {fog} vs sunset {sun}");
}

#[test]
fn headlights_light_the_road_ahead_at_night() {
    // Same frame with the headlight cone and without it (lamps and palette kept).
    let mut s = sim(MODE_ARCADE, Some(TrackSpec { focus: 1, difficulty: 0.2, seed: 1 }), ENV_NIGHT);
    s.position = s.track_len * 0.3;
    s.render();
    let (w, h) = (s.w, s.h);
    let y = h * 60 / 100;
    let lit: i32 = (w * 2 / 5..w * 3 / 5).map(|x| s.fb[(y * w + x) * 4] as i32).sum();
    let y2 = h * 52 / 100; // far beyond the beam
    let dark: i32 = (w * 2 / 5..w * 3 / 5).map(|x| s.fb[(y2 * w + x) * 4] as i32).sum();
    assert!(lit > dark + 20 * (w as i32 / 5), "lit road {lit} vs far road {dark}");
}

#[test]
fn fog_hides_far_props() {
    let seg_m = drivesim::SEG_LEN * drivesim::cues::M_PER_UNIT;
    let at = |e: u32, m: f32| sim(MODE_ARCADE, None, e).fog_at(m / seg_m);
    assert!(at(ENV_FOG, 120.0) > 0.97, "fog at 120 m: {}", at(ENV_FOG, 120.0));
    assert!(at(ENV_FOG, 40.0) < 0.5, "fog at 40 m: {}", at(ENV_FOG, 40.0));
    assert!(at(ENV_SUNSET, 120.0) < 0.6, "sunset at 120 m: {}", at(ENV_SUNSET, 120.0));
    // On screen: a billboard ~150 m ahead shows at Sunset and is lost in the fog.
    let board_shows = |e: u32| {
        let mut s = sim(MODE_ARCADE, Some(TrackSpec { focus: 1, difficulty: 0.0, seed: 2 }), e);
        for g in s.segs.iter_mut() {
            g.props = Default::default();
        }
        s.render();
        let plain = s.fb.clone();
        let ahead = ((s.position + 150.0 / drivesim::cues::M_PER_UNIT) / drivesim::SEG_LEN) as usize % s.segs.len();
        s.segs[ahead].props[0] = drivesim::Prop { off: 1.6, kind: drivesim::PropKind::Billboard, corner: 0 };
        s.render();
        s.fb.iter().zip(&plain).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap()
    };
    assert!(board_shows(ENV_SUNSET) > 40, "sunset board diff {}", board_shows(ENV_SUNSET));
    assert!(board_shows(ENV_FOG) < 12, "fog board diff {}", board_shows(ENV_FOG));
}

#[test]
fn rain_draws_streaks_and_every_env_renders_opaque() {
    for e in 0..ENV_COUNT {
        let mut s = sim(MODE_ARCADE, None, e);
        s.speed = MAX_SPEED * 0.7;
        s.show_line = true;
        s.show_cues = true;
        for i in 0..20 {
            s.position = s.track_len * i as f32 / 20.0;
            s.render();
            assert!(s.fb.chunks(4).all(|p| p[3] == 255), "env {e}");
        }
    }
    let mut a = sim(MODE_ARCADE, None, ENV_RAIN);
    a.render();
    let before = a.fb.clone();
    a.step(1.0 / 60.0, 0.0, 0.0, 0.0, 0.0);
    a.render();
    assert_ne!(before, a.fb, "rain should move between frames");
}
