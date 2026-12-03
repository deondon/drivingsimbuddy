//! 🏁 Real tracks (ADR-0016): circuits built from OpenStreetMap centrelines.
//!
//! Geometry © OpenStreetMap contributors, ODbL 1.0 (https://www.openstreetmap.org/copyright).
//! Raw extract, query and licence notes: `drivesim/data/tracks/` (SOURCE.md). The files
//! `<id>.csv` hold lat,lon in driving order with the start line first; `<id>.ele.csv` holds
//! SRTM elevation (NASA, public domain) every ~20 m along the lap.
//!
//! Conversion (no crates):
//! 1. lat/lon → local metres (equirectangular about the mean latitude; error < 0.1% at this size).
//! 2. Resample at the sim's segment length (SEG_LEN = 1.11 m), so the lap is as long as the real one.
//! 3. Heading per segment, unwrapped; the lap turns exactly ±2π. The residual after removing that
//!    steady turn is smoothed with a periodic Gaussian (OSM polylines have corners at every node).
//! 4. Curve per segment = heading change / MAP_TURN, the same scale the physics and the
//!    bird's-eye map use (R ≈ 317 m / curve). Tiny curves (R > ~6 km) are set to 0 so straights
//!    stay straight, and the rest is scaled so the lap still turns exactly once: the heading closes.
//!    Corners are numbered by `corners::corners_real`, which ignores the small ripples left over.
//!    The small position gap that is left is spread along the lap by `build_map`.
//! 5. Elevation: periodic interpolation of the SRTM profile, heavily smoothed (SRTM is ±several m
//!    and sees trees), relative to the start line, so the lap closes in height too.

use crate::corners::{corners_real, REAL_CORNERS};
use crate::{decorate, PropKind, Segment, KERB_KNOWN, KERB_L, KERB_R, MAP_TURN, ROAD_HALF_M, SEG_LEN, UNITS_PER_M};

pub struct RealTrack {
    /// Track key for ghosts, laps and the lap library: `real-<id>`.
    pub key: &'static str,
    pub name: &'static str,
    /// Officially published length (m) and turn count, from `url`.
    pub official_m: f32,
    pub official_turns: usize,
    /// Our corner splitter does not match the official numbers well enough (see tests).
    pub approximate: bool,
    pub url: &'static str,
    /// 📏 Published full road width (m) for the whole track, 0 = none published (the sim's 12.2 m).
    /// A per-point width in the csv's 4th column wins over it (ADR-0040).
    pub width_m: f32,
    csv: &'static str,
    ele: &'static str,
}

macro_rules! track {
    ($id:literal, $key:literal, $name:literal, $m:expr, $turns:expr, $approx:expr, $url:literal) => {
        track!($id, $key, $name, $m, $turns, $approx, $url, 0.0)
    };
    ($id:literal, $key:literal, $name:literal, $m:expr, $turns:expr, $approx:expr, $url:literal, $w:expr) => {
        RealTrack {
            key: $key,
            name: $name,
            official_m: $m,
            official_turns: $turns,
            approximate: $approx,
            url: $url,
            width_m: $w,
            csv: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../data/tracks/", $id, ".csv")),
            ele: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../data/tracks/", $id, ".ele.csv")),
        }
    };
}

