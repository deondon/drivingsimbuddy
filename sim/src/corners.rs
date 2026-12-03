//! Corner-by-corner analysis (ADR-0005).
//!
//! Corners come from the same bend split as the racing-line solver. During a lap
//! the sim records, per segment, the time spent there, the entry speed, the
//! lowest speed, the biggest error from the optimal line and off-road time.
//! At the line each corner is scored over its window against the optimal line's
//! time over the same stretch. Windows tile the lap: each one runs from the fastest
//! point of the straight before the corner (where braking starts) to the fastest
//! point of the straight after it, so the braking zone and the exit drag are counted,
//! and the corner losses add up to the whole lap's loss.

use crate::racing_line::{bends, RacingLine};
use crate::Segment;

/// Bends shorter than this (segments) are merged into a neighbour.
const MIN_LEN: usize = 15;
/// Same-sign bends this close together are one corner.
const JOIN_GAP: usize = 6;
/// A short bend joins a neighbour only if it is this close; otherwise it is dropped.
const NEAR: usize = 30;
/// Default window before the start / after the end (before `fit_windows`).
pub const LEAD: usize = 20;
/// Exit speed is read this many segments after the corner's end.
pub const TAIL: usize = 15;
/// Floats per corner in `sim_corner_meta`.
pub const META_N: usize = 3;
/// Floats per corner in `sim_last_corners` (see `CornerStats::to_array`).
pub const STATS_N: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    /// 1-based, in lap order.
    pub id: usize,
    pub start: usize,
    /// Segment with the largest |curve|.
    pub apex: usize,
    /// Exclusive.
    pub end: usize,
    /// +1 = bends right, -1 = left.
    pub sign: f32,
    /// Analysis window [from, to) in driving order; may wrap the start line.
    pub from: usize,
    pub to: usize,
}

/// Number the corners of a lap in order.
pub fn corners(segs: &[Segment]) -> Vec<Corner> {
    let n = segs.len();
    let raw = bends(segs);
    // 1. Join same-sign bends separated by a tiny straight.
    let mut joined: Vec<(usize, usize, f32)> = Vec::new();
    for b in raw {
        match joined.last_mut() {
            Some(l) if l.2 == b.2 && b.0 - l.1 <= JOIN_GAP => l.1 = b.1,
            _ => joined.push(b),
        }
    }
    // 2. Merge short bends into the nearer neighbour (or drop them if isolated).
    let mut out: Vec<(usize, usize, f32)> = Vec::new();
    let mut i = 0;
    while i < joined.len() {
        let b = joined[i];
        if b.1 - b.0 >= MIN_LEN {
            out.push(b);
            i += 1;
            continue;
        }
        let gap_prev = out.last().map(|l| b.0 - l.1).unwrap_or(usize::MAX);
        let gap_next = joined.get(i + 1).map(|nx| nx.0 - b.1).unwrap_or(usize::MAX);
        if gap_prev <= gap_next && gap_prev <= NEAR {
            out.last_mut().unwrap().1 = b.1;
        } else if gap_next <= NEAR {
            // Becomes the lead-in of the next bend (which keeps its own sign).
            joined[i + 1].0 = b.0;
        }
        i += 1;
    }
    out.iter()
        .enumerate()
        .map(|(k, &(a, b, s))| {
            let apex = (a..b)
                .max_by(|&x, &y| segs[x].curve.abs().total_cmp(&segs[y].curve.abs()))
                .unwrap_or(a);
            Corner { id: k + 1, start: a % n, apex, end: b, sign: s, from: (a + n - LEAD) % n, to: (b + TAIL) % n }
        })
        .collect()
}

/// Corner finder for real tracks (ADR-0016). OSM centrelines leave small ripples in the curve
/// (a long sweeper drawn with few nodes wobbles around its true radius), which the generated-lap
/// splitter above would cut into many tiny corners. Here a bend is where the curve, averaged over
/// ±`RealCorners::avg` segments, is at least `min_curve`; same-direction bends closer than `join`
/// segments are one corner, and a corner must turn the car at least `min_deg` degrees.
#[derive(Clone, Copy, Debug)]
pub struct RealCorners {
    pub avg: usize,
    pub min_curve: f32,
    pub join: usize,
    pub min_deg: f32,
}

