//! Car spec: every number the manual drivetrain needs, as plain data so a car can be
//! swapped at run time (loaded from a car file by the page). Default = 2002 Toyota Corolla (E120, 1.8 L 1ZZ-FE, 5-speed C59).

pub const MAX_GEARS: usize = 6;
pub const MAX_CURVE: usize = 16;
/// Floats of the base car in the exchange buffer (see `CarSpec::from_floats`).
pub const BASE_LEN: usize = 12 + MAX_GEARS + 1 + MAX_CURVE * 2;
/// Floats in the wasm exchange buffer: the base car + the optional 🛞 tyre block (ADR-0047).
pub const BUF_LEN: usize = BASE_LEN + crate::tyre_spec::LEN;

use crate::tyre_spec::TyreSpec;

#[derive(Clone, Debug, PartialEq)]
pub struct CarSpec {
    /// Kerb mass + driver, kg.
    pub mass: f32,
    /// Loaded tyre radius, m.
    pub wheel_r: f32,
    pub final_drive: f32,
    pub reverse: f32,
    pub redline: f32,
    pub idle: f32,
    /// Flywheel + crank inertia, kg·m².
    pub engine_i: f32,
    /// Clutch friction capacity, N·m.
    pub clutch_max: f32,
    /// Total brake force at the tyres, N.
    pub brake_f: f32,
    /// Rolling resistance coefficient.
    pub roll: f32,
    /// ½·ρ·Cd·A, N per (m/s)².
    pub aero: f32,
    pub n_gears: usize,
    pub ratios: [f32; MAX_GEARS],
    pub n_curve: usize,
    /// (rpm, N·m at the crank) points, rpm ascending.
    pub curve: [(f32, f32); MAX_CURVE],
    /// 🛞 Imported tyre grip per axle (ADR-0047). None = today's grip. Data only until ADR-0015 I2.
    pub tyre: Option<TyreSpec>,
}

impl Default for CarSpec {
    fn default() -> Self {
        CarSpec::corolla_2002()
    }
}

impl CarSpec {
    /// 2002 Toyota Corolla (E120), 1ZZ-FE 1.8 L: 100 kW @ 6000, 171 N·m @ 4200 (published
    /// peaks); C59 5-speed 3.166/1.904/1.392/1.031/0.725, final 3.941 (Monkeywrench C59 listing);
    /// 195/60R15 → r ≈ 0.31 m; kerb ≈ 1081 kg + driver. The torque curve SHAPE is estimated
    /// to hit those two published points (159 N·m at 6000 rpm = 100 kW).
    pub fn corolla_2002() -> Self {
        let mut ratios = [0.0; MAX_GEARS];
        ratios[..5].copy_from_slice(&[3.166, 1.904, 1.392, 1.031, 0.725]);
        let mut curve = [(0.0, 0.0); MAX_CURVE];
        let pts = [(1000.0, 118.0), (2000.0, 143.0), (3000.0, 160.0), (4200.0, 171.0), (5000.0, 168.0), (6000.0, 159.0), (6500.0, 148.0), (7000.0, 128.0)];
        curve[..pts.len()].copy_from_slice(&pts);
        CarSpec {
            mass: 1160.0,
            wheel_r: 0.31,
            final_drive: 3.941,
            reverse: 3.333,
            redline: 6500.0,
            idle: 850.0,
            engine_i: 0.16,
            clutch_max: 280.0,
            brake_f: 10_500.0,
            roll: 0.014,
            aero: 0.36,
            n_gears: 5,
            ratios,
            n_curve: pts.len(),
            curve,
            tyre: None,
        }
    }

