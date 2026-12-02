# Zerokiwix

Lanceur et gestionnaire **Kiwix** autonome pour **Cardputer Zero / Raspberry Pi CM0**
(Debian ARM, 512 Mo de RAM) — **sans X11/Wayland** : rendu direct dans
`/dev/fb0`, entrées au clavier physique via `evdev`.

- Catalogue **OPDS**, téléchargement `.zim` avec **reprise HTTP Range**,
  bibliothèque locale, pilotage de `kiwix-serve`.
- **Aide en démo façon demoscene** (touche `H`) avec musique : scènes
  enchaînées en rythme, touches et mode d'emploi dans les quatre langues ;
  `Z`/`C` changent de scène, `M` coupe le son, `Échap` ferme.
- **Les téléchargements continuent application fermée** : un processus
  temporaire par fichier (unité `systemd` utilisateur, aucun service
  permanent), 4 à la fois. Les fichiers incomplets sont relistés au
  démarrage : `Entrée` met en pause ou reprend, `D` deux fois efface.
- **Le serveur répond aussi quand on quitte l'écran de Zerokiwix** :
  `kiwix-serve` tourne dans une unité `systemd` temporaire, arrêtée par
  « Arrêter » ou en quittant l'application.
- **Page des téléchargements en 3D** : cubes qui rebondissent en rythme sur un
  champ d'étoiles, musique chiptune originale (`M` coupe le son).
- UI **LVGL 9** pilotée **100 % au clavier** (alias `Z`/`C`, `F`/`X`, `;`/`.`
  pour ne jamais utiliser Fn), bandeau d'aide en bas d'écran.
- Interface en **français, anglais, japonais et chinois simplifié** (§10 de `coordination.md`), palette Famicom,
  polices **Noto Sans CJK** via TinyTTF (titres d'articles JA/ZH inclus).
- `sudo` sur les seules commandes qui l'exigent (extinction, Wi-Fi selon
  polkit) : mot de passe saisi sur l'appareil, gardé **en mémoire** et vidé.
  Jamais de règle sudoers.

## Arborescence

```
zerokiwix/
├── Cargo.toml
├── .cargo/config.toml        # env DEP_LV_CONFIG_PATH + linkers croisés ARM
├── lv_conf/lv_conf.h         # configuration LVGL (mémoire 512 Ko, logs)
├── coordination.md           # fichier de coordination inter-LLM (§10 = règles famille)
├── crates/
│   └── zerostack-fx/         # effets et son réutilisables (voir son README)
├── packaging/
│   ├── build-deb.sh          # paquet APPLaunch (§10.6) → dist/
│   └── icon.png              # généré par tools/make_logo.py (§10.1)
├── tools/
│   └── make_logo.py          # logo famille (livre + zéro barré, rose #ff5fa2)
└── src/
    ├── main.rs               # args (--demo/--png/--lang/--sudo), init, boucle timer
    ├── app.rs                # drain des Cmd, tiques 1 s / 500 ms, kiwix-serve
    ├── state.rs              # Cmd / UiMsg + files + état partagé
    ├── i18n.rs               # tous les textes FR/EN/JA/ZH (jamais de texte en dur)
    ├── demo.rs               # mode démo sans matériel → PNG (§10.9)
    ├── music.rs              # partition du morceau des téléchargements
    ├── compat.rs             # atan2f local (glibc de la carte plus ancienne)
    ├── sudo.rs               # sudo -S -k, NoNewPrivs, vidage du mot de passe (§10.5)
    ├── ui/
    │   ├── mod.rs            # 4 pages + surcouches (aide, confirmation, mot de passe)
    │   ├── theme.rs          # palette Famicom, styles, bandeau d'aide (§10.2)
    │   ├── font.rs           # TinyTTF sur Noto Sans CJK (§10.3)
    │   ├── stage.rs          # canevas plein écran, textes et bande-son des démos
    │   ├── intro.rs          # l'aide en démo
    │   ├── dlshow.rs         # les téléchargements en 3D
    │   └── (keyboard alias §10.4 dans hal/keyboard.rs)
    ├── hal/
    │   ├── display.rs        # driver Flush LVGL → mmap /dev/fb0 (RGB565)
    │   └── keyboard.rs       # thread evdev → codes LVGL + alias clavier
    ├── catalog/opds.rs       # parseur OPDS streaming (quick-xml)
    ├── download/manager.rs   # streaming reqwest + reprise Range (blocs 32 Ko)
    ├── download/jobs.rs      # processus détachés, fichiers de suivi, liste
    ├── library/              # scan local des .zim
    ├── server/               # supervision kiwix-serve (tokio::process)
    └── system/               # meminfo, nmcli, point d'accès (NM shared), ip, poweroff
```

## Compilation

```sh
export PATH="$HOME/.cargo/bin:$PATH"   # les shims mise sont cassés sans ça

cargo build            # natif (développement)
cargo test             # tests hors-ligne (application et zerostack-fx)
cargo build --release --target aarch64-unknown-linux-gnu
file target/aarch64-unknown-linux-gnu/release/zerokiwix   # ELF ARM64 strié ≈ 3,2 Mo

./packaging/build-deb.sh    # → dist/Zerokiwix_<version>_rev1_arm64.deb
python3 tools/make_logo.py  # régénère les PNG + packaging/icon.png (besoin de rsvg-convert)
```

Le binaire cible : **< 30 Mo en RSS** (mesuré 5,7 Mo avec polices chargées,
budget ferme).

## Exécution

```sh
./zerokiwix                      # normal (lancé par APPLaunch, --sudo sudo)
./zerokiwix --help               # tous les arguments

# Sans matériel (§10.9) : rend un écran dans un PNG
./zerokiwix --demo system --lang fr --png /tmp/system.png
./zerokiwix --demo help --at 24 --png /tmp/aide.png      # instant de la démo
```

Variables d'environnement — **inactives en usage normal** :

| Variable | Rôle |
|---|---|
| `ZK_DEBUG=1` | traces `println!` (macro `zlog!`) |
| `ZK_KEYS=9,9,9` | injection de codes LVGL comme la thread evdev |
| `ZK_TAB=0..3` | force l'onglet affiché |
| `ZK_FB` | chemin du framebuffer (défaut `/dev/fb0`) |
| `ZK_LIB` | dossier des `.zim` |
| `ZK_PORT` | port HTTP de `kiwix-serve` (défaut 8080) |
| `ZK_CONFIG` | fichier des réglages (langue), défaut `~/.local/share/zerokiwix/settings` |

## Tests

- `cargo test` : hors-ligne uniquement (OPDS, reprise, bibliothèque, sudo,
  séquences NM, clavier).
- `--demo <scène> --png` : contrôle visuel de chaque écran **en quatre langues** (`--lang fr|en|ja|zh`) sans
  appareil. Scènes : `library`, `catalog`, `downloads`, `system`, `help`,
  `confirm`, `password`.
- Sur l'appareil : voir la section « Tests appareil » de `coordination.md` —
  elle dit explicitement ce qui **n'a pas** été vérifié.

## Licence

MIT, voir [`LICENSE`](LICENSE).