/// Tuned on the eight OSM tracks against their published turn counts
/// (`cargo run --release --example real_corner_sweep`): R < ~320 m averaged over ±10 m, same-way
/// bends within 5.5 m joined, at least 8° of turn.
pub const REAL_CORNERS: RealCorners = RealCorners { avg: 9, min_curve: 1.0, join: 5, min_deg: 8.0 };

pub fn corners_real(segs: &[Segment], p: RealCorners) -> Vec<Corner> {
    let n = segs.len();
    if n == 0 {
        return Vec::new();
    }
    let a = p.avg as isize;
    let avg: Vec<f32> = (0..n as isize)
        .map(|i| (-a..=a).map(|d| segs[(i + d).rem_euclid(n as isize) as usize].curve).sum::<f32>() / (2 * a + 1) as f32)
        .collect();
    let mut runs: Vec<(usize, usize, f32)> = Vec::new();
    let mut i = 0;
    while i < n {
        if avg[i].abs() < p.min_curve {
            i += 1;
            continue;
        }
        let s = avg[i].signum();
        let start = i;
        while i < n && avg[i].abs() >= p.min_curve && avg[i].signum() == s {
            i += 1;
        }
        match runs.last_mut() {
            Some(l) if l.2 == s && start - l.1 <= p.join => l.1 = i,
            _ => runs.push((start, i, s)),
        }
    }
    let turn_deg = |a: usize, b: usize| segs[a..b].iter().map(|g| g.curve.abs()).sum::<f32>() * crate::MAP_TURN * 180.0 / std::f32::consts::PI;
    runs.retain(|&(a, b, _)| turn_deg(a, b) >= p.min_deg);
    runs.iter()
        .enumerate()
        .map(|(k, &(a, b, s))| {
            let apex = (a..b).max_by(|&x, &y| segs[x].curve.abs().total_cmp(&segs[y].curve.abs())).unwrap_or(a);
            Corner { id: k + 1, start: a, apex, end: b, sign: s, from: (a + n - LEAD) % n, to: (b + TAIL) % n }
        })
        .collect()
}

/// Split each straight between two corners at its fastest point on the optimal line
/// (the last one, where braking starts): the part before belongs to the corner behind,
/// the part after to the corner ahead.
pub fn fit_windows(cs: &mut [Corner], p: &[f32]) {
    let n = p.len();
    let m = cs.len();
    if m == 0 || n == 0 {
        return;
    }
    for k in 0..m {
        let prev_end = cs[(k + m - 1) % m].end % n;
        let gap = (cs[k].start + n - prev_end) % n;
        let mut best = cs[k].start;
        let mut top = f32::MIN;
        for d in 0..gap {
            let i = (prev_end + d) % n;
            if p[i] >= top {
                top = p[i];
                best = i;
            }
        }
        cs[k].from = best;
        cs[(k + m - 1) % m].to = best;
    }
}

impl Corner {
    /// Segment indices of the analysis window, in driving order (wraps the start line).
    pub fn window(&self, n: usize) -> impl Iterator<Item = usize> {
        let len = match (self.to + n - self.from) % n {
            0 => n,
            l => l,
        };
        let first = self.from;
        (0..len).map(move |k| (first + k) % n)
    }
    fn wraps(&self, n: usize) -> bool {
        self.window(n).any(|i| i == 0) && self.from != 0
    }
    pub fn exit_seg(&self, n: usize) -> usize {
        (self.end + TAIL) % n
    }
}

