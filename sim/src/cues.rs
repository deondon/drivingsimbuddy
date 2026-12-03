//! Live in-lap coaching cues (ADR-0003).
//!
//! Per numbered corner (ADR-0005) the solved racing line gives four timing points:
//! 1. Braking start: the first braking segment of the brake run that leads into
//!    the corner (none if the line takes the corner without braking).
//! 2. Turn-in: the corner's first segment.
//! 3. Apex: the corner's sharpest segment.
//! 4. Throttle: the first gas segment after the apex, before the next corner.
//!
//! Braking boards (3 · 2 · 1 bars) stand at 100 / 50 / 25 m before each braking
//! cue, on the outside of the corner. A board that would stand in or before the
//! previous corner is left out.

use crate::corners::Corner;
use crate::racing_line::{RacingLine, PEDAL_BRAKE, PEDAL_GAS};
use crate::{Prop, PropKind, MAX_SPEED, SEG_LEN};

pub const CUE_BRAKE: u8 = 0;
pub const CUE_TURN_IN: u8 = 1;
pub const CUE_APEX: u8 = 2;
pub const CUE_GAS: u8 = 3;
/// Floats per cue in `sim_cues`: [segment, kind, corner id, target km/h].
pub const CUE_N: usize = 4;
/// Metres per road unit: MAX_SPEED units/s is 240 km/h.
pub const M_PER_UNIT: f32 = 240.0 / 3.6 / MAX_SPEED;
/// Metres before the braking cue for the 3, 2 and 1 boards.
pub const BOARD_M: [f32; 3] = [100.0, 50.0, 25.0];
/// Board offset from the road centre (half-widths), outside the posts.
const BOARD_OFF: f32 = 1.6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    pub seg: usize,
    pub kind: u8,
    /// 1-based corner id.
    pub corner: usize,
    /// Target speed at this point on the optimal line.
    pub kmh: f32,
}

fn kmh(p: f32) -> f32 {
    p * 240.0
}

/// Segments between the end of the previous corner and this corner's start.
fn gap_before(cs: &[Corner], k: usize, n: usize) -> usize {
    let m = cs.len();
    let prev_end = cs[(k + m - 1) % m].end % n;
    match (cs[k].start + n - prev_end) % n {
        0 if m == 1 => n - (cs[k].end - cs[k].start),
        g => g,
    }
}

/// Cues for one lap, sorted in lap order (by segment).
pub fn cues(cs: &[Corner], line: &RacingLine) -> Vec<Cue> {
    let n = line.p.len();
    let mut out = Vec::new();
    if n == 0 {
        return out;
    }
    let m = cs.len();
    for (k, c) in cs.iter().enumerate() {
        // 1. Walk back from the turn-in over the straight: skip hold/gas just before
        //    the corner, then follow the brake run back to its first segment.
        //    A run that starts on the straight may reach back into the previous
        //    corner (trail braking); follow it, but not past that corner's apex.
        let gap = gap_before(cs, k, n);
        let prev_apex = cs[(k + m - 1) % m].apex % n;
        let reach = match (c.start + n - prev_apex) % n {
            0 => n - 1,
            r => r - 1,
        };
        let mut brake = None;
        for d in 1..=reach {
            let i = (c.start + n - d) % n;
            if line.pedal[i] == PEDAL_BRAKE {
                brake = Some(i);
            } else if brake.is_some() || d >= gap {
                break;
            }
        }
        let low = (c.start..c.end).map(|i| line.p[i % n]).fold(1.0f32, f32::min);
        if let Some(i) = brake {
            out.push(Cue { seg: i, kind: CUE_BRAKE, corner: c.id, kmh: kmh(low) });
        }
        out.push(Cue { seg: c.start % n, kind: CUE_TURN_IN, corner: c.id, kmh: kmh(line.p[c.start % n]) });
        out.push(Cue { seg: c.apex % n, kind: CUE_APEX, corner: c.id, kmh: kmh(line.p[c.apex % n]) });
        // 4. First gas after the apex, before the next corner starts.
        let next_start = cs[(k + 1) % m].start;
        let span = match (next_start + n - c.apex % n) % n {
            0 => n,
            s => s,
        };
        if let Some(i) = (1..span).map(|d| (c.apex + d) % n).find(|&i| line.pedal[i] == PEDAL_GAS) {
            out.push(Cue { seg: i, kind: CUE_GAS, corner: c.id, kmh: kmh(line.p[i]) });
        }
    }
    out.sort_by_key(|q| (q.seg, q.kind));
    out
}

/// Braking boards per segment (off = 0: no board). Kind is `PropKind::Board(bars)`.
pub fn boards(cs: &[Corner], cues: &[Cue], n: usize) -> Vec<Prop> {
    boards_at(cs, cues, n, &BOARD_M)
}

