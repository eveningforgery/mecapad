# MecaPad

Un petit utilitaire Windows qui applique à une manette Xbox le profil **« Mécanique et Précis »** de
[ProInput](https://github.com/Damosgore/ProInput_Beta) (stick gauche en 8 bits, zone morte en croix, sortie à 250 Hz),
sans toucher au reste de ta configuration HidHide / Joystick Gremlin / vJoy.

A small Windows tray utility that applies ProInput's **"Mechanical and Precise"** stick profile to an Xbox pad
(8-bit left stick, cross-shaped dead zone, 250 Hz output) without touching the rest of a HidHide / Joystick Gremlin /
vJoy setup. **[English below](#english).**

---

## Français

### Ce que ça fait

MecaPad lit ta vraie manette, transforme le signal des sticks et des gâchettes, et le renvoie au jeu à travers une
manette Xbox 360 virtuelle. Pendant ce temps, la vraie manette est masquée aux jeux pour qu'ils n'en voient qu'une.

- Une icône près de l'horloge, un clic pour activer ou désactiver. Pas de fenêtre, pas d'installation.
- Les 5 préréglages de ProInput 0.12.5, avec les mêmes valeurs et le même calcul (le moteur est porté de ProInput).
- Pas de droits administrateur, pas de redémarrage de périphérique.
- Quand tu désactives ou quittes, tout est remis exactement comme avant.

### Installation

1. **ViGEmBus 1.22.0** (le pilote de la manette virtuelle), une seule fois :
   <https://github.com/nefarius/ViGEmBus/releases/tag/v1.22.0> → `ViGEmBus_1.22.0_x64_x86_arm64.exe`
2. **HidHide** (pour masquer la vraie manette). Si tu l'utilises déjà pour Star Citizen, il n'y a rien à faire.
   Sinon : <https://github.com/nefarius/HidHide/releases>, puis redémarre le PC.
3. Dézippe MecaPad où tu veux et lance `mecapad.exe`.

S'il manque un des deux pilotes, MecaPad te le dit et propose d'ouvrir la page de téléchargement.

Le programme n'est pas signé : au premier lancement, Windows SmartScreen peut afficher « Windows a protégé votre
ordinateur ». Clique sur *Informations complémentaires*, puis *Exécuter quand même*.

### Utilisation

1. Branche la manette, lance `mecapad.exe` : l'icône passe au **vert**, le profil est actif.
2. Lance Rocket League **après** MecaPad.
3. Pour arrêter : clic sur l'icône → *Désactiver le profil*, ou *Quitter*.

| Icône | Signification |
|---|---|
| Verte | Profil actif, vraie manette masquée et remplacée par la manette virtuelle |
| Grise | Inactif : rien n'est modifié sur le PC |
| Orange | En attente d'une manette, ou profil actif mais vraie manette **non** masquée |
| Rouge | Erreur (la première ligne du menu dit laquelle) |

Windows range souvent les nouvelles icônes derrière la flèche **^** près de l'horloge : tu peux la faire glisser dans
la barre pour la garder visible.

**Si le jeu voit deux manettes** (ou continue d'utiliser la vraie) : un programme avait déjà ouvert la manette avant
que MecaPad ne la masque, souvent Steam ou le jeu lui-même. Laisse le profil actif, débranche la manette et rebranche-la
une fois. Pour l'éviter, lance MecaPad avant Steam et avant le jeu.

**Pour vérifier** : menu *Outils → Voir ce que voient les jeux*. Tu dois y voir une seule manette,
« Controller (XBOX 360 For Windows) ».

### Le profil « Mécanique et Précis »

Valeurs identiques à celles de ProInput 0.12.5 (préréglage `mecaprecis`) :

| Réglage | Valeur |
|---|---|
| Résolution du stick gauche | 8 bits (256 positions par axe) |
| Forme de la zone morte | Croix (chaque axe a la sienne) |
| Zone morte intérieure | 6 % |
| Anti-zone morte | 6 % |
| Zone morte extérieure | 1 % |
| Course | Carrée |
| Courbe de réponse | Sinus, force 0,25 |
| Stick droit | Inchangé |
| Gâchettes | Courbe 0,9 |

Les autres préréglages sont dans le menu *Profil* : Freestyle, Damos, 8 bits seul, Natif.

### À propos du 250 Hz

MecaPad envoie par défaut à 250 Hz, parce que c'est le réglage dont tout le monde parle. À savoir quand même :

- La vidéo à l'origine de la mode ([Damosgore, « Kaydop a-t-il percé le secret des mécaniques ? »](https://www.youtube.com/watch?v=j9FiOoSCKow),
  par l'auteur de ProInput) valide le **8 bits** après des tests à l'aveugle, mais conclut que le **250 Hz** n'apporte
  rien : il ajoute un retard aléatoire de 0 à 4 ms, et « ça semble vraiment juste être un handicap ».
- Une manette qui n'envoie elle-même que 125 rapports par seconde ne peut pas en donner 250 : dans ce cas, le 250 Hz
  ne fait que rééchantillonner le même signal avec un peu de retard en plus.

Pour comparer toi-même : menu *Fréquence de sortie → Automatique*. Chaque changement de la manette est alors transmis
tout de suite, avec la latence la plus faible. Le changement est immédiat, sans relancer le jeu.

Pour savoir ce que ta manette envoie vraiment, ouvre un terminal dans le dossier de MecaPad et lance ceci en faisant
tourner le stick gauche :

```powershell
.\mecapad.exe --test
```

### Sans conflit avec Star Citizen (HidHide, Joystick Gremlin, vJoy)

- MecaPad n'installe rien et ne modifie ni vJoy ni Joystick Gremlin.
- Dans HidHide, il **ajoute** seulement ses propres lignes : les nœuds de la manette Xbox dans la liste des
  périphériques masqués, et `mecapad.exe` dans la liste des applications. Il active le masquage s'il était éteint.
- Quand tu désactives le profil ou que tu quittes, il **retire** uniquement ce qu'il a ajouté. Tes joysticks, ton
  palonnier, tes applications autorisées et l'état du masquage reviennent exactement comme avant. Une ligne qui
  existait déjà avant MecaPad n'est jamais retirée.
- Ce qu'il a ajouté est noté sur le disque avant toute modification. Après un plantage ou une coupure de courant,
  relance simplement MecaPad : il remet HidHide en état au démarrage. Tu peux aussi le faire à la main avec
  *Outils → Restaurer HidHide maintenant* ou `mecapad.exe --restore`.
- HidHide n'accepte qu'un programme à la fois : ferme la fenêtre « HidHide Configuration Client » avant d'activer ou
  de désactiver le profil, sinon MecaPad te préviendra qu'il n'a pas pu masquer la manette.

Tu peux laisser MecaPad actif pendant Star Citizen (le jeu verra une manette Xbox 360 à la place de la tienne), mais le
plus simple est de le désactiver.

### Configuration

Au premier lancement, MecaPad crée `mecapad.toml` à côté du programme (ou dans `%APPDATA%\MecaPad` si le dossier est
protégé). Les choix faits dans le menu y sont enregistrés. Le fichier est commenté en français et en anglais ; tu peux
y définir tes propres profils :

```toml
profile = "perso"
output_hz = 250          # 0 = automatique, sinon 125, 250, 500, 1000

[profiles.perso.left]
bits = 8
shape = "cross"          # "radial", "square", "cross"
gate = "square"
dead = 0.08
anti = 0.06
outer_dead = 0.02
curve_type = "sine"
sine_amount = 0.25
```

Après modification : menu *Outils → Recharger la configuration*.

### Ligne de commande

| Commande | Effet |
|---|---|
| `mecapad` | Démarre dans la zone de notification |
| `mecapad --no-activate` | Démarre sans activer le profil |
| `mecapad --on` / `--off` / `--toggle` / `--quit` | Pilote l'instance déjà lancée (pratique pour un raccourci ou un Stream Deck) |
| `mecapad --test [secondes]` | Essai à blanc : mesure la manette et la cadence, sans rien modifier |
| `mecapad --diagnose [--out fichier]` | Écrit le rapport de diagnostic |
| `mecapad --restore` | Remet HidHide comme avant MecaPad |
| `mecapad --bench` | Mesure la régularité du minuteur du PC |

### En cas de souci

- **La manette n'est pas détectée** : *Outils → Rapport de diagnostic*. Le rapport liste ce que voient XInput, HidHide
  et ViGEmBus. Il signale aussi le cas où la manette est déjà masquée dans HidHide par un autre outil (un reste de
  ProInput par exemple), ce qui la rend invisible partout.
- **La manette reste invisible après un plantage** : relance MecaPad, ou `mecapad.exe --restore`.
- Le journal est dans `%LOCALAPPDATA%\MecaPad\mecapad.log` (*Outils → Ouvrir le journal*).

### Limites

- Manettes XInput uniquement (Xbox 360, Xbox One, Series, SCUF Xbox et compatibles). Pas de DualSense ni de Switch Pro.
- Le jeu voit une manette Xbox 360 : les vibrations sont transmises, pas celles des gâchettes des manettes Xbox One.
- Les palettes d'une SCUF sont câblées sur les boutons dans la manette, elles passent donc telles quelles.
- État des tests de la version 0.1.0 : le calcul des sticks est vérifié par la suite de tests portée de ProInput ; la
  lecture de la manette, la détection des périphériques et la cadence ont été vérifiées sur une vraie manette Xbox.
  Le passage par ViGEmBus et HidHide suit leur documentation et leur code source, mais n'a pas encore été essayé de
  bout en bout par l'auteur. Si quelque chose cloche, le rapport de diagnostic dit quoi.

### Fair-play

MecaPad ne touche pas au jeu : ni injection, ni lecture de mémoire, ni macro, ni automatisation. Il présente une
manette virtuelle standard, comme le font DS4Windows ou Steam Input, et ne transforme que ce que tes doigts font.
Les règlements de tournoi sur les remappeurs varient : vérifie celui de ta compétition.

---

## English

### What it does

MecaPad reads your real pad, reshapes the stick and trigger signal, and passes it to the game through a virtual
Xbox 360 pad. Meanwhile the real pad is hidden from games so they only see one.

- A tray icon, one click to turn it on or off. No window, no installer.
- The 5 presets of ProInput 0.12.5, same values and same maths (the engine is a port of ProInput's).
- No administrator rights, no device restart.
- When you turn it off or quit, everything is put back exactly as it was.

### Install

1. **ViGEmBus 1.22.0** (the virtual pad driver), once:
   <https://github.com/nefarius/ViGEmBus/releases/tag/v1.22.0> → `ViGEmBus_1.22.0_x64_x86_arm64.exe`
2. **HidHide** (hides the real pad): <https://github.com/nefarius/HidHide/releases>, then restart the PC.
3. Unzip MecaPad anywhere and run `mecapad.exe`.

If a driver is missing, MecaPad says so and offers to open its download page. The program is not signed: on first run
Windows SmartScreen may show "Windows protected your PC"; pick *More info*, then *Run anyway*.

### Use

Plug the pad in, start `mecapad.exe` (the icon turns **green**), then start the game. Click the icon for the menu:
profile, output rate, turn off, quit.

| Icon | Meaning |
|---|---|
| Green | Profile on, real pad hidden and replaced by the virtual one |
| Gray | Off: nothing is changed on the PC |
| Orange | Waiting for a pad, or profile on but the real pad is **not** hidden |
| Red | Error (the first line of the menu says which) |

**If the game sees two pads**: a program had the pad open before MecaPad hid it (often Steam or the game). Keep the
profile on, unplug the pad and plug it back in once. Starting MecaPad before Steam and the game avoids it.
*Tools → See what games see* opens the Windows controller panel: it must list a single
"Controller (XBOX 360 For Windows)".

### The "Mechanical and Precise" profile

Same values as ProInput 0.12.5 (preset `mecaprecis`): left stick at 8 bits, cross-shaped dead zone of 6 %, anti dead
zone 6 %, outer dead zone 1 %, square gate, sine response curve at 0.25, right stick untouched, triggers with a 0.9
curve. The other presets (Freestyle, Damos, 8-bit only, Native) are in the *Profile* menu.

### About 250 Hz

The default output rate is 250 Hz because that is the setting people ask for. Two things worth knowing:

- The video that started the trend (by ProInput's author, linked above) endorses **8 bits** after blind tests but
  concludes that **250 Hz** brings nothing: it adds a random 0 to 4 ms of delay.
- A pad that itself only reports 125 times a second cannot deliver 250: the setting then only resamples the same
  signal a little later.

*Output rate → Automatic* forwards every change of the pad at once, with the lowest latency, and can be switched
while the game runs. `mecapad --test` measures what your pad really sends (keep the left stick moving while it runs).

### Coexisting with a HidHide / Joystick Gremlin / vJoy setup

MecaPad never touches vJoy or Joystick Gremlin. In HidHide it only **adds** its own entries (the Xbox pad's nodes to
the hidden devices, `mecapad.exe` to the applications, the cloak switch on if it was off) and **removes exactly those**
when the profile is turned off. Entries that existed before are never removed. What it added is written to disk before
any change, so a crash is undone at the next start (or with `mecapad --restore`). HidHide accepts one client at a time:
close "HidHide Configuration Client" before turning the profile on or off.

### Configuration and command line

`mecapad.toml` is created next to the program on first run, with comments, and holds the menu choices and any custom
profile (see the French section for an example).

| Command | Effect |
|---|---|
| `mecapad` | Start in the notification area |
| `mecapad --no-activate` | Start without turning the profile on |
| `mecapad --on` / `--off` / `--toggle` / `--quit` | Control the running instance |
| `mecapad --test [seconds]` | Dry run: measures the pad and the pacing, changes nothing |
| `mecapad --diagnose [--out file]` | Write the diagnostic report |
| `mecapad --restore` | Put HidHide back as it was before MecaPad |
| `mecapad --bench` | Measure how regular the PC's timer is |

### Limits

- XInput pads only (Xbox 360, Xbox One, Series, SCUF for Xbox and compatibles).
- The game sees an Xbox 360 pad: rumble is forwarded, Xbox One trigger rumble is not.
- Testing status of 0.1.0: the stick maths is checked by the test-suite ported from ProInput; pad reading, device
  detection and pacing were checked on a real Xbox pad. The ViGEmBus and HidHide path follows their documentation and
  source code but has not yet been run end to end by the author. The diagnostic report tells what is wrong if
  something is.

### Fair play

MecaPad does not touch the game: no injection, no memory access, no macro, no automation. It presents a standard
virtual pad, like DS4Windows or Steam Input, and only reshapes what your thumbs do. Tournament rules about remappers
vary: check yours.

### Build from source

Rust (stable, MSVC toolchain) on Windows:

```powershell
cargo test
```

```powershell
cargo build --release
```

The program is `target\release\mecapad.exe`.

---

## Credits and license

- The processing engine and the presets are a Rust port of [ProInput](https://github.com/Damosgore/ProInput_Beta) by
  Damosgore (GPL-3.0). MecaPad is not affiliated with ProInput; it only covers the "apply a profile" part, for XInput
  pads.
- [ViGEmBus](https://github.com/nefarius/ViGEmBus) and [HidHide](https://github.com/nefarius/HidHide) by Nefarius
  Software Solutions. Neither is bundled.
- [vigem-client](https://github.com/CasualX/vigem-client) by CasualX (MIT).

MecaPad is free software under the **GNU General Public License v3.0 or later**. See [LICENSE](LICENSE). It comes with
no warranty.
