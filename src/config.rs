//! `mecapad.toml`: which profile to apply and how. Created with comments on first run, next to the program
//! (or in `%APPDATA%\MecaPad` when that folder is read-only). Choices made from the tray menu are written back
//! by replacing only the line concerned, so comments and custom profiles are kept.

use crate::profile::{presets, Profile, OUTPUT_RATES, READ_RATES};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "mecapad.toml";

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Built-in preset id or the name of a profile defined under [profiles.<name>].
    pub profile: String,
    /// 0 = automatic (send when the state changes), or a fixed rate in Hz.
    pub output_hz: u32,
    /// How often the real pad is read, in Hz.
    pub read_hz: u32,
    /// Apply the profile as soon as the program starts.
    pub activate_on_start: bool,
    /// Forward the game's vibration to the real pad.
    pub rumble: bool,
    /// "auto", "fr" or "en".
    pub language: String,
    /// XInput slot of the real pad: -1 = automatic, or 0..3.
    pub source_slot: i32,
    /// Part of each wait that is spun instead of slept, in microseconds (0 = lowest CPU use).
    pub spin_us: u32,
    pub hidhide: HidHideConfig,
    pub profiles: BTreeMap<String, Profile>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct HidHideConfig {
    /// Hide the real pad from games while the profile is active.
    pub enabled: bool,
    /// Extra device instance paths to hide with it.
    pub extra_devices: Vec<String>,
}

impl Default for HidHideConfig {
    fn default() -> Self {
        HidHideConfig { enabled: true, extra_devices: Vec::new() }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            profile: "mecaprecis".into(),
            output_hz: 250,
            read_hz: 1000,
            activate_on_start: true,
            rumble: true,
            language: "auto".into(),
            source_slot: -1,
            spin_us: 0,
            hidhide: HidHideConfig::default(),
            profiles: BTreeMap::new(),
        }
    }
}

pub const DEFAULT_TEXT: &str = r##"# MecaPad - configuration
# FR : enregistre ce fichier puis clique "Recharger la configuration" dans le menu de l'icône (ou relance MecaPad).
# EN : save this file, then pick "Reload configuration" in the tray menu (or restart MecaPad).

# Profil appliqué / Profile applied:
#   "mecaprecis" = Mécanique et Précis : stick gauche 8 bits, zone morte en croix 6 %, anti-zone morte 6 %,
#                  zone externe 1 %, courbe sinus 0,25, gâchettes 0,9   (préréglage ProInput / ProInput preset)
#   "freestyle", "damos", "bits8", "native", ou un profil défini plus bas / or a profile defined below.
profile = "mecaprecis"

# Fréquence d'envoi de la manette virtuelle, en Hz / Output rate of the virtual pad, in Hz:
#   250 = le réglage "250 Hz" / the "250 Hz" setting.   0 = automatique : envoi immédiat à chaque changement
#   (latence la plus faible) / automatic: sent at once on every change (lowest latency).
#   Valeurs / values: 0, 125, 250, 500, 1000
output_hz = 250

# Fréquence de lecture de la vraie manette en mode automatique : 125, 250, 500, 1000
# How often the real pad is read in automatic mode (at a fixed output rate it is read when each report goes out).
read_hz = 1000

# Activer le profil dès le lancement / Apply the profile as soon as MecaPad starts.
activate_on_start = true

# Transmettre les vibrations du jeu à la vraie manette / Forward the game's vibration to the real pad.
rumble = true

# Langue / language: "auto", "fr", "en"
language = "auto"

# Emplacement XInput de la vraie manette : -1 = automatique / XInput slot of the real pad: -1 = automatic, or 0..3
source_slot = -1

# Attente active en fin de période, en microsecondes (0 = CPU minimal ; 100 à 250 = cadence plus régulière).
# Busy-wait at the end of each period, in microseconds (0 = lowest CPU; 100 to 250 = steadier pacing).
spin_us = 0

[hidhide]
# Masquer la vraie manette aux jeux pendant que le profil est actif (indispensable, sinon le jeu voit deux manettes).
# Hide the real pad from games while the profile is active (needed, or the game sees two pads).
# MecaPad n'ajoute que ses propres entrées à HidHide et les retire en quittant ; le reste de ta configuration
# (joysticks, Joystick Gremlin, vJoy...) n'est jamais modifié.
# MecaPad only adds its own entries to HidHide and removes them when it stops; the rest of your setup is never touched.
enabled = true
# Chemins d'instance supplémentaires à masquer / extra device instance paths to hide, e.g. ["HID\\VID_045E&PID_02FF&IG_00\\..."]
extra_devices = []