/// Real tracks (ADR-0016): 3 · 2 · 1 boards at 300 / 200 / 100 m, like a real circuit.
pub const REAL_BOARD_M: [f32; 3] = [300.0, 200.0, 100.0];

/// Braking boards at `metres` (3, 2, 1 bars) before each braking cue.
pub fn boards_at(cs: &[Corner], cues: &[Cue], n: usize, metres: &[f32; 3]) -> Vec<Prop> {
    let mut out = vec![Prop::default(); n];
    let seg_m = SEG_LEN * M_PER_UNIT;
    for q in cues.iter().filter(|q| q.kind == CUE_BRAKE) {
        let Some(k) = cs.iter().position(|c| c.id == q.corner) else { continue };
        // Room between the previous corner's end and the braking cue.
        let room = (q.seg + n - cs[(k + cs.len() - 1) % cs.len()].end % n) % n;
        // Short straight (tight tracks): squeeze the three boards into ~90 % of the room, like
        // real circuits do, instead of dropping them (the playtester could not see boards on the CTMP DDT).
        let room_m = room as f32 * seg_m;
        let squeeze = (room_m * 0.9 / metres[0]).min(1.0);
        if metres[2] * squeeze < 15.0 {
            continue;
        }
        for (b, m) in metres.iter().enumerate() {
            let back = (m * squeeze / seg_m).round() as usize;
            if back >= room || back >= n {
                continue;
            }
            let i = (q.seg + n - back) % n;
            out[i] = Prop { off: -cs[k].sign * BOARD_OFF, kind: PropKind::Board(3 - b as u8), corner: cs[k].id.min(255) as u8 };
        }
    }
    out
}

