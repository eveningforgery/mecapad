//! Analog pipeline: calibration -> dead zones / outer gate -> response curve -> anti dead zone -> gain -> quantisation.
//!
//! This is a faithful Rust port of the processing engine of ProInput by Damosgore
//! (https://github.com/Damosgore/ProInput_Beta, GPL-3.0): `Engine.cs`, `ResponseCurve.cs` and the
//! wire encoding of `Pacing.cs`. The maths is kept identical so that a profile behaves the same in both tools.

use crate::profile::{AxisCal, CurveKind, CurvePoints, Inner, Outer, Stick, Trigger};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

/// Sign as .NET's `Math.Sign`: 0 for 0 (Rust's `signum` gives 1 for +0).
#[inline]
fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

impl AxisCal {
    pub fn apply(&self, v: f64) -> f64 {
        let r = if v >= self.center {
            (v - self.center) / (self.max - self.center)
        } else {
            (v - self.center) / (self.center - self.min)
        };
        r.clamp(-1.0, 1.0)
    }
}

/// Disc-to-square FG-squircular mapping (C. Fong, "Analytical Methods for Squaring the Disc", 2014), radial form:
/// the direction of the input is kept exactly, the axes are untouched and the rim of the disc reaches the edge of the square.
pub mod squircle {
    use super::Vec2;

    /// Factor R/rho for a disc radius `rho` (0..1) along the unit direction (dx, dy).
    pub fn factor(rho: f64, dx: f64, dy: f64) -> f64 {
        let k = 2.0 * dx * dy;
        (2.0 / (1.0 + (1.0 - rho * rho * k * k).max(0.0).sqrt())).sqrt()
    }

    /// (u, v) inside the unit disc -> (x, y) inside the square [-1, 1]^2, same direction.
    pub fn disc_to_square(u: f64, v: f64) -> Vec2 {
        let mut rho = (u * u + v * v).sqrt();
        if rho == 0.0 {
            return Vec2::default();
        }
        let (dx, dy) = (u / rho, v / rho);
        rho = rho.min(1.0);
        let r = rho * factor(rho, dx, dy);
        Vec2::new((dx * r).clamp(-1.0, 1.0), (dy * r).clamp(-1.0, 1.0))
    }
}

/// Quantise so that the whole axis, end to end, has 2^bits distinct values ("8 bits" = 256 positions, 128 on each
/// side of the centre). Zero and both ends are exact; the grid is asymmetric like XInput (one more step on the negative side).
pub fn quant(v: f64, bits: u32) -> f64 {
    let v = v.clamp(-1.0, 1.0);
    if bits == 0 {
        return v;
    }
    let n = 1i64 << (bits - 1);
    let scale = if v < 0.0 { n } else { n - 1 } as f64;
    // f64::round rounds half away from zero, like MidpointRounding.AwayFromZero; "+ 0.0" turns -0.0 into 0.0
    (v * scale).round() / scale + 0.0
}

#[inline]
fn remap(r: f64, d: f64, a: f64, o: f64) -> f64 {
    if r <= d {
        0.0
    } else {
        a + (1.0 - a) * ((r - d) / (1.0 - o - d)).clamp(0.0, 1.0)
    }
}

const LUT_N: usize = 512;

/// A response curve 0..1 -> 0..1, ready to evaluate (the custom curve owns its lookup table).
#[derive(Clone, Debug)]
pub enum Curve {
    Power(f64),
    Sine(f64),
    Custom(Box<[f64]>),
}

/// Sinusoid pivoting on the centre (0.5, 0.5): f(t) = t - a*sin(2*pi*t)/(2*pi).
pub fn sine(t: f64, amount: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let a = amount.clamp(-1.0, 1.0);
    let tau = 2.0 * std::f64::consts::PI;
    (t - a * (tau * t).sin() / tau).clamp(0.0, 1.0)
}

impl Curve {
    pub fn new(kind: CurveKind, power: f64, sine_amount: f64, points: Option<&CurvePoints>, smooth: f64) -> Curve {
        match kind {
            CurveKind::Power => Curve::Power(power),
            CurveKind::Sine => Curve::Sine(sine_amount),
            CurveKind::Custom => Curve::Custom(build_lut(points.copied().unwrap_or_default(), smooth)),
        }
    }