/// The track list: the built-in OSM tracks, then any LOCAL tracks. `sim/build.rs` writes
/// `$OUT_DIR/local_tracks.rs` = `track_list!(<one RealTrack per extra local track>);`
/// (made on your own machine, git-ignored). A clean checkout has none, so this is the
/// built-in list only.
macro_rules! track_list {
    ($($local:expr),* $(,)?) => {
/// Beginner / driver-school layouts first, then the bigger circuits, then local tracks. The
/// browser's list (`static/tracks.js`) uses the same order.
pub const TRACKS: &[RealTrack] = &[
    track!("ctmp_ddt", "real-ctmp-ddt", "CTMP Driver Development Track", 2880.0, 20, false,
        "https://canadiantiremotorsportpark.com/blogs/faq/faq-2"),
    // Not a raceway in OSM: the loop is built from the streets (see osm_tracks.py TORONTO).
    track!("toronto_street", "real-toronto", "Toronto Exhibition Place street circuit", 2874.0, 11, true,
        "https://www.indycar.com/Schedule/2024/Toronto"),
    track!("shannonville_nelson", "real-shan-nelson", "Shannonville Nelson", 1800.0, 7, true,
        "https://www.shannonville.com/the-track/"),
    track!("brands_indy", "real-brands-indy", "Brands Hatch Indy", 1944.0, 7, false,
        "https://www.brandshatch.co.uk/about/circuit-map"),
    track!("lime_rock", "real-lime-rock", "Lime Rock Park", 2414.0, 7, false,
        "https://limerock.com/"),
    track!("tmp_cayuga", "real-tmp", "Toronto Motorsports Park", 3000.0, 14, true,
        "https://torontomotorsportspark.com/road-course-rentals/"),
    track!("shannonville_pro", "real-shan-pro", "Shannonville Pro", 2470.0, 9, true,
        "https://www.shannonville.com/the-track/"),
    // 10 numbered turns, but Turn 5 is two corners (5a Moss Corner, 5b): 11 corners to drive.
    // 📏 12 m: "repaved and widened to 12 metres (40 feet)" (canadiantiremotorsportpark.com/pages/history).
    track!("ctmp_gp", "real-ctmp-gp", "CTMP Grand Prix", 3957.0, 11, false,
        "https://canadiantiremotorsportpark.com/blogs/faq/faq-2", 12.0),
    // Length matches; our corner finder merges two of the 20 official turns (18).
    // 📏 "40 feet wide throughout" = 12.19 m (calabogiemotorsports.com/our-story).
    track!("calabogie", "real-calabogie", "Calabogie Motorsports Park", 5050.0, 20, true,
        "https://calabogiemotorsports.com/about", 12.19),
    $($local),*
];
    };
}
include!(concat!(env!("OUT_DIR"), "/local_tracks.rs"));

/// Number of built-in (OSM) tracks; index ≥ this is a local track.
pub const BUILT_IN: usize = 9;

/// Heading smoothing (Gaussian sigma, metres).
pub const SMOOTH_M: f64 = 12.0;
/// |curve| below this is a straight (R > 317 m / DEAD ≈ 6 km). Kept tiny: long gentle bends
/// (CTMP's back straight) must keep their curve or the lap's shape drifts.
pub const DEAD: f32 = 0.05;
/// Elevation smoothing (Gaussian sigma, metres).
pub const ELE_SMOOTH_M: f64 = 45.0;
/// 📏 Width smoothing (Gaussian sigma, metres) and the sane range of a full road width (ADR-0040).
pub const WIDTH_SMOOTH_M: f64 = 8.0;
pub const WIDTH_MIN_M: f32 = 3.0;
pub const WIDTH_MAX_M: f32 = 25.0;
/// 📏 Kerb rule when the source has no kerbs: inside of each corner at the apex ± this (m) …
pub const KERB_APEX_M: f32 = 25.0;
/// … and outside at the exit ± this (m).
pub const KERB_EXIT_M: f32 = 30.0;

const R_EARTH: f64 = 6_371_008.8;

/// Rows of numbers from a data file (lines starting with '#' are comments).
fn rows(text: &str) -> Vec<(f64, f64)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut it = l.split(',');
            Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
        })
        .collect()
}

impl RealTrack {
    /// The OSM centreline as (lat, lon), driving order, start line first (not repeated at the end).
    pub fn latlon(&self) -> Vec<(f64, f64)> {
        rows(self.csv)
    }

