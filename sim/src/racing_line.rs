//! Optimal racing line for Arcade physics.
//!
//! In the pseudo-3D model every lane is the same length, so lateral position
//! never shortens the lap. What limits speed is the bend pushing the car
//! outward: per segment the car moves `(steer - k_lat * p² * curve) / 30` road
//! half-widths, where `p` is speed as a fraction of MAX_SPEED and `k_lat` is the
//! lateral load per curve unit divided by tyre grip. Full lock holds a bend only
//! while `k_lat * p² * |curve| <= 1`, i.e. below v = √(grip·g·R).
//! Above that the car drifts out, and the road width is the drift budget.
//!
//! Solver:
//! 1. Split the lap into bends (runs of same-sign curve).
//! 2. Per bend, binary-search the highest constant speed whose total drift
//!    fits the usable road width.
//! 3. Backward pass (braking limit) and forward pass (acceleration limit),
//!    repeated round the loop so the flying lap is consistent.
//! 4. Lateral line: in each bend, start on the inside and drift to the outside,
//!    using only as much width as the drift needs; between bends, cross over
//!    as late as the steering rate allows.

use crate::Segment;

pub const PEDAL_BRAKE: i8 = -1;
pub const PEDAL_HOLD: i8 = 0;
pub const PEDAL_GAS: i8 = 1;

/// Lateral movement per segment at full steer, in road half-widths.
const STEER_PER_SEG: f32 = 1.0 / 30.0;
/// Usable road for the car's centre, in half-widths: the kerb starts at 1.0 and the
/// car is ~0.16 half-widths wide each side, so 0.8 keeps all four tyres on asphalt.
const EDGE: f32 = 0.8;
/// Speed fraction gained or lost per second (Arcade physics in lib.rs).
fn accel(p: f32) -> f32 {
    crate::ARCADE_ACCEL * (1.0 - crate::ARCADE_ACCEL_FADE * p)
}
/// Braking with the throttle off also gets engine braking (coast) on top.
/// `brake_k` scales the tyre-limited part (ADR-0008: wet road = 0.75); coast is engine drag.
fn brake_rate(brake_k: f32) -> f32 {
    crate::ARCADE_BRAKE * brake_k + crate::ARCADE_COAST
}
/// Seconds to cross one segment at speed fraction p (SEG_LEN / (p * MAX_SPEED)).
fn seg_time(p: f32) -> f32 {
    1.0 / (60.0 * p.max(0.02))
}

pub struct RacingLine {
    /// Lateral position per segment, road half-widths (+ = right).
    pub x: Vec<f32>,
    /// Target speed per segment as a fraction of MAX_SPEED.
    pub p: Vec<f32>,
    /// Pedal per segment: gas, hold or brake.
    pub pedal: Vec<i8>,
    /// Flying-lap time in seconds if the line is driven exactly.
    pub lap_time: f32,
}

/// Drift over a bend, in LOCAL half-widths: `curves` holds (curve, 1 / width scale) per segment
/// (ADR-0040: the same sideways metres use more of a narrow road).
fn drift(k: f32, p: f32, curves: &[(f32, f32)]) -> f32 {
    curves.iter().map(|&(c, inv)| (k * p * p * c.abs() - 1.0).max(0.0) * STEER_PER_SEG * inv).sum()
}

/// 📏 Usable half-width for the car's centre on a road of width scale `ws` (ADR-0040): the
/// car and the margin take the same metres as on the default road, so `EDGE` exactly at ws = 1.
pub fn edge(ws: f32) -> f32 {
    (1.0 - (1.0 - EDGE) / ws).max(0.3)
}

/// Bends as (start, end_exclusive, sign).
pub(crate) fn bends(segs: &[Segment]) -> Vec<(usize, usize, f32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < segs.len() {
        let c = segs[i].curve;
        if c.abs() < 0.05 {
            i += 1;
            continue;
        }
        let s = c.signum();
        let start = i;
        while i < segs.len() && segs[i].curve.abs() >= 0.05 && segs[i].curve.signum() == s {
            i += 1;
        }
        out.push((start, i, s));
    }
    out
}

/// Solve with real-road grip (Clutch School / Dynamic Track).
pub fn solve_real(segs: &[Segment]) -> RacingLine {
    solve(segs, crate::LAT_G_PER_CURVE / crate::GRIP_REAL)
}

pub fn solve(segs: &[Segment], k_lat: f32) -> RacingLine {
    solve_with(segs, k_lat, 1.0)
}

