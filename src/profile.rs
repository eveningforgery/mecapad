//! Profile model: what is done to each stick and trigger. Same fields, defaults, limits and built-in presets as
//! ProInput (https://github.com/Damosgore/ProInput_Beta, `Model.cs` / `Profiles.cs`, GPL-3.0), in TOML-friendly form.

use serde::{Deserialize, Serialize};

/// Shape of the inner dead zone.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Inner {
    /// Circular.
    #[default]
    #[serde(alias = "circle", alias = "circular")]
    Radial,
    Square,
    /// Cross: each axis has its own dead band.
    #[serde(alias = "cross")]
    Axial,
}

/// Shape of the travel (outer gate).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Outer {
    #[default]
    Native,
    Circle,
    Square,
    /// Progressive circle-to-square that keeps every angle.
    #[serde(rename = "squircle", alias = "squirclesquare")]
    SquircleSquare,
    /// ProInput 0.9.2 name, same mapping as `squircle`.
    #[serde(rename = "ellipticalsquare")]
    EllipticalSquare,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum CurveKind {
    #[default]
    Power,
    Sine,
    Custom,
}

/// Calibration of one axis: minimum, centre and maximum as read from the device (-1..1).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct AxisCal {
    pub min: f64,
    pub center: f64,
    pub max: f64,
}

impl Default for AxisCal {
    fn default() -> Self {
        AxisCal { min: -1.0, center: 0.0, max: 1.0 }
    }
}

impl AxisCal {
    pub fn valid(&self) -> bool {
        self.min.is_finite()
            && self.center.is_finite()
            && self.max.is_finite()
            && self.min >= -1.0
            && self.max <= 1.0
            && self.center - self.min > 0.05
            && self.max - self.center > 0.05
    }
}

/// The five movable points [x, y] of a custom response curve. (0,0) and (1,1) are fixed ends.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(transparent)]
pub struct CurvePoints(pub [[f64; 2]; 5]);

impl Default for CurvePoints {
    fn default() -> Self {
        let s = 1.0 / 6.0;
        CurvePoints([[s, s], [2.0 * s, 2.0 * s], [3.0 * s, 3.0 * s], [4.0 * s, 4.0 * s], [5.0 * s, 5.0 * s]])
    }
}