    /// 📏 Full road width per data point (csv 4th column, metres); `None` where it is empty.
    pub fn point_widths(&self) -> Vec<Option<f32>> {
        self.csv
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .filter(|l| {
                let mut it = l.split(',');
                it.next().and_then(|v| v.trim().parse::<f64>().ok()).is_some() && it.next().and_then(|v| v.trim().parse::<f64>().ok()).is_some()
            })
            .map(|l| l.split(',').nth(3).and_then(|v| v.trim().parse::<f32>().ok()).filter(|w| w.is_finite() && *w > 0.0))
            .collect()
    }

    /// 📏 Default full width (m) where a point has none: the published one, else the sim's.
    pub fn default_width_m(&self) -> f32 {
        if self.width_m > 0.0 {
            self.width_m
        } else {
            2.0 * ROAD_HALF_M
        }
    }

    /// 📏 Road half-width (m) at the start of each of `n` segments: the csv's per-point widths
    /// (by distance along the lap), smoothed, else the track default (ADR-0040). A track with no
    /// width data gets exactly `ROAD_HALF_M` everywhere, so it drives as before.
    pub fn half_widths(&self, n: usize) -> Vec<f32> {
        let w = self.point_widths();
        let def = self.default_width_m();
        if w.iter().all(Option::is_none) {
            return vec![if self.width_m > 0.0 { def / 2.0 } else { ROAD_HALF_M }; n];
        }
        let xy = self.xy();
        let m = xy.len().min(w.len());
        let mut cum = vec![0.0];
        for i in 0..m {
            cum.push(cum[i] + dist(xy[i], xy[(i + 1) % m]));
        }
        let total = cum[m].max(1e-9);
        let raw: Vec<f64> = (0..n)
            .map(|i| {
                let s = i as f64 / n as f64 * total;
                let k = cum.partition_point(|&c| c <= s).clamp(1, m) - 1;
                let t = ((s - cum[k]) / (cum[k + 1] - cum[k]).max(1e-9)).clamp(0.0, 1.0);
                let (a, b) = (w[k].unwrap_or(def) as f64, w[(k + 1) % m].unwrap_or(def) as f64);
                a + (b - a) * t
            })
            .collect();
        let seg_m = (SEG_LEN / UNITS_PER_M) as f64;
        smooth_periodic(&raw, WIDTH_SMOOTH_M / seg_m)
            .iter()
            .map(|&v| (v as f32).clamp(WIDTH_MIN_M, WIDTH_MAX_M) / 2.0)
            .collect()
    }