/// Result for one corner of one lap. Speeds are km/h; NaN = not measured
/// (the window was not driven in full, e.g. a standing start).
#[derive(Clone, Copy, Debug)]
pub struct CornerStats {
    pub time_lost: f32,
    pub entry: f32,
    pub ideal_entry: f32,
    pub apex: f32,
    pub ideal_apex: f32,
    pub exit: f32,
    pub ideal_exit: f32,
    pub max_dev: f32,
    pub offroad: f32,
}

impl CornerStats {
    pub fn to_array(&self) -> [f32; STATS_N] {
        [self.time_lost, self.entry, self.ideal_entry, self.apex, self.ideal_apex, self.exit, self.ideal_exit, self.max_dev, self.offroad]
    }
}

/// Per-segment record of the lap in progress.
#[derive(Clone, Debug, Default)]
pub struct CornerAcc {
    t: Vec<f32>,
    /// Entry speed fraction; negative = segment not visited this lap.
    v: Vec<f32>,
    vmin: Vec<f32>,
    dev: Vec<f32>,
    off: Vec<f32>,
    last: Option<usize>,
    /// The lap began from rest: corners before the car first reaches line pace are not measured.
    from_rest: bool,
    on_pace: Option<usize>,
}

const KMH: f32 = 240.0;

impl CornerAcc {
    pub fn new(n: usize, from_rest: bool) -> CornerAcc {
        CornerAcc {
            t: vec![0.0; n],
            v: vec![-1.0; n],
            vmin: vec![f32::MAX; n],
            dev: vec![0.0; n],
            off: vec![0.0; n],
            last: None,
            from_rest,
            on_pace: if from_rest { None } else { Some(0) },
        }
    }

    /// Record one step on segment `i` at speed fraction `pct`.
    pub fn add(&mut self, i: usize, dt: f32, pct: f32, x: f32, line_x: f32, line_p: f32) {
        let n = self.t.len();
        if i >= n {
            return;
        }
        if self.last != Some(i) {
            // Fill segments skipped in one frame (fast car, long frame), like the lap vector.
            if let Some(l) = self.last {
                let gap = (i + n - l) % n;
                for k in 1..gap.min(9) {
                    let j = (l + k) % n;
                    if self.v[j] < 0.0 {
                        self.v[j] = pct;
                        self.vmin[j] = self.vmin[j].min(pct);
                    }
                }
            }
            if self.v[i] < 0.0 {
                self.v[i] = pct;
            }
            self.last = Some(i);
        }
        if self.on_pace.is_none() && pct >= 0.95 * line_p {
            self.on_pace = Some(i);
        }
        self.t[i] += dt;
        self.vmin[i] = self.vmin[i].min(pct);
        self.dev[i] = self.dev[i].max((x - line_x).abs());
        if x.abs() > 1.0 {
            self.off[i] += dt;
        }
    }

