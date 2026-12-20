//! French and English texts of the tray icon, its menu and its notifications.

use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    /// "fr" / "en", or the language of Windows for anything else ("auto").
    pub fn from_setting(s: &str) -> Lang {
        match s.trim().to_ascii_lowercase().as_str() {
            "fr" => Lang::Fr,
            "en" => Lang::En,
            _ => {
                const LANG_FRENCH: u16 = 0x0c;
                if unsafe { GetUserDefaultUILanguage() } & 0x3ff == LANG_FRENCH {
                    Lang::Fr
                } else {
                    Lang::En
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msg {
    // tooltip / status
    StatusIdle,
    StatusStarting,
    StatusActive,
    StatusWaitingPad,
    StatusError,
    HiddenYes,
    HiddenNo,
    OutputAuto,
    // menu
    MenuActivate,
    MenuDeactivate,
    MenuProfile,
    MenuOutput,
    MenuOutputAuto,
    MenuAutostart,
    MenuActivateOnStart,
    MenuTools,
    MenuCheck,
    MenuDiagnostic,
    MenuOpenConfig,
    MenuReloadConfig,
    MenuOpenLog,
    MenuRestore,
    MenuAbout,
    MenuQuit,
    // notifications
    NoteActive,
    NoteStopped,
    NoteWaitingPad,
    NotePadBack,
    NoteNoVigem,
    NoteVigemError,
    NoteNoVirtualSlot,
    NoteNoHidHide,
    NoteHidHideBusy,
    NoteHidHideError,
    NoteHidHideInverse,
    NoteNoPadNodes,
    NoteConfigError,
    NoteConfigReloaded,
    NoteRestored,
    NoteNothingToRestore,
    NoteRestoreFailed,
    NoteRecovered,
    NoteAlreadyRunning,
    NoteSessionFailed,
    NoteNoXInput,
    NoteSaveFailed,
    AskOpenDownload,
    Welcome,
    AboutText,
}

pub fn text(lang: Lang, m: Msg) -> &'static str {
    use Msg::*;
    let (fr, en) = match m {
        StatusIdle => ("Inactif (manette d'origine, rien n'est modifié)", "Off (original pad, nothing is changed)"),
        StatusStarting => ("Démarrage…", "Starting…"),
        StatusActive => ("Actif", "Active"),
        StatusWaitingPad => ("En attente d'une manette…", "Waiting for a pad…"),
        StatusError => ("Erreur", "Error"),
        HiddenYes => ("vraie manette masquée", "real pad hidden"),
        HiddenNo => ("vraie manette NON masquée", "real pad NOT hidden"),
        OutputAuto => ("auto", "auto"),
        MenuActivate => ("Activer le profil", "Turn the profile on"),
        MenuDeactivate => ("Désactiver le profil", "Turn the profile off"),
        MenuProfile => ("Profil", "Profile"),
        MenuOutput => ("Fréquence de sortie", "Output rate"),
        MenuOutputAuto => ("Automatique (à chaque changement)", "Automatic (on every change)"),
        MenuAutostart => ("Lancer au démarrage de Windows", "Start with Windows"),
        MenuActivateOnStart => ("Activer le profil au lancement", "Turn the profile on at launch"),
        MenuTools => ("Outils", "Tools"),
        MenuCheck => ("Voir ce que voient les jeux (joy.cpl)", "See what games see (joy.cpl)"),
        MenuDiagnostic => ("Rapport de diagnostic", "Diagnostic report"),
        MenuOpenConfig => ("Ouvrir la configuration", "Open the configuration"),
        MenuReloadConfig => ("Recharger la configuration", "Reload configuration"),
        MenuOpenLog => ("Ouvrir le journal", "Open the log"),
        MenuRestore => ("Restaurer HidHide maintenant", "Restore HidHide now"),
        MenuAbout => ("À propos", "About"),
        MenuQuit => ("Quitter (tout est remis comme avant)", "Quit (everything is put back)"),
        NoteActive => ("Profil actif : {}. Lance le jeu maintenant.", "Profile on: {}. Start the game now."),
        NoteStopped => ("Profil désactivé : la manette d'origine est de retour.", "Profile off: the original pad is back."),
        NoteWaitingPad => ("Aucune manette XInput détectée. Branche ta manette, MecaPad la prendra automatiquement.", "No XInput pad found. Plug your pad in, MecaPad will pick it up."),
        NotePadBack => ("Manette retrouvée.", "Pad found again."),
        NoteNoVigem => (
            "ViGEmBus n'est pas installé : c'est le pilote qui crée la manette virtuelle, sans lui le profil ne peut pas être appliqué. Installe ViGEmBus (ViGEmBus_1.22.0_x64_x86_arm64.exe), puis clique « Activer le profil ».",
            "ViGEmBus is not installed: it is the driver that creates the virtual pad, without it the profile cannot be applied. Install ViGEmBus (ViGEmBus_1.22.0_x64_x86_arm64.exe), then pick \"Turn the profile on\".",
        ),
        NoteVigemError => ("La manette virtuelle n'a pas pu être créée : {}", "The virtual pad could not be created: {}"),
        NoteNoVirtualSlot => (
            "La manette virtuelle n'est pas apparue dans XInput (4 manettes déjà branchées ?). Profil non appliqué.",
            "The virtual pad did not show up in XInput (4 pads already connected?). Profile not applied.",
        ),
        NoteNoHidHide => (
            "HidHide n'est pas installé : le profil tourne, mais la vraie manette reste visible et le jeu verra deux manettes (et utilisera peut-être la mauvaise). Installe HidHide, redémarre le PC, puis réactive le profil.",
            "HidHide is not installed: the profile runs, but the real pad stays visible and the game will see two pads (and may use the wrong one). Install HidHide, restart the PC, then turn the profile on again.",
        ),
        NoteHidHideBusy => (
            "HidHide est utilisé par un autre programme (ferme « HidHide Configuration Client »), puis réactive. La vraie manette n'est pas masquée.",
            "HidHide is in use by another program (close \"HidHide Configuration Client\"), then turn the profile on again. The real pad is not hidden.",
        ),
        NoteHidHideError => ("HidHide a refusé la modification : {}. La vraie manette n'est pas masquée.", "HidHide refused the change: {}. The real pad is not hidden."),
        NoteHidHideInverse => (
            "HidHide est en mode inversé : la manette n'est masquée que pour les applications de sa liste. Ajoute ton jeu à cette liste.",
            "HidHide runs in inverse mode: the pad is only hidden from the applications on its list. Add your game to that list.",
        ),
        NoteNoPadNodes => (
            "La manette n'a pas été trouvée dans le gestionnaire de périphériques : elle n'est pas masquée (voir le rapport de diagnostic).",
            "The pad was not found in the device tree: it is not hidden (see the diagnostic report).",
        ),
        NoteConfigError => ("mecapad.toml contient une erreur, réglages par défaut utilisés : {}", "mecapad.toml has an error, default settings used: {}"),
        NoteConfigReloaded => ("Configuration rechargée.", "Configuration reloaded."),
        NoteRestored => ("HidHide remis comme avant.", "HidHide put back as it was."),
        NoteNothingToRestore => ("Rien à restaurer : MecaPad n'a aucune entrée dans HidHide.", "Nothing to restore: MecaPad has no entry in HidHide."),
        NoteRestoreFailed => ("HidHide n'a pas pu être restauré : {}. Réessaie depuis le menu Outils.", "HidHide could not be restored: {}. Try again from the Tools menu."),
        NoteRecovered => ("La session précédente s'était arrêtée brutalement : HidHide a été remis comme avant.", "The previous session ended abruptly: HidHide was put back as it was."),
        NoteAlreadyRunning => ("MecaPad est déjà lancé (icône près de l'horloge).", "MecaPad is already running (icon next to the clock)."),
        NoteSessionFailed => ("Le profil s'est arrêté : {}", "The profile stopped: {}"),
        NoteNoXInput => ("XInput est introuvable sur ce système.", "XInput is missing on this system."),
        NoteSaveFailed => ("Le réglage n'a pas pu être enregistré dans mecapad.toml : {}", "The setting could not be saved to mecapad.toml: {}"),
        AskOpenDownload => ("Ouvrir la page de téléchargement officielle ?", "Open the official download page?"),
        Welcome => (
            "MecaPad est lancé : son icône est dans la zone de notification, près de l'horloge (parfois derrière la flèche ^).\n\n   Vert : profil actif, la vraie manette est masquée et remplacée par une manette virtuelle.\n   Gris : inactif, rien n'est modifié sur le PC.\n   Orange ou rouge : il manque quelque chose (la première ligne du menu dit quoi).\n\nUn clic sur l'icône ouvre le menu : profil, fréquence de sortie, désactiver, quitter.\nLance MecaPad avant le jeu. Si le jeu voit deux manettes, débranche puis rebranche la manette une fois.",
            "MecaPad is running: its icon is in the notification area, next to the clock (sometimes behind the ^ arrow).\n\n   Green: profile on, the real pad is hidden and replaced by a virtual one.\n   Gray: off, nothing is changed on the PC.\n   Orange or red: something is missing (the first line of the menu says what).\n\nA click on the icon opens the menu: profile, output rate, turn off, quit.\nStart MecaPad before the game. If the game sees two pads, unplug the pad and plug it back in once.",
        ),
        AboutText => (
            "MecaPad {}\n\nApplique un profil de stick (préréglages de ProInput, dont « Mécanique et Précis ») à travers une manette Xbox 360 virtuelle, et masque la vraie manette pendant ce temps.\n\nNécessite ViGEmBus (manette virtuelle) et HidHide (masquage) :\n  github.com/nefarius/ViGEmBus/releases\n  github.com/nefarius/HidHide/releases\n\nMoteur de traitement porté de ProInput (Damosgore), licence GPL-3.0.\nAucune macro, aucune automatisation : seul ce que tu fais au stick est transformé.\nNon approuvé par Epic/Psyonix : vérifie le règlement de tes compétitions.",
            "MecaPad {}\n\nApplies a stick profile (ProInput's presets, including \"Mechanical and Precise\") through a virtual Xbox 360 pad, and hides the real pad meanwhile.\n\nNeeds ViGEmBus (virtual pad) and HidHide (hiding):\n  github.com/nefarius/ViGEmBus/releases\n  github.com/nefarius/HidHide/releases\n\nProcessing engine ported from ProInput (Damosgore), GPL-3.0.\nNo macro, no automation: only what you do with the stick is transformed.\nNot endorsed by Epic/Psyonix: check the rules of your competitions.",
        ),
    };
    match lang {
        Lang::Fr => fr,
        Lang::En => en,
    }
}

/// The text with its `{}` replaced by `arg`.
pub fn fmt(lang: Lang, m: Msg, arg: &str) -> String {
    text(lang, m).replacen("{}", arg, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_setting() {
        assert_eq!(Lang::from_setting("fr"), Lang::Fr);
        assert_eq!(Lang::from_setting(" EN "), Lang::En);
        let _ = Lang::from_setting("auto");
        assert_eq!(fmt(Lang::En, Msg::NoteActive, "X"), "Profile on: X. Start the game now.");
        assert!(text(Lang::Fr, Msg::MenuQuit).starts_with("Quitter"));
    }
}