    pub fn eval(&self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Curve::Sine(a) => sine(t, *a),
            Curve::Custom(lut) => {
                let pos = t * LUT_N as f64;
                let i = (pos as usize).min(LUT_N - 1);
                let f = pos - i as f64;
                lut[i] + (lut[i + 1] - lut[i]) * f
            }
            Curve::Power(p) => {
                if *p == 1.0 {
                    t
                } else {
                    t.powf(*p)
                }
            }
        }
    }
}

/// Monotone cubic through (0,0), the five points and (1,1) (Fritsch-Carlson: no overshoot), blended with the
/// straight segments by `smooth` (0 = polyline, 1 = full spline).
fn build_lut(pts: CurvePoints, smooth: f64) -> Box<[f64]> {
    let mut k: Vec<(f64, f64)> = vec![(0.0, 0.0)];
    k.extend(pts.0.iter().map(|p| (p[0], p[1])));
    k.push((1.0, 1.0));
    let n = k.len();
    let mut d = vec![0.0; n - 1];
    let mut m = vec![0.0; n];
    for i in 0..n - 1 {
        d[i] = (k[i + 1].1 - k[i].1) / (k[i + 1].0 - k[i].0).max(1e-9);
    }
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { (d[i - 1] + d[i]) / 2.0 };
    }
    for i in 0..n - 1 {
        if d[i] == 0.0 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
            continue;
        }
        let (a, b) = (m[i] / d[i], m[i + 1] / d[i]);
        let s = a * a + b * b;
        if s > 9.0 {
            let tau = 3.0 / s.sqrt();
            m[i] = tau * a * d[i];
            m[i + 1] = tau * b * d[i];
        }
    }
    let sm = smooth.clamp(0.0, 1.0);
    let mut lut = vec![0.0; LUT_N + 1];
    let mut seg = 0usize;
    for (j, slot) in lut.iter_mut().enumerate() {
        let x = j as f64 / LUT_N as f64;
        while seg < n - 2 && x > k[seg + 1].0 {
            seg += 1;
        }
        let h = (k[seg + 1].0 - k[seg].0).max(1e-9);
        let u = ((x - k[seg].0) / h).clamp(0.0, 1.0);
        let lin = k[seg].1 + (k[seg + 1].1 - k[seg].1) * u;
        let (u2, u3) = (u * u, u * u * u);
        let cub = (2.0 * u3 - 3.0 * u2 + 1.0) * k[seg].1
            + (u3 - 2.0 * u2 + u) * h * m[seg]
            + (-2.0 * u3 + 3.0 * u2) * k[seg + 1].1
            + (u3 - u2) * h * m[seg + 1];
        *slot = (lin + (cub - lin) * sm).clamp(0.0, 1.0);
    }
    lut[0] = 0.0;
    lut[LUT_N] = 1.0;
    lut.into_boxed_slice()
}

/// A stick's settings with its curve prepared, so the hot loop never allocates.
#[derive(Clone, Debug)]
pub struct StickEngine {
    s: Stick,
    curve: Curve,
    has_curve: bool,
    cal_x: AxisCal,
    cal_y: AxisCal,
    identity: bool,
}

impl StickEngine {
    pub fn new(s: &Stick) -> Self {
        let curve = Curve::new(s.curve_type, s.curve, s.sine_amount, s.curve_points.as_ref(), s.curve_smooth);
        let has_curve = s.curve_type != CurveKind::Power || s.curve != 1.0;
        let identity = s.bypass || *s == Stick::default();
        StickEngine {
            s: s.clone(),
            curve,
            has_curve,
            cal_x: s.x.unwrap_or_default(),
            cal_y: s.y.unwrap_or_default(),
            identity,
        }
    }

    /// True when the stick is passed through untouched (the raw 16-bit values can be forwarded as they are).
    pub fn is_identity(&self) -> bool {
        self.identity
    }

