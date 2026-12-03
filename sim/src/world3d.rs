//! 🎨 Data for the 3D renderer (ADR-0017). Render-only: nothing here is read by physics.
//!
//! The sim keeps the road as pseudo-3D segments (curve, height, roadside props). The browser's
//! three.js view needs real coordinates, so this module integrates the segments into a closed
//! centre line in metres, the same way `build_map` closes the bird's-eye map.

use crate::{Prop, PropKind, Segment, MAP_TURN, SEG_LEN, UNITS_PER_M};
use std::f32::consts::PI;

/// Floats per segment in `sim_world`: x, y, z (m), heading (rad, 0 = -z), then 4 props
/// as (offset in road half-widths, code): segment prop 0, prop 1, real-track mark, cue board.
pub const WORLD_STRIDE: usize = 12;

/// Floats in `sim_pose`.
pub const POSE_LEN: usize = 22;

/// Floats per car in `sim_traffic3d`: segment position (float), lateral x (half-widths), r, g, b (0..1).
pub const TRAFFIC_STRIDE: usize = 5;

/// One number per prop kind for the page (0 = no prop):
/// Pine 1 · Post 2 · Palm 3 · Lamp 4 · Billboard 5 · Board(n) 10+n · TurnSign(n) 100+n ·
/// Landmark(n) 1000+n · SectorSign(n) 2000+n. The corner id (for 🚦 tints) is not sent.
pub fn prop_code(p: &Prop) -> f32 {
    if p.off == 0.0 {
        return 0.0;
    }
    match p.kind {
        PropKind::Pine => 1.0,
        PropKind::Post => 2.0,
        PropKind::Palm => 3.0,
        PropKind::Lamp => 4.0,
        PropKind::Billboard => 5.0,
        PropKind::Board(n) => 10.0 + n as f32,
        PropKind::TurnSign(n) => 100.0 + n as f32,
        PropKind::Landmark(n) => 1000.0 + n as f32,
        PropKind::SectorSign(n) => 2000.0 + n as f32,
    }
}

/// Closed centre line: one point per segment start, in metres. Heading per segment is
/// `curve · MAP_TURN` plus a constant bias so the lap turns exactly ±360°; the remaining
/// position gap is spread linearly over the lap so the end meets the start.
pub fn centre_line(segs: &[Segment]) -> Vec<[f32; 4]> {
    let n = segs.len();
    if n == 0 {
        return Vec::new();
    }
    let seg_m = SEG_LEN / UNITS_PER_M;
    let total: f32 = segs.iter().map(|s| s.curve).sum();
    let target = if total < 0.0 { -2.0 * PI } else { 2.0 * PI };
    let bias = (target - MAP_TURN * total) / n as f32;
    let mut pts = Vec::with_capacity(n + 1);
    let (mut x, mut z, mut a) = (0.0f32, 0.0f32, 0.0f32);
    for s in segs {
        pts.push([x, s.y1 / UNITS_PER_M, z, a]);
        a += s.curve * MAP_TURN + bias;
        x += a.sin() * seg_m;
        z -= a.cos() * seg_m;
    }
    let (gx, gz) = (x, z);
    for (i, p) in pts.iter_mut().enumerate() {
        let f = i as f32 / n as f32;
        p[0] -= gx * f;
        p[2] -= gz * f;
    }
    pts
}

/// The whole `sim_world` buffer (WORLD_STRIDE floats per segment).
pub fn world(segs: &[Segment], marks: &[Prop], boards: &[Prop]) -> Vec<f32> {
    let pts = centre_line(segs);
    let mut out = Vec::with_capacity(segs.len() * WORLD_STRIDE);
    for (i, s) in segs.iter().enumerate() {
        out.extend_from_slice(&pts[i]);
        let none = Prop::default();
        for p in [s.props[0], s.props[1], *marks.get(i).unwrap_or(&none), *boards.get(i).unwrap_or(&none)] {
            out.push(p.off);
            out.push(prop_code(&p));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(n: usize, curve: f32) -> Vec<Segment> {
        (0..n).map(|_| Segment { curve, ..Default::default() }).collect()
    }

    #[test]
    fn a_lap_closes_on_itself() {
        let segs = ring(2000, 1.0);
        let pts = centre_line(&segs);
        let seg_m = SEG_LEN / UNITS_PER_M;
        // The step from the last point back to the first is one normal segment long.
        let (a, b) = (pts[pts.len() - 1], pts[0]);
        let gap = ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        assert!((gap - seg_m).abs() < seg_m * 0.05, "gap {gap} vs segment {seg_m}");
    }

    #[test]
    fn segment_length_is_metres() {
        let pts = centre_line(&ring(500, 0.0));
        let d = ((pts[1][0] - pts[0][0]).powi(2) + (pts[1][2] - pts[0][2]).powi(2)).sqrt();
        assert!((d - SEG_LEN / UNITS_PER_M).abs() < 0.05, "{d}");
    }

    #[test]
    fn prop_codes_are_distinct_and_empty_is_zero() {
        let mk = |kind| Prop { off: 1.5, kind, corner: 0 };
        assert_eq!(prop_code(&Prop::default()), 0.0);
        let codes = [mk(PropKind::Pine), mk(PropKind::Post), mk(PropKind::Board(3)), mk(PropKind::TurnSign(7)), mk(PropKind::Landmark(2)), mk(PropKind::SectorSign(2))]
            .map(|p| prop_code(&p));
        assert_eq!(codes, [1.0, 2.0, 13.0, 107.0, 1002.0, 2002.0]);
    }
}