/// Next cue at or ahead of road position `z` (wraps the lap): (cue, metres to it).
pub fn next_cue(cues: &[Cue], z: f32, track_len: f32) -> Option<(Cue, f32)> {
    cues.iter()
        .map(|q| (*q, (q.seg as f32 * SEG_LEN - z).rem_euclid(track_len)))
        // A cue passed less than half a segment ago still counts as "now".
        .map(|(q, d)| if d > track_len - SEG_LEN * 0.5 { (q, d - track_len) } else { (q, d) })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(q, d)| (q, d.max(0.0) * M_PER_UNIT))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corners::corners;
    use crate::racing_line::solve_real;
    use crate::track_gen::TrackSpec;
    use crate::{build_track, track_gen, Segment, Sim, MODE_ARCADE};

    fn tracks() -> Vec<Vec<Segment>> {
        let mut t = vec![build_track()];
        for (focus, d, seed) in [(4, 1.0, 3), (7, 1.0, 5), (0, 0.7, 9), (1, 0.2, 2)] {
            t.push(track_gen::generate(TrackSpec { focus, difficulty: d, seed }));
        }
        t
    }

    /// The brake run that leads into each corner, from the line's pedal map.
    fn brakes_into(segs: &[Segment], line: &RacingLine, c: &Corner, prev_end: usize) -> bool {
        let n = segs.len();
        let gap = (c.start + n - prev_end % n) % n;
        (1..=gap).any(|d| line.pedal[(c.start + n - d) % n] == PEDAL_BRAKE)
    }

    #[test]
    fn every_braking_corner_gets_one_brake_cue_before_its_start() {
        for segs in tracks() {
            let line = solve_real(&segs);
            let cs = corners(&segs);
            let q = cues(&cs, &line);
            let n = segs.len();
            let mut braked = 0;
            for (k, c) in cs.iter().enumerate() {
                let prev_end = cs[(k + cs.len() - 1) % cs.len()].end;
                let bs: Vec<_> = q.iter().filter(|x| x.corner == c.id && x.kind == CUE_BRAKE).collect();
                if brakes_into(&segs, &line, c, prev_end) {
                    braked += 1;
                    assert_eq!(bs.len(), 1, "corner {} needs one brake cue", c.id);
                    let ahead = (c.start + n - bs[0].seg) % n;
                    let prev_apex = cs[(k + cs.len() - 1) % cs.len()].apex;
                    assert!(ahead >= 1 && ahead < (c.start + n - prev_apex) % n, "brake cue for T{} not before its start", c.id);
                    assert_eq!(line.pedal[bs[0].seg], PEDAL_BRAKE);
                    // It is the first segment of the run: the one before it does not brake.
                    let before = (bs[0].seg + n - 1) % n;
                    assert!(line.pedal[before] != PEDAL_BRAKE || before == prev_apex, "T{} cue is not the start of braking", c.id);
                    assert!(bs[0].kmh < 240.0 && bs[0].kmh > 10.0);
                } else {
                    assert!(bs.is_empty(), "flat-out corner {} got a brake cue", c.id);
                }
            }
            assert!(braked > 0, "track with no braking at all");
        }
    }

    #[test]
    fn cues_are_in_lap_order_and_each_corner_has_turn_in_and_apex() {
        for segs in tracks() {
            let line = solve_real(&segs);
            let cs = corners(&segs);
            let q = cues(&cs, &line);
            assert!(q.windows(2).all(|w| (w[0].seg, w[0].kind) < (w[1].seg, w[1].kind)), "cues out of order");
            for c in &cs {
                assert_eq!(q.iter().filter(|x| x.corner == c.id && x.kind == CUE_TURN_IN).count(), 1);
                assert_eq!(q.iter().filter(|x| x.corner == c.id && x.kind == CUE_APEX).count(), 1);
                if let Some(g) = q.iter().find(|x| x.corner == c.id && x.kind == CUE_GAS) {
                    assert_eq!(line.pedal[g.seg], PEDAL_GAS);
                    assert_ne!(g.seg, c.apex);
                }
            }
        }
    }

    #[test]
    fn flat_out_corners_get_no_brake_cue() {
        // A gentle bend (flat out) then a hairpin (needs braking), on a closed lap.
        let mut segs = vec![Segment::default(); 1200];
        for g in &mut segs[300..360] {
            g.curve = 0.4;
        }
        for g in &mut segs[700..760] {
            g.curve = -6.0;
        }
        let line = solve_real(&segs);
        let cs = corners(&segs);
        assert_eq!(cs.len(), 2);
        let q = cues(&cs, &line);
        assert!(line.p[300..360].iter().all(|&v| v >= 0.999), "gentle bend is not flat out");
        assert!(!q.iter().any(|x| x.corner == 1 && x.kind == CUE_BRAKE), "flat-out T1 got a brake cue");
        assert_eq!(q.iter().filter(|x| x.corner == 2 && x.kind == CUE_BRAKE).count(), 1);
        assert_eq!(boards(&cs, &q, segs.len()).iter().filter(|p| p.off != 0.0).count(), 3);
    }

    #[test]
    fn boards_stand_before_the_brake_cue_on_the_outside() {
        let s = Sim::new(32, 18);
        let n = s.segs.len();
        assert_eq!(s.boards.len(), n);
        let seg_m = SEG_LEN * M_PER_UNIT;
        let brakes: Vec<_> = s.cues.iter().filter(|q| q.kind == CUE_BRAKE).collect();
        assert!(!brakes.is_empty());
        let mut seen = 0;
        for q in brakes {
            let c = s.corners.iter().find(|c| c.id == q.corner).unwrap();
            for (b, m) in BOARD_M.iter().enumerate() {
                let i = (q.seg + n - (m / seg_m).round() as usize) % n;
                let p = s.boards[i];
                if p.off != 0.0 {
                    seen += 1;
                    assert_eq!(p.kind, PropKind::Board(3 - b as u8));
                    assert!(p.off * c.sign < 0.0, "board for T{} not on the outside", c.id);
                }
            }
        }
        assert!(seen >= 3, "only {seen} boards");
        assert_eq!(s.boards.iter().filter(|p| p.off != 0.0).count(), seen);
    }

    #[test]
    fn boards_follow_a_track_change() {
        let mut s = Sim::new(32, 18);
        s.set_mode(MODE_ARCADE);
        s.set_track(Some(TrackSpec { focus: 4, difficulty: 1.0, seed: 3 }));
        assert_eq!(s.boards.len(), s.segs.len());
        assert!(s.boards.iter().any(|p| p.off != 0.0));
        assert_eq!(s.cues, cues(&s.corners, &s.line));
    }

    #[test]
    fn next_cue_counts_down_to_the_braking_point() {
        let s = Sim::new(32, 18);
        let q = *s.cues.iter().find(|q| q.kind == CUE_BRAKE).unwrap();
        let z = (q.seg as f32 - 60.0) * SEG_LEN;
        let (c, d) = next_cue(&s.cues, z.rem_euclid(s.track_len), s.track_len).unwrap();
        // Nothing else sits between, unless another cue is closer.
        assert!(c.seg == q.seg || (c.seg + s.segs.len() - q.seg) % s.segs.len() > s.segs.len() - 60);
        if c.seg == q.seg {
            assert!((d - 60.0 * SEG_LEN * M_PER_UNIT).abs() < 0.5, "distance {d}");
        }
        let (c0, d0) = next_cue(&s.cues, q.seg as f32 * SEG_LEN + 10.0, s.track_len).unwrap();
        assert_eq!(c0, q);
        assert_eq!(d0, 0.0);
    }
}
