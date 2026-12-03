//! 🛞 Tyre grip data per axle (ADR-0047), loaded with a car file by the page.
//!
//! DATA ONLY. The sim does not drive on these numbers yet: they wait for ADR-0015 I2 (the
//! load-sensitive slip-angle tyre in `tyre.rs`). Until then, a car with a tyre block drives exactly
//! like the same car without one (guarded by `sim/tests/cars.rs`). The block is optional, so every
//! saved car stays valid.
//!
//! μ(Fz) = μ_ref · (Fz / FZ0)^(load_exp − 1)  (AC form: DY_REF at FZ0, LS_EXPY).

/// Floats in the exchange buffer after the base car: 1 flag (0 = no block, 1 = block) + 2 axles × 6.
pub const LEN: usize = 1 + 2 * AXLE_LEN;
pub const AXLE_LEN: usize = 6;

/// Range checks (the same numbers are in `car.js` `TYRE_RANGE`).
pub const MU: (f32, f32) = (0.6, 2.0);
pub const FZ0: (f32, f32) = (1000.0, 8000.0);
pub const LOAD_EXP: (f32, f32) = (0.6, 1.0);
pub const WIDTH: (f32, f32) = (0.12, 0.40);
pub const PEAK_SLIP_DEG: (f32, f32) = (2.0, 20.0);

const G: f32 = 9.81;

/// One axle's tyre. Buffer order: mu_x, mu_y, fz0, load_exp, width, peak_slip_deg.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxleTyre {
    /// Peak friction along the road at the reference load (AC `DX_REF`).
    pub mu_x: f32,
    /// Peak friction across the road at the reference load (AC `DY_REF`).
    pub mu_y: f32,
    /// Reference load, N (AC `FZ0`).
    pub fz0: f32,
    /// Load sensitivity exponent (AC `LS_EXPY`): 1 = none, < 1 = grip per newton falls with load.
    pub load_exp: f32,
    /// Tread width, m.
    pub width: f32,
    /// Slip angle at peak grip, degrees (AC `FRICTION_LIMIT_ANGLE`, else 8°).
    pub peak_slip_deg: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TyreSpec {
    pub front: AxleTyre,
    pub rear: AxleTyre,
}

impl AxleTyre {
    fn from_floats(b: &[f32]) -> Option<AxleTyre> {
        let ok = |v: f32, r: (f32, f32)| v.is_finite() && (r.0..=r.1).contains(&v);
        let a = AxleTyre { mu_x: b[0], mu_y: b[1], fz0: b[2], load_exp: b[3], width: b[4], peak_slip_deg: b[5] };
        (ok(a.mu_x, MU) && ok(a.mu_y, MU) && ok(a.fz0, FZ0) && ok(a.load_exp, LOAD_EXP) && ok(a.width, WIDTH) && ok(a.peak_slip_deg, PEAK_SLIP_DEG)).then_some(a)
    }

    pub fn to_floats(&self) -> [f32; AXLE_LEN] {
        [self.mu_x, self.mu_y, self.fz0, self.load_exp, self.width, self.peak_slip_deg]
    }

    /// Peak lateral friction at a wheel load `fz` (N).
    pub fn mu_y_at(&self, fz: f32) -> f32 {
        self.mu_y * (fz.max(1.0) / self.fz0).powf(self.load_exp - 1.0)
    }

    /// Peak longitudinal friction at a wheel load `fz` (N).
    pub fn mu_x_at(&self, fz: f32) -> f32 {
        self.mu_x * (fz.max(1.0) / self.fz0).powf(self.load_exp - 1.0)
    }
}

impl TyreSpec {
    /// Read the block that follows the base car in the exchange buffer. `Ok(None)` = flag 0 (no
    /// block: today's grip); `Err(())` = a bad flag or any value out of range (the car is refused).
    pub fn from_floats(b: &[f32]) -> Result<Option<TyreSpec>, ()> {
        if b.len() < LEN {
            return Err(());
        }
        match b[0] {
            f if f == 0.0 => Ok(None),
            f if f == 1.0 => {
                let front = AxleTyre::from_floats(&b[1..1 + AXLE_LEN]).ok_or(())?;
                let rear = AxleTyre::from_floats(&b[1 + AXLE_LEN..LEN]).ok_or(())?;
                Ok(Some(TyreSpec { front, rear }))
            }
            _ => Err(()),
        }
    }

    /// The buffer block for `tyre` (flag + both axles; zeros after a 0 flag).
    pub fn to_floats(tyre: Option<&TyreSpec>) -> [f32; LEN] {
        let mut b = [0.0; LEN];
        if let Some(t) = tyre {
            b[0] = 1.0;
            b[1..1 + AXLE_LEN].copy_from_slice(&t.front.to_floats());
            b[1 + AXLE_LEN..].copy_from_slice(&t.rear.to_floats());
        }
        b
    }

    /// Steady lateral grip in g on a flat road, no aero, static load shared evenly by the four
    /// wheels (weight split is not imported; estimate). The Garage shows this as `🛞 1.18 g`.
    pub fn lateral_g(&self, mass: f32) -> f32 {
        let fz = mass * G / 4.0;
        0.5 * (self.front.mu_y_at(fz) + self.rear.mu_y_at(fz))
    }

    /// Same for braking (μ_x).
    pub fn braking_g(&self, mass: f32) -> f32 {
        let fz = mass * G / 4.0;
        0.5 * (self.front.mu_x_at(fz) + self.rear.mu_x_at(fz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m2() -> TyreSpec {
        let a = AxleTyre { mu_x: 1.30, mu_y: 1.28, fz0: 2494.0, load_exp: 0.8119, width: 0.265, peak_slip_deg: 7.99 };
        TyreSpec { front: a, rear: AxleTyre { width: 0.275, ..a } }
    }

    #[test]
    fn flag_zero_is_no_block_and_round_trips() {
        assert_eq!(TyreSpec::from_floats(&[0.0; LEN]), Ok(None));
        let t = m2();
        assert_eq!(TyreSpec::from_floats(&TyreSpec::to_floats(Some(&t))), Ok(Some(t)));
        assert_eq!(TyreSpec::to_floats(None), [0.0; LEN]);
    }

    #[test]
    fn rejects_out_of_range_and_bad_flags() {
        let ok = TyreSpec::to_floats(Some(&m2()));
        for (i, v) in [(0, 2.0), (0, f32::NAN), (1, 0.3), (2, 2.5), (3, 500.0), (4, 1.2), (5, 0.05), (6, 45.0), (8, 9000.0), (10, 0.5)] {
            let mut b = ok;
            b[i] = v;
            assert_eq!(TyreSpec::from_floats(&b), Err(()), "index {i} = {v}");
        }
        assert_eq!(TyreSpec::from_floats(&ok[..5]), Err(()));
    }

    #[test]
    fn load_sensitivity_lowers_grip_above_the_reference_load() {
        let a = m2().front;
        assert!((a.mu_y_at(a.fz0) - 1.28).abs() < 1e-5);
        assert!(a.mu_y_at(2.0 * a.fz0) < 1.28);
        assert!(a.mu_y_at(0.5 * a.fz0) > 1.28);
        // M2 ≈ 1600 kg: 3924 N per wheel → μ ≈ 1.17 (a real M2 Competition skidpads ≈ 1.0–1.05 g).
        let g = m2().lateral_g(1600.0);
        assert!((1.10..1.25).contains(&g), "{g}");
    }
}