# ---------------------------------------------------------------------------------------------------------------
# Profils personnalisés / Custom profiles.  Utilisation / use:  profile = "perso"
# Toutes les clés sont optionnelles (valeurs par défaut = aucune modification) / every key is optional.
#
# [profiles.perso.left]            # stick gauche / left stick   (.right = stick droit / right stick)
# bits = 8                         # résolution : 0 = native, 6 à 16 / resolution: 0 = native, 6 to 16
# shape = "cross"                  # zone morte / dead zone: "radial", "square", "cross"
# gate = "square"                  # course / travel: "native", "circle", "square", "squircle"
# dead = 0.06                      # zone morte intérieure / inner dead zone (0.06 = 6 %)
# anti = 0.06                      # anti-zone morte / anti dead zone
# outer_dead = 0.01                # zone morte extérieure / outer dead zone
# curve_type = "sine"              # "power", "sine", "custom"
# sine_amount = 0.25               # force du sinus / sine strength, -1..1
# curve = 1.0                      # exposant de la courbe "power" / exponent of the "power" curve, 0.4..3
# curve_points = [[0.175, 0.13], [0.365, 0.3], [0.54, 0.495], [0.69, 0.67], [0.84, 0.835]]   # "custom"
# curve_smooth = 1.0               # lissage de la courbe "custom" / smoothing of the "custom" curve, 0..1
# gain_x = 1.0
# gain_y = 1.0
#
# [profiles.perso.left_trigger]    # gâchette gauche / left trigger   (.right_trigger = droite / right)
# dead = 0.0                       # début de course ignoré / ignored start of the travel
# max = 1.0                        # course donnant 100 % / travel that gives 100 %
# curve = 0.9
"##;

#[derive(Debug)]
pub enum ConfigError {
    Io(String),
    Parse(String),
    Invalid(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(e) | ConfigError::Parse(e) | ConfigError::Invalid(e) => f.write_str(e),
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, ConfigError> {
        let cfg: Config = toml::from_str(text).map_err(|e| ConfigError::Parse(e.to_string()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if !OUTPUT_RATES.contains(&self.output_hz) {
            return Err(ConfigError::Invalid(format!("output_hz = {} (allowed: {:?})", self.output_hz, OUTPUT_RATES)));
        }
        if !READ_RATES.contains(&self.read_hz) {
            return Err(ConfigError::Invalid(format!("read_hz = {} (allowed: {:?})", self.read_hz, READ_RATES)));
        }
        if !(-1..=3).contains(&self.source_slot) {
            return Err(ConfigError::Invalid(format!("source_slot = {} (allowed: -1..3)", self.source_slot)));
        }
        if self.spin_us > 2000 {
            return Err(ConfigError::Invalid(format!("spin_us = {} (allowed: 0..2000)", self.spin_us)));
        }
        for (name, p) in &self.profiles {
            if !p.valid() {
                return Err(ConfigError::Invalid(format!("profile \"{name}\": a value is out of range")));
            }
        }
        if self.resolve(&self.profile).is_none() {
            return Err(ConfigError::Invalid(format!("unknown profile \"{}\"", self.profile)));
        }
        Ok(())
    }

    /// The settings of a profile by id: a custom profile wins over a built-in preset of the same name.
    pub fn resolve(&self, id: &str) -> Option<Profile> {
        if let Some(p) = self.profiles.get(id) {
            return Some(p.clone());
        }
        presets().into_iter().find(|p| p.id.eq_ignore_ascii_case(id)).map(|p| p.profile)
    }

    /// (id, display name) of every profile that can be picked: presets first, then custom ones.
    pub fn profile_choices(&self, french: bool) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = presets()
            .into_iter()
            .filter(|p| !self.profiles.contains_key(p.id))
            .map(|p| (p.id.to_string(), (if french { p.name_fr } else { p.name_en }).to_string()))
            .collect();
        out.extend(self.profiles.keys().map(|k| (k.clone(), k.clone())));
        out
    }
}

/// Where the configuration file lives: next to the program when it is there or can be created there,
/// otherwise `%APPDATA%\MecaPad`. Created with its comments when missing.
pub fn locate() -> PathBuf {
    let beside = crate::win::exe_path().parent().map(|d| d.join(FILE_NAME)).unwrap_or_else(|| PathBuf::from(FILE_NAME));
    if beside.exists() {
        return beside;
    }
    let dir = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(crate::win::data_dir).join("MecaPad");
    let roaming = dir.join(FILE_NAME);
    if roaming.exists() {
        return roaming;
    }
    if std::fs::write(&beside, DEFAULT_TEXT).is_ok() {
        return beside;
    }
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(&roaming, DEFAULT_TEXT);
    roaming
}

pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|e| ConfigError::Io(format!("{}: {e}", path.display())))?;
    Config::parse(text.trim_start_matches('\u{feff}'))
}