    /// The car this sim shipped with before car specs existed (6-speed hatch, 190 N·m).
    pub fn classic_trainer() -> Self {
        let mut s = CarSpec::corolla_2002();
        s.mass = 1250.0;
        s.final_drive = 4.1;
        s.reverse = 3.5;
        s.engine_i = 0.18;
        s.clutch_max = 320.0;
        s.brake_f = 11_000.0;
        s.roll = 0.015;
        s.aero = 0.42;
        s.n_gears = 6;
        s.ratios = [3.6, 2.1, 1.45, 1.1, 0.9, 0.75];
        // 190 N·m peak, the old parabola 0.62 + 0.38·(1 − ((rpm−4200)/3200)²)
        let mut curve = [(0.0, 0.0); MAX_CURVE];
        let mut n = 0;
        let mut rpm: f32 = 1000.0;
        while rpm <= 7300.0 {
            let x: f32 = (rpm - 4200.0) / 3200.0;
            curve[n] = (rpm, 190.0 * (0.62 + 0.38 * (1.0 - x * x).max(0.0)));
            n += 1;
            rpm += 450.0;
        }
        s.curve = curve;
        s.n_curve = n;
        s
    }

    /// Crank torque at `rpm` (linear interpolation, flat beyond the ends), N·m at full throttle.
    pub fn torque_at(&self, rpm: f32) -> f32 {
        let n = self.n_curve.max(1);
        if rpm <= self.curve[0].0 || n == 1 {
            return self.curve[0].1;
        }
        for i in 1..n {
            let (r1, t1) = self.curve[i];
            if rpm <= r1 {
                let (r0, t0) = self.curve[i - 1];
                return t0 + (t1 - t0) * ((rpm - r0) / (r1 - r0).max(1e-3));
            }
        }
        self.curve[n - 1].1
    }

    pub fn peak_torque(&self) -> f32 {
        self.curve[..self.n_curve.max(1)].iter().fold(0.0, |m, p| m.max(p.1))
    }