    pub fn apply(&self, raw: Vec2) -> Vec2 {
        let s = &self.s;
        if s.bypass {
            return raw;
        }
        let (mut x, mut y) = (self.cal_x.apply(raw.x), self.cal_y.apply(raw.y));
        let mut r = (x * x + y * y).sqrt();
        let mut m = x.abs().max(y.abs());
        if r > 1.0 && s.gate == Outer::Circle {
            m /= r;
            x /= r;
            y /= r;
            r = 1.0;
        }
        let squircle_gate = matches!(s.gate, Outer::SquircleSquare | Outer::EllipticalSquare);
        if s.shape == Inner::Axial {
            if m > 0.0 && s.gate == Outer::Square {
                let k = r.min(1.0) / m;
                x *= k;
                y *= k;
            } else if r > 0.0 && squircle_gate {
                let q = squircle::disc_to_square(x, y);
                x = q.x;
                y = q.y;
            }
            x = sign(x) * remap(x.abs(), s.dead, 0.0, s.outer_dead);
            y = sign(y) * remap(y.abs(), s.dead, 0.0, s.outer_dead);
        } else if s.dead != 0.0 || s.outer_dead != 0.0 || s.gate == Outer::Square || squircle_gate {
            // Everything is measured along the ray through the input, in the stick's own (raw) coordinates:
            //   dz = distance where the dead zone ends (circle: d, square: d / mh), in_edge = where the input range ends,
            //   out_edge = where the output range ends. mh is the largest component of the unit direction (0.707..1).
            if m == 0.0 {
                return ZERO;
            }
            let mh = m / r;
            let dz = if s.shape == Inner::Square { s.dead / mh } else { s.dead };
            let in_edge = if s.gate == Outer::Native { 1.0 / mh } else { 1.0 };
            let out_edge = if s.gate == Outer::Circle { 1.0 } else { 1.0 / mh };
            if r <= dz {
                return ZERO;
            }
            let u = ((r - dz) / (in_edge * (1.0 - s.outer_dead) - dz).max(1e-6)).clamp(0.0, 1.0);
            if squircle_gate {
                let q = squircle::disc_to_square(x / r * u, y / r * u);
                x = q.x;
                y = q.y;
            } else {
                let k = out_edge * u / r;
                x *= k;
                y *= k;
            }
        }
        if self.has_curve {
            let rr = (x * x + y * y).sqrt();
            if rr > 0.0 && rr < 1.0 {
                let k = self.curve.eval(rr) / rr;
                x *= k;
                y *= k;
            }
        }
        // The anti dead zone comes after the response curve and before the gains and the quantisation; it acts on the magnitude.
        if s.anti > 0.0 {
            let rr = (x * x + y * y).sqrt();
            if rr > 0.0 && rr < 1.0 {
                let k = (s.anti + (1.0 - s.anti) * rr) / rr;
                x *= k;
                y *= k;
            }
        }
        Vec2::new(quant(x * s.gain_x, s.bits), quant(y * s.gain_y, s.bits))
    }
}

/// A trigger's settings with its curve prepared.
#[derive(Clone, Debug)]
pub struct TriggerEngine {
    t: Trigger,
    curve: Curve,
    identity: bool,
}

impl TriggerEngine {
    pub fn new(t: &Trigger) -> Self {
        let curve = Curve::new(t.curve_type, t.curve, t.sine_amount, t.curve_points.as_ref(), t.curve_smooth);
        let identity = t.dead == 0.0 && t.max == 1.0 && t.curve_type == CurveKind::Power && t.curve == 1.0;
        TriggerEngine { t: t.clone(), curve, identity }
    }

    pub fn is_identity(&self) -> bool {
        self.identity
    }

    /// Start/end remap, then the response curve (< 1 reacts earlier, > 1 is finer at the start of the travel).
    pub fn apply(&self, v: f64) -> f64 {
        if v <= self.t.dead {
            return 0.0;
        }
        let t = ((v - self.t.dead) / (self.t.max - self.t.dead)).clamp(0.0, 1.0);
        self.curve.eval(t)
    }
}

/// XInput stick value -> -1..1 (same scale as XInput: -32768..32767).
#[inline]
pub fn norm_axis(n: i16) -> f64 {
    if n < 0 {
        n as f64 / 32768.0
    } else {
        n as f64 / 32767.0
    }
}

/// -1..1 -> the 16-bit value put on the wire (.NET `Math.Round`: half to even).
#[inline]
pub fn wire_axis(v: f64) -> i16 {
    let v = v.clamp(-1.0, 1.0);
    (if v < 0.0 { v * 32768.0 } else { v * 32767.0 }).round_ties_even() as i16
}