    /// Name of the OSM way at `frac` (0..1) of the lap, e.g. "Paddock Hill" (empty if unnamed,
    /// a straight or the venue's own name; see `scripts/osm_tracks.py`).
    pub fn name_at(&self, frac: f32) -> &'static str {
        let rows: Vec<(f64, f64, &'static str)> = self
            .csv
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .filter_map(|l| {
                // lat,lon,name[,w_m] (names never hold a comma; see the scripts).
                let mut it = l.split(',');
                Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next().unwrap_or("").trim()))
            })
            .collect();
        let xy = self.xy();
        let n = xy.len();
        let mut cum = vec![0.0];
        for i in 0..n {
            cum.push(cum[i] + dist(xy[i], xy[(i + 1) % n]));
        }
        let s = frac.clamp(0.0, 1.0) as f64 * cum[n];
        let k = cum.partition_point(|&c| c <= s).clamp(1, n) - 1;
        rows.get(k).map_or("", |r| r.2)
    }

    /// The centreline in local metres (x east, y north).
    pub fn xy(&self) -> Vec<(f64, f64)> {
        let ll = self.latlon();
        let lat_c = ll.iter().map(|p| p.0).sum::<f64>() / ll.len() as f64;
        let k = lat_c.to_radians().cos();
        let (la0, lo0) = ll[0];
        ll.iter().map(|&(la, lo)| ((lo - lo0).to_radians() * R_EARTH * k, (la - la0).to_radians() * R_EARTH)).collect()
    }

    /// Length of the closed OSM centreline in metres.
    pub fn length_m(&self) -> f64 {
        let p = self.xy();
        (0..p.len()).map(|i| dist(p[i], p[(i + 1) % p.len()])).sum()
    }

    /// The lap as sim segments.
    pub fn build(&self) -> Vec<Segment> {
        let seg_m = (SEG_LEN / UNITS_PER_M) as f64;
        let pts = resample(&spline(&self.xy()), seg_m);
        let n = pts.len();
        // Heading (compass bearing: + = clockwise = right turn) of each segment, unwrapped.
        let mut h: Vec<f64> = (0..n)
            .map(|i| {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                (b.0 - a.0).atan2(b.1 - a.1)
            })
            .collect();
        for i in 1..n {
            while h[i] - h[i - 1] > std::f64::consts::PI {
                h[i] -= 2.0 * std::f64::consts::PI;
            }
            while h[i] - h[i - 1] < -std::f64::consts::PI {
                h[i] += 2.0 * std::f64::consts::PI;
            }
        }
        // The last segment leads back into the first: the total turn is one full circle.
        let mut last = h[0] - h[n - 1];
        while last > std::f64::consts::PI {
            last -= 2.0 * std::f64::consts::PI;
        }
        while last < -std::f64::consts::PI {
            last += 2.0 * std::f64::consts::PI;
        }
        let total = h[n - 1] - h[0] + last;
        let total = (total / (2.0 * std::f64::consts::PI)).round() * 2.0 * std::f64::consts::PI;
        let ramp = |i: usize| total * i as f64 / n as f64;
        let resid: Vec<f64> = (0..n).map(|i| h[i] - h[0] - ramp(i)).collect();
        let sm = smooth_periodic(&resid, SMOOTH_M / seg_m);
        let hs: Vec<f64> = (0..n).map(|i| sm[i] + ramp(i)).collect();
        // Tiny curves (R > ~6 km) are float noise on a straight: zero them. What they carried
        // (well under a degree in all) goes back onto the bends so the lap still turns exactly once.
        let mut curve: Vec<f32> = (0..n)
            .map(|i| {
                let next = if i + 1 < n { hs[i + 1] } else { hs[0] + total };
                ((next - hs[i]) / MAP_TURN as f64) as f32
            })
            .collect();
        for c in curve.iter_mut() {
            if c.abs() < DEAD {
                *c = 0.0;
            }
        }
        let want = (total / MAP_TURN as f64) as f32;
        let have: f32 = curve.iter().sum();
        if have.abs() > 1e-3 {
            let k = want / have;
            curve.iter_mut().for_each(|c| *c *= k);
        }
        // Elevation at each segment boundary, relative to the start line (world units).
        let ele = self.elevation(n, seg_m);
        let hw = self.half_widths(n);
        let mut segs: Vec<Segment> = (0..n)
            .map(|i| Segment {
                curve: curve[i],
                y1: ele[i],
                y2: ele[(i + 1) % n],
                half_w: hw[i],
                ..Default::default()
            })
            .collect();
        add_kerbs(&mut segs);
        decorate(&mut segs);
        // Ontario and England: pines, not palms.
        for s in segs.iter_mut() {
            for p in s.props.iter_mut() {
                // The generic orange billboards repeat everywhere: on a real track only the
                // landmarks, turn signs and brake boards should stand out (playtest: "all look alike").
                if p.kind == PropKind::Billboard {
                    p.kind = PropKind::Pine;
                }
                if p.kind == PropKind::Palm {
                    p.kind = PropKind::Pine;
                }
            }
        }
        segs
    }

    /// Smoothed elevation (world units, start = 0) at the start of each of `n` segments.
    fn elevation(&self, n: usize, seg_m: f64) -> Vec<f32> {
        let prof = rows(self.ele);
        if prof.len() < 4 {
            return vec![0.0; n];
        }
        let lap = n as f64 * seg_m;
        // The profile's own lap length can differ slightly (it is measured on the raw polyline).
        let plen = prof[prof.len() - 1].0 + (prof[1].0 - prof[0].0);
        let raw: Vec<f64> = (0..n)
            .map(|i| {
                let s = i as f64 * seg_m / lap * plen;
                let k = prof.partition_point(|p| p.0 <= s).max(1) - 1;
                let (a, b) = (prof[k], if k + 1 < prof.len() { prof[k + 1] } else { (plen, prof[0].1) });
                let t = if b.0 > a.0 { (s - a.0) / (b.0 - a.0) } else { 0.0 };
                a.1 + (b.1 - a.1) * t
            })
            .collect();
        let sm = smooth_periodic(&raw, ELE_SMOOTH_M / seg_m);
        sm.iter().map(|e| ((e - sm[0]) * UNITS_PER_M as f64) as f32).collect()
    }
}