    /// Read a spec from the exchange buffer, or None when it is nonsense. Layout:
    /// 0 mass · 1 wheel_r · 2 final · 3 reverse · 4 redline · 5 idle · 6 engine_i · 7 clutch_max ·
    /// 8 brake_f · 9 roll · 10 aero · 11 n_gears · 12..18 ratios · 18 n_curve · 19.. (rpm, Nm) × 16 ·
    /// 51.. 🛞 tyre block (`tyre_spec::LEN`: flag, then front and rear). A buffer of only
    /// `BASE_LEN` floats (before ADR-0047) is a car without a tyre block.
    /// Every field is range-checked, so a bad import can never produce NaN physics.
    pub fn from_floats(b: &[f32]) -> Option<CarSpec> {
        if b.len() < BASE_LEN || b.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let ok = |v: f32, lo: f32, hi: f32| (lo..=hi).contains(&v);
        let n_gears = b[11] as usize;
        let n_curve = b[18] as usize;
        if !(ok(b[0], 300.0, 4000.0) && ok(b[1], 0.2, 0.5) && ok(b[2], 1.0, 8.0) && ok(b[3], 1.0, 6.0)
            && ok(b[4], 3000.0, 12000.0) && ok(b[5], 500.0, 1500.0) && ok(b[6], 0.03, 1.0)
            && ok(b[7], 40.0, 2000.0) && ok(b[8], 3000.0, 40000.0) && ok(b[9], 0.005, 0.05) && ok(b[10], 0.05, 1.5)
            && (1..=MAX_GEARS).contains(&n_gears) && (2..=MAX_CURVE).contains(&n_curve))
        {
            return None;
        }
        let mut s = CarSpec::corolla_2002();
        s.mass = b[0]; s.wheel_r = b[1]; s.final_drive = b[2]; s.reverse = b[3];
        s.redline = b[4]; s.idle = b[5]; s.engine_i = b[6]; s.clutch_max = b[7];
        s.brake_f = b[8]; s.roll = b[9]; s.aero = b[10]; s.n_gears = n_gears; s.n_curve = n_curve;
        s.ratios = [0.0; MAX_GEARS];
        for i in 0..n_gears {
            let r = b[12 + i];
            if !ok(r, 0.3, 8.0) {
                return None;
            }
            s.ratios[i] = r;
        }
        let mut last = -1.0;
        for i in 0..n_curve {
            let (rpm, nm) = (b[19 + 2 * i], b[20 + 2 * i]);
            if !(ok(rpm, 0.0, 15000.0) && ok(nm, 5.0, 2000.0)) || rpm <= last {
                return None;
            }
            last = rpm;
            s.curve[i] = (rpm, nm);
        }
        if b.len() >= BUF_LEN {
            s.tyre = TyreSpec::from_floats(&b[BASE_LEN..BUF_LEN]).ok()?;
        }
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corolla_matches_published_peaks() {
        let c = CarSpec::corolla_2002();
        assert!((c.torque_at(4200.0) - 171.0).abs() < 0.5);
        let kw = c.torque_at(6000.0) * 6000.0 * std::f32::consts::PI / 30.0 / 1000.0;
        assert!((kw - 100.0).abs() < 1.5, "kw {kw}");
        assert_eq!(c.n_gears, 5);
    }

    #[test]
    fn torque_interpolates_and_clamps() {
        let c = CarSpec::corolla_2002();
        assert_eq!(c.torque_at(0.0), c.curve[0].1);
        assert_eq!(c.torque_at(99_999.0), c.curve[c.n_curve - 1].1);
        let mid = c.torque_at(1500.0);
        assert!(mid > 118.0 && mid < 143.0);
    }

    fn pack(c: &CarSpec) -> Vec<f32> {
        let mut b = vec![c.mass, c.wheel_r, c.final_drive, c.reverse, c.redline, c.idle, c.engine_i, c.clutch_max, c.brake_f, c.roll, c.aero, c.n_gears as f32];
        b.extend_from_slice(&c.ratios);
        b.push(c.n_curve as f32);
        for p in c.curve {
            b.push(p.0);
            b.push(p.1);
        }
        b.extend_from_slice(&TyreSpec::to_floats(c.tyre.as_ref()));
        b
    }

    #[test]
    fn round_trips_through_the_buffer() {
        for c in [CarSpec::corolla_2002(), CarSpec::classic_trainer()] {
            assert_eq!(pack(&c).len(), BUF_LEN);
            assert_eq!(CarSpec::from_floats(&pack(&c)).unwrap(), c);
            // A pre-ADR-0047 buffer (no tyre block) is still a valid car.
            assert_eq!(CarSpec::from_floats(&pack(&c)[..BASE_LEN]).unwrap(), c);
        }
    }

    #[test]
    fn tyre_block_round_trips_and_is_range_checked() {
        use crate::tyre_spec::AxleTyre;
        let mut c = CarSpec::corolla_2002();
        let a = AxleTyre { mu_x: 0.9, mu_y: 0.9, fz0: 2939.0, load_exp: 0.8074, width: 0.185, peak_slip_deg: 8.5 };
        c.tyre = Some(TyreSpec { front: a, rear: a });
        assert_eq!(CarSpec::from_floats(&pack(&c)).unwrap(), c);
        let mut b = pack(&c);
        b[BASE_LEN + 2] = 3.5; // front μ_y far beyond any road tyre
        assert!(CarSpec::from_floats(&b).is_none());
        let mut b = pack(&c);
        b[BASE_LEN] = 7.0; // unknown flag
        assert!(CarSpec::from_floats(&b).is_none());
    }

    #[test]
    fn rejects_nonsense() {
        let ok = pack(&CarSpec::corolla_2002());
        for (i, v) in [(0, 0.0), (0, f32::NAN), (1, 5.0), (2, 0.0), (4, 50.0), (11, 0.0), (11, 9.0), (12, 99.0), (18, 1.0)] {
            let mut b = ok.clone();
            b[i] = v;
            assert!(CarSpec::from_floats(&b).is_none(), "index {i} = {v}");
        }
        assert!(CarSpec::from_floats(&ok[..10]).is_none());
        let mut b = ok.clone();
        b[21] = 500.0; // rpm goes backwards
        assert!(CarSpec::from_floats(&b).is_none());
    }
}
