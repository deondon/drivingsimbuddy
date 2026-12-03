//! Dynamic Track: generate a lap that trains one skill at a chosen difficulty.
//!
//! A sim-racing coach changes the track between laps. Each focus builds a
//! different shape of lap; `difficulty` (0 = easy, 1 = hard) scales how hard
//! that shape is. The same (focus, difficulty, seed) always gives the same lap.

use crate::{add_road, decorate, Segment, SEG_LEN};

pub const FOCUS_ASSESS: u32 = 0;
pub const FOCUS_SMOOTH: u32 = 1;
pub const FOCUS_LIMITS: u32 = 2;
pub const FOCUS_LINE: u32 = 3;
pub const FOCUS_BRAKING: u32 = 4;
pub const FOCUS_EXIT: u32 = 5;
pub const FOCUS_ELEVATION: u32 = 6;
pub const FOCUS_COMBOS: u32 = 7;
pub const FOCUS_TRAFFIC: u32 = 8;
pub const FOCUS_CONSISTENCY: u32 = 9;
/// 🧑‍🏫 Arcade coach: one lap made of "elements" that the coach adds one by one as the
/// level (`difficulty`, 0..1) rises. Every lap gets a new seed, so a whole new layout.
pub const FOCUS_LADDER: u32 = 10;
/// ⏩ Test laps: the same coach lap with each element once and short straights (~¼ the length).
pub const FOCUS_LADDER_SHORT: u32 = 11;

/// A coach lap, full or short.
pub fn is_ladder(focus: u32) -> bool {
    focus == FOCUS_LADDER || focus == FOCUS_LADDER_SHORT
}

/// The coach's element ladder, easiest first. `LADDER[i]` = the level where element `i` joins
/// the lap. A new element starts gentle and grows over the next `RAMP` of level.
pub const EL_SWEEPERS: usize = 0; // 🟢 gentle sweepers and long straights (always)
pub const EL_BENDS: usize = 1; // ↪️ sharper bends
pub const EL_BRAKING: usize = 2; // 🛑 a long straight into a tight bend
pub const EL_CHICANE: usize = 3; // 🌀 left-right chicane
pub const EL_HILLS: usize = 4; // ⛰️ hills and crests
pub const EL_HAIRPIN: usize = 5; // 🔁 hairpin
pub const EL_TRAFFIC: usize = 6; // 🚗 traffic
pub const EL_CREST_BENDS: usize = 7; // 🎢 bends over the top of a crest
pub const EL_ESSES: usize = 8; // 〰️ esses: linked bends, no room between
pub const EL_WEATHER: usize = 9; // 🌧️ rain or night (set by the page, not the road)
pub const LADDER: [f32; 10] = [0.0, 0.08, 0.16, 0.25, 0.34, 0.44, 0.54, 0.64, 0.74, 0.85];
pub const RAMP: f32 = 0.3;

/// Bit `i` set = element `i` is on a ladder lap at this level.
pub fn ladder_mask(level: f32) -> u32 {
    LADDER.iter().enumerate().filter(|(_, &u)| level >= u).fold(0, |m, (i, _)| m | 1 << i)
}