/// Replaces (or adds) one top-level `key = value` line, leaving every other line as it is.
pub fn set_top_level(text: &str, key: &str, value: &str) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    let (mut done, mut in_table) = (false, false);
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with('[') {
            if !done {
                // the key was missing: add it before the first table
                while out.last().is_some_and(|l| l.trim().is_empty()) {
                    out.pop();
                }
                out.push(format!("{key} = {value}"));
                out.push(String::new());
                done = true;
            }
            in_table = true;
        }
        if !in_table && !done {
            if let Some(rest) = t.strip_prefix(key) {
                if rest.trim_start().starts_with('=') {
                    out.push(format!("{key} = {value}"));
                    done = true;
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    if !done {
        out.push(format!("{key} = {value}"));
    }
    let mut s = out.join(newline);
    s.push_str(newline);
    s
}

/// Writes one top-level setting back to the file. Returns an error text when the file could not be updated.
pub fn persist(path: &Path, key: &str, value: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| DEFAULT_TEXT.to_string());
    let updated = set_top_level(&text, key, value);
    // never write something that no longer parses
    toml::from_str::<Config>(updated.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    crate::win::write_atomic(path, &updated).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Inner, Outer};

    #[test]
    fn default_text_parses_to_the_defaults() {
        let cfg = Config::parse(DEFAULT_TEXT).unwrap();
        assert_eq!(cfg, Config::default());
        assert_eq!(cfg.profile, "mecaprecis");
        assert_eq!(cfg.output_hz, 250);
        assert!(cfg.hidhide.enabled && cfg.activate_on_start);
    }

    #[test]
    fn empty_file_is_the_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn custom_profile_and_validation() {
        let text = "profile = \"perso\"\noutput_hz = 0\n[profiles.perso.left]\nbits = 8\nshape = \"cross\"\ngate = \"square\"\ndead = 0.08\n[profiles.perso.left_trigger]\ncurve = 0.8\n";
        let cfg = Config::parse(text).unwrap();
        let p = cfg.resolve("perso").unwrap();
        assert!(p.left.bits == 8 && p.left.shape == Inner::Axial && p.left.gate == Outer::Square && p.left_trigger.curve == 0.8);
        assert!(cfg.profile_choices(true).iter().any(|(id, _)| id == "perso"));
        assert!(Config::parse("profile = \"nope\"").is_err());
        assert!(Config::parse("output_hz = 300").is_err());
        assert!(Config::parse("read_hz = 100").is_err());
        assert!(Config::parse("[profiles.x.left]\ndead = 2.0").is_err());
        assert!(Config::parse("[profiles.x.left]\ndeadzone = 0.1").is_err());
        assert!(Config::parse("profile = ").is_err());
    }

    #[test]
    fn set_top_level_replaces_only_that_line() {
        let t = set_top_level(DEFAULT_TEXT, "output_hz", "0");
        let cfg = Config::parse(&t).unwrap();
        assert_eq!(cfg.output_hz, 0);
        assert_eq!(cfg.profile, "mecaprecis");
        assert_eq!(t.lines().count(), DEFAULT_TEXT.lines().count());
        assert!(t.contains("# Profils personnalisés"));
        let t = set_top_level(&t, "profile", "\"freestyle\"");
        assert_eq!(Config::parse(&t).unwrap().profile, "freestyle");
        // a key inside a table is not a top-level key
        let t2 = set_top_level("[hidhide]\nenabled = true\n", "enabled", "false");
        assert!(t2.starts_with("enabled = false") && t2.contains("[hidhide]\nenabled = true"));
        // missing key, no table
        assert_eq!(set_top_level("# hi\n", "rumble", "false"), "# hi\nrumble = false\n");
        // "profile" must not match "profiles"
        let t3 = set_top_level("profiles_dir = 1\nprofile = \"a\"\n", "profile", "\"b\"");
        assert_eq!(t3, "profiles_dir = 1\nprofile = \"b\"\n");
    }
}