/// Like `solve`, with braking deceleration scaled by `brake_k` (1 = dry, ADR-0008).
pub fn solve_with(segs: &[Segment], k_lat: f32, brake_k: f32) -> RacingLine {
    let brake = brake_rate(brake_k);
    let n = segs.len();
    let mut p = vec![1.0f32; n];
    // Keep 15% of the width in reserve: at full lock there is no steering left
    // to correct a small speed error, so a driver needs margin.
    let bends = bends(segs);
    let inv: Vec<f32> = segs.iter().map(|s| 1.0 / s.ws()).collect();
    let edges: Vec<f32> = segs.iter().map(|s| edge(s.ws())).collect();

    // 2. Highest constant speed per bend that fits the drift budget.
    let mut bend_drift = Vec::with_capacity(bends.len());
    for &(a, b, _) in &bends {
        let curves: Vec<(f32, f32)> = segs[a..b].iter().zip(&inv[a..b]).map(|(s, &v)| (s.curve, v)).collect();
        // The narrowest part of the bend sets its drift budget (📏 ADR-0040).
        let budget = 2.0 * edges[a..b].iter().cloned().fold(EDGE.max(1.0), f32::min) * 0.85;
        let (mut lo, mut hi) = (0.05f32, 1.0f32);
        if drift(k_lat, hi, &curves) <= budget {
            lo = hi;
        } else {
            for _ in 0..40 {
                let mid = (lo + hi) / 2.0;
                if drift(k_lat, mid, &curves) <= budget {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
        }
        for v in &mut p[a..b] {
            *v = lo;
        }
        bend_drift.push(drift(k_lat, lo, &curves));
    }

    // 3. Braking (backward) and acceleration (forward) limits, round the loop.
    for _ in 0..3 {
        for k in (0..2 * n).rev() {
            let i = k % n;
            let j = (i + 1) % n;
            let lim = p[j] + brake * seg_time(p[j]);
            if p[i] > lim {
                p[i] = lim;
            }
        }
        for k in 0..2 * n {
            let i = k % n;
            let j = (i + 1) % n;
            let lim = p[i] + accel(p[i]) * seg_time(p[i]);
            if p[j] > lim {
                p[j] = lim;
            }
        }
    }

    let pedal: Vec<i8> = (0..n)
        .map(|i| {
            let d = p[(i + 1) % n] - p[i];
            if d > 1e-4 {
                PEDAL_GAS
            } else if d < -1e-4 {
                PEDAL_BRAKE
            } else if p[i] >= 0.999 {
                PEDAL_GAS
            } else {
                PEDAL_HOLD
            }
        })
        .collect();

    // 4. Lateral line.
    let mut x = vec![f32::NAN; n];
    let mut entries = Vec::with_capacity(bends.len());
    for (bi, &(a, b, s)) in bends.iter().enumerate() {
        // Centre the used width: enter at +D/2 on the inside, exit at -D/2 outside.
        let half = (bend_drift[bi] / 2.0).min(edges[a]);
        let mut xi = s * half;
        entries.push(xi);
        for (k, seg) in segs[a..b].iter().enumerate() {
            let e = edges[a + k];
            xi = xi.clamp(-e, e);
            x[a + k] = xi;
            xi -= s * (k_lat * p[a + k] * p[a + k] * seg.curve.abs() - 1.0).max(0.0) * STEER_PER_SEG * inv[a + k];
            xi = xi.clamp(-e, e);
        }
    }
    if bends.is_empty() {
        x.iter_mut().for_each(|v| *v = 0.0);
    } else {
        // Gaps between bends: hold the exit side, then cross to the next entry as late as possible.
        for bi in 0..bends.len() {
            let (_, end, _) = bends[bi];
            let (next_start, _, _) = bends[(bi + 1) % bends.len()];
            let from = x[(end + n - 1) % n];
            let to = entries[(bi + 1) % bends.len()];
            let gap = (next_start + n - end) % n;
            // Crossing rate in local half-widths: the widest part of the gap is the slowest.
            let slow = (0..gap).map(|k| inv[(end + k) % n]).fold(1.0f32.min(inv[end % n]), f32::min);
            let need = ((to - from).abs() / (STEER_PER_SEG * 0.8 * slow)).ceil() as usize;
            let ramp = need.min(gap).max(1);
            for k in 0..gap {
                let i = (end + k) % n;
                let t = if k + ramp >= gap { (k + ramp + 1 - gap) as f32 / ramp as f32 } else { 0.0 };
                x[i] = from + (to - from) * t.min(1.0);
            }
        }
    }

    // 📏 Never wider than the local road (a narrow neck inside a crossing).
    for (v, &e) in x.iter_mut().zip(&edges) {
        *v = v.clamp(-e, e);
    }
    let lap_time = p.iter().map(|&v| seg_time(v)).sum();
    RacingLine { x, p, pedal, lap_time }
}

/// 🏁 Real tracks (ADR-0016) run one bend straight into the next (esses), where the line above
/// would jump across the road between two segments. Limit how fast it may cross (80% of full
/// steer, like the gaps above): the crossing starts earlier, at the end of the previous bend.
pub fn limit_crossings(x: &mut [f32]) {
    let n = x.len();
    let r = STEER_PER_SEG * 0.8;
    // Only true jumps (the drift inside a bend may legitimately be faster than r).
    let jumps: Vec<usize> = (0..n).filter(|&i| (x[(i + 1) % n] - x[i]).abs() > 3.0 * r).collect();
    for i in jumps {
        let j = (i + 1) % n;
        let target = x[j];
        for m in 0..n / 2 {
            let k = (i + n - m) % n;
            let lim = r * (m + 1) as f32;
            let v = x[k].clamp(target - lim, target + lim);
            if v == x[k] {
                break;
            }
            x[k] = v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_track, Sim, GRIP_REAL, LAT_G_PER_CURVE, MAX_SPEED, MODE_ARCADE};
    const K: f32 = LAT_G_PER_CURVE / GRIP_REAL;

    #[test]
    fn line_stays_on_the_road_and_respects_limits() {
        let segs = build_track();
        let l = solve(&segs, K);
        let n = segs.len();
        assert!(l.x.iter().all(|v| v.is_finite() && v.abs() <= EDGE + 1e-4));
        assert!(l.p.iter().all(|&v| v > 0.05 && v <= 1.0));
        for i in 0..n {
            let j = (i + 1) % n;
            assert!(l.p[j] <= l.p[i] + accel(l.p[i]) * seg_time(l.p[i]) + 1e-4, "accel limit at {i}");
            assert!(l.p[i] <= l.p[j] + brake_rate(1.0) * seg_time(l.p[j]) + 1e-4, "brake limit at {i}");
        }
        assert!(l.lap_time > 20.0 && l.lap_time < 120.0, "lap {}", l.lap_time);
    }

    /// With real grip, corner speed follows v = √(grip·g·R): tighter is slower,
    /// and the hairpin needs real braking.
    #[test]
    fn tight_bends_are_slower_and_need_braking() {
        let segs = build_track();
        let l = solve(&segs, K);
        // Slowest point of each whole bend, grouped by the bend's sharpest curve.
        let min_in = |lo: f32, hi: f32| {
            bends(&segs)
                .iter()
                .filter(|&&(a, b, _)| {
                    let m = segs[a..b].iter().map(|s| s.curve.abs()).fold(0.0, f32::max);
                    m >= lo && m < hi
                })
                .map(|&(a, b, _)| l.p[a..b].iter().cloned().fold(1.0f32, f32::min))
                .fold(1.0f32, f32::min)
        };
        let (hard, soft) = (min_in(5.5, 7.0), min_in(1.5, 2.5));
        assert!(hard < soft * 0.9, "hard {:.0} km/h vs gentle {:.0} km/h", hard * 240.0, soft * 240.0);
        assert!(hard * 240.0 < 120.0, "hairpin at {:.0} km/h is not realistic", hard * 240.0);
        assert!(l.pedal.iter().filter(|&&q| q == PEDAL_BRAKE).count() > 50);
    }

    /// Drive one flying lap with Arcade physics following the line.
    /// It must stay on the road and land close to the predicted lap time.
    #[test]
    fn following_the_line_reproduces_the_predicted_lap() {
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        s.traffic.clear();
        let l = solve(&s.segs, s.k_lat());
        let n = s.segs.len();
        let seg_of = |s: &Sim| (((s.position + s.player_z) / crate::SEG_LEN).floor() as usize) % n;
        s.speed = l.p[seg_of(&s)] * MAX_SPEED;
        s.player_x = l.x[seg_of(&s)];
        let dt = 1.0 / 240.0;
        let mut worst = 0.0f32;
        let mut laps = s.laps;
        let mut t = 0.0;
        while s.laps == laps && t < 300.0 {
            let i = seg_of(&s);
            let j = (i + 3) % n;
            let pct = s.speed / MAX_SPEED;
            let steer = ((l.x[j] - s.player_x) * 8.0 + s.k_lat() * pct * pct * s.segs[i].curve).clamp(-1.0, 1.0);
            let target = l.p[(i + 1) % n];
            let (thr, brk) = if pct < target - 0.002 { (1.0, 0.0) } else if pct > target + 0.003 { (0.0, 1.0) } else { (0.6, 0.0) };
            s.step(dt, steer, thr, brk, 0.0);
            worst = worst.max(s.player_x.abs());
            t += dt;
        }
        laps += 1;
        assert_eq!(s.laps, laps);
        assert!(worst < 1.0, "left the road: |x| reached {worst}");
        let err = (s.last_lap - l.lap_time).abs() / l.lap_time;
        assert!(err < 0.08, "lap {} vs predicted {} ({:.1}%)", s.last_lap, l.lap_time, err * 100.0);
    }
}