/// How grown-up element `i` is at `level`: 0 just unlocked (gentle) .. 1 full strength.
fn ramp(level: f32, i: usize) -> f32 {
    ((level - LADDER[i]) / RAMP).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackSpec {
    pub focus: u32,
    pub difficulty: f32,
    pub seed: u32,
}

impl TrackSpec {
    /// Traffic cars on the lap: only the traffic step uses many.
    pub fn traffic(&self) -> usize {
        match self.focus {
            FOCUS_LADDER | FOCUS_LADDER_SHORT => {
                let l = self.difficulty.clamp(0.0, 1.0);
                if l >= LADDER[EL_TRAFFIC] {
                    (3.0 + 21.0 * ramp(l, EL_TRAFFIC)) as usize
                } else {
                    0
                }
            }
            FOCUS_TRAFFIC => (8.0 + 28.0 * self.difficulty) as usize,
            FOCUS_ASSESS | FOCUS_CONSISTENCY => 8,
            _ => 0,
        }
    }
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
    fn sign(&mut self) -> f32 {
        if self.next() < 0.5 {
            -1.0
        } else {
            1.0
        }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Steepest grade a generated lap may use: real roads stay near 10%.
const MAX_GRADE: f32 = 0.10;

/// Segments needed to climb `dy` (in segment lengths) at no more than MAX_GRADE.
fn hill_len(dy: f32) -> usize {
    ((dy.abs() / MAX_GRADE).ceil() as usize).max(30)
}

/// A climb or descent long enough to respect MAX_GRADE, optionally bending.
fn slope(s: &mut Vec<Segment>, curve: f32, dy: f32) {
    let l = hill_len(dy);
    add_road(s, l * 3 / 10, l - 2 * (l * 3 / 10), l * 3 / 10, curve, dy);
}

/// Bring the road back to its start height, a final straight to the line, then props.
fn finish(mut s: Vec<Segment>) -> Vec<Segment> {
    let back = -s.last().map(|g| g.y2).unwrap_or(0.0) / SEG_LEN;
    slope(&mut s, 0.0, back);
    add_road(&mut s, 25, 25, 25, 0.0, 0.0);
    decorate(&mut s);
    s
}

/// 🧑‍🏫 Arcade coach lap at `level` (0 = very easy .. 1 = everything). Each unlocked element
/// appears at least once; the seed shuffles their order, turn directions, sizes and the
/// straights between them, so every lap is a new layout.
fn ladder(level: f32, seed: u32, short: bool) -> Vec<Segment> {
    let l = level.clamp(0.0, 1.0);
    let mut r = Rng(seed.wrapping_mul(2_654_435_761) ^ 0x51_7cc1);
    for _ in 0..3 {
        r.next();
    }
    let n = |x: f32| x.round().max(4.0) as usize;
    let mut s: Vec<Segment> = Vec::new();
    add_road(&mut s, 25, 25, 25, 0.0, 0.0);
    // Most bends turn one way, like a real circuit; some turn back.
    let hand = r.sign();
    let side = |r: &mut Rng| if r.next() < 0.68 { hand } else { -hand };

    let mut pieces: Vec<usize> = Vec::new();
    for e in [EL_BENDS, EL_BRAKING, EL_CHICANE, EL_HILLS, EL_HAIRPIN, EL_CREST_BENDS, EL_ESSES] {
        if l >= LADDER[e] {
            pieces.push(e);
            // A grown-up element sometimes comes twice (not the long hills).
            if !short && ramp(l, e) >= 0.7 && r.next() < 0.3 && e != EL_HILLS && e != EL_CREST_BENDS {
                pieces.push(e);
            }
        }
    }
    // Gentle sweepers fill the lap; fewer as more elements arrive, so laps stay a similar length.
    if short {
        // Test lap: just the newest element (the one being learned) plus one sweeper.
        pieces = pieces.last().copied().into_iter().collect();
    }
    let sweeps = if short { 1 } else { (4 + (r.next() * 3.0) as usize).saturating_sub(pieces.len() / 2).max(1) };
    pieces.extend(std::iter::repeat(EL_SWEEPERS).take(sweeps));
    for i in (1..pieces.len()).rev() {
        let j = ((r.next() * (i + 1) as f32) as usize).min(i);
        pieces.swap(i, j);
    }

    for &e in &pieces {
        // A straight between elements: long when easy, shorter as the level rises.
        let link = if short { 4 } else { n(lerp(34.0, 12.0, l) * r.range(0.6, 1.4)) };
        add_road(&mut s, if short { 4 } else { 10 }, link, if short { 4 } else { 10 }, 0.0, 0.0);
        let t = ramp(l, e);
        match e {
            EL_SWEEPERS => {
                let c = lerp(1.2, 3.0, l) * r.range(0.8, 1.15);
                let sgn = side(&mut r);
                add_road(&mut s, 30, n(r.range(35.0, 75.0)), 30, sgn * c, 0.0);
                if r.next() < 0.4 {
                    // A second, opposite sweeper: a gentle S.
                    add_road(&mut s, 10, n(r.range(10.0, 25.0)), 10, 0.0, 0.0);
                    add_road(&mut s, 25, n(r.range(25.0, 50.0)), 25, -sgn * c * r.range(0.7, 1.0), 0.0);
                }
            }
            EL_BENDS => {
                let c = lerp(3.2, 6.5, t) * r.range(0.9, 1.1);
                let hold = n(lerp(38.0, 24.0, t) * r.range(0.85, 1.15));
                add_road(&mut s, n(hold as f32 * 0.6), hold, n(hold as f32 * 0.6), side(&mut r) * c, 0.0);
            }
            EL_BRAKING => {
                add_road(&mut s, 30, n(lerp(45.0, 85.0, t)), 15, 0.0, 0.0);
                let c = lerp(4.5, 7.5, t) * r.range(0.92, 1.04);
                add_road(&mut s, 10, n(lerp(22.0, 34.0, t)), 15, side(&mut r) * c, 0.0);
            }
            EL_CHICANE => {
                let c = lerp(2.8, 7.0, t) * r.range(0.92, 1.08);
                let gap = n(lerp(12.0, 4.0, t));
                let sgn = r.sign();
                add_road(&mut s, 12, n(lerp(28.0, 18.0, t)), 12, sgn * c, 0.0);
                add_road(&mut s, gap, 4, gap, 0.0, 0.0);
                add_road(&mut s, 12, n(lerp(28.0, 18.0, t)), 12, -sgn * c, 0.0);
            }
            EL_HILLS => {
                let h = lerp(4.0, 12.0, t) * r.range(0.85, 1.1);
                let h = if r.next() < 0.3 { -h } else { h }; // sometimes a dip
                slope(&mut s, 0.0, h);
                add_road(&mut s, 6, n(lerp(16.0, 6.0, t)), 6, 0.0, 0.0);
                slope(&mut s, 0.0, -h);
            }
            EL_HAIRPIN => {
                add_road(&mut s, 30, 60, 15, 0.0, 0.0);
                let c = lerp(8.5, 11.5, t) * r.range(0.95, 1.03);
                add_road(&mut s, 12, n(lerp(30.0, 46.0, t)), 15, side(&mut r) * c, 0.0);
            }
            EL_CREST_BENDS => {
                let h = lerp(5.0, 12.0, t) * r.range(0.85, 1.1);
                slope(&mut s, 0.0, h);
                add_road(&mut s, 6, n(lerp(12.0, 4.0, t)), 6, 0.0, 0.0);
                slope(&mut s, side(&mut r) * lerp(2.0, 5.0, t), -h);
            }
            EL_ESSES => {
                let k = if t > 0.5 { 4 } else { 3 };
                let c = lerp(3.0, 6.0, t) * r.range(0.9, 1.1);
                let gap = n(lerp(10.0, 4.0, t));
                let mut sgn = r.sign();
                for _ in 0..k {
                    add_road(&mut s, 10, n(lerp(22.0, 14.0, t)), 10, sgn * c, 0.0);
                    add_road(&mut s, gap, 2, gap, 0.0, 0.0);
                    sgn = -sgn;
                }
            }
            _ => {}
        }
    }
    finish(s)
}

pub fn generate(spec: TrackSpec) -> Vec<Segment> {
    if is_ladder(spec.focus) {
        return ladder(spec.difficulty, spec.seed, spec.focus == FOCUS_LADDER_SHORT);
    }
    let d = spec.difficulty.clamp(0.0, 1.0);
    let mut r = Rng(spec.seed.wrapping_mul(2_654_435_761) ^ (spec.focus + 1).wrapping_mul(40_503));
    let mut s: Vec<Segment> = Vec::new();
    // Every lap starts and ends on a straight, so changing the track at the line is seamless.
    add_road(&mut s, 25, 25, 25, 0.0, 0.0);
    let n = |x: f32| x.round().max(4.0) as usize;
    let bend = |s: &mut Vec<Segment>, r: &mut Rng, c: f32, hold: f32, hill: f32| {
        let e = n(hold * 0.6);
        add_road(s, e, n(hold), e, r.sign() * c, hill);
    };
    match spec.focus {
        FOCUS_SMOOTH => {
            // Long flowing sweepers: rewards gentle, steady steering.
            for _ in 0..6 {
                let c = lerp(1.5, 5.0, d) * r.range(0.8, 1.1);
                add_road(&mut s, 50, n(lerp(70.0, 40.0, d)), 50, r.sign() * c, 0.0);
                add_road(&mut s, 15, 15, 15, 0.0, 0.0);
            }
        }
        FOCUS_LIMITS => {
            // Bends that need the full road width: punishes running wide.
            for _ in 0..7 {
                let c = lerp(3.0, 7.5, d) * r.range(0.85, 1.1);
                bend(&mut s, &mut r, c, lerp(30.0, 60.0, d), 0.0);
                add_road(&mut s, 20, 20, 20, 0.0, 0.0);
            }
        }
        FOCUS_LINE => {
            // Mixed bends of different radii: the line changes every corner.
            for _ in 0..8 {
                let c = lerp(2.5, 8.0, d) * r.range(0.6, 1.1);
                let hold = r.range(20.0, 60.0);
                bend(&mut s, &mut r, c, hold, 0.0);
                add_road(&mut s, n(r.range(10.0, 30.0)), 10, 10, 0.0, 0.0);
            }
        }
        FOCUS_BRAKING => {
            // Long straights into tight hairpins: brake late, but brake enough.
            for _ in 0..5 {
                add_road(&mut s, 40, n(lerp(60.0, 90.0, d)), 20, 0.0, 0.0);
                let c = lerp(5.0, 11.0, d) * r.range(0.9, 1.05);
                add_road(&mut s, 10, n(lerp(25.0, 50.0, d)), 15, r.sign() * c, 0.0);
            }
        }
        FOCUS_EXIT => {
            // Medium bends onto long straights: exit speed decides the straight.
            for _ in 0..5 {
                let c = lerp(4.0, 9.0, d) * r.range(0.9, 1.05);
                bend(&mut s, &mut r, c, lerp(25.0, 45.0, d), 0.0);
                add_road(&mut s, 30, 90, 30, 0.0, 0.0);
            }
        }
        FOCUS_ELEVATION => {
            // Crests and dips, with bends placed over the top of the hills.
            for _ in 0..5 {
                let h = lerp(6.0, 22.0, d) * r.range(0.8, 1.1);
                slope(&mut s, 0.0, h);
                // A short crest, then a bending descent.
                add_road(&mut s, 6, n(lerp(14.0, 4.0, d)), 6, 0.0, 0.0);
                let c = r.sign() * lerp(2.0, 5.5, d);
                slope(&mut s, c, -h);
                add_road(&mut s, 15, 15, 15, 0.0, 0.0);
            }
        }
        FOCUS_COMBOS => {
            // Chicanes: quick left-right changes with less and less room between.
            for _ in 0..5 {
                let c = lerp(3.0, 8.0, d) * r.range(0.9, 1.1);
                let gap = n(lerp(20.0, 4.0, d));
                let sgn = r.sign();
                add_road(&mut s, 12, n(lerp(30.0, 18.0, d)), 12, sgn * c, 0.0);
                add_road(&mut s, gap, 4, gap, 0.0, 0.0);
                add_road(&mut s, 12, n(lerp(30.0, 18.0, d)), 12, -sgn * c, 0.0);
                add_road(&mut s, 30, 30, 30, 0.0, 0.0);
            }
        }
        FOCUS_TRAFFIC => {
            // Moderate track: the challenge is the cars, not the corners.
            for _ in 0..6 {
                bend(&mut s, &mut r, lerp(2.0, 4.0, d), 40.0, 0.0);
                add_road(&mut s, 30, 40, 30, 0.0, 0.0);
            }
        }
        _ => {
            // Assessment and consistency: a bit of everything.
            bend(&mut s, &mut r, lerp(2.5, 6.0, d), 40.0, 0.0);
            slope(&mut s, 0.0, lerp(4.0, 12.0, d));
            bend(&mut s, &mut r, lerp(4.0, 9.0, d), 30.0, 0.0);
            add_road(&mut s, 40, 80, 20, 0.0, 0.0);
            let c = lerp(5.0, 10.0, d);
            add_road(&mut s, 10, 35, 15, r.sign() * c, 0.0);
            let sgn = r.sign();
            add_road(&mut s, 12, 20, 12, sgn * lerp(3.0, 7.0, d), 0.0);
            add_road(&mut s, 8, 4, 8, 0.0, 0.0);
            add_road(&mut s, 12, 20, 12, -sgn * lerp(3.0, 7.0, d), 0.0);
            slope(&mut s, 0.0, -lerp(4.0, 12.0, d));
            bend(&mut s, &mut r, lerp(2.0, 4.0, d), 60.0, 0.0);
        }
    }
    finish(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::racing_line;

    fn all_specs() -> Vec<TrackSpec> {
        let mut v = Vec::new();
        for focus in 0..10 {
            for k in 0..=4 {
                v.push(TrackSpec { focus, difficulty: k as f32 / 4.0, seed: 7 + focus });
            }
        }
        v
    }

    #[test]
    fn every_generated_lap_is_closed_and_drivable() {
        for spec in all_specs() {
            let t = generate(spec);
            assert!(t.len() > 500 && t.len() < 3000, "{spec:?} len {}", t.len());
            assert!(t.last().unwrap().y2.abs() < 1.0, "{spec:?} ends at height {}", t.last().unwrap().y2);
            assert_eq!(t[0].curve, 0.0);
            assert_eq!(t.last().unwrap().curve, 0.0);
            for w in t.windows(2) {
                assert!((w[0].y2 - w[1].y1).abs() < 1e-3);
            }
            let line = racing_line::solve(&t, crate::LAT_G_PER_CURVE);
            assert!(line.lap_time.is_finite() && line.lap_time > 10.0, "{spec:?} lap {}", line.lap_time);
        }
    }

    #[test]
    fn harder_means_sharper_or_hillier() {
        for focus in [FOCUS_LIMITS, FOCUS_LINE, FOCUS_BRAKING, FOCUS_EXIT, FOCUS_COMBOS, FOCUS_SMOOTH] {
            let max_c = |d: f32| generate(TrackSpec { focus, difficulty: d, seed: 3 }).iter().map(|s| s.curve.abs()).fold(0.0, f32::max);
            assert!(max_c(1.0) > max_c(0.0) * 1.5, "focus {focus}: {} vs {}", max_c(1.0), max_c(0.0));
        }
        let hill = |d: f32| generate(TrackSpec { focus: FOCUS_ELEVATION, difficulty: d, seed: 3 }).iter().map(|s| s.y2).fold(0.0, f32::max);
        assert!(hill(1.0) > hill(0.0) * 2.0);
    }

    #[test]
    fn generated_hills_respect_a_real_road_grade() {
        for spec in all_specs() {
            let t = generate(spec);
            let worst = t.iter().map(|s| (s.y2 - s.y1).abs() / SEG_LEN).fold(0.0, f32::max);
            assert!(worst <= MAX_GRADE * 1.6, "{spec:?} grade {:.0}%", worst * 100.0);
        }
    }

    #[test]
    fn hard_braking_laps_actually_need_the_brakes_and_are_slower() {
        let easy = racing_line::solve_real(&generate(TrackSpec { focus: FOCUS_BRAKING, difficulty: 0.0, seed: 1 }));
        let hard = racing_line::solve_real(&generate(TrackSpec { focus: FOCUS_BRAKING, difficulty: 1.0, seed: 1 }));
        let brakes = |l: &racing_line::RacingLine| l.pedal.iter().filter(|&&q| q == racing_line::PEDAL_BRAKE).count();
        assert!(brakes(&hard) > 20, "hard braking lap brakes on {} segments", brakes(&hard));
        assert!(hard.p.iter().cloned().fold(1.0, f32::min) < easy.p.iter().cloned().fold(1.0, f32::min));
    }

    #[test]
    fn same_spec_same_lap_and_seed_changes_it() {
        let a = generate(TrackSpec { focus: FOCUS_LINE, difficulty: 0.5, seed: 11 });
        let b = generate(TrackSpec { focus: FOCUS_LINE, difficulty: 0.5, seed: 11 });
        let c = generate(TrackSpec { focus: FOCUS_LINE, difficulty: 0.5, seed: 12 });
        let sig = |t: &[Segment]| t.iter().map(|s| s.curve).sum::<f32>();
        assert_eq!(sig(&a), sig(&b));
        assert_ne!(sig(&a), sig(&c));
    }

    // ---- 🧑‍🏫 Arcade coach ladder (FOCUS_LADDER) ----

    fn lad(level: f32, seed: u32) -> Vec<Segment> {
        generate(TrackSpec { focus: FOCUS_LADDER, difficulty: level, seed })
    }
    fn max_curve(t: &[Segment]) -> f32 {
        t.iter().map(|s| s.curve.abs()).fold(0.0, f32::max)
    }
    fn max_height(t: &[Segment]) -> f32 {
        t.iter().map(|s| s.y2.abs()).fold(0.0, f32::max)
    }
    /// Bends (|curve| > 2) followed within 60 segments by a bend the other way: chicanes / esses.
    fn quick_flips(t: &[Segment]) -> usize {
        let mut n = 0;
        let mut i = 0;
        while i < t.len() {
            let c = t[i].curve;
            if c.abs() > 2.0 {
                let mut j = i + 1;
                while j < t.len() && t[j].curve.abs() > 2.0 && t[j].curve.signum() == c.signum() {
                    j += 1;
                }
                if t[j.min(t.len() - 1)..(j + 60).min(t.len())].iter().any(|s| s.curve.abs() > 2.0 && s.curve.signum() != c.signum()) {
                    n += 1;
                }
                i = j;
            } else {
                i += 1;
            }
        }
        n
    }
    /// Layout fingerprint: mean signed curve in 48 bins along the lap.
    fn shape(t: &[Segment]) -> Vec<f32> {
        (0..48).map(|b| {
            let (a, z) = (b * t.len() / 48, (b + 1) * t.len() / 48);
            t[a..z].iter().map(|s| s.curve).sum::<f32>() / (z - a) as f32
        }).collect()
    }

    #[test]
    #[ignore]
    fn ladder_print_lengths() {
        for k in 0..=10 {
            let l = k as f32 / 10.0;
            let v: Vec<usize> = (1..30).map(|s| lad(l, s * 7919).len()).collect();
            let mc: f32 = (1..30).map(|s| max_curve(&lad(l, s))).sum::<f32>() / 29.0;
            println!("level {l:.1}: len {}..{} curve {mc:.2} mask {:010b}", v.iter().min().unwrap(), v.iter().max().unwrap(), ladder_mask(l));
        }
    }

    #[test]
    fn short_test_laps_are_much_shorter_and_drivable() {
        for (lv, seed) in [(0.0, 1), (0.5, 2), (1.0, 3)] {
            let full = generate(TrackSpec { focus: FOCUS_LADDER, difficulty: lv, seed }).len();
            let short = generate(TrackSpec { focus: FOCUS_LADDER_SHORT, difficulty: lv, seed });
            assert!(short.len() * 2 < full, "level {lv}: short {} vs full {full}", short.len());
            assert!(short.len() > 150);
            let first = short.first().unwrap().y1;
            assert!((short.last().unwrap().y2 - first).abs() < 1.0, "short lap closes flat");
        }
    }

    #[test]
    fn ladder_adds_one_element_at_a_time_in_order() {
        assert_eq!(ladder_mask(0.0), 1 << EL_SWEEPERS);
        let mut prev = 0u32;
        for k in 0..=100 {
            let m = ladder_mask(k as f32 / 100.0);
            assert_eq!(m & prev, prev, "elements are never taken away as the level rises");
            assert!((m ^ prev).count_ones() <= 1, "at most one new element per step");
            prev = m;
        }
        assert_eq!(ladder_mask(1.0), (1 << LADDER.len()) - 1);
        assert!(LADDER.windows(2).all(|w| w[0] < w[1] && w[1] - w[0] >= 0.07), "gentle, evenly spaced steps");
    }

    #[test]
    fn ladder_level_0_is_gentle_flat_and_empty() {
        for seed in 1..40 {
            let t = lad(0.0, seed);
            assert!(max_curve(&t) < 2.0, "seed {seed}: curve {}", max_curve(&t));
            assert!(max_height(&t) < 1e-3, "seed {seed}: hills on level 0");
            assert_eq!(quick_flips(&t), 0, "seed {seed}: chicane on level 0");
            assert_eq!(TrackSpec { focus: FOCUS_LADDER, difficulty: 0.0, seed }.traffic(), 0);
            let line = racing_line::solve(&t, crate::LAT_G_PER_CURVE / crate::GRIP_ARCADE);
            let brakes = line.pedal.iter().filter(|&&q| q == racing_line::PEDAL_BRAKE).count();
            assert_eq!(brakes, 0, "seed {seed}: level 0 is flat out, no braking");
        }
    }

    #[test]
    fn ladder_elements_show_up_on_the_road_when_unlocked() {
        for seed in 1..25 {
            // Before the chicane: no left-right flips; from it on: at least one.
            assert!(quick_flips(&lad(LADDER[EL_CHICANE], seed)) >= 1, "seed {seed}: chicane missing");
            // Before hills: flat. From hills on: the road climbs.
            assert!(max_height(&lad(LADDER[EL_HILLS] - 0.01, seed)) < 1e-3, "seed {seed}: hill too early");
            assert!(max_height(&lad(LADDER[EL_HILLS], seed)) > 1.0, "seed {seed}: hill missing");
            // Hairpins are the tightest bends: none before they unlock.
            for l in [0.1, 0.2, 0.3, LADDER[EL_HAIRPIN] - 0.01] {
                assert!(max_curve(&lad(l, seed)) < 8.0, "seed {seed} level {l}: hairpin too early {}", max_curve(&lad(l, seed)));
            }
            assert!(max_curve(&lad(LADDER[EL_HAIRPIN], seed)) >= 8.0, "seed {seed}: hairpin missing");
            // Traffic joins at its rung and grows after.
            let tr = |l: f32| TrackSpec { focus: FOCUS_LADDER, difficulty: l, seed }.traffic();
            assert_eq!(tr(LADDER[EL_TRAFFIC] - 0.01), 0);
            assert!(tr(LADDER[EL_TRAFFIC]) >= 3 && tr(1.0) > tr(LADDER[EL_TRAFFIC]) * 4);
        }
    }

    #[test]
    fn ladder_gets_harder_as_the_level_rises() {
        let avg = |l: f32, f: &dyn Fn(&[Segment]) -> f32| (1..21).map(|s| f(&lad(l, s))).sum::<f32>() / 20.0;
        let curve = |t: &[Segment]| max_curve(t);
        let flips = |t: &[Segment]| quick_flips(t) as f32;
        let mut last = (0.0, 0.0);
        for l in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let now = (avg(l, &curve), avg(l, &flips));
            assert!(now.0 >= last.0 - 0.3 && now.1 >= last.1 - 0.3, "level {l}: {now:?} after {last:?}");
            last = now;
        }
        let slow = |l: f32| (1..11).map(|s| racing_line::solve(&lad(l, s), crate::LAT_G_PER_CURVE / crate::GRIP_ARCADE).p.iter().cloned().fold(1.0, f32::min)).sum::<f32>();
        assert!(slow(1.0) < slow(0.0) * 0.6, "hard laps need much slower corners");
    }

    #[test]
    fn ladder_every_lap_is_a_new_layout() {
        for l in [0.0, 0.3, 0.6, 1.0] {
            let shapes: Vec<_> = (1..13).map(|s| shape(&lad(l, s))).collect();
            for i in 0..shapes.len() {
                for j in i + 1..shapes.len() {
                    let d: f32 = shapes[i].iter().zip(&shapes[j]).map(|(a, b)| (a - b).abs()).sum();
                    assert!(d > 2.0, "level {l}: seeds {} and {} look the same (d {d})", i + 1, j + 1);
                }
            }
            assert_eq!(shape(&lad(l, 5)), shape(&lad(l, 5)), "same seed, same lap");
        }
    }

    #[test]
    fn ladder_laps_close_and_are_drivable() {
        for k in 0..=20 {
            for seed in 1..13 {
                let l = k as f32 / 20.0;
                let t = lad(l, seed * 7919);
                assert!(t.len() > 500 && t.len() < 3000, "level {l} seed {seed}: len {}", t.len());
                assert!(t.last().unwrap().y2.abs() < 1.0);
                assert_eq!(t[0].curve, 0.0);
                assert_eq!(t.last().unwrap().curve, 0.0);
                for w in t.windows(2) {
                    assert!((w[0].y2 - w[1].y1).abs() < 1e-3);
                }
                let worst = t.iter().map(|s| (s.y2 - s.y1).abs() / SEG_LEN).fold(0.0, f32::max);
                assert!(worst <= MAX_GRADE * 1.6, "level {l}: grade {:.0}%", worst * 100.0);
                let line = racing_line::solve(&t, crate::LAT_G_PER_CURVE);
                assert!(line.lap_time.is_finite() && line.lap_time > 10.0);
            }
        }
    }

    #[test]
    fn traffic_scales_only_on_the_traffic_step() {
        assert_eq!(TrackSpec { focus: FOCUS_LINE, difficulty: 1.0, seed: 0 }.traffic(), 0);
        let lo = TrackSpec { focus: FOCUS_TRAFFIC, difficulty: 0.0, seed: 0 }.traffic();
        let hi = TrackSpec { focus: FOCUS_TRAFFIC, difficulty: 1.0, seed: 0 }.traffic();
        assert!(hi > lo * 3);
    }
}