/// 0..1 -> the 8-bit trigger value put on the wire.
#[inline]
pub fn wire_trigger(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round_ties_even().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    //! Ported from ProInput's own test-suite (tests/ProInput.Tests/Program.cs) so the port keeps the same behaviour.
    // the literals are the ones of the original tests (0.7071 for a diagonal, and so on)
    #![allow(clippy::approx_constant, clippy::manual_range_contains)]
    use super::*;
    use crate::profile::{presets, CurvePoints};
    use std::collections::BTreeSet;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }
    fn near_eps(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() < eps
    }
    fn ap(x: f64, y: f64, s: &Stick) -> Vec2 {
        StickEngine::new(s).apply(Vec2::new(x, y))
    }
    fn st() -> Stick {
        Stick::default()
    }

    #[test]
    fn identity_and_bypass() {
        assert_eq!(ap(0.3, -0.7, &st()), Vec2::new(0.3, -0.7));
        let s = Stick { bypass: true, gain_x: 2.0, bits: 6, ..st() };
        assert_eq!(ap(0.1, 0.2, &s), Vec2::new(0.1, 0.2));
        assert!(StickEngine::new(&st()).is_identity());
        assert!(!StickEngine::new(&Stick { bits: 8, ..st() }).is_identity());
    }

    #[test]
    fn calibration_maps_min_centre_max() {
        let c = AxisCal { min: -0.9, center: 0.05, max: 0.95 };
        assert!(near(c.apply(0.05), 0.0) && near(c.apply(-0.9), -1.0) && near(c.apply(0.95), 1.0));
    }

    #[test]
    fn dead_zones() {
        assert_eq!(ap(0.04, 0.04, &Stick { dead: 0.06, ..st() }), ZERO);
        let o = ap(0.5, 0.5, &Stick { dead: 0.1, ..st() });
        assert!(near(o.x, o.y) && o.x > 0.0);
        assert_eq!(ap(0.07, 0.07, &Stick { shape: Inner::Square, dead: 0.08, ..st() }), ZERO);
        let o = ap(0.02, 0.5, &Stick { shape: Inner::Axial, dead: 0.05, ..st() });
        assert!(o.x == 0.0 && o.y > 0.0);
    }

    #[test]
    fn gates() {
        let h = 0.5f64.sqrt();
        let sq = ap(h, h, &Stick { gate: Outer::Square, ..st() });
        assert!(near(sq.x, 1.0) && near(sq.y, 1.0));
        let c = ap(1.0, 1.0, &Stick { gate: Outer::Circle, ..st() });
        assert!(near((c.x * c.x + c.y * c.y).sqrt(), 1.0));
        assert_eq!(ap(0.3, 0.2, &Stick { gate: Outer::Native, ..st() }), Vec2::new(0.3, 0.2));
        let g = Stick { gate: Outer::Square, ..st() };
        assert!(near_eps(ap(0.7071, 0.7071, &g).x, 1.0, 2e-3) && ap(0.3, 0.2, &g) != ZERO);
    }

    #[test]
    fn anti_dead_zone_curve_gain() {
        assert!(ap(0.001, 0.0, &Stick { anti: 0.1, ..st() }).x >= 0.1);
        let s = Stick { curve: 2.0, ..st() };
        assert!(ap(0.5, 0.0, &s).x < 0.5 && near(ap(1.0, 0.0, &s).x, 1.0) && ap(0.0, 0.0, &s) == ZERO);
        assert!(ap(0.5, 0.0, &Stick { curve: 0.6, ..st() }).x > 0.5);
        assert!(near(ap(0.2, 0.0, &Stick { gain_x: 2.0, ..st() }).x, 0.4));
        assert_eq!(ap(0.8, 0.0, &Stick { gain_x: 2.0, ..st() }).x, 1.0);
        let p = Stick { dead: 0.07, anti: 0.10, curve: 1.6, ..st() };
        assert!(ap(0.09, 0.0, &p).x >= 0.1 - 1e-9);
    }

    #[test]
    fn quantisation_has_2_pow_bits_positions() {
        for bits in 6..=16u32 {
            let n = 1i64 << (bits - 1);
            let mut levels = BTreeSet::new();
            for i in -n..n {
                let v = i as f64 / (if i < 0 { n } else { n - 1 }) as f64;
                levels.insert(quant(v, bits).to_bits());
            }
            assert_eq!(levels.len(), 1usize << bits, "bits {bits}");
            assert!(quant(0.0, bits) == 0.0 && quant(-1.0, bits) == -1.0 && quant(1.0, bits) == 1.0);
        }
    }

    #[test]
    fn eight_bit_sweep_takes_256_positions() {
        let e = StickEngine::new(&Stick { bits: 8, ..st() });
        let mut set = BTreeSet::new();
        let (mut pos, mut has0, mut has1, mut hasm1) = (0, false, false, false);
        for i in -32768i32..=32767 {
            let v = e.apply(Vec2::new(i as f64 / 32768.0, 0.0)).x;
            if set.insert(v.to_bits()) && v >= 0.0 {
                pos += 1;
            }
            has0 |= v == 0.0;
            has1 |= v == 1.0;
            hasm1 |= v == -1.0;
        }
        assert_eq!(set.len(), 256);
        assert!(pos == 128 && has0 && has1 && hasm1, "positive side: {pos}");
    }

    #[test]
    fn sine_curve_properties() {
        assert!(near(sine(0.0, 1.0), 0.0) && near(sine(1.0, 1.0), 1.0) && sine(0.25, 1.0) < 0.25 && sine(0.25, -1.0) > 0.25);
        assert!(near(sine(0.4, 0.0), 0.4));
        for a in [-1.0, -0.5, 0.25, 0.5, 1.0] {
            assert!(near_eps(sine(0.5, a), 0.5, 1e-12), "pivot {a}");
            assert!(near_eps(sine(0.3, a) + sine(0.7, a), 1.0, 1e-12), "point symmetry {a}");
            let mut prev = 0.0;
            for i in 0..=200 {
                let v = sine(i as f64 / 200.0, a);
                assert!(v >= prev - 1e-12);
                prev = v;
            }
        }
    }

    #[test]
    fn curve_kinds_apply_to_sticks_and_triggers() {
        let s = Stick { curve_type: CurveKind::Sine, sine_amount: 1.0, ..st() };
        assert!(ap(0.25, 0.0, &s).x < 0.25 && near(ap(1.0, 0.0, &s).x, 1.0) && ap(0.0, 0.0, &s) == ZERO);
        let t = TriggerEngine::new(&Trigger { dead: 0.1, max: 0.9, curve: 1.0, curve_type: CurveKind::Sine, sine_amount: -1.0, ..Trigger::default() });
        assert!(t.apply(0.3) > (0.3 - 0.1) / 0.8 && near(t.apply(0.9), 1.0) && t.apply(0.05) == 0.0);
        let c = Stick {
            curve_type: CurveKind::Custom,
            curve_points: Some(CurvePoints([[0.2, 0.05], [0.4, 0.1], [0.6, 0.2], [0.8, 0.5], [0.9, 0.8]])),
            curve_smooth: 0.0,
            ..st()
        };
        assert!(ap(0.4, 0.0, &c).x < 0.15);
    }

    #[test]
    fn cross_dead_zone_with_square_gate_is_continuous_and_reaches_corners() {
        let s = Stick { shape: Inner::Axial, gate: Outer::Square, dead: 0.1, anti: 0.1, outer_dead: 0.02, ..st() };
        let e = StickEngine::new(&s);
        let (mut max_jump, mut prev, mut first) = (0.0f64, ZERO, true);
        let mut deg = -25.0f64;
        while deg <= 25.0 {
            let a = deg.to_radians();
            let o = e.apply(Vec2::new(a.cos(), a.sin()));
            if !first {
                max_jump = max_jump.max((o.x - prev.x).abs()).max((o.y - prev.y).abs());
            }
            prev = o;
            first = false;
            deg += 0.02;
        }
        assert!(max_jump < 0.01, "jump {max_jump}");
        assert!(near_eps(e.apply(Vec2::new(0.1001, 0.0)).x, 0.1, 0.01) && e.apply(Vec2::new(0.09, 0.0)) == ZERO);
        let c = e.apply(Vec2::new(0.7071, 0.7071));
        assert!(c.x > 0.95 && c.y > 0.95);
    }

    #[test]
    fn square_and_circular_presets() {
        let sq = Stick { shape: Inner::Square, gate: Outer::Square, dead: 0.1, ..st() };
        assert!(ap(0.09, 0.09, &sq) == ZERO && ap(-0.09, 0.09, &sq) == ZERO);
        assert!(ap(0.11, 0.0, &sq) != ZERO && ap(0.0, -0.11, &sq) != ZERO && ap(0.11, 0.11, &sq) != ZERO);
        let ci = Stick { shape: Inner::Radial, gate: Outer::Circle, dead: 0.1, ..st() };
        assert!(ap(0.09, 0.09, &ci) != ZERO && ap(0.07, 0.07, &ci) == ZERO);
        for (shape, gate, corner) in [(Inner::Square, Outer::Square, true), (Inner::Radial, Outer::Circle, false)] {
            let e = StickEngine::new(&Stick { shape, gate, dead: 0.1, anti: 0.05, outer_dead: 0.02, ..st() });
            let rim = e.apply(Vec2::new(0.7071, 0.7071));
            if corner {
                assert!(rim.x > 0.97 && rim.y > 0.97);
            }
            let (mut max_jump, mut prev, mut first) = (0.0f64, ZERO, true);
            let mut deg = 0.0f64;
            while deg <= 360.0 {
                let a = deg.to_radians();
                let o = e.apply(Vec2::new(a.cos(), a.sin()));
                if !first {
                    max_jump = max_jump.max((o.x - prev.x).abs()).max((o.y - prev.y).abs());
                }
                prev = o;
                first = false;
                deg += 0.05;
            }
            assert!(max_jump < 0.02, "jump {max_jump}");
        }
    }

    #[test]
    fn squircle_gate() {
        let g = Stick { gate: Outer::SquircleSquare, ..st() };
        let e = StickEngine::new(&g);
        for t in [0.05, 0.3, 0.5, 0.8, 1.0] {
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let o = e.apply(Vec2::new(dx * t, dy * t));
                assert!(near(o.x, dx * t) && near(o.y, dy * t), "axis {dx},{dy} at {t}: {o:?}");
            }
        }
        let c = 0.5f64.sqrt();
        let k = e.apply(Vec2::new(c, c));
        assert!(near(k.x, 1.0) && near(k.y, 1.0));
        let k2 = e.apply(Vec2::new(-c, c));
        assert!(near(k2.x, -1.0) && near(k2.y, 1.0));
        let mut worst = 0.0f64;
        let mut a = 1;
        while a < 360 {
            for t in [0.1, 0.3, 0.5, 0.7, 0.9, 0.99] {
                let rad = (a as f64).to_radians();
                let (ca, sa) = (rad.cos() * t, rad.sin() * t);
                if ca.abs() < 1e-6 || sa.abs() < 1e-6 {
                    continue;
                }
                let o = e.apply(Vec2::new(ca, sa));
                worst = worst.max((o.y / o.x - sa / ca).abs() / (sa / ca).abs());
                assert!(sign(o.x) == sign(ca) && sign(o.y) == sign(sa));
            }
            a += 7;
        }
        assert!(worst < 1e-9, "relative slope error {worst}");
        let gain = |s: &Stick, rho: f64| {
            let c = rho / 2f64.sqrt();
            let o = ap(c, c, s);
            (o.x * o.x + o.y * o.y).sqrt() / rho
        };
        let lin = Stick { gate: Outer::Square, ..st() };
        assert!(gain(&g, 0.2) < 1.01 && near_eps(gain(&g, 0.5), 1.035, 0.003) && near_eps(gain(&g, 0.9), 1.18, 0.01));
        assert!(near_eps(gain(&g, 1.0), 2f64.sqrt(), 1e-6));
        assert!(near_eps(gain(&lin, 0.2), 2f64.sqrt(), 1e-6) && near_eps(gain(&lin, 0.5), 2f64.sqrt(), 1e-6));
        let s = Stick { gate: Outer::SquircleSquare, dead: 0.1, outer_dead: 0.05, ..st() };
        let o = ap(1.0, 1.0, &s);
        assert!(near_eps(o.x, 1.0, 1e-6) && near_eps(o.y, 1.0, 1e-6));
        assert_eq!(ap(0.05, 0.05, &s), ZERO);
        let ax = ap(0.95, 0.0, &s);
        assert!(near_eps(ax.x, 1.0, 1e-6) && ax.y == 0.0);
        let legacy = Stick { gate: Outer::EllipticalSquare, ..st() };
        assert_eq!(ap(0.6, 0.3, &legacy), ap(0.6, 0.3, &g));
        for i in -20..=20 {
            for j in -20..=20 {
                let q = squircle::disc_to_square(i as f64 / 20.0, j as f64 / 20.0);
                assert!(q.x.is_finite() && q.y.is_finite() && q.x.abs() <= 1.0 && q.y.abs() <= 1.0);
            }
        }
    }

    #[test]
    fn anti_dead_zone_holds_with_every_inner_shape_and_a_custom_curve() {
        let damos = presets().into_iter().find(|p| p.id == "damos").unwrap().profile.left;
        for shape in [Inner::Radial, Inner::Square, Inner::Axial] {
            for ang in [0.0f64, 0.4, 0.785] {
                let s = Stick { dead: 0.07, anti: 0.10, bits: 0, shape, ..damos.clone() };
                let o = ap(0.075 * ang.cos() * 1.5, 0.075 * ang.sin() * 1.5, &s);
                let mag = (o.x * o.x + o.y * o.y).sqrt();
                assert!(mag == 0.0 || mag >= 0.1 - 1e-9, "{shape:?} {ang}: {mag}");
            }
        }
    }

    #[test]
    fn wire_encoding() {
        assert_eq!(wire_axis(2.0), 32767);
        assert_eq!(wire_axis(-2.0), -32768);
        assert_eq!(wire_trigger(2.0), 255);
        assert_eq!(wire_trigger(-1.0), 0);
        assert_eq!(wire_axis(0.5), wire_axis(0.5 + 1e-7));
        // an untouched stick goes through bit for bit
        let e = StickEngine::new(&st());
        for n in [-32768i16, -32767, -12345, -1, 0, 1, 255, 12345, 32766, 32767] {
            let o = e.apply(Vec2::new(norm_axis(n), norm_axis(n)));
            assert_eq!(wire_axis(o.x), n);
        }
        for t in 0..=255u8 {
            assert_eq!(wire_trigger(t as f64 / 255.0), t);
        }
    }

    /// Hand-computed values for the "Mechanical and Precise" preset: 8-bit left stick, 6 % cross dead zone,
    /// 6 % anti dead zone, 1 % outer dead zone, square gate, sine curve 0.25.
    #[test]
    fn mecaprecis_reference_values() {
        let p = presets().into_iter().find(|p| p.id == "mecaprecis").unwrap().profile;
        let e = StickEngine::new(&p.left);
        // inside the cross: dead on that axis
        assert_eq!(e.apply(Vec2::new(0.05, 0.0)), ZERO);
        assert_eq!(e.apply(Vec2::new(0.05, 0.5)).x, 0.0);
        // full deflection (and the last 1 %) reaches the end of the axis
        assert_eq!(e.apply(Vec2::new(1.0, 0.0)), Vec2::new(1.0, 0.0));
        assert_eq!(e.apply(Vec2::new(-0.995, 0.0)), Vec2::new(-1.0, 0.0));
        // diagonal on the rim reaches the corner of the square
        let h = 0.5f64.sqrt();
        assert_eq!(e.apply(Vec2::new(h, h)), Vec2::new(1.0, 1.0));
        // half deflection on one axis, step by step
        let lin: f64 = (0.5 - 0.06) / (1.0 - 0.01 - 0.06);
        let tau = 2.0 * std::f64::consts::PI;
        let curved = lin - 0.25 * (tau * lin).sin() / tau;
        let anti = 0.06 + 0.94 * curved;
        let expect = (anti * 127.0).round() / 127.0;
        let o = e.apply(Vec2::new(0.5, 0.0));
        assert!(near(o.x, expect) && o.y == 0.0, "{o:?} vs {expect}");
        // every output is on the 8-bit grid
        for i in 0..=1000 {
            let v = e.apply(Vec2::new(i as f64 / 1000.0, 0.0)).x;
            assert!(near(v * 127.0, (v * 127.0).round()), "not on the grid: {v}");
        }
        // just outside the dead zone the output starts at the anti dead zone value (on the 8-bit grid)
        let first = e.apply(Vec2::new(0.0601, 0.0)).x;
        assert!(first >= 0.06 - 1.0 / 127.0 && first <= 0.06 + 1.0 / 127.0, "{first}");
        // the right stick is untouched, the triggers use a 0.9 power curve
        assert!(StickEngine::new(&p.right).is_identity());
        let t = TriggerEngine::new(&p.left_trigger);
        assert!(near(t.apply(0.5), 0.5f64.powf(0.9)) && t.apply(0.0) == 0.0 && near(t.apply(1.0), 1.0));
    }
}