impl CurvePoints {
    pub const MIN_GAP: f64 = 0.01;
    pub fn valid(&self) -> bool {
        let mut prev = 0.0;
        for p in self.0 {
            let (x, y) = (p[0], p[1]);
            if !x.is_finite() || !y.is_finite() || !(0.0..=1.0).contains(&y) {
                return false;
            }
            if x < prev + Self::MIN_GAP - 1e-9 || x > 1.0 - Self::MIN_GAP + 1e-9 {
                return false;
            }
            prev = x;
        }
        true
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Stick {
    /// Pass the stick through untouched.
    pub bypass: bool,
    /// Inner dead zone shape: "radial", "square" or "cross".
    pub shape: Inner,
    /// Travel shape: "native", "circle", "square" or "squircle".
    pub gate: Outer,
    /// Inner dead zone (0.06 = 6 %).
    pub dead: f64,
    /// Anti dead zone: the smallest output once outside the dead zone.
    pub anti: f64,
    /// Outer dead zone: the last part of the travel that already gives 100 %.
    pub outer_dead: f64,
    pub gain_x: f64,
    pub gain_y: f64,
    /// Resolution: 0 = native, otherwise 6..16 bits over the whole axis (8 = 256 positions).
    pub bits: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<AxisCal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<AxisCal>,
    /// Exponent of the "power" curve (1 = linear).
    pub curve: f64,
    /// "power", "sine" or "custom".
    pub curve_type: CurveKind,
    /// Strength of the "sine" curve, -1..1 (> 0: precise around the centre).
    pub sine_amount: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve_points: Option<CurvePoints>,
    /// Smoothing of the "custom" curve, 0 (straight segments) .. 1 (spline).
    pub curve_smooth: f64,
}

impl Default for Stick {
    fn default() -> Self {
        Stick {
            bypass: false,
            shape: Inner::Radial,
            gate: Outer::Native,
            dead: 0.0,
            anti: 0.0,
            outer_dead: 0.0,
            gain_x: 1.0,
            gain_y: 1.0,
            bits: 0,
            x: None,
            y: None,
            curve: 1.0,
            curve_type: CurveKind::Power,
            sine_amount: 1.0,
            curve_points: None,
            curve_smooth: 0.5,
        }
    }
}

impl Stick {
    pub fn valid(&self) -> bool {
        let f = |v: f64| v.is_finite();
        f(self.dead)
            && f(self.anti)
            && f(self.outer_dead)
            && f(self.gain_x)
            && f(self.gain_y)
            && self.dead >= 0.0
            && self.dead < 0.9
            && (0.0..=1.0).contains(&self.anti)
            && self.outer_dead >= 0.0
            && self.outer_dead < 0.9
            && self.dead + self.outer_dead < 0.95
            && (0.1..=4.0).contains(&self.gain_x)
            && (0.1..=4.0).contains(&self.gain_y)
            && (self.bits == 0 || (6..=16).contains(&self.bits))
            && f(self.curve)
            && (0.4..=3.0).contains(&self.curve)
            && f(self.sine_amount)
            && (-1.0..=1.0).contains(&self.sine_amount)
            && f(self.curve_smooth)
            && (0.0..=1.0).contains(&self.curve_smooth)
            && self.curve_points.is_none_or(|p| p.valid())
            && self.x.is_none_or(|c| c.valid())
            && self.y.is_none_or(|c| c.valid())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Trigger {
    /// Start of the travel that still gives 0.
    pub dead: f64,
    /// Part of the travel that already gives 100 % (0.95 = full at 95 %).
    pub max: f64,
    pub curve: f64,
    pub curve_type: CurveKind,
    pub sine_amount: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve_points: Option<CurvePoints>,
    pub curve_smooth: f64,
}

impl Default for Trigger {
    fn default() -> Self {
        Trigger { dead: 0.0, max: 1.0, curve: 1.0, curve_type: CurveKind::Power, sine_amount: 1.0, curve_points: None, curve_smooth: 0.5 }
    }
}

impl Trigger {
    pub fn valid(&self) -> bool {
        self.dead.is_finite()
            && self.max.is_finite()
            && self.curve.is_finite()
            && self.dead >= 0.0
            && self.dead < 0.9
            && self.max > self.dead + 0.05
            && self.max <= 1.0
            && (0.4..=3.0).contains(&self.curve)
            && self.sine_amount.is_finite()
            && (-1.0..=1.0).contains(&self.sine_amount)
            && self.curve_smooth.is_finite()
            && (0.0..=1.0).contains(&self.curve_smooth)
            && self.curve_points.is_none_or(|p| p.valid())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub left: Stick,
    pub right: Stick,
    pub left_trigger: Trigger,
    pub right_trigger: Trigger,
}

impl Profile {
    pub fn valid(&self) -> bool {
        self.left.valid() && self.right.valid() && self.left_trigger.valid() && self.right_trigger.valid()
    }

    /// One line describing the left stick, for the menu and the log.
    pub fn summary(&self) -> String {
        let l = &self.left;
        if l.bypass || *l == Stick::default() {
            return "native".into();
        }
        let shape = match l.shape {
            Inner::Radial => "radial",
            Inner::Square => "square",
            Inner::Axial => "cross",
        };
        let bits = if l.bits == 0 { "native res".to_string() } else { format!("{}-bit", l.bits) };
        format!(
            "{bits}, {shape} dead zone {:.0} %, anti {:.0} %, outer {:.0} %",
            l.dead * 100.0,
            l.anti * 100.0,
            l.outer_dead * 100.0
        )
    }
}

pub struct Preset {
    pub id: &'static str,
    pub name_fr: &'static str,
    pub name_en: &'static str,
    pub profile: Profile,
}

/// Output / read rates accepted (Hz). Output 0 = automatic (a report is sent whenever the state changes).
/// Nothing above 1000 Hz: XInput pads do not report faster, and a timer cannot keep a steadier pace without
/// keeping a processor core busy.
pub const OUTPUT_RATES: [u32; 5] = [0, 125, 250, 500, 1000];
pub const READ_RATES: [u32; 4] = [125, 250, 500, 1000];

/// How fast the loop runs for a chosen read rate (automatic output): twice the rate, so a report of the pad is
/// never picked up a whole period late.
pub fn loop_hz(read_hz: u32) -> u32 {
    read_hz.clamp(1, 1000) * 2
}

/// The built-in presets of ProInput 0.12.5, same ids and values.
pub fn presets() -> Vec<Preset> {
    let trig = |max: f64, curve: f64| Trigger { dead: 0.0, max, curve, ..Trigger::default() };
    let mecaprecis = Profile {
        left: Stick {
            shape: Inner::Axial,
            gate: Outer::Square,
            dead: 0.06,
            anti: 0.06,
            outer_dead: 0.01,
            bits: 8,
            curve_type: CurveKind::Sine,
            sine_amount: 0.25,
            curve_smooth: 1.0,
            ..Stick::default()
        },
        right: Stick::default(),
        left_trigger: trig(1.0, 0.9),
        right_trigger: trig(1.0, 0.9),
    };
    let freestyle = Profile {
        left: Stick {
            shape: Inner::Axial,
            gate: Outer::Square,
            dead: 0.1,
            anti: 0.1,
            outer_dead: 0.05,
            bits: 8,
            curve_type: CurveKind::Sine,
            sine_amount: 0.0,
            curve_smooth: 1.0,
            ..Stick::default()
        },
        right: Stick::default(),
        left_trigger: trig(0.95, 0.7),
        right_trigger: trig(0.95, 0.7),
    };
    let damos = Profile {
        left: Stick {
            shape: Inner::Square,
            gate: Outer::Square,
            bits: 8,
            curve_type: CurveKind::Custom,
            sine_amount: 0.0,
            curve_smooth: 1.0,
            curve_points: Some(CurvePoints([[0.175, 0.13], [0.365, 0.3], [0.54, 0.495], [0.69, 0.67], [0.84, 0.835]])),
            ..Stick::default()
        },
        right: Stick::default(),
        left_trigger: trig(1.0, 0.9),
        right_trigger: trig(1.0, 0.9),
    };
    vec![
        Preset { id: "mecaprecis", name_fr: "Mécanique et Précis", name_en: "Mechanical and Precise", profile: mecaprecis },
        Preset { id: "freestyle", name_fr: "Freestyle", name_en: "Freestyle", profile: freestyle },
        Preset { id: "damos", name_fr: "Damos", name_en: "Damos", profile: damos },
        Preset {
            id: "bits8",
            name_fr: "8 bits seul (stick gauche)",
            name_en: "8-bit only (left stick)",
            profile: Profile { left: Stick { bits: 8, ..Stick::default() }, ..Profile::default() },
        },
        Preset { id: "native", name_fr: "Natif (aucune modification)", name_en: "Native (no change)", profile: Profile::default() },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_valid_and_match_proinput() {
        let all = presets();
        let ids: Vec<_> = all.iter().map(|p| p.id).collect();
        assert_eq!(ids, ["mecaprecis", "freestyle", "damos", "bits8", "native"]);
        assert!(all.iter().all(|p| p.profile.valid()));
        let m = &all[0].profile;
        assert_eq!(m.right, Stick::default());
        assert!(m.left.shape == Inner::Axial && m.left.gate == Outer::Square && m.left.bits == 8);
        assert!(m.left.dead == 0.06 && m.left.anti == 0.06 && m.left.outer_dead == 0.01);
        assert!(m.left.curve_type == CurveKind::Sine && m.left.sine_amount == 0.25 && m.left.curve_smooth == 1.0);
        assert!(m.left_trigger.curve == 0.9 && m.right_trigger.curve == 0.9 && m.left_trigger.max == 1.0);
        let f = &all[1].profile;
        assert!(f.left.dead == 0.1 && f.left.anti == 0.1 && f.left.outer_dead == 0.05 && f.left.sine_amount == 0.0);
        assert!(f.left_trigger.max == 0.95 && f.left_trigger.curve == 0.7);
        assert_eq!(all[4].profile, Profile::default());
    }

    #[test]
    fn validation_limits() {
        assert!(Stick::default().valid() && Trigger::default().valid());
        assert!(!Stick { dead: 0.9, ..Stick::default() }.valid());
        assert!(!Stick { dead: 0.5, outer_dead: 0.5, ..Stick::default() }.valid());
        assert!(!Stick { bits: 5, ..Stick::default() }.valid());
        assert!(!Stick { bits: 17, ..Stick::default() }.valid());
        assert!(!Stick { curve_smooth: 1.5, curve_type: CurveKind::Custom, ..Stick::default() }.valid());
        assert!(!Stick { gain_x: f64::NAN, ..Stick::default() }.valid());
        assert!(!Trigger { sine_amount: 2.0, curve_type: CurveKind::Sine, ..Trigger::default() }.valid());
        assert!(!Trigger { max: 0.04, ..Trigger::default() }.valid());
        assert!(CurvePoints::default().valid());
        assert!(!CurvePoints([[0.5, 0.1], [0.4, 0.2], [0.6, 0.3], [0.7, 0.4], [0.8, 0.5]]).valid());
    }

    #[test]
    fn profile_round_trips_through_toml() {
        for p in presets() {
            let text = toml::to_string(&p.profile).unwrap();
            let back: Profile = toml::from_str(&text).unwrap();
            assert_eq!(back, p.profile, "{}", p.id);
        }
        let p: Profile = toml::from_str("[left]\nshape = \"cross\"\ngate = \"squircle\"\ndead = 0.08\nbits = 8\n").unwrap();
        assert!(p.left.shape == Inner::Axial && p.left.gate == Outer::SquircleSquare && p.left.dead == 0.08 && p.valid());
        assert!(toml::from_str::<Profile>("[left]\ndeadzone = 0.08\n").is_err(), "unknown keys are refused");
    }

    #[test]
    fn loop_rate() {
        assert_eq!(loop_hz(125), 250);
        assert_eq!(loop_hz(250), 500);
        assert_eq!(loop_hz(1000), 2000);
        assert_eq!(loop_hz(8000), 2000);
    }
}