/// 📏 Kerb rule (ADR-0040) when the source has no kerbs: on the inside of every corner at the
/// apex ± `KERB_APEX_M` and on the outside at the exit ± `KERB_EXIT_M`. Every segment gets
/// `KERB_KNOWN`: the edges without a kerb are plain (no rumble strip).
pub fn add_kerbs(segs: &mut [Segment]) {
    let n = segs.len();
    if n == 0 {
        return;
    }
    let seg_m = SEG_LEN / UNITS_PER_M;
    let (ra, re) = ((KERB_APEX_M / seg_m).round() as isize, (KERB_EXIT_M / seg_m).round() as isize);
    let cs = corners_real(segs, REAL_CORNERS);
    for s in segs.iter_mut() {
        s.kerb |= KERB_KNOWN;
    }
    for c in cs {
        // Bends right (sign +1): the inside is the right (x > 0).
        let (inside, outside) = if c.sign > 0.0 { (KERB_R, KERB_L) } else { (KERB_L, KERB_R) };
        for d in -ra..=ra {
            segs[(c.apex as isize + d).rem_euclid(n as isize) as usize].kerb |= inside;
        }
        for d in -re..=re {
            segs[(c.end as isize + d).rem_euclid(n as isize) as usize].kerb |= outside;
        }
    }
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// Closed centripetal Catmull-Rom spline through the OSM nodes, as a dense polyline (~0.25 m).
/// OSM draws a bend as a polygon; the spline turns it back into a smooth bend whose heading
/// changes between the nodes, not at them. Centripetal parameterisation never loops or overshoots.
pub fn spline(p: &[(f64, f64)]) -> Vec<(f64, f64)> {
    // Drop nodes closer than 0.5 m to the previous one (duplicates make zero-length knots).
    let mut q: Vec<(f64, f64)> = Vec::with_capacity(p.len());
    for &v in p {
        if q.last().map_or(true, |&l| dist(l, v) > 0.5) {
            q.push(v);
        }
    }
    while q.len() > 3 && dist(q[0], q[q.len() - 1]) <= 0.5 {
        q.pop();
    }
    let m = q.len();
    if m < 4 {
        return q;
    }
    let mut out = Vec::new();
    for i in 0..m {
        let (p0, p1, p2, p3) = (q[(i + m - 1) % m], q[i], q[(i + 1) % m], q[(i + 2) % m]);
        let t1 = dist(p0, p1).sqrt();
        let t2 = t1 + dist(p1, p2).sqrt();
        let t3 = t2 + dist(p2, p3).sqrt();
        let steps = (dist(p1, p2) / 0.25).ceil().max(1.0) as usize;
        for k in 0..steps {
            let t = t1 + (t2 - t1) * k as f64 / steps as f64;
            let lerp = |a: (f64, f64), b: (f64, f64), ta: f64, tb: f64| {
                let w = (t - ta) / (tb - ta);
                (a.0 + (b.0 - a.0) * w, a.1 + (b.1 - a.1) * w)
            };
            let a1 = lerp(p0, p1, 0.0, t1);
            let a2 = lerp(p1, p2, t1, t2);
            let a3 = lerp(p2, p3, t2, t3);
            let b1 = lerp(a1, a2, 0.0, t2);
            let b2 = lerp(a2, a3, t1, t3);
            out.push(lerp(b1, b2, t1, t2));
        }
    }
    out
}

/// Points every `step` metres round the closed polyline (the count is rounded so the
/// spacing divides the lap evenly).
fn resample(p: &[(f64, f64)], step: f64) -> Vec<(f64, f64)> {
    let m = p.len();
    let mut cum = vec![0.0];
    for i in 0..m {
        cum.push(cum[i] + dist(p[i], p[(i + 1) % m]));
    }
    let total = cum[m];
    let n = (total / step).round().max(8.0) as usize;
    let ds = total / n as f64;
    let mut out = Vec::with_capacity(n);
    let mut j = 0;
    for k in 0..n {
        let s = k as f64 * ds;
        while j + 1 < m && cum[j + 1] < s {
            j += 1;
        }
        let (a, b) = (p[j], p[(j + 1) % m]);
        let len = (cum[j + 1] - cum[j]).max(1e-9);
        let t = (s - cum[j]) / len;
        out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
    out
}

/// Gaussian blur of a periodic signal (sigma in samples).
pub fn smooth_periodic(v: &[f64], sigma: f64) -> Vec<f64> {
    let n = v.len();
    if sigma < 0.5 || n == 0 {
        return v.to_vec();
    }
    let r = (sigma * 3.0).ceil() as isize;
    let w: Vec<f64> = (-r..=r).map(|d| (-(d * d) as f64 / (2.0 * sigma * sigma)).exp()).collect();
    let ws: f64 = w.iter().sum();
    (0..n as isize)
        .map(|i| (-r..=r).map(|d| v[(i + d).rem_euclid(n as isize) as usize] * w[(d + r) as usize]).sum::<f64>() / ws)
        .collect()
}

/// Index of the track with this key.
pub fn by_key(key: &str) -> Option<usize> {
    TRACKS.iter().position(|t| t.key == key)
}

#[cfg(test)]
mod width_tests {
    use super::*;

    /// A 1 km square-ish loop (four 250 m sides near 44° N), 12 m wide on one side and 6 m elsewhere.
    fn square(csv: &'static str) -> RealTrack {
        RealTrack { key: "real-test", name: "Test", official_m: 1000.0, official_turns: 4, approximate: false, url: "", width_m: 0.0, csv, ele: "" }
    }

    #[test]
    fn per_point_widths_come_from_the_csv_and_are_smoothed() {
        let t = square("# test\n44.0,-78.0,Start,12\n44.00225,-78.0,,12\n44.00225,-77.99687,North,6\n44.0,-77.99687,,6\n");
        assert_eq!(t.point_widths(), vec![Some(12.0), Some(12.0), Some(6.0), Some(6.0)]);
        assert_eq!(t.name_at(0.0), "Start");
        let segs = t.build();
        let n = segs.len();
        // First side (0..25%) wide, third side (50..75%) narrow; smooth in between.
        assert!((segs[n / 8].half_w - 6.0).abs() < 0.2, "{}", segs[n / 8].half_w);
        assert!((segs[5 * n / 8].half_w - 3.0).abs() < 0.2, "{}", segs[5 * n / 8].half_w);
        assert!(segs.windows(2).all(|w| (w[1].half_w - w[0].half_w).abs() < 0.2), "no steps");
    }

    #[test]
    fn missing_or_junk_widths_use_the_default_and_extremes_are_clamped() {
        let t = square("44.0,-78.0,,\n44.00225,-78.0,,x\n44.00225,-77.99687,,-3\n44.0,-77.99687\n");
        assert_eq!(t.point_widths(), vec![None, None, None, None]);
        assert!(t.half_widths(100).iter().all(|&h| h == ROAD_HALF_M));
        let t = square("44.0,-78.0,,90\n44.00225,-78.0,,1\n44.00225,-77.99687,,1\n44.0,-77.99687,,90\n");
        assert!(t.half_widths(400).iter().all(|&h| (WIDTH_MIN_M / 2.0..=WIDTH_MAX_M / 2.0).contains(&h)));
    }
}