    /// Score each corner for the lap just finished.
    pub fn finish(&self, cs: &[Corner], line: &RacingLine) -> Vec<CornerStats> {
        let n = self.t.len();
        let nan = f32::NAN;
        cs.iter()
            .map(|c| {
                let warm = match self.on_pace {
                    Some(p) => !self.from_rest || (!c.wraps(n) && c.from >= p),
                    None => false,
                };
                let complete = c.window(n).all(|i| self.v[i] >= 0.0);
                if !complete || !warm || line.p.len() != n {
                    return CornerStats { time_lost: nan, entry: nan, ideal_entry: nan, apex: nan, ideal_apex: nan, exit: nan, ideal_exit: nan, max_dev: nan, offroad: nan };
                }
                let (mut t, mut ideal, mut dev, mut off) = (0.0, 0.0, 0.0f32, 0.0);
                for i in c.window(n) {
                    t += self.t[i];
                    ideal += 1.0 / (60.0 * line.p[i].max(0.02));
                    dev = dev.max(self.dev[i]);
                    off += self.off[i];
                }
                let apex_v = (c.start..c.end).map(|i| self.vmin[i % n]).fold(f32::MAX, f32::min);
                let ideal_apex = (c.start..c.end).map(|i| line.p[i % n]).fold(f32::MAX, f32::min);
                let ex = c.exit_seg(n);
                CornerStats {
                    time_lost: t - ideal,
                    entry: self.v[c.start] * KMH,
                    ideal_entry: line.p[c.start] * KMH,
                    apex: apex_v * KMH,
                    ideal_apex: ideal_apex * KMH,
                    exit: self.v[ex] * KMH,
                    ideal_exit: line.p[ex] * KMH,
                    max_dev: dev,
                    offroad: off,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_track, track_gen, Sim, MAX_SPEED, MODE_ARCADE, SEG_LEN};

    fn arcade() -> Sim {
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        s.traffic.clear();
        s
    }

    /// Drive flying laps with the racing-line follower from racing_line.rs tests.
    /// `late` = a corner id whose braking is skipped until `late_segs` before its start.
    fn drive(s: &mut Sim, laps: u32, late: Option<(usize, usize)>) {
        let n = s.segs.len();
        let seg_of = |s: &Sim| (((s.position + s.player_z) / SEG_LEN).floor() as usize) % n;
        let late = late.map(|(id, k)| {
            let c = s.corners[id - 1];
            ((c.start + n - 120) % n, (c.start + n - k) % n)
        });
        s.speed = s.line.p[seg_of(s)] * MAX_SPEED;
        s.player_x = s.line.x[seg_of(s)];
        let dt = 1.0 / 240.0;
        let target_laps = s.laps + laps;
        let mut t = 0.0;
        while s.laps < target_laps && t < 600.0 {
            let i = seg_of(s);
            let j = (i + 3) % n;
            let pct = s.speed / MAX_SPEED;
            let steer = ((s.line.x[j] - s.player_x) * 8.0 + s.k_lat() * pct * pct * s.segs[i].curve).clamp(-1.0, 1.0);
            let mut target = s.line.p[(i + 1) % n];
            if let Some((a, b)) = late {
                if (i + n - a) % n < (b + n - a) % n {
                    target = 1.0; // keep the throttle pinned through the braking zone
                }
            }
            let (thr, brk) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
            s.step(dt, steer, thr, brk, 0.0);
            t += dt;
        }
        assert_eq!(s.laps, target_laps, "laps did not finish");
    }

    #[test]
    fn default_track_has_numbered_corners_in_order() {
        let segs = build_track();
        let cs = corners(&segs);
        assert!(cs.len() >= 6, "only {} corners", cs.len());
        for (k, c) in cs.iter().enumerate() {
            assert_eq!(c.id, k + 1);
            assert!(c.start < c.apex + 1 && c.apex < c.end && c.end - c.start >= MIN_LEN, "{c:?}");
            assert!(segs[c.apex].curve.abs() >= 1.0);
            if k > 0 {
                assert!(c.start >= cs[k - 1].end, "overlap {:?} {:?}", cs[k - 1], c);
            }
        }
        // Generated laps get corners too, and none is shorter than MIN_LEN.
        for focus in 0..10 {
            let segs = track_gen::generate(track_gen::TrackSpec { focus, difficulty: 0.7, seed: 3 });
            let cs = corners(&segs);
            assert!(!cs.is_empty(), "focus {focus}");
            assert!(cs.iter().all(|c| c.end - c.start >= MIN_LEN));
        }
    }

    #[test]
    fn a_lap_on_the_line_loses_little_time_anywhere() {
        let mut s = arcade();
        drive(&mut s, 2, None);
        assert_eq!(s.last_corners.len(), s.corners.len());
        for (c, st) in s.corners.iter().zip(&s.last_corners) {
            assert!(st.time_lost.is_finite(), "corner {} not measured", c.id);
            assert!(st.time_lost.abs() < 0.3, "corner {} lost {:.2} s", c.id, st.time_lost);
            assert!((st.entry - st.ideal_entry).abs() < 12.0, "corner {} entry {} vs {}", c.id, st.entry, st.ideal_entry);
            assert!(st.offroad < 0.05);
        }
    }

    #[test]
    fn braking_too_late_for_the_tightest_corner_makes_it_the_worst() {
        let mut s = arcade();
        s.set_track(Some(track_gen::TrackSpec { focus: track_gen::FOCUS_BRAKING, difficulty: 0.7, seed: 5 }));
        s.traffic.clear();
        let hairpin = s
            .corners
            .iter()
            .max_by(|a, b| s.segs[a.apex].curve.abs().total_cmp(&s.segs[b.apex].curve.abs()))
            .unwrap()
            .id;
        drive(&mut s, 1, None);
        drive(&mut s, 1, Some((hairpin, 8)));
        let worst = s
            .last_corners
            .iter()
            .enumerate()
            .filter(|(_, c)| c.time_lost.is_finite())
            .max_by(|a, b| a.1.time_lost.total_cmp(&b.1.time_lost))
            .unwrap();
        let st = s.last_corners[hairpin - 1];
        assert_eq!(worst.0 + 1, hairpin, "worst is corner {} ({:.2} s), hairpin {} lost {:.2} s", worst.0 + 1, worst.1.time_lost, hairpin, st.time_lost);
        assert!(st.time_lost > 0.3, "hairpin lost only {:.2} s", st.time_lost);
        assert!(st.entry > st.ideal_entry + 15.0, "entry {:.0} vs ideal {:.0}", st.entry, st.ideal_entry);
        // Windows tile the lap, so the corner losses add up to the lap's loss.
        let sum: f32 = s.last_corners.iter().map(|c| c.time_lost).sum();
        let lap = s.last_lap - s.line.lap_time;
        assert!((sum - lap).abs() < 0.1, "corners {sum:.2} s vs lap {lap:.2} s");
    }

    /// Running wide must cost time on the forgiving Arcade lap too, or the app
    /// would teach late braking.
    #[test]
    fn late_braking_costs_time_on_the_default_arcade_lap() {
        let clean = {
            let mut s = arcade();
            s.traffic.clear();
            drive(&mut s, 2, None);
            s.last_lap
        };
        let mut s = arcade();
        s.traffic.clear();
        let hairpin = s
            .corners
            .iter()
            .max_by(|a, b| s.segs[a.apex].curve.abs().total_cmp(&s.segs[b.apex].curve.abs()))
            .unwrap()
            .id;
        drive(&mut s, 1, None);
        drive(&mut s, 1, Some((hairpin, 8)));
        assert!(s.last_lap > clean + 0.3, "late braking {:.2} s vs clean {:.2} s", s.last_lap, clean);
        assert!(s.last_corners[hairpin - 1].time_lost > 0.3, "hairpin lost {:.2} s", s.last_corners[hairpin - 1].time_lost);
    }

    #[test]
    fn standing_start_does_not_blame_the_first_corners() {
        let mut s = arcade();
        let n = s.segs.len();
        let mut t = 0.0;
        while s.laps < 1 && t < 300.0 {
            let i = s.player_seg();
            let pct = s.speed / MAX_SPEED;
            let steer = ((s.line.x[(i + 3) % n] - s.player_x) * 8.0 + s.k_lat() * pct * pct * s.segs[i].curve).clamp(-1.0, 1.0);
            let target = s.line.p[(i + 1) % n];
            let (thr, brk) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
            s.step(1.0 / 120.0, steer, thr, brk, 0.0);
            t += 1.0 / 120.0;
        }
        assert_eq!(s.laps, 1);
        let measured: Vec<_> = s.last_corners.iter().filter(|c| c.time_lost.is_finite()).collect();
        assert!(!measured.is_empty(), "no corner measured on a standing lap");
        assert!(measured.iter().all(|c| c.time_lost < 0.3), "{measured:?}");
    }

    #[test]
    #[ignore]
    fn print_corners() {
        let segs = build_track();
        for c in corners(&segs) {
            println!("{:?} curve {:.1}", c, segs[c.apex].curve);
        }
    }
}
