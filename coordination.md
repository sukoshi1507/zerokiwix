# coordination.md — Fichier de coordination inter-LLM

> Document destiné à un **LLM partenaire** reprenant ou épaulant ce projet.
> Lis ce fichier **en premier**, puis `README.md`, puis le code.
> Mets à jour ce fichier à chaque étape importante (section « État d'avancement »).

> **⚠ À lire avant toute chose : Zerokiwix est une app de la famille ZeroStack et doit en réutiliser les assets
> et les conventions. Voir la section 10 (obligatoire). Ce point avait été oublié au départ.**

---

## 1. Contexte projet

**Zerokiwix** — lanceur / gestionnaire Kiwix autonome pour **Cardputer Zero
(Raspberry Pi CM0)**, Debian ARM, **512 Mo de RAM**, petit écran LCD, clavier
physique, carte SD.

Contraintes **non négociables** :

| Contrainte | Détail |
|---|---|
| Pas de X11/Wayland | Rendu direct `/dev/fb0`, entrées `evdev` |
| RAM applicative | **< 30 Mo** en RSS (tout le reste pour le noyau + `kiwix-serve`) |
| Cible | Debian ARM — **aarch64** (vérifié) et armv7 (non vérifié, pas de cross-gcc installé) |
| UI | LVGL 9, navigation **100 % clavier** (Z/C/F/X, `;` `.`, Entrée, Échap, `H` — §10.4) |
| Réseau | `tokio` mono-thread, `reqwest` streaming, `quick-xml` en streaming (jamais de XML complet en RAM) |
| Serveur | `kiwix-serve` piloté en arrière-plan, `--threads=2`, supervision + arrêt propre |

## 2. Environnement de build (CE MACHINE)

```sh
# Cargo/rustc sont shimés par mise → utiliser le chemin direct :
export PATH="/home/sukoshi/.cargo/bin:$PATH"

cargo build                                  # natif x86_64 (dev, tests)
cargo test                                   # unit tests (hors-ligne)
cargo build --release --target aarch64-unknown-linux-gnu   # cible CM0
```

- Cross-linker : `aarch64-linux-gnu-gcc` (présent dans `/usr/bin`).
  Pour armv7 : installer `gcc-arm-linux-gnueabihf` (pas encore fait).
- **`DEP_LV_CONFIG_PATH`** est défini automatiquement par `.cargo/config.toml`
  (relative → `lv_conf/`). **Ne pas le supprimer** : la compilation de
  `lvgl-rust-sys` échoue sans lui.
- Cible : **LLVM/`rustc stable 1.89+`**, édition 2021.

## 3. Choix techniques — NE PAS REVENIR EN ARRIÈRE

1. **`lvgl-rust` 0.3.2 (LVGL 9.6)**, pas le crate `lvgl` 0.6.2 :
   l'ancien crate ne compile plus (83 erreurs, API C divergente).
   `lvgl-rust` vendorise et compile LVGL en C via `lvgl-rust-sys` (bindgen).
2. **`lv_conf.h` custom** dans `lv_conf/` avec `LV_USE_OBJ_ID 1` +
   `LV_USE_OBJ_ID_BUILTIN 0` — obligatoire : `lvgl-rust` gère lui-même les
   OBJ_ID (handles). Sans cela → `compile_error!`.
3. **Features LVGL** : `use-string-functions` + `color_depth_16` (RGB565).
   Le driver framebuffer étend RGB565→XRGB8888 si le fb est 32 bpp.
4. **Tokio `new_current_thread`** (mono-thread). Les threads `evdev` sont des
   `std::thread` (bloquants, un par périphérique).
5. **Handles LVGL** : `Owned<W>` = propriétaire (delete au drop),
   `Handle<W>` = référence copiable 4 B, `ObjMut<W>` = accès exclusif.
   - Création : `Widget::create_owned(&mut parent)` ou `Widget::create(&mut parent)`.
   - Mutations : `handle.get_mut(&mut lv)?` → methods `set_*`/`align`.
   - Lectures : `handle.get(&lv)?` (accès partagé).
   - Callbacks : `obj.on_with(EventCode::CLICKED, data, f)` avec `f` **ZST**
     (aucune capture !) + `data: UserData` (≤ 4 B : `u32`, `Handle<W>`…).
     Dans un handler : `e.lv()` = accès partagé, `lv.post(...)` = exécution
     exclusive différée.
   - **Toute mutation LVGL doit se faire avec le token** (le `session` de
     `main.rs`) — jamais depuis une task tokio.
6. **Registre LVGL** : ~64 slots (`LVGL_RUST_HANDLE_SLOTS`). Si `RegistryFull`,
   baisser le nombre de handles stockés ou activer `growable-registry`.

## 4. Architecture actuelle

```
src/
├── main.rs          # ordre d'init : fb → lv_init(session) → group → display → keypad → ui::build → boucle
├── state.rs         # ✓ Cmd/UiMsg + files Mutex<Vec> + état partagé (LIBRARY, CATALOG, IP, LANG…)
├── app.rs           # ✓ backend tokio : drain CMDQ → exécute (scan/HTTP/nmcli) → push UiMsg ; tique 1 s / 500 ms
├── i18n.rs          # ✓ FR/EN : toutes les chaînes d'UI (screen_title(), menu(), pills()…), jamais de texte en dur
├── ui/
│   ├── mod.rs       # ✓ build() (barre de titre + pastilles + 7 écrans + 3 surcouches), pile de navigation,
│   │                #   rebuild_group (groupe = écran courant, §13.1 règle 7), refresh()/render(), handlers ZST
│   ├── theme.rs     # ✓ palette zeromount §13.1 règle 4 (SEUL endroit des couleurs) : title_bar/content/footer/pill/page/row/panel
│   └── font.rs      # ✓ TinyTTF : chemins Noto CJK §10.3, OnceLock, repli DejaVu (cf. piège §7 : préfixe A:)
├── hal/
│   ├── display.rs   # ✓ FbFlush (impl Flush → mmap /dev/fb0, mode Direct) + Display::create
│   └── keyboard.rs  # ✓ thread evdev → KeyState → Indev keypad ; alias Z C F X ; `;` `.` ; H (§10.4)
├── catalog/opds.rs  # ✓ OpdsClient::search (streaming quick-xml) + test unitaire
├── download/manager.rs # ✓ Download::run (Range/reprise, blocs 32 Ko, Progress atomique)
├── library/mod.rs   # ✓ scan .zim + human_size
├── server/mod.rs    # ✓ KiwixServer (start/stop/supervise, tokio::process)
└── system/mod.rs    # ✓ mem_free_kb, local_ip (parse testé), wifi_scan/connect, poweroff
```

### Flux de données UI ↔ backend (modèle à respecter)

```
clavier LVGL ──handler──▶ state::push_cmd(Cmd) ──▶ CMDQ (Mutex<Vec<Cmd>>)
                                                        │
                                    app::run() (task tokio) drain cmds
                                                        │
                                              exécute (scan, HTTP, nmcli…)
                                                        │
                                    state::push_msg(UiMsg) ◀─┘
                                                        │
main.rs boucle : ui.refresh() drain MSGQ ──▶ mutations LVGL (avec token)
```

**Règles :**
- Handlers LVGL → **que** `state::push_cmd` (rapide, pas d'I/O).
- Backend tokio → **que** `state::push_msg` (jamais d'appel LVGL).
- `ui.refresh()` est le **seul** endroit qui touche les widgets dynamiques.
- Les handlers sont ZST : toute donnée passe par `data: UserData` ou un static.

## 5. État d'avancement

> **État au 2026-12-02** : **refonte d'interface §13.1 codée et validée hors matériel** (27 tests verts,
> builds dev + aarch64 sans warning, 20 captures `--demo` FR/EN conformes, `.deb` rebâti 1,20 Mo).
> **Reste à faire sur l'appareil** (parti avec l'opérateur) : les 3 critères device du §13.1 — preuve
> `ZK_DEBUG` du groupe de focus, séquence pause/reprise sous `ZK_KEYS`, RSS < 30 Mo — puis re-vérifier
> le rendu des 7 écrans. **Rien n'est committé** (9 fichiers modifiés, §11).

- [x] **Étape 1** — projet, `Cargo.toml`, `.cargo/config.toml`, HAL LVGL
      (`/dev/fb0` + `evdev`), boucle timer, groupe de focus, écran placeholder.
      **Vérifié** : `cargo build` (x86_64), `cargo test` (1 test OPDS ✓),
      `cargo build --release --target aarch64-unknown-linux-gnu` → binaire
      **864 Ko strié**.
- [x] **Backend** — OPDS streaming (testé), téléchargement avec reprise,
      bibliothèque, supervision `kiwix-serve`, système (RAM/IP/Wi-Fi/poweroff).
- [x] **Étape 2** — 4 écrans branchés aux files Cmd/UiMsg : `state.rs`
      (enums + files + état partagé), `app.rs` (drain CMDQ, tique lente 1 s /
      rapide 500 ms, `spawn_blocking` pour nmcli), `ui/` (TabView 4 pages),
      `main.rs` (`ui::build` + `ui::refresh` dans la boucle +
      `tokio::spawn(app::run())`).
      **Vérifié** : build natif + aarch64 sans warning, 12 tests verts,
      exécution sur l'appareil (binaire déployé, RSS 3504 kB).
- [x] **Étape 3 — VALIDÉE sur l'appareil (2026-11-30)** — saisie texte au
      clavier, scroll des listes, confirmation avant `poweroff`,
      **intégration §10.2/10.3/10.4** :
      1. `src/i18n.rs` — ✓ FR/EN complet, 3 tests (jamais de texte en dur).
      2. `src/ui/theme.rs` — ✓ palette Famicom §10.2, bandeau d'aide bas,
         surcouches confirmation + aide (`H`), styles locaux sombres
         (`page`, `style_tabview`, `style_input`, `style_row`).
      3. `src/ui/font.rs` — ✓ TinyTTF sur Noto CJK §10.3 (préfixe `A:`).
      4. `src/hal/keyboard.rs` — ✓ alias §10.4 (Z/C, F/X, `;`/`.`, `H`),
         inactifs dans un champ de texte, 4 tests.
      5. Handlers `TextArea` (READY/FOCUSED/DEFOCUSED/CANCEL), focus capturé
         pendant les surcouches.
      **Vérifié sur la carte** : 4 pages rendues (captures PNG), accents sans
      tofu, fond sombre partout, barre d'onglets correcte (onglet actif bleu),
      bandeau d'aide, navigation `LV_KEY_NEXT` change d'onglet, log propre sans
      `ZK_DEBUG`, **RSS 5672-5804 kB** (budget 30 Mo ✓). Voir §7 (causes du
      tofu et du blanc), §9 (journal) et §12 (blocage CPU, résolu).
- [x] **Étape 5 (§10) — partie UI faite** : palette (`theme.rs`), polices
      (`font.rs`), FR/EN (`i18n.rs`), alias clavier (`keyboard.rs`),
      bandeau d'aide, confirmation poweroff.
      **RSS mesuré avec polices chargées : 5672-5804 kB** (budget 30 Mo ✓).
      **sudo §10.5 FAIT** : module `src/sudo.rs` (port de `zeromount`
      `root.rs` **sans helper** — l'app ne fait qu'exécuter ses propres
      commandes) : `sudo -S -k -p ""`, mot de passe sur `stdin` seulement,
      tampon `Vec<u8>` vidé après usage, `NoNewPrivs` lu dans
      `/proc/self/status`, `--sudo` accepté seulement si le nom de fichier
      est `sudo` (garde-fou du modèle). Surcouche mot de passe :
      champ `password_mode` + placeholder, **le message d'erreur prend la
      place du titre** (rouge `ERROR` — le panneau n'a pas la hauteur pour
      une ligne de plus ; 80 % de haut sinon « Annuler » déborde), Échap
      annule depuis les 3 objets. Flux : `Cmd::PowerOff` →
      `UiMsg::NeedPassword` → saisie → `Cmd::RootRun` avec
      `state::ROOT_PENDING` (`PowerOff` ou `Wifi(ssid)`), `PasswordRefused`
      rouvre la saisie avec le motif, champ vide = re-demande **sans**
      dépenser une tentative PAM ; déjà root → `poweroff` direct ;
      `NoNewPrivs` → message clair sans saisie. Wi-Fi : repli automatique
      vers sudo si `nmcli` refuse (`system::is_auth_error`). Scène de démo
      `password` (§10.9) + `--sudo` parsé. 9 tests ajoutés → **21 verts**.
      **Reste (étape 5)** : ~~logo §10.1 / `.deb` §10.6 / JA-ZH~~ — **TOUS
      TRAITÉS** : voir l'entrée « Étape 5 » juste après (logo + `.deb` faits,
      JA/ZH arbitrés non requis au titre de §10.3).
- [x] **Étape 4** — point d'accès Wi-Fi, autostart, réglages (`ZK_FB`,
      `ZK_LIB`, `ZK_PORT`), mode démo `--png` (§10.9).
      **Fait — point d'accès Wi-Fi** : profil NetworkManager partagé
      `zerokiwix-hotspot` (`ipv4.method shared` : **NM fournit le DHCP —
      aucun `hostapd`/`dnsmasq`**, conforme §10.5), `WIFI_IFACE=wlan0`,
      `HOTSPOT_SSID=ZeroKiwix`. Séquence `hotspot_up_seq()` (création du
      profil si absent + activation) figée dans `RootPending::Seq` **avant**
      la saisie, rejouée sous un même `sudo` (mot de passe cloné par étape,
      `sudo::wipe` à la fin) ; déjà root → `run_seq` direct ; `NoNewPrivs` →
      message. Bascule actif/inactif via `hotspot_active()`, journal i18n
      `hotspot_on(ssid)`/`hotspot_off()`. 3 tests (`hotspot_argv_has_no_shell`,
      `active_hotspot_is_detected`, `a_sequence_stops_at_the_first_failure`).
      **Fait — mode démo `--png` (§10.9)** : `src/demo.rs` — driver
      `MemFlush` (mêmes coordonnées que `FbFlush`, tampon RGB565 320×170 en
      mémoire), PNG écrit sans dépendance (IHDR/IDAT stocké/IEND + CRC32
      maison), amorçage des états (`LIBRARY`, `CATALOG`, `WIFI_NETS`,
      `UiMsg::Download`, `LANG`), 7 scènes (`library`, `catalog`, `downloads`,
      `system`, `help`, `confirm`, `password`) × FR/EN (`--lang`), erreurs
      d'arguments propres.
      **Fait — débordement de la page Système (170 px)** : deux causes
      trouvées au pixel — (1) `theme::HELP_H` valait 16 alors que le bandeau
      fait **26 px réels** (texte 20 + `pad_ver` 2×2 + bordure 1×2) → corrigé
      à 26 ; (2) **`lv_obj_class.height_def = LV_DPI_DEF` (130 px)** : un
      `lv_obj` nu (rangée d'actions, rangées de téléchargement) faisait
      130 px de haut et repoussait le reste sous le bandeau → hauteur
      explicite (`set_height(22)` / `31`). La rangée [Éteindre | Point
      d'accès] est maintenant à y=65→87, dernière ligne réseau y=134→156,
      bandeau y=144 — **tout le contenu tient ou reste atteignable au
      clavier** (le scroll inclut la marge `pad_bottom(HELP_H)`).
      `style_action_row()` ajouté au thème (le thème LVGL par défaut pose sa
      « carte » **blanche** sur un `Obj` nu). Diagnostic `diag_system()`
      (`ZK_DEBUG`) : position réelle des lignes après calcul de layout.
      **Vérifié hors matériel** : 14 captures (7 scènes × FR/EN), palette
      §10.2 au pixel, `cargo test` **24 verts**, builds dev + aarch64 sans
      warning. **Reste (étape 4)** : ~~autostart~~ **ARBITRÉ — pas de unit
      systemd** : la politique de la famille impose « no boot service any
      more (store policy) » (zerotag) et §10.5 interdit un service
      permanent ; l'app est lancée par **APPLaunch** via le `.desktop`
      installé par le `.deb` (§10.6, étape 5), `Exec=/usr/bin/zerokiwix
      --sudo sudo`. Réglages `ZK_FB`/`ZK_LIB`/`ZK_PORT` déjà en place.
      **Étape 4 donc terminée hors test matériel.**
- [x] **Étape 5 (§10) — logo + `.deb` faits** :
      1. **Logo §10.1** : `tools/make_logo.py` (copie du modèle
         `../zeromount/tools/make_logo.py` : importe `zero()`/`tile()` de
         `../zerostack-logos/make_logos.py` **sans le lancer**). Motif
         **livre ouvert + zéro barré** (thème Kiwix : savoir hors-ligne),
         couleur **rose `#ff5fa2`** (dernière couleur libre de la famille).
         Sorties : `assets/logo/zerokiwix.svg`,
         `assets/images/zerokiwix{,_100,_80}.png`, `packaging/icon.png`
         (260 px) — **vérifié visuellement**. `rsvg-convert` présent.
      2. **Paquet `.deb` APPLaunch §10.6** : `packaging/build-deb.sh`
         (modèle `../zeromount/packaging/build-deb.sh`) →
         `dist/Zerokiwix_0.1.0_rev1_arm64.deb` (**1,17 Mo**, `dist/` est
         dans `.gitignore`, **jamais committé**) : binaire
         `/usr/bin/zerokiwix`, `.desktop`
         `/usr/share/APPLaunch/applications/zerokiwix.desktop`
         (`Exec=/usr/bin/zerokiwix --sudo sudo`,
         `Icon=share/images/zerokiwix.png`,
         `Categories=Education;Utility;`), icône dans
         `share/images/`, `README.md` + `copyright` dans
         `/usr/share/doc/zerokiwix/`, version lue dans `Cargo.toml`,
         **garde-fou `grep` qui échoue si `Exec=` perd son mot `sudo`**
         (testé : bloque sans, passe avec), `Depends: fonts-noto-cjk,
         kiwix-tools, curl, network-manager, sudo`. Contenu vérifié avec
         `dpkg-deb -I/-c` + extraction.
      3. **`README.md` réécrit** (il décrivait l'étape 1) : arborescence
         réelle, build, args, variables §10.9, tests, licence.
      **Reste (étape 5)** : **JA/ZH — ARBITRÉ non requis** : §10.3 fixe le
      minimum à **FR + EN** (la famille : « ZeroMount : FR/EN pour
      l'instant, JA/ZH pas fait ») et **Noto Sans CJK couvre déjà l'affichage
      des titres d'articles JA/ZH** (c'est la contrainte réelle énoncée) ;
      `LICENSE` (MIT) **à ajouter par le propriétaire** (§11 — le `.deb`
      publie pour l'instant un `copyright` placeholder prévenu en stderr) ;
      `app-builder.json` + `packaging/icon.png` du Store **uniquement en fin
      de projet**, **jamais `czdev publish`**.
- [x] **Refonte d'interface §13/§13.1 — CODÉE HORS MATÉRIEL (2026-12-02)**
      (décision du propriétaire, cf. §13) : **plus aucun `TabView`** —
      structure de la famille : **menu d'accueil + 7 écrans à un seul but**
      (Accueil, Bibliothèque, Télécharger, Téléchargements, Serveur,
      Système, Aide), **barre de titre 18 px** (nom gauche / info à droite
      colorée selon l'état), **pastilles de touches** en bas (déplacement en
      premier, verbatim §13.1 règle 2), **ligne sélectionnée** =
      `SELECTED_ROW` + marqueur `▶` accent + valeur `DIM`, **groupe de focus
      = écran courant seul** (`lv_group_remove_all_objs` + ré-ajout des
      seuls objets visibles à chaque changement — règle 7, qui est la clé
      du POINT OUVERT ci-dessous), Échap = écran précédent, Accueil = quitte.
      `theme.rs` réécrit sur la palette zeromount (`BACKGROUND #0e1116`,
      `SURFACE #161b24`, `BAR #0a0d12`, `BORDER #38445a`, `DIM #9aa5b8`,
      `SELECTED_ROW #16253d`, `INSET/BAR_H/FOOT_H/ROW_H 18`, rose `#ff5fa2`
      primaire) ; `i18n.rs` : `screen_title` + 7 titres + menu + pastilles +
      nouvelles chaînes, tests `pills_match_spec` /
      `home_menu_never_shuts_down` (« Éteindre » **jamais** sur l'Accueil,
      en dernière ligne de Système avec confirmation + mot de passe) ;
      pages masquées par `set_hidden` (widgets créés une fois) ; pile
      `Vec<Screen>` + `selections[7]` ; surcouches (aide/confirm/password)
      en premier dans le groupe quand ouvertes ; champ de saisie dans le
      groupe sur l'écran Recherche. Mode démo adapté : **10 scènes** ×
      FR/EN (`Scene::screen()` : aide → Accueil, confirm/password →
      Système).
      **Vérifié hors matériel** : `cargo build` + `cargo build --release
      --target aarch64-unknown-linux-gnu` **sans warning** ; `cargo test`
      **27 verts** (24 anciens + `pills_match_spec`,
      `home_menu_never_shuts_down`, `screen_titles_are_short` porté à 15 :
      « Téléchargements ») ; **20 captures `--demo`** (10 scènes × FR/EN)
      dans `/tmp/opencode/zk-demo/` : barre de titre, pastilles conformes
      verbatim, marqueur ▶, valeurs colorées (ON vert, ‖ orange, ✓ vert,
      erreurs rouges), surcouches centrées, **palette au pixel = charte
      zeromount quantifiée RGB565** (seule dérivée non alignée : 33 px
      d'anticrémage gamma du glyphe du champ de saisie) ; aucun contenu
      coupé (« Éteindre » atteignable au scroll sur Système). **Correctif
      au passage** : le placeholder du champ mot de passe restait « Mot de
      passe… » en EN — `seed(args.lang)` était appelé **après** `ui::build`
      dans la démo et `sync_language` ne rafraîchissait que le placeholder
      de recherche → `seed` déplacé avant `build` + `sync_language` met
      aussi à jour `pw_hint` ; 20 captures régénérées, placeholder EN
      « Password… » vérifié.
      **Reste** : critères **device** de §13.1 (preuve `ZK_DEBUG` du groupe,
      séquence pause/reprise `ZK_KEYS` sans atteindre « Éteindre », RSS
      < 30 Mo) — **l'appareil est parti avec l'opérateur** : à faire au
      retour ; `.deb` **rebâti** (`dist/Zerokiwix_0.1.0_rev1_arm64.deb`
      1,20 Mo). Rien committé (§11).

### Tests appareil — ce qui est vérifié / ce qui ne l'est pas (§10.9)

> **Refonte §13.1 (2026-12-02)** : les vérifications visuelles ci-dessous
> datent de l'UI à **TabView 4 onglets** (remplacée). Ce qui reste valable
> après la refonte : droits/fd/threads, RSS, chaîne OPDS → DL → serveur,
> saisie `TextArea`, surcouche mot de passe. **À re-vérifier sur la carte** :
> rendu des 7 écrans + barre de titre + pastilles, navigation Z/C/F/X entre
> écrans, groupe de focus (preuve `ZK_DEBUG`), pause/reprise, RSS.

**Vérifié sur l'appareil (UI TabView, historique)** : démarrage, ouverture `/dev/fb0` (320×170,
16 bpp, stride 640), exécution du binaire aarch64 strié, **RSS 5672-5804 kB**,
threads evdev en lecture (`event0` `gpio_ir_recv`, `event1` `vc4-hdmi`,
`event3` `tca8418c` ouverts), capture framebuffer (PNG), rendu des 4 pages
(sans tofu, fond sombre, barre d'onglets + bandeau d'aide), navigation au
clavier (`LV_KEY_NEXT` → changement d'onglet, vérifié par injection).

**Vérifié sur l'appareil le 2026-12-01 (test #2, session complète)** :
- **Chaîne complète OPDS → téléchargement → bibliothèque → serveur** :
  requête OPDS réelle depuis la carte (`library.kiwix.org` 301 →
  `opds.library.kiwix.org`, hrefs `.zim.meta4` normalisés par `zim_url()`),
  recherche « wikiquote » → résultats affichés, téléchargement **complet :
  `wikiquote_fr_all_maxi_2026-11.zim` = 114 813 371 o, zéro erreur au
  journal**, ≈1 Mo/s, RSS constant. Création automatique du répertoire de
  bibliothèque (`default_lib_dir` + `ensure_parent`).
- **Bibliothèque** : « Bibliothèque — 1 fichier(s) », ligne rendue, case à
  cocher basculée au clavier (ENTER → `VALUE_CHANGED` → `Cmd::ToggleZim`).
- **`kiwix-serve` réel** (kiwix-tools 3.7.0) : spawné avec
  `--port=8080 --threads=2 <zim>`, **`curl` → 200 (5 053 o)** sur
  127.0.0.1:8080 avec la home du ZIM, bouton « Serveur: ON » + IP affichée
  (vert), **résolution DNS + streaming `reqwest` OK sur l'appareil**,
  RAM libre 243 Mo.
- **Surcouche mot de passe ouverte depuis « Éteindre »** (par
  `ZK_KEYS` — un ENTER a atteint le bouton, capture `state11.png`) : le
  panneau « Mot de passe root » s'affiche sans `ZK_DEBUG` ni erreur.
- **Saisie `TextArea` fonctionnelle sur carte** (recherche tapée par
  injection → résultats).

**PAS vérifié sur l'appareil** : clavier **physique** du Cardputer (l'injection
evdev vers `/dev/input/event3` n'atteint pas les lecteurs depuis SSH — les
événements écrits dans le nœud ne sont pas redistribués ; seule l'injection
`uinput` root ou de vraies touches fonctionneraient), alias §10.4 en conditions
réelles, **pause/reprise d'un téléchargement (bloqué : voir le point ouvert
ci-dessous)**, saisie du mot de passe Wi-Fi, armv7. **`--demo --png` implémenté et testé hors matériel** (10 scènes
depuis la refonte §13.1, x FR/EN ; le rendu a été comparé pixel à pixel aux captures d'écran de l'appareil) —
reste à vérifier sur la carte que le mode normal n'est pas régressé par le
nouveau branchement des arguments. **`sudo` §10.5 + point d'accès** : 27
tests hors-ligne verts (stdin, vidage, timeout, sandbox, garde-fou `--sudo`,
argv NM sans shell, détection `active`, séquence stoppée à la 1ʳᵉ erreur) et
l'ouverture de la surcouche est **observée sur la carte**, mais **le flux
complet (saisie → `sudo -S` → `poweroff`) n'a pas été exécuté** (mot de passe
root inconnu de l'agent ; `sudo -n` refusé). **Point d'accès Wi-Fi** : la séquence NM et la bascule actif/inactif sont
testées en unitaire (argv sans shell, détection `active`, arrêt à la 1ʳᵉ
erreur) et la scène `system` montre le bouton, mais **le profil
`zerokiwix-hotspot` n'a jamais été créé sur la carte** (NM + polkit + sudo).
**`.deb` §10.6** : construit et inspecté hors appareil (`dpkg-deb -I/-c`,
garde-fou `Exec` testé) mais **jamais installé ni lancé via APPLaunch** sur
la carte (mot de passe root requis pour `dpkg -i`) ; ~~`dist/` obsolète~~
**rebâti le 2026-12-02** après la refonte (`packaging/build-deb.sh` →
`Zerokiwix_0.1.0_rev1_arm64.deb` 1,20 Mo) ; **jamais installé**. **Logo §10.1** : PNG contrôlés
sur cet écran, pas encore vus dans le lanceur.

> **Bandeau d'aide d'alias testable sans matériel** : `ZK_KEYS=9,9,9` (codes
> LVGL séparés par des virgules) injecte des touches dans `KeyState` comme le
> ferait la thread evdev, et `ZK_TAB=0..6` force l'écran affiché (index
> `i18n::S_*`, depuis la refonte) — les deux
> sont des variables de test §10.9, inactives en fonctionnement normal.

### POINT OUVERT (2026-12-01) : trajectoire de focus sous `ZK_KEYS` — à élucider

> **Mise à jour 2026-12-02 (refonte §13.1)** : la cause structurelle
> probable est traitée — il n'y a **plus de TabView ni d'onglets** : le
> groupe est reconstruit à chaque changement d'écran et ne contient que
> les objets **visibles** de l'écran courant (règle 7, `rebuild_group` +
> `group_signature` dans `src/ui/mod.rs`). Les faits ci-dessous restent
> valables pour comprendre l'ancien comportement ; **la séquence
> pause/reprise doit être rejouée sur l'appareil** (parti avec
> l'opérateur) pour clore ce point.

**Contexte** : le seul test restant de la chaîne est la **pause/reprise** :
séquence prévue = 5×NEXT (onglet0 → champ recherche) → taper `vikidia` → ENTER
(résultats : **2 entrées**, vérifié sur l'OPDS) → 12×(20,19) (attente fetch)
→ 3×NEXT (search → ligne 0) → ENTER (lance le DL) → 5×NEXT (ligne 0 → rangée
DL 0) → ENTER (pause) → plateau → ENTER (reprise). Le téléchargement **démarre
bien** (fichier `.zim` apparaît et pousse ≈1 Mo/s) mais **aucun des ENTER
finals n'a atteint la rangée Téléchargements** : le focus dévie et, à un
essai, un ENTER a ouvert la **surcouche mot de passe via « Éteindre »**
(capture `zk-dev-state11.png`) — donc le focus est passé par la page Système.

**Faits de terrain (fiables)** :
1. **Ordre de création du groupe** (boucle `build` + source LVGL `lv_group_add_obj`
   = `lv_ll_ins_tail` → ordre chronologique strict) : `tab0 → [contenus
   Bibliothèque] → tab1 → [contenus Catalogue] → tab2 → [contenus
   Téléchargements] → tab3 → [contenus Système]`. Les boutons d'onglet sont
   **dans le groupe** (les `FOCUSED` → `post(set_tab)` le supposent).
2. **Objets masqués ignorés** par la traversée (`focus_next_core` saute
   `LV_OBJ_FLAG_HIDDEN`, source vérifiée) : lignes biblio vides, lignes
   catalogue vides, rangées DL vides, réseaux Wi-Fi vides → **l'ordre
   effectif change en fonction de l'état** (1 fichier en biblio = 1 ligne
   visible !).
3. Focus au démarrage = **premier objet du groupe** ; cadence d'injection =
   21 iters/touche (10 appui + 10 relâchement), début à iter 0 alors que le
   fetch catalogue arrive à ≈1-2 s ; `diag_nav` n'échantillonne que tous les
   **100 iters** (≈2 s) → trajectoire sous-échantillonnée (les logs `uniq`
   montrent des sauts entre échantillons, pas forcément des sauts réels du
   focus).
4. `chemin` = indices `lv_obj_get_index` de l'objet vers le parent racine.
   Observés : `[1,0,0,-1]` au repos (1 fichier en biblio), `[0,0,0,1,1,0,-1]`
   (actif=1, ≈ ligne de résultats), `[3,1,1,1,0,-1]` (actif=1, index 3 dans
   un conteneur à colonnes = potentiellement « Suivant »), `[4,0,1,1,0,-1]`
   (actif=1), `[2,2,-1]` puis `[0,3,3,1,0,-1]` (actif=3 = page Système).
   **Le mappage chemin → widget n'est pas établi avec certitude** (l'arbre
   réel tabview/cont/pages diffère de l'hypothèse à un niveau près) : ajouter
   un diagnostic `ZK_DEBUG` (classe + index du focus, ou rôle du widget) est
   probablement plus rapide que la déduction.
5. **Hypothèses à tester** : (a) le ENTER du `TextArea` (READY → `on_search`)
   est-il consommé différemment d'un ENTER bouton ; (b) `on_text_cancel` /
   `focus_next` postés déplacent-ils le focus à un moment inattendu ;
   (c) l'arrivée des résultats (`set_hidden(false)` sur les lignes) modifie-t-
   elle la traversée en cours ; (d) le scroll `scroll_on_focus` du TabView
   (onglet 0 → 1) fausse-t-il l'interprétation `actif`/`chemin` au moment de
   l'échantillonnage ; (e) sur course, deux ENTER peuvent-ils atterrir sur
   des widgets différents selon l'arrivée du fetch (décalage du début
   d'injection vers iter ≥ 200 envisagé dans `src/main.rs`).
6. **Bug de concurrence corrigé au passage** : double ENTER sur une ligne du
   catalogue lançait **deux tâches écrivant le même fichier** (deux `File`
   en append → contenu entrelacé, ZIM corrompu) — garde ajouté dans
   `start_download` (« Déjà en cours »), déployé.

**État machine (mis à jour 2026-12-02)** : **aucune app lancée** sur la
machine de dev (l'appareil est parti avec l'opérateur — plus rien à `pkill`
ici, `gh0st.service`/`zeromount-downloads.service` sont des unités **de la
carte**) ; bibliothèque = la carte (`~/.local/share/zerokiwix` inexistant sur
cette machine), seul `wikiquote_fr_all_maxi_2026-11.zim` y est conservé ;
`dist/*.deb` **rebâti 2026-12-02** ; **27 tests verts**, builds dev + aarch64
sans warning ; rien commité (§11).
*(État au moment de l'annotation d'origine, 2026-12-01 : binaire déployé en
`/tmp/zerokiwix`, app lancée, `gh0st.service` arrêté, 25 tests, `dist/`
obsolète.)*

## 6. Conventions de code

- **Français** pour les commentaires doc et l'UI ; identifiants en anglais.
- Gestion d'erreur : `anyhow` partout ; erreurs LVGL via helper
  `fn e(err: lvgl_rust::Error) -> anyhow::Error` puis `.map_err(e)`.
- Pas d'`unwrap` dans le code production (sauf constructions prouves sûres :
  `cstr()` sur litéraux, tests).
- `unsafe` **uniquement** dans `hal/display.rs` (mmap) et derrière les
  wrappers `lvgl-rust` ; chaque bloc porte une justification SAFETY.
- Mémoire : **aucune allocation par frame** dans la boucle UI ; les textes
  dynamiques passent par `CString` local (LVGL copie) ou `Box::leak` pour les
  statiques de démarrage.
- `Cargo.toml` : release = `opt-level="z"`, LTO, `codegen-units=1`,
  `panic="abort"`, strip. **Ne pas ajouter de dépendance lourde** sans besoin.

## 7. Pièges connus (ne pas re-débuguer)

| Symptôme | Cause / solution |
|---|---|
| `DEP_LV_CONFIG_PATH is required` | `.cargo/config.toml` absent ou `[env]` supprimé |
| `compile_error! LV_USE_OBJ_ID` | `lv_conf/lv_conf.h` : `LV_USE_OBJ_ID 1` + `LV_USE_OBJ_ID_BUILTIN 0` |
| `mise ERROR No version is set for shim: cargo` | Utiliser `export PATH="/home/sukoshi/.cargo/bin:$PATH"` |
| `EventCode` handler ne se déclenche pas | Le handler doit être **ZST** (pas de capture) — utiliser `on_with` |
| `RegistryFull` | Trop de `Handle` : réduire les handles gardés en statique |
| Écran noir | Vérifier `ZK_FB` (défaut `/dev/fb0`), bpp lû dans les logs au démarrage |
| Clavier mort | Aucun `/dev/input/event*` déclarant `KEY_ENTER` → checker `evtest` |
| Contraste fb 16 vs 32 bpp | Géré par `FbFlush::flush` (extension RGB565→XRGB8888) |
| Accents en tofu (□) avec TinyTTF | `LV_FS_DEFAULT_DRIVER_LETTER 0` → règles « lean » de `lv_fs_resolve_path` : **le 1er caractère du chemin est le driver letter**. `"/usr/…"` → letter `/` → aucun driver → ouverture échoue silencieusement → `font::ui()` = `None`. **Préfixer tous les chemins de `CANDIDATES` par `A:`** (65 = `LV_FS_POSIX_LETTER`) : `A:/usr/share/fonts/…` |
| Fond blanc / thème bleu par défaut | `lv_theme_apply` appelle `lv_obj_remove_style_all` ; nos styles posés **après** gagnent par ordre d'insertion. Si le fond reste blanc : le `bg_color` local n'est pas posé (ou est posé avant) — vérifier que `theme::apply` tourne **après** toute création LVGL et que le selector est `Part::MAIN` |
| `lvgl_rust::Error` refuse `.context()` | N'implémente pas `std::error::Error` → helper `fn gl<T>(r) -> anyhow::Result<T>` (`map_err(\|e\| anyhow!("{e:?}"))`), présent dans `ui/mod.rs` et `theme.rs` |
| `lvgl_rust::style::color` introuvable | Le module `style` est **privé** : `color::hex` est ré-exporté à la **racine** (`lvgl_rust::color::hex`) |
| `lv_obj_get_child` / `lv_label_set_text` / `lv_group_focus_obj` | Pas dans les wrappers → FFI direct `lvgl_rust::sys::…` (usage dans `diag_nav`) ; les constantes de touches sont `lv_key_t_LV_KEY_*` |
| Scroll clampé / pages masquées (ancien TabView) | **Sans objet depuis la refonte §13.1** (plus de TabView) : les pages sont maintenant masquées volontairement (`set_hidden`) et c'est le comportement voulu — seul l'écran courant est visible et défilable. L'astreinte d'alors (« ne jamais masquer une page », `set_tab_bar_size(28)`) concernait le défilement horizontal des onglets |
| Handlers LVGL qui veulent appeler LVGL | Interdit : `Owned::handle()` est `&self`, `Owned` n'a pas `as_ptr()`, `screen` emprunte `&mut Lvgl` → styles/labels posés **après** `drop(screen)` via handles ; depuis un handler : `e.lv().post(f, data)` |
| Deux apps sur le framebuffer | Interdit : tuer `zeromount-cardputer` **avec `SIGCONT` d'abord** (PID fils de `gh0st shell`, unité `app-zeromount-cardputer`) ; **ne jamais arrêter `zeromount-downloads.service`** (worker curl, unité séparée) |
| Zone de l'écran qui affiche le contenu d'une autre zone | **`FbFlush::flush` (mode Direct)** : `pixels` couvre tout l'écran → l'offset source doit être `y1 * stride + x1 * 2`. Sans `x1 * 2`, une flush partielle (`x1 > 0`, ex. `area=(310,34)-(313,157)`) recopie la colonne 0 à droite. Cf. journal 2026-11-30 (trouvé à l'époque sur l'onglet actif, mais le bug est indépendant de l'UI) |
| Tofu sur les accents (bis) | Même avec `font::ui()` = `Some`, le **thème LVGL par défaut applique `text_font` Montserrat (ASCII) à `theme->styles.scr`**, hérité par tout le sous-arbre → `theme::apply(screen, police)` pose la police locale **sur l'écran** après `lv_theme_apply` (insertion après = gagne), sinon tout reste en Montserrat. (À l'époque : `theme::style_tabview` — supprimé avec le TabView, le principe est le même) |
| Écriture dans `/dev/input/event*` sans effet | Depuis SSH, écrire des `input_event` dans le nœud evdev **n'est pas redistribué** aux lecteurs (et `uinput` exige root). Utiliser `ZK_KEYS` / `ZK_TAB` (§10.9) pour tester la navigation sans matériel |
| Écran de verrouillage pendant les tests | `gh0st.service` (systemd --user) verrouille au bout d'un moment et recouvre le framebuffer : les captures semblent « corrompues ». `systemctl --user stop gh0st.service` **pendant** le test, puis `start` à la fin |
| **Lignes grises horizontales (2 px, RGB (90,93,99)) sous les boutons, prises pour la barre de progression** | **Ombre de bouton du thème clair** : `LV_THEME_DEFAULT_DARK 0` → `styles.btn` pose `shadow_color=GREY #9E9E9E` `shadow_opa=50 %` `ofs_y=3` (gris @50 % sur surface à travers RGB565 = (90,93,99) exactement). **Fix** : `theme::button()` → `set_style_shadow_opa(0)`. Ne jamais re-chercher un scrollbar ni la barre là-dessus |
| Barre `lv_bar` invisible dans une rangée flex colonne | Le thème clair hérite d'un `pad_row` (intervalle entre enfants) de 8 px : bouton 22 + 8 + barre 5 = 35 > 27 px de contenu → la barre est poussée **hors de la rangée** (clippée). Fix : `set_style_pad_row(0)` sur la rangée. Repérer avec `lv_obj_get_child` + `lv_obj_get_coords` (à l'époque : offset du scroll TabView x ≈ +640 = 2 onglets × 320) |
| « Serveur: OFF » alors que le ZIM est bon, aucun message au journal | **`kiwix-serve` 3.7.0 a retiré `--nolocalpages`** (inconnu → exit 2 immédiat, notre stderr est dédié → process fantôme). Ne jamais ré-ajouter l'option ; en cas de doute : `kiwix-serve --help` sur la carte. Les plantages répétés remontent maintenant au journal (5 tentatives) |
| Téléchargement qui « plante » toute la bibliothèque / fichier `.zim` corrompu | `/var/lib` est à root : l'app tourne comme utilisateur normal → répertoire système **jamais créable**. Chemin = `default_lib_dir()` (`~/.local/share/zerokiwix`, `ZK_LIB` le remplace) + `ensure_parent()` avant écriture. Jamais deux tâches sur le même fichier : garde « Déjà en cours » dans `start_download` |

## 8. Commandes utiles

```sh
export PATH="/home/sukoshi/.cargo/bin:$PATH"
cargo build 2>&1 | grep -E "^error" -A10   # erreurs seules
cargo test                                   # tests unitaires (27 verts)
cargo build --release --target aarch64-unknown-linux-gnu
file target/aarch64-unknown-linux-gnu/release/zerokiwix   # vérif ELF ARM64

# Déploiement test (adresse SSH fournie par le propriétaire) :
scp target/aarch64-unknown-linux-gnu/release/zerokiwix <hote>:/tmp/zerokiwix
ssh <hote> 'pgrep -f "^/tmp/zerokiwix" | xargs -r kill'   # kill TOUJOURS à distance
ssh <hote> '/tmp/zerokiwix > /tmp/zk.log 2>&1 &'

# Capturer l'écran (320×170, RGB565, stride 640 → PNG) :
ssh <hote> 'cat /dev/fb0 > /tmp/fb.raw' && scp <hote>:/tmp/fb.raw /tmp/opencode/
# → script python PIL sous /tmp/opencode/ (raw RGB565 stride 640 → PNG)

# Mesures :
ssh <hote> 'grep VmRSS /proc/$(pgrep -f "^/tmp/zerokiwix")/status'
ssh <hote> 'cat /tmp/zk.log'

# Captures hors matériel (10 scènes × FR/EN, cf. §10.9) :
./target/debug/zerokiwix --demo home --png /tmp/opencode/zk-demo/home.png [--lang en] [--frames 300]

# AVANT un test : tuer zeromount-cardputer (SIGCONT d'abord) ;
# APRÈS le test : le relancer. Ne JAMAIS toucher à zeromount-downloads.service.
```

- Sur la carte, `/dev/fb0` et `/dev/input` demandent les droits adaptés
  (voir §10.5 — sudo avec mot de passe saisi à la demande, jamais de
  sudoers).

## 9. Journal des changements

| Date | Qui | Quoi |
|---|---|---|
| 2026-11-29 | LLM principal | Étape 1 complète (HAL, build ARM64 vérifié) + backend compilé ; `state.rs`/`app.rs`/`ui/` en cours (étape 2) ; ce fichier créé |
| 2026-11-29 | LLM principal | `coordination.md` créé ; `src/ui.rs` conservé comme placeholder compilable (restructuration `ui/` prévue étape 2) ; build + tests verts |
| 2026-11-29 | Claude (session `zeromount`) | Ajout de la **section 10** (intégration à la famille ZeroStack : logo, palette, polices, Z C F X, sudo/sandbox, `.deb`, matériel, interdits) et de l'**étape 5** ; aucun code modifié |
| 2026-11-29 | LLM principal | **Étape 2 finie** : `state.rs` (Cmd/UiMsg/files/état), `app.rs` (drain CMDQ + tiques 1 s/500 ms), `ui/` (TabView 4 pages), branchement `main.rs` ; build natif + aarch64 sans warning |
| 2026-11-29 | LLM principal | **Étape 3 codée** : `i18n.rs` (FR/EN, 3 tests), `ui/theme.rs` (palette §10.2, bandeau d'aide, surcouches), `ui/font.rs` (TinyTTF Noto CJK), alias clavier §10.4 (`keyboard.rs`, 4 tests), handlers TextArea, focus capturé sur surcouches ; **12 tests verts** ; ELF aarch64 strié **3,1 Mo** |
| 2026-11-29 | LLM principal | **Bugs corrigés** : (1) flush framebuffer en mode Direct — `src_base = y1 * stride` (l'écran restait ancien/vides) ; (2) `local_ip` prenait le champ 0 (=`lo` → 127.0.0.1) → champ **1**, parseur extrait + 4 tests ; (3) dépendances de build (`color::hex` racine, `gl()` helper, `lv_key_t_*`) |
| 2026-11-29 | LLM principal | **Test appareil #1** : déployé (`/tmp/zerokiwix`), **RSS 3504 kB** (budget 30 Mo ✓), fb 320×170 16bpp ouvert, 3 threads evdev en lecture, capture PNG. **Défauts observés** : tofu sur les accents (police TinyTTF non chargée → cause = chemin sans préfixe `A:`, cf. §7), thème Famicom non appliqué (fond blanc), et surtout le binaire tourne à ~100 % CPU **sans jamais redessiner** (le framebuffer garde l'ancien rendu, IP affichée = ancien bug) — **diagnostic en cours, étape 3 NON validée**. Aucun `strace`/`gdb` sur la carte |
| 2026-11-30 | Claude (session `zeromount`) | **Dépôt Git créé** (`git init -b main`, auteur `sukoshi1507`, `.gitignore` : `/target /dist /.mimocode *.deb`). 24 fichiers indexés, **aucun commit encore** : le propriétaire décide quand. Voir §11 |
| 2026-11-30 | Claude (session `zeromount`) | **Diagnostic externe du blocage à 100 % CPU** (lecture seule, rien modifié) : voir §12 |
| 2026-11-30 | LLM principal | **Blocage CPU résolu** (fix §12) : `LV_MEM_SIZE` 512 Ko + `LV_ASSERT_HANDLER` = message + `abort()` ; RSS 5652 kB |
| 2026-11-30 | LLM principal | **Tofu accents résolu** (2 causes) : (a) `font::ui()` ne marchait pas sans préfixe `A:` (corrigé, log prouve `fichier=Ok(19484784)`) ; (b) surtout, le **thème LVGL par défaut pose `text_font` Montserrat (ASCII) dans `theme->styles.scr`, hérité par le TabView** → `theme::style_tabview(tv, police)` pose police locale + fond sombre. `LV_USE_LOG 1` + `LV_LOG_PRINTF 1` activés dans `lv_conf.h` (rebuild déclenché par `rerun_if_changed`) |
| 2026-11-30 | LLM principal | **Fond blanc résolu** : `theme::page()` pose `bg_color BG` + `bg_opa 255` en style local sur chaque page ; `style_tabview` utilise `lv_tabview_get_tab_bar`/`get_content` (pas d'indices d'enfants) ; `style_input`/`style_row` pour le champ de recherche et les lignes (styles clairs du thème). Appels dépréciés `lv_obj_add_flag/has_flag` remplacés par `lv_obj_set_floating`/`lv_obj_is_hidden`/`lv_obj_set_scroll_on_focus` |
| 2026-11-30 | LLM principal | **BUG FLUSH (le plus important)** : en mode Direct, `FbFlush::flush` ne prenait pas `x1` en compte dans l'offset source — toute flush de zone (`x1 > 0`, cf. log `area=(310,34)-(313,157)`) recopiait la **colonne 0** du tampon à droite : l'onglet actif affichait le contenu du premier bouton au lieu du sien. Fix : `src_base = y1 * stride + x1 * 2`. Diagnostics de debug (`arbre`, `diag_fond`, dump barre) purgés ; traces `println!("[zk]…")` passées derrière la macro `zlog!` (`ZK_DEBUG`) |
| 2026-11-30 | LLM principal | **Navigation testée sans matériel** : injection evdev vers `/dev/input/event3` **inefficace** depuis SSH (le nœud écrit mais les lecteurs ne reçoivent rien) ; outils de test ajoutés §10.9 : `ZK_KEYS` (injection dans `KeyState` comme la thread evdev) et `ZK_TAB` (force l'onglet). **Étape 3 validée** : 4 pages rendues, navigation OK, RSS 5672-5804 kB, log propre. `gh0st.service` (session, écran de verrouillage gênant les captures) restauré après test, `zeromount-cardputer` relancé |
| 2026-11-30 | LLM principal | **Mode démo `--png` (§10.9) implémenté** : `src/demo.rs` (`MemFlush` = même logique de coordonnées que `FbFlush` sur tampon RGB565 320×170, encodeur PNG sans dépendance — 1er essai avec champs de chunk dans le mauvais ordre, CRC avant `type` : PNG illisible, corrigé), amorçage des statuts d'état, surcouches ouvertes via `lv.post` (chemin identique au clavier), `main.rs` branche le mode démo **avant** l'ouverture du framebuffer. 6 scènes × FR/EN régénérées et contrôlées : palette §10.2 conforme au pixel, rendu identique aux captures d'appareil. `cargo test` : 12 verts, build sans warning |
| 2026-11-30 | LLM principal | **sudo §10.5 implémenté** (fondation de l'étape 4/5) : `src/sudo.rs` porté de `zeromount` `root.rs` **sans helper** (`sudo -S -k -p ""` sur les commandes de l'app, mot de passe sur stdin + tampon vidé, `interpret` adapté aux sorties sudo/nmcli, tests portés : stdin+wipe, timeout, `NoNewPrivs`, garde-fou `--sudo`) ; `state.rs` : `Cmd::RootRun`, `UiMsg::NeedPassword(String)`, `RootPending{PowerOff,Wifi}` ; `app.rs` : flux poweroff (root direct / sandbox → message / sinon saisie), `root_run` (spawn_blocking + poll, `PasswordRefused` → re-saisie, tentative PAM ménagée si champ vide), Wi-Fi repli sudo si polkit refuse (`system::is_auth_error`, `wifi_connect` conserve maintenant le texte nmcli) ; UI : surcouche `PwUi` (champ `password_mode`, Échap partout, **erreur dans le titre en rouge** — le panneau 72 % faisait déborder « Annuler », passé à 80 %), scène démo `password` + `--sudo`. 21 tests verts, builds dev + aarch64 sans warning, captures `password.png`/`password_en.png` contrôlées (mesure pixel : panneau 17→152, bandeau d'aide dégagé). **Carte injoignable ce jour** : flux sudo non testé sur matériel |
| 2026-11-30 | LLM principal | **Point d'accès Wi-Fi (étape 4) implémenté** : `system/mod.rs` (`HOTSPOT_CON`, `HOTSPOT_SSID`, `WIFI_IFACE`, `hotspot_add_args/up_args/down_args/exists/active/up_seq/up/down`, `run_argv`, `run_seq`, `wifi_connect_args`, `parse_active`), bouton `on_hotspot` → `Cmd::Hotspot`, séquence sudo rejouable (`RootPending::Seq`). 3 tests → **24 verts** |
| 2026-11-30 | LLM principal | **Débordement de la page Système corrigé** (mesures au pixel sur `system.png`) : (1) `theme::HELP_H` 16 → **26** (vraie hauteur du bandeau : texte 20 + pad 2×2 + bordure 2) ; (2) **`lv_obj_class.height_def = LV_DPI_DEF`** → tout `lv_obj` nu fait 130 px par défaut : la rangée d'actions et les rangées de téléchargement repoussaient le contenu sous le bandeau → `set_height(22)` / `set_height(31)` ; (3) `theme::style_action_row()` (le thème par défaut y pose sa carte **blanche**) ; (4) ordre corrigé : actions **avant** la liste des réseaux (les lignes masquées sont exclues du flex). `HELP_H` corrigé profite à **toutes** les pages (marge basse du scroll). Diagnostic `diag_system()` (`ZK_DEBUG`) appelé par la démo. 14 captures régénérées (7 scènes × FR/EN), 24 tests verts, builds dev + aarch64 sans warning |
| 2026-11-30 | LLM principal | **Étape 4 finie — autostart arbitré** : **pas de unit systemd** (politique famille « no boot service any more (store policy) » + §10.5 pas de service permanent) ; l'app démarre via **APPLaunch** et son `.desktop` (§10.6). `ZK_FB`/`ZK_LIB`/`ZK_PORT` déjà en place |
| 2026-11-30 | LLM principal | **Logo §10.1** : `tools/make_logo.py` (structure du modèle `zeromount` : import de `zero()`/`tile()` sans exécuter le générateur famille) — motif **livre ouvert + zéro barré**, rose **`#ff5fa2`** ; produit `assets/logo/zerokiwix.svg`, `assets/images/zerokiwix{,_100,_80}.png`, `packaging/icon.png` (contrôlé visuellement) |
| 2026-11-30 | LLM principal | **Paquet `.deb` APPLaunch §10.6** : `packaging/build-deb.sh` (modèle zeromount) → `dist/Zerokiwix_0.1.0_rev1_arm64.deb` **1,17 Mo** (`dist/` ignoré par git) : `/usr/bin/zerokiwix`, `.desktop` `Exec=/usr/bin/zerokiwix --sudo sudo` + **garde-fou `grep` testé** (bloque sans le mot `sudo`), icône §10.1 dans `share/images/`, `README.md`+`copyright` dans `share/doc/zerokiwix/`, version lue dans `Cargo.toml`, `Depends: fonts-noto-cjk, kiwix-tools, curl, network-manager, sudo`. **`README.md` réécrit** (décrivait l'étape 1). **JA/ZH arbitrés non requis** (§10.3 : minimum FR+EN, Noto CJK couvre les titres). `LICENSE` (MIT) reste à ajouter par le propriétaire → le build prévient en stderr et écrit un `copyright` placeholder |
| 2026-11-30 | LLM principal | **Correctifs visuels (a–d) vérifiés au pixel** : (a) `theme::page()` pose `text_color TEXT` (le thème clair hérité grisait le texte des pages) ; (b) `style_action_row` renommée **`style_container`** — un `lv_obj` nu doit effacer la « carte » blanche du thème, quel que soit son rôle ; (c) **page Catalogue en 2 colonnes** (titre + taille à gauche, auteur/langue à droite — une seule ligne par entrée au lieu de 2) ; (d) `i18n::page_info` raccourci en `Page {page} — {count}`. Au passage : **onglet actif lisible** (`set_style_text_color(btn, TEXT, checked)` dans `style_tabview` — le thème clair ne distingue pas l'onglet courant), **libellé de bouton à largeur fixe** (`set_width(pct(100))` + centrage du texte APRÈS récupération du handle : un libellé plus long gardait sa largeur contenu et débordait), **rangées DL à largeur pleine** (`rm.set_width(pct(100))`), tofu **`⏸` → `‖`** dans `dl_paused` (glyphes absents de Noto CJK : `⏸ ▮ ❚ ✔ ☑ ▸ ⏵` — OK : `‖ ▶ ✓ ■ □ × ● ○ ⚠ ◀`), page Téléchargements resserrée (`pad_row 1`, rangée `pad_hor 2/pad_ver 1`, bouton `set_height(22)` + `pad_ver 0` après `button_label`). Captures régénérées, mesures pixel conformes |
| 2026-12-01 | LLM principal | **« Barre grise » de la page Téléchargements = ombre de bouton (diagnostic clos, au pixel)**. Symptôme : 2 lignes grises (90,93,99) à y56/57, y88/89, y120/121. **Cause racine** : LVGL est lié avec `LV_THEME_DEFAULT_DARK 0` → **thème clair** → `styles.btn` (LVGL `lv_theme_default.c`) pose `shadow_color=GREY #9E9E9E`, `shadow_width=DPX(3)`, `shadow_opa=LV_OPA_50`, `shadow_offset_y=DPX(3)` ; gris @50 % sur surface à travers RGB565 = exactement (90,93,99). La barre de progression n'y était pour rien. **Fix** : `theme::button()` pose `set_style_shadow_opa(0)` ; `theme::bar()` neuf (piste BG, indicateur accent §10.2, radius 2, sans ombre) appliqué aux `lv_bar`. **Second défaut trouvé au passage** : le `pad_row` (intervalle flex colonne) hérité du thème = 8 px poussait la barre hors de la rangée (22+8+5 = 35 > 27 contenu) → `rm.set_style_pad_row(0)` ; la barre se place alors à y56-60 (5 px) sous le bouton y34-55. Vérifié au pixel sur les 14 captures : **0 pixel d'ombre** (restes résiduels = antialiasing de texte, 1-9 px dispersés), barres 42 %/17 %/100 % conformes, 24 tests verts, builds dev + aarch64 sans warning. Tout le debug (barres masquées, styles rouge/vert, `zlog` `bar_value`/`render`, `diag_dl` + hit-test) **retiré** ; `diag_system()` reste sous `ZK_DEBUG` |
| 2026-12-01 | LLM principal | **Test appareil #2 — chaîne complète OPDS → DL → bibliothèque → kiwix-serve VÉRIFIÉE sur carte ; 4 correctifs ; un point ouvert (§5)**. **Correctifs** : (1) `LIB_DIR` `/var/lib/zerokiwix` → **`~/.local/share/zerokiwix`** (`default_lib_dir()`, repli `/tmp/zerokiwix-lib`) + `create_dir_all` au démarrage + `ensure_parent()` dans `Download::run` + test dédié — `/var/lib` est à root : sur installation fraîche **tous les téléchargements échouaient** (modèle : `zeromount` garde aussi ses données sous le home) ; (2) **`kiwix-serve` 3.7.0 a retiré `--nolocalpages`** → exit 2 instantané, stderr dédié → « serveur fantôme » (aucun process, aucun message) : option supprimée de `KiwixServer::start` ; (3) après 5 relances ratées, ligne au journal « Serveur : kiwix-serve a planté (5 tentatives) » (l'état fantôme était invisible dans l'app) ; (4) **garde anti double-téléchargement** dans `start_download` (double ENTER sur une ligne = deux `File` append sur le même chemin → ZIM corrompu) — trouvé en observant un `.zim` pousser anormalement vite. **Vérifié sur carte** (captures `zk-dev-*.png`) : recherche OPDS réelle (301 → `opds.library.kiwix.org`, `.zim.meta4` gérés), téléchargement complet **114 813 371 o zéro erreur**, bibliothèque + case à cocher au clavier, `curl 200` (5 053 o) sur `127.0.0.1:8080` avec le ZIM servi, « Serveur: ON » + IP, RAM 243 Mo, surcouche mot de passe ouverte depuis « Éteindre », 25 tests verts. **Point ouvert documenté dans §5** : la séquence pause/reprise n'a pas abouti (focus dévié — un ENTER a ouvert la surcouche via « Éteindre ») ; ordre de groupe, cadence d'injection (21 iters/touche), échantillonnage `diag_nav` (tous 100 iters) et `chemin` observés y sont consignés avec les hypothèses pour le LLM partenaire. `dist/*.deb` **obsolète** (rebâtir avant installation) |
| 2026-12-01 | Claude (session `zerostack`) | **Revue d'interface vs charte famille (lecture seule)** : palette, clavier, polices, FR/EN conformes ; écarts E1-E6 (barre de titre, structure en onglets, bandeau d'aide, composants, sélection, densité) consignés au **§13**, lien avec le point ouvert du focus (§5). **§11 corrigé** : commit initial `554b089` poussé, dépôt GitHub public créé. Aucun code modifié |
| 2026-12-01 | Claude (session `zerostack`) | **Décision du propriétaire : refonte de la structure** (menu + écrans à un seul but, barre de titre, pastilles d'aide, groupe de focus limité à l'écran, plus d'onglets). Cahier des charges et critères d'acceptation au **§13.1**. Aucun code modifié |
| 2026-12-02 | LLM principal | **Refonte §13/§13.1 codée** : `src/ui/mod.rs` réécrit (1580+ lignes) — `Screen` 7 écrans + pile de navigation (`goto`/`nav_back`/`quit`/`goto_screen_idx`), barre de titre (`update_title`, info colorée selon l'état), pastilles verbatim, `rebuild_group` (**groupe = écran courant seul** : `remove_all` + seuls objets visibles, surcouches d'abord, champ de saisie sur Recherche — règle 7 / clé du POINT OUVERT §5), `sync_markers` (▶ suit le focus, sélection mémorisée), `group_signature` (le groupe ne se refait que si la structure change), `refresh`/`render` (données seules, widgets créés une fois), `diag_nav`/`diag_system` (`ZK_DEBUG`). `theme.rs` palette zeromount + `floating()` ; `i18n.rs` : `screen_title`, menu, `pills`, `count_files`/`server`/`server_toggle`/`server_url`/`wifi_row`/`dl_paused`/`dl_done`/`dl_empty`/`onoff`, morts `search_btn`/`dl_row` retirés ; `demo.rs` 10 scènes (`Scene::screen()`) ; `main.rs` `goto_screen_idx`. **Correctifs au build** : `set_hidden` helper (pas d'`is_hidden` sur `ObjMut` — `lv_obj_set_hidden` est déjà un no-op), pages créées sans appel style dans la boucle, `scroll_on_focus(btn.upcast())`, `LAST_QUERY.0`, SAFETY sur `lv_obj_get_index`, textes des boutons de surcouche (`confirm_yes`/`confirm_no`/`close_btn`/`pw_ok` n'étaient pas posés — warnings de morts), `LAST_STRUCT` branché sur `group_signature`, titre « Téléchargements » 15 c. **Vérifié hors matériel** : build dev + cross aarch64 sans warning, **27 tests verts**, **20 captures `--demo`** (10 scènes × FR/EN) contrôlées à l'œil + au pixel (palette RGB565 conforme, 33 px d'anticrémage hors charte), `.deb` rebâti (1,20 Mo). **Critères device reportés** (appareil parti avec l'opérateur) : preuve groupe `ZK_DEBUG`, pause/reprise `ZK_KEYS`, RSS < 30 Mo. Rien committé (§11) |
| 2026-12-02 | Claude | **Espace libre (§10.7)** : `system::free_bytes` (`statvfs`, dépendance `libc` déjà dans l'arbre) ; `Download::run` refuse (`NoSpace`) si `Content-Length` (repli : taille du catalogue) + 64 Mo ne tient pas, **avant** de toucher au fichier. **Langue mémorisée (§10.3)** : `src/settings.rs`, `~/.local/share/zerokiwix/settings` (`ZK_CONFIG` le remplace), chargée avant `ui::build`. **Deux défauts corrigés** : le filtre de langue du catalogue (`LAST_QUERY.1`) ne suivait pas la bascule (`state::set_lang`) ; un slot en erreur ou terminé n'était jamais libéré (réessai impossible, « 4 téléchargements maximum » définitif) → `pick_slot`. **31 tests verts**, builds dev + aarch64 sans warning. **Non vérifié sur l'appareil**, non commité |
| 2026-12-02 | Claude | **JA et ZH-Hans ajoutés** (à la demande du propriétaire ; l'arbitrage « JA/ZH non requis » du §5 est périmé) : `i18n.rs` réécrit en quatre langues (`Lang::{Fr,En,Ja,Zh}`, filtre catalogue `fra/eng/jpn/zho`), messages du backend et de `sudo` sortis du code, unités `o/Ko` en FR et `B/KB` ailleurs. **Formes chinoises** : TinyTTF n'ouvre que la variante 0 (JP) d'une collection ; en chinois, `font.rs` projette le `.ttc` en `MAP_PRIVATE`, redirige la 1ʳᵉ entrée vers la variante SC (index 2) et échange la police à chaud. `LV_MEM_SIZE` 1 Mo, cache TinyTTF 128 glyphes. **Hors matériel** : 33 tests, builds dev + aarch64 sans warning, 40 captures, bascule à chaud identique au pixel à un démarrage en chinois, pic mémoire x86 ≈ 11-12 Mo en démo. **Non vérifié** : RSS et rendu sur l'appareil, relecture des traductions par un locuteur ; pas de saisie JA/ZH. Détails d'erreurs techniques (contextes `anyhow`) encore en français. Non commité |
| 2026-12-02 | Claude | **Test appareil de la version 4 langues.** **Défaut corrigé** : Entrée dans la recherche lançait seule un téléchargement (le `TextArea` valide à l'appui, l'écran change, le relâchement « clique » la ligne focalisée ; reproduit sur carte) → `ignore_held_key()` dans `rebuild_group`. Explique sans doute l'ancien POINT OUVERT du §5. **`ZK_KEYS` corrigé** : durées en temps (150/350 ms), le comptage en itérations perdait des touches (2 échecs sur 14, puis 16/16). Compteur « en cours » : les slots en erreur n'y sont plus. **Vérifié sur carte** : 40 captures `--demo` identiques au pixel au PC ; groupe de focus = écran courant (Accueil 6, Recherche 1, Catalogue 12, Téléchargements 1) ; pause 8 s (taille figée) puis reprise ; reprise après redémarrage (début du fichier inchangé) ; langue mémorisée ; refus faute d'espace (tmpfs 42 Mo) ; RSS ≈ 6 Mo (fr/ja), ≈ 10 Mo (zh). Critères device §13.1 n° 3 et 4 remplis. **Non vérifié** : clavier physique, extinction/point d'accès via `sudo`, `.deb` via APPLaunch. **Corrigé ensuite** : un `.zim` incomplet apparaissait dans la bibliothèque → écriture dans `.zim.part`, renommé une fois complet. Commité et poussé à la demande du propriétaire |
| 2026-12-02 | Claude | **Écrans « démo » (demandes du propriétaire)** : (1) l'aide devient une démo demoscene plein écran avec musique (`ui/intro.rs`, effets et morceau de `zerostack-cardputer3d` v0.2.0, 5 scènes / 32 mesures) ; (2) la page Téléchargements devient une scène 3D (cubes rebondissants sur champ d'étoiles, état = couleur/mouvement) avec un **nouveau morceau** (`music.rs`, 16 mesures, 126 bpm). Le canevas (`ui/stage.rs`, couche du dessus) recouvre les lignes LVGL, qui restent le groupe de focus. **Effets et son recréés factorisés dans `crates/zerostack-fx`** (sans LVGL, couleurs en paramètre) à la demande du propriétaire ; les verser dans `zerostack-cardputer3d` reste à décider (autre dépôt, non touché). **Règle** : tout nouvel effet ou voix réutilisable va dans cette crate. (3) Catalogue : ligne Langue en haut ; Entrée sur un résultat ouvre Téléchargements (les téléchargements partaient mais rien ne le montrait) ; focus sur le premier résultat à l'arrivée de la liste. (4) `compat.rs` : `atan2f` local, sinon `GLIBC_2.43` absent sur la carte ; `build-deb.sh` refuse tout symbole > 2.41. **Vérifié sur carte (touches simulées)** : aide et téléchargements affichés, `pw-cat` lancé puis arrêté à la fermeture, M, pause/reprise, téléchargement réel en `.part` dans un dossier de test ; CPU ≈ 30 % d'un cœur (aide), ≈ 27 % (téléchargement + 3D + son), RSS ≈ 10-11 Mo. **Non vérifié** : le son à l'oreille, clavier physique, lancement via APPLaunch avec le `.deb`. |
| 2026-12-02 | Claude | **Téléchargements persistants (demande du propriétaire, « les deux »)**. `download/jobs.rs` : un processus `zerokiwix --worker <dest>` par fichier, lancé par `systemd-run --user --collect` (unité **temporaire**, repli : groupe de processus à part) ; suivi par fichiers `.job`/`.status`/`.lock` (verrou `flock`) à côté du `.part`. Pause = arrêt du travailleur, reprise = `Range`. Liste (8 lignes, 4 actifs) reconstruite depuis le dossier, `D` deux fois = effacer (jamais un `.zim` complet), anciens `.part` sans fiche retrouvés par `catalog/v2/entries?name=`. Compteur sur la ligne d'accueil. Règle : **tout téléchargement passe par un travailleur**. Vérifié : tests, travailleur complet en local (fichier identique) ; sur carte, sans interface : le travailleur survit à l'arrêt de l'unité qui l'a créé, second travailleur refusé, RSS ≈ 5 Mo ; l'environnement de l'app lancée par APPLaunch (cgroup `gh0st.service/app-zerokiwix`) fournit `XDG_RUNTIME_DIR` et le bus utilisateur. **Non vérifié sur carte** : le parcours complet dans l'interface (fermer/rouvrir, pause, reprise, `D`, ancien `.part`), car le propriétaire utilisait l'appareil. |
| 2026-12-02 | Claude | **Défaut signalé par le propriétaire : serveur « lancé » mais injoignable.** Cause constatée sur carte : le lanceur (`gh0st shell`) met en `SIGSTOP` le groupe de processus d'une app en arrière-plan ; `kiwix-serve`, enfant, restait en écoute sans répondre (état `T`). Correctif : `kiwix-serve` dans une unité systemd temporaire `zerokiwix-serve-<port>.service` (repli : enfant dans un groupe à part), reprise à la réouverture, arrêtée par « Arrêter » ou en quittant. **Piège à retenir : tout ce qui doit vivre app en arrière-plan sort du groupe de l'app.** Vérifié sur carte sans interface (port 8099) : page HTTP 200 faux lanceur gelé puis arrêté, 200 → arrêt propre, RSS ≈ 25 Mo avec wikiquote. **Confirmé ensuite par le propriétaire** avec le paquet installé : la page répond. Non vérifié explicitement : reprise du serveur à la réouverture après une fermeture forcée. |
| 2026-12-02 | Claude | **Version 0.9.0, publiée à la demande explicite du propriétaire** (tag `v0.9.0` + release GitHub avec le `.deb`) — l'interdiction de tag/release antérieure est levée pour cette version ; **`czdev publish` reste interdit**. `crates/zerostack-fx` **versée dans la crate commune** `zerostack-cardputer3d` **v0.3.0** (demande du propriétaire ; commit + tag poussés dans ce dépôt) et supprimée ici ; **tout effet réutilisable s'ajoute désormais là-bas**. Traductions JA/ZH **validées par le propriétaire** (la réserve « non relues » est levée). README réécrit en entier, captures `docs/ecrans.png` (mode démo). |
| 2026-12-02 | Claude | **Interface alignée sur ZeroCart (demande du propriétaire)** : palette « Famicom » des sœurs (valeurs prises dans `zerotier`, MIT ; rien copié de `zerocart`), cadre rouge à coins jaunes (aussi sur les démos), accueil en **6 tuiles à icônes** (pixel art original, `ui/icons.rs`, `ui/home.rs`), icônes dans la barre de titre et les listes. **Remplace §13.1 règle 4** (palette zeromount) ; le rose reste sur la seule icône du lanceur. Sur l'accueil, haut/bas deviennent des directions (`keyboard::GRID_MODE`). Les barres « copper » gardent les couleurs fixes de la crate commune. |
| 2026-12-02 | Claude | **Préparation du CardputerZero AppStore** (demande du propriétaire) : `app-builder.json` (`zerokiwix`, code `ZKWX`, libre à cette date), `screenshots/` EN+FR (`tools/screenshots.sh`, données de démo selon la langue), `docs/store.md` (décisions ouvertes, plan de la vidéo, procédure), `CHANGELOG.md`. **Rien publié ; `czdev publish` reste réservé au propriétaire.** Scripts de validation du store **lus mais non exécutés**. Vidéo prévue par le propriétaire le 2026-12-03. |
| 2026-12-02 | Claude | **Version 1.0.0** à la demande du propriétaire (« tout sauf la publication ») : version montée, commit, push, tag `v1.0.0`, release GitHub avec le `.deb`. **Store non publié** (`czdev publish` non lancé) ; vidéo à faire par le propriétaire. |
| 2026-12-03 | Claude | **1.0.1**, commit, tag et release à la demande du propriétaire. La vidéo du propriétaire montrait des téléchargements en ERREUR (coupures réseau). Le travailleur réessaie seul (état `retry`, 2→60 s, 20 échecs sans progrès au plus), coupe un flux muet après 60 s, messages courts ; ligne **Langue** en tête de Système. 55 tests ; sur la carte : reprise après coupure contre un serveur local, affichage « Réseau… », changement de langue (touches simulées). Non vérifié : vraie coupure Wi-Fi, flux figé, installation du paquet. Vidéo : contient le GPS, copie nettoyée dans `dist/` (voir `docs/store.md`). **Store non publié.** |
| 2026-12-03 | Claude | **Publication au store** à la demande du propriétaire : `czdev publish` de la 1.0.1, PR https://github.com/CardputerZero/packages/pull/1257 (CI `validate` réussie). Première version : attend la vidéo en commentaire (copie sans GPS `dist/zerokiwix-demo.mp4`, déposée par le propriétaire) puis la fusion par un mainteneur. |
| 2026-12-03 | Claude | **Gh0st OS 0.6.0 : `--sudo sudo` retiré de `Exec`** (et le garde-fou de `build-deb.sh`) : l'OS ne sort plus aucune app du bac à sable sur ce critère. Message et README renvoient à Réglages > Apps > ZeroKiwix > Isolation désactivée. **Vérifié sur carte par le propriétaire** : le paquet `1.0.1-rev2` fonctionne ; `sudo -S` isolation désactivée confirmé sur ZeroMount. Commit et push sans release ni store (pas encore prêt). |
| 2026-12-15 | Claude | **1.1.0** : revue de code (`REVIEW.md`) traitée en entier. Rendu au repos réduit (message `Changed` dédupliqué, IP en cache 30 s, liste des téléchargements 5 s au repos), `stop`/`discard` vérifient le PID (`/proc/<pid>/cmdline`) et ne suppriment rien sous un travailleur vivant, place libre réservée entre processus (`download/space.rs`, fichiers `.reserve` sous flock du dossier), serveur relancé quand on coche un ZIM (`ZIM_SETTLE` 1,5 s), journaux par écran (`Channel`, 20 s), erreurs traduites (`i18n::Step`), `ui/mod.rs` en 6 fichiers, démo derrière `--features demo`, CI, `rustfmt.toml`, dépendance épinglée au commit `fc0c72d`. **À savoir** : un `AtomicU64` statique ne peut pas partager la place (processus distincts) ; les `drop` « volontaires » de `ui` étaient inutiles ; `gh0st.rs` diverge déjà de `../ZeroFlipper` (`tools/check-gh0st.sh` le dit) ; la CI n'a pas été exécutée. Essais sur la carte (version extraite avec `dpkg-deb -x`, `gh0st.service` arrêté puis relancé) : 150 Go refusés à deux, réservation périmée ignorée après SIGKILL, pause puis reprise puis D D sans retour de la ligne, serveur qui suit les cases (career+life → life → rien), repos sur l'Accueil 0,35 % d'un cœur contre 0,55 % pour la 1.0.3 (RSS 6 Mo). |

## 10. Intégration à la famille ZeroStack (OBLIGATOIRE)

Zerokiwix est le 6ᵉ projet de `/home/sukoshi/Documents/githubsuko/zerostack/` (frères : `zeromount`, `zerotag`,
`zerocart`, `zerotier`, `zeroptimize`). **Chaque frère est un dépôt Git indépendant** : tu peux **lire** leurs fichiers
et **copier** du code ou des assets (même propriétaire, licence MIT pour `zeromount`/`zerotier`/`zerotag`/`zeroptimize` ;
`zerocart` est GPL-3.0 : ne rien copier de `zerocart`). **Ne modifie jamais un autre dépôt** et n'y ajoute pas de
chemin relatif `../` dans `Cargo.toml` (un clone propre casserait) : si tu veux du code partagé, c'est un crate git
épinglé par tag (voir `zerostack-cardputer3d`).

> **Écart assumé : LVGL.** Les frères dessinent en **rendu logiciel 320×170 sans LVGL** ; Zerokiwix a choisi LVGL 9
> (§3). **Ne change pas ce choix.** Mais l'apparence, la navigation, les polices et le paquet doivent rester ceux de la
> famille. Ce que les frères font en code (`canvas`, `style.rs`) se refait ici en styles LVGL.

### 10.1 Logo et icône (à générer, pas à dessiner à la main)

- Générateur de la famille : `../zerostack-logos/make_logos.py` (tuile sombre à dégradé, grille, **zéro barré** au centre,
  **une couleur d'accent par app**). Couleurs déjà prises : cyan `#3de8ff` (zerocart), vert `#4dff9a` (zerotag),
  orange `#ff6a3d` (zerotier), violet `#c58bff` (zeroptimize), jaune `#ffd23d` (zeromount).
  **Prends une couleur libre** pour Zerokiwix, par ex. rose `#ff5fa2` (ou autre, mais distincte et lisible sur fond sombre).
- **Modèle à suivre** : `../zeromount/tools/make_logo.py`. Il importe `zero()` et `tile()` du générateur de la famille
  **sans le lancer** (`src.split("# ---- ZeroCart")[0]` + `exec`), dessine le motif de l'app (là : une clé USB) et produit
  `assets/logo/zeromount.svg`, `assets/images/zeromount{,_100,_80}.png` et `packaging/icon.png`. Copie ce script en
  `tools/make_logo.py`, remplace le motif par un **livre / globe + zéro barré** (thème Kiwix : savoir hors-ligne) et
  produis `assets/logo/zerokiwix.svg`, `assets/images/zerokiwix{,_100,_80}.png`, `packaging/icon.png`. Nécessite `rsvg-convert`.
- Ne touche pas à `../zerostack-logos` (autre dossier) : ajoute ton logo chez toi. Le propriétaire l'y intégrera.

### 10.2 Style visuel « Famicom » et palette

> **Remplacé sur le fond/les surfaces par la refonte §13.1 règle 4 (2026-12-02)** :
> `theme.rs` utilise maintenant la palette **zeromount** complète (`BACKGROUND #0e1116`,
> `SURFACE #161b24`, `BAR #0a0d12`, `BORDER #38445a`, `DIM #9aa5b8`, `SELECTED_ROW #16253d`,
> `INSET 4`, `BAR_H/FOOT_H/ROW_H 18`) + primaire rose `#ff5fa2`. Les valeurs ci-dessous restent
> valables pour le **texte/accent/warn/ok/err** (inchangés par la refonte).

Valeurs lues dans `../zeromount/crates/zeromount-ui/src/style.rs` (écran **320×170**, fond sombre, pas de dégradé lourd) :

| Rôle | Valeur |
|---|---|
| Texte | `#e9eef7` |
| Accent (liens, sélection) | `#3d9bff` |
| Primaire (titres, boutons, jaune ZeroMount) | `#f3c93a` — pour Zerokiwix, remplace par ta couleur d'accent du logo |
| Avertissement | `#ff8a4d` |
| OK / succès | `#7fd48a` |
| Erreur | `#e88080` |

Lis `style.rs` et `widgets.rs` (lignes de liste avec valeur à droite, barre de progression, pastilles de touches dans
le bandeau d'aide en bas : `[Enter] reprendre  [Esc] retour`) et reproduis **la même structure d'écran** : titre en
haut, liste au milieu, **bandeau d'aide en bas avec les touches**. Un écran = un seul but, peu de texte. Définis les
couleurs en **un seul endroit** (`src/ui/theme.rs`) et fais-y référence partout.

### 10.3 Polices et langues

- Les frères chargent **Noto Sans CJK** du système (`fonts-noto-cjk`, dépendance du paquet) :
  `/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc` (et `-Medium`, `-Bold`), repli
  `/usr/share/fonts/noto-cjk/…` (voir `../zeromount/crates/zeromount-ui/src/font.rs`). Gh0st OS n'en fournit que
  Regular et Bold.
- Pour LVGL : activer **TinyTTF** (`LV_USE_TINY_TTF 1`, `LV_TINY_TTF_FILE_SUPPORT 1`) et créer les polices depuis ces
  chemins (même ordre de recherche). **Mesure le RSS** : le budget de 30 Mo est ferme ; si TinyTTF + CJK le dépasse,
  limite le cache glyphes (`lv_tiny_ttf_set_size`, `LV_TINY_TTF_CACHE_*`) ou génère des polices bitmap réduites avec
  `lv_font_conv` (FR/EN seuls = jeu latin ; JA/ZH plus lourds). Note dans le journal ce que tu as mesuré.
- Langues : la famille propose **FR, EN, JA, ZH-Hans** (ZeroMount : FR/EN pour l'instant, JA/ZH « pas fait »). Minimum
  attendu ici : **FR + EN**, chaînes dans **un seul module** (`src/i18n.rs`, une table par langue, jamais de texte en dur
  dans les écrans), langue choisie dans les réglages et mémorisée. Les titres d'articles Kiwix peuvent être en JA/ZH : la
  police doit donc couvrir le CJK **au moins pour l'affichage des titres**.

### 10.4 Clavier : on ne doit pas avoir à utiliser Fn

Le clavier du Cardputer a 3 couches (base, Sym, Fn) ; les flèches sont sur Fn. **Règle de la famille** (demande du
propriétaire, appliquée dans `zeromount`, `App::on_key` / `nav_alias`) :

| Touche | Action |
|---|---|
| **Z** / **C** | gauche / droite |
| **F** / **X** | haut / bas |
| `;` et `.` | haut / bas (touches des flèches, sans Fn) |
| Entrée / Échap | valider / retour |
| `H` | aide de l'écran |

- Les flèches « vraies » (Fn) **restent valables** en plus.
- **Exception : dans un champ de texte** (`TextArea`, mot de passe Wi-Fi, recherche), Z C F X sont de **simples lettres** :
  l'alias ne s'applique que hors saisie.
- Dans `src/hal/keyboard.rs`, ajoute ces alias à `map_key` (aujourd'hui `KEY_UP/DOWN/LEFT/RIGHT` seulement) en
  consultant l'état « un champ de texte a le focus » avant de les convertir.
- **Le lanceur APPLaunch garde `/dev/input/event3` ouvert** : en dehors de l'app, un autre lecteur ne reçoit rien. Teste
  les touches **dans** l'app (affiche le dernier code reçu dans un écran de debug). Ne cherche pas à « corriger » ça.
- Détails du clavier (table officielle de la couche Sym, détection appui long) : `../zeromount/crates/zeromount-core/src/input.rs`.

### 10.5 Droits, sandbox et `sudo` (Gh0st OS)

Cible réelle : **Gh0st OS** (Debian 13, glibc 2.41), qui lance chaque app dans un **bwrap** avec `NoNewPrivs=1`
(`sudo` y est inutilisable). **Depuis Gh0st OS 0.6.0, aucun mot de la ligne `Exec` n'en fait sortir l'app** : seul
l'utilisateur le peut (Réglages > Apps > ZeroKiwix > Isolation désactivée).

- Zerokiwix a besoin de droits root pour : `poweroff`, `nmcli` (Wi-Fi selon la configuration polkit), éventuellement
  `/dev/fb0` et `/dev/input`. **N'ajoute jamais de règle sudoers.** Modèle à suivre : `../zeromount/crates/zeromount-core/src/root.rs`
  (`sudo -S -k -p ""`, mot de passe saisi sur l'appareil, gardé **en mémoire seulement** et effacé, jamais stocké).
- `kiwix-serve` lui-même **ne demande pas root** : lance-le comme l'utilisateur, jamais via sudo.
- Pas de **service en arrière-plan** permanent (règle de la famille) : `kiwix-serve` est un enfant de l'app, arrêté proprement
  à la sortie. Si une tâche doit survivre à l'app (ex. téléchargement d'un gros `.zim`), fais comme `zeromount` :
  un **worker** lancé par `systemd-run --user --unit=…` (voir `../zeromount/crates/zeromount-core/src/download.rs`),
  qui dialogue avec l'app par de petits fichiers JSON. **À évaluer** : un `.zim` complet (Wikipédia) fait des dizaines de
  Go, un téléchargement qui meurt avec l'app est inacceptable (c'est exactement le bug qu'a eu ZeroMount).
- Téléchargements HTTP : `zeromount` utilise le binaire **`curl`** (pas un client Rust) car un binaire statique glibc ne
  résout pas les noms de façon fiable sur un appareil avec une autre glibc. **Ton `reqwest` (rustls) a le même risque de
  DNS si tu lies en statique glibc** : teste la résolution **sur l'appareil**, pas seulement le build ; sinon passe
  par `curl` avec reprise (`-C -`).

### 10.6 Paquet `.deb` au format APPLaunch

Copie `../zeromount/packaging/build-deb.sh` (script `sh`, sortie `dist/Zerokiwix_<version>_rev1_arm64.deb`) et adapte :

- binaire dans `/usr/bin/zerokiwix` ; `.desktop` dans `/usr/share/APPLaunch/applications/zerokiwix.desktop` avec
  `Exec=/usr/bin/zerokiwix`, `Icon=share/images/zerokiwix.png`,
  `Categories=Education;Utility;` ; icône dans `/usr/share/APPLaunch/share/images/` (générée au §10.1) ;
- `README.md` et `LICENSE` (MIT) dans `/usr/share/doc/zerokiwix/` ;
- `DEBIAN/control` : `Architecture: arm64`, `Maintainer: sukoshi1507 <17269210+sukoshi1507@users.noreply.github.com>`,
  `Depends: fonts-noto-cjk, kiwix-tools, curl, network-manager` (vérifie les noms de paquets réels sur Debian 13 ;
  `kiwix-serve` est dans `kiwix-tools`) ;
- **version** lue dans `Cargo.toml` ; **ne jamais commiter `dist/`** ;
- l'icône `packaging/icon.png` et `app-builder.json` (fiche du CardputerZero Store) ne sont à produire **qu'en fin de
  projet** ; **ne lance jamais `czdev publish`** : seul le propriétaire décide de publier.

### 10.7 Matériel (faits vérifiés sur l'appareil, ne pas redéduire)

Source : `../zerostack-cardputer3d/docs/hardware.md`. Ce qui touche Zerokiwix :

- **Le sélecteur HOST/SLAVE** (curseur au-dessus du port USB-A) **ne peut pas être lu par logiciel**. Le hub USB et la puce
  Ethernet restent listés dans les deux positions. Si tu veux détecter « un ordinateur est branché », seul l'état du
  contrôleur UDC (`configured`/`suspended`) est fiable. **Zerokiwix n'a normalement pas besoin d'USB gadget**, ne t'y mêle pas.
- En **SLAVE**, le hub est coupé : **USB-A, réseau filaire et USB-C1 ne marchent plus**, le Wi-Fi si. Si tu proposes un clavier
  ou une clé USB externes, rappelle-le à l'utilisateur.
- **Mémoire** : 512 Mo au total (voir budget §1). Mesure le RSS sur l'appareil avec `grep VmRSS /proc/$(pidof zerokiwix)/status`.
- **Stockage** : les `.zim` vont sur la carte SD ; vérifie l'espace libre **avant** un téléchargement (`statvfs`, marge 64 Mo,
  comme `enqueue` dans `download.rs` de `zeromount`) et affiche un message clair.

### 10.8 Ce qui ne doit JAMAIS entrer dans ce dépôt

- Les **photos du fabricant** de `../cardputer-reference/photos/` : références privées, **ni commit, ni paquet**.
- Aucun texte, nom ou clin d'œil privé repris d'un autre projet de la famille (seulement du code et des assets génériques).
- **L'adresse IP de l'appareil de test, mots de passe, e-mail personnel** : jamais dans le code, la doc ou un commit. Demande
  l'adresse au propriétaire (SSH désactivé par défaut sur Gh0st OS, avahi aussi).
- Auteur des commits : `sukoshi1507 <17269210+sukoshi1507@users.noreply.github.com>` (comme les autres projets).

### 10.9 Tests avant de déclarer une étape finie

Les frères sont **testés à un niveau élevé** (`zeromount` : ~80 tests, captures d'écran reproductibles, essais sur l'appareil).
Reprends l'esprit :

- Chaque module non graphique a des **tests unitaires hors-ligne** (OPDS, reprise de téléchargement, scan `.zim`…).
- Un mode **démo sans matériel** qui rend un écran dans un PNG (`zerokiwix --demo <scène> --png out.png`) permet de
  contrôler chaque écran, FR et EN, sans l'appareil : regarde le PNG. Pour LVGL, rends dans un tampon mémoire avec le
  même `Flush` que le framebuffer et écris le PNG. **Implémenté** (`src/demo.rs`) : scènes `home`, `library`, `search`,
  `catalog`, `downloads`, `server`, `system`, `help`, `confirm`, `password` (depuis la refonte §13.1 — les surcouches
  `help`/`confirm`/`password` s'ouvrent sur leur écran d'origine via `Scene::screen()`), langue `--lang fr|en`, nombre
  d'itérations `--frames` (défaut 300) ; encodeur PNG maison sans dépendance ; les captures se regénèrent en
  `./target/debug/zerokiwix --demo <scène> --png /tmp/opencode/zk-demo/<scène>.png`.
- Teste **sur l'appareil** (le propriétaire fournit l'adresse) : démarrage, RSS, clavier, un vrai `kiwix-serve`, un
  téléchargement interrompu puis repris. **Dis explicitement ce qui n'a pas été vérifié sur l'appareil.**
- **Sans matériel** (§10.9, Variables d'environnement inactives en usage normal) :
  - `ZK_DEBUG=1` : traces `println!` (macro `zlog!`) — sans elle, le log est vide ;
  - `ZK_KEYS=9,9,9` : codes LVGL injectés dans `KeyState` appui/relâchement comme la thread evdev
    (9 = `LV_KEY_NEXT`, 11 = `LV_KEY_PREV`, 19 = droite, 20 = gauche, 17 = haut, 18 = bas, 10 = ENTER, 27 = ESC) ;
  - `ZK_TAB=0..6` : force l'écran affiché (index `i18n::S_*`, pile `[Accueil, écran]`) à l'itération 50 (contrôle le rendu d'un écran sans simuler toute la navigation) ;
  - `ZK_FB` : chemin du framebuffer (défaut `/dev/fb0`).

## 11. Dépôt Git (créé le 2026-11-30)

Le dossier est maintenant un dépôt Git (branche `main`). **Ne relance pas `git init`** et ne change pas l'auteur.

- Auteur déjà configuré dans le dépôt : `sukoshi1507 <17269210+sukoshi1507@users.noreply.github.com>`.
  Pas de nom ni d'e-mail personnels dans les commits.
- **Mis à jour le 2026-12-01 (par Claude, session `zerostack`, à la demande du propriétaire)** : le **commit initial existe**
  (`554b089`, « Initial commit: Zerokiwix 0.1.0 ») et il est **poussé** sur `origin/main`. Ne pas réécrire cet historique.
  Pour la suite : **ne commite et ne pousse pas** tant que le propriétaire ne l'a pas demandé. Tu peux utiliser `git status` /
  `git diff` pour voir ce que tu as changé (tout ce qui est modifié après `554b089` apparaît comme modification non commitée).
- **Ne jamais ajouter** : `target/`, `dist/`, `*.deb`, `.mimocode/` (déjà ignorés), les photos de `../cardputer-reference`,
  l'adresse IP de l'appareil de test, des mots de passe, des captures d'écran d'un autre projet.
- **2026-12-02 (Claude, à la demande du propriétaire)** : fichier `LICENSE` (MIT) ajouté, refonte §13.1 **commitée et poussée**
  sur `origin/main`. Les mentions « rien committé » et « `LICENSE` à ajouter » ailleurs dans ce fichier sont **périmées**.
  La règle reste : pas de nouveau commit ni push sans demande du propriétaire.
- Dépôt GitHub créé le 2026-12-01 : `https://github.com/sukoshi1507/zerokiwix` (**public**, comme les autres projets).
  **Toujours valable : jamais de `czdev publish`, de tag ni de release** avant la fin du projet (voir §5, étape 5 : `app-builder.json`
  et le Store « uniquement en fin de projet »). `app-builder.json` et `CHANGELOG.md` n'existent pas encore.

## 12. Diagnostic externe du « 100 % CPU sans redessiner » (2026-11-30, par Claude, session `zeromount`)

> **RÉSOLU (LLM principal, 2026-11-30)** : `LV_MEM_SIZE (512 * 1024)` +
> `LV_ASSERT_HANDLER` = `fprintf(stderr); abort();`. `[zk] boucle it=1` au
> démarrage, RSS 5672-5804 kB. L'hypothèse ci-dessous (pool LVGL plein →
> `while(1)`) était la bonne. À garder : `LV_USE_LOG 1` + `LV_LOG_PRINTF 1`
> restent activés dans `lv_conf.h` (le rebuild LVGL se déclenche par
> `rerun_if_changed(lv_conf.h)`), le journal reste propre hors warnings.

**Ce que j'ai observé sur l'appareil** (processus `zerokiwix` en cours, `top -H` + `/proc/<pid>/task/*`) :

- Le **fil principal** est à **~90 % CPU, 100 % en espace utilisateur** (`utime` élevé, `stime` ≈ 0), état `R`.
  Les 3 fils evdev dorment normalement (`wchan=evdev_read`). RSS 3,6 Mo.
- Le journal `/tmp/zk.log` s'arrête sur **`[zk] build_system: avant create`** : jamais de « create OK », jamais de
  « build OK », jamais de `boucle it=…`.

**Conclusion : le blocage n'est PAS le flush du framebuffer ni le thème.** Le programme ne **sort jamais de
`ui::build`** : il boucle dans le premier `Label::create(&mut p)` de la 4ᵉ page (Système), donc la boucle LVGL de `main.rs`
n'est **jamais atteinte** et rien n'est dessiné (c'est pour ça que le framebuffer garde l'ancien rendu).
Les pages Bibliothèque, Catalogue et Téléchargements, construites avant, passent.

**Cause la plus probable (hypothèse à vérifier, non prouvée) : le tas LVGL est plein.** `lv_conf/lv_conf.h` :
`LV_USE_STDLIB_MALLOC = LV_STDLIB_BUILTIN` avec **`LV_MEM_SIZE 65536` (64 Ko)**. Ce pool unique doit contenir les ~90 widgets,
leurs styles, **et la police TinyTTF** (glyphes en cache, kerning). Quand `lv_malloc` échoue, LVGL passe par
`LV_ASSERT_MALLOC` (activé : `LV_USE_ASSERT_MALLOC 1`) dont le handler **par défaut est `while(1);`** : c'est une boucle
infinie silencieuse en espace utilisateur, exactement le symptôme (90 % CPU, plus aucun journal, même pas une erreur).
Cela tombe à la 4ᵉ page parce que c'est là que le pool déborde.

**Vérification en une minute :** dans `lv_conf/lv_conf.h`, passer à `LV_USE_STDLIB_MALLOC LV_STDLIB_CLIB` (LVGL utilise alors
le `malloc` du système : le budget de 30 Mo de RSS le permet largement) **ou**, plus prudent, `LV_MEM_SIZE (512 * 1024)`.
Reconstruire, relancer : si `[zk] boucle it=1` apparaît, c'est la cause. Dans ce cas, **mesure ensuite le RSS** (§10.3/§10.7)
et note-le dans le journal.

**À faire aussi pour ne plus perdre de temps avec ce genre de blocage :**

1. Remplacer le `while(1)` des assertions par un **abort avec un message** : `#define LV_ASSERT_HANDLER_INCLUDE`/
   `LV_ASSERT_CUSTOM_INCLUDE` vers un petit en-tête qui définit `LV_ASSERT_HANDLER` en appelant `abort()` (avec
   `panic = "abort"` le journal montrera la sortie). Ainsi un échec de `lv_malloc` fait **planter bruyamment** au lieu de tourner.
2. Garder les `println!("[zk] …")` de phase tant que l'étape 3 n'est pas validée, puis les passer derrière `ZK_DEBUG`.
3. Pour diagnostiquer sans `strace`/`gdb` : `top -H -b -n1 -p $(pidof zerokiwix)` (quel fil brûle le CPU, `us` ou `sy`) et
   `cat /proc/<pid>/task/*/wchan` (un fil `R` avec `wchan=0` en `us` élevé = boucle utilisateur, pas un appel système).

**Autres points relevés en lisant le code (secondaires, à traiter après) :**

- `main.rs` : `tick_inc(ms)` incrémente de la durée **demandée** et non de la durée **réellement écoulée** (le `sleep` tokio
  dure ≥ `ms`). Les animations et délais LVGL dérivent. Mesurer avec `Instant` et passer le delta réel.
- `hal/keyboard.rs` : le relâchement (`value == 0`) remet l'état à « aucune touche » quel que soit l'appui concerné ; avec deux
  touches enfoncées, relâcher la première coupe la seconde. Acceptable sur ce clavier, à garder en tête pour les appuis longs.
- `hal/keyboard.rs` : le champ « un champ de texte a le focus » (alias Z C F X) doit venir d'un état mis à jour par les
  handlers FOCUSED/DEFOCUSED : vérifie sur l'appareil qu'une saisie de mot de passe Wi-Fi contenant `z`, `c`, `f` ou `x`
  produit bien des lettres (non vérifié : seulement des tests unitaires).
- Les deux défauts notés avant (accents en carrés, fond blanc) sont déjà décrits au §7 avec leur correctif (`A:` devant les
  chemins de police, styles posés après `theme::apply`) : **à revérifier sur l'appareil** une fois ce blocage levé, parce que
  le test précédent ne les a jamais vraiment exercés (l'écran ne se redessinait pas).

## 13. Écarts d'interface avec la famille ZeroStack (revue du 2026-12-01, par Claude, session `zerostack`)

> **ÉTAT (2026-12-02) : refonte réalisée** (décision du propriétaire ci-dessous, cahier des charges §13.1) —
> **E1-E6 tous traités** : barre de titre ✓, menu + 7 écrans ✓, pastilles verbatim ✓, composants Famicom ✓,
> marqueur ▶ + `SELECTED_ROW` ✓, écran Recherche dédié (Catalogue allégé) ✓. Vérification hors matériel au §5
> (étape « Refonte d'interface ») ; **re-vérification sur l'appareil à faire**. Le tableau ci-dessous décrit
> l'UI **d'avant** (utile pour comprendre le pourquoi de la refonte).

> Revue **lecture seule** demandée par le propriétaire : les 5 scènes de démo (`--demo library|catalog|downloads|system|help
> --lang fr --png`) ont été comparées à la charte du §10 et à une capture de `zeromount` (`--png`). **Aucun code modifié.**
> Ce qui est **conforme** : palette §10.2 (texte, accent, avertissement, succès, erreur identiques ; couleur primaire rose =
> celle du logo), alias clavier Z/C/F/X/`;`/`.`/`H` inactifs dans un champ de saisie (§10.4), Noto Sans CJK du système
> (Regular seulement : pas de dépendance à `Medium`, qui n'existe pas sur Gh0st OS), FR/EN dans `i18n.rs`, logo et `.deb`
> APPLaunch. **Écarts constatés** (le choix de LVGL reste intouchable, §10 : c'est la *structure* et le *style* qui divergent) :

| # | Écart | Famille (`zeromount`, `zerotag`…) | Zerokiwix aujourd'hui |
|---|---|---|---|
| E1 | Barre de titre | nom de l'app à gauche, info à droite (ex. espace libre) | absente : les 4 onglets occupent le haut |
| E2 | Structure | **un écran = un but** : menu à lignes, Entrée ouvre, Échap revient | **TabView à 4 onglets** (Bibliothèque / Catalogue / Téléch. / Système) ; libellés tronqués (« Bibliothè… », « Téléch. ») |
| E3 | Bandeau d'aide | **pastilles de touches encadrées**, déplacement en premier (`F/X move  Enter select  H help  Esc exit`) | texte simple `[Enter] valider [Esc] retour [H] aide`, bordure rose, **sans** les touches de déplacement |
| E4 | Composants | rendu « Famicom » : peu d'arrondis, marqueur triangulaire de sélection, lignes avec valeur à droite | cases à cocher blanches, boutons à contour bleu arrondi : aspect LVGL standard (thème clair hérité, cf. §7 et le journal du 2026-12-01) |
| E5 | Sélection | ligne sélectionnée nettement visible (fond `SELECTED_ROW` + marqueur) | pas de marqueur net sur les listes Bibliothèque / Téléchargements |
| E6 | Densité | texte court, peu d'éléments | page Catalogue chargée (recherche, langue, Précédent/Suivant, liste coupée en bas) |

**Lien avec le POINT OUVERT du §5 (focus sous `ZK_KEYS`)** : l'ordre de traversée du groupe de focus dépend de l'état (boutons
d'onglet *dans* le groupe, objets masqués sautés, lignes vides invisibles). Ce n'est donc pas qu'un défaut de l'outil de test :
**au clavier réel, la navigation peut atterrir sur « Éteindre »** (observé : un Entrée a ouvert la surcouche mot de passe).
C'est une conséquence directe de E2. Pistes (à arbitrer par le propriétaire, **ne pas les appliquer sans son accord**) :

1. **Harmonisation légère** (E3, E4, E5, onglets raccourcis) sans changer la structure ;
2. **Refonte de la structure** (E1, E2, E6) : un menu principal + écrans à un seul but, groupe de focus réduit à l'écran courant
   (ce qui règle aussi le point ouvert), pastilles d'aide comme dans `zeromount` (`widgets.rs`).

> **DÉCISION DU PROPRIÉTAIRE (2026-12-01) : refonte de la structure, pour correspondre aux frères.** LVGL reste (§10) ; l'écran,
> la navigation et le style doivent devenir ceux de `zeromount`. **Cette refonte remplace les pistes 1 et 2 ci-dessus.**
> Elle est à faire par le LLM partenaire (qui seul peut tester sur l'appareil) ; Claude (session `zerostack`) relit les captures
> à la demande. **Ne pas commiter sans l'accord du propriétaire (§11).**

### 13.1 Cahier des charges de la refonte

**Modèle à lire d'abord** (lecture seule, ne pas copier de `zerocart`, GPL) : `../zeromount/crates/zeromount-ui/src/style.rs`
(palette et constantes), `widgets.rs` (`frame`, `bar` = barre de titre, `footer` = pastilles de touches, lignes de liste,
`progress`), et `../zeromount/crates/zeromount-app/src/app.rs` (enum `Screen` : `Home`, `Images`, `Categories`, `CatalogList`,
`CatalogDetail`, `Downloads`, `Settings`, `Status`, `Demo`, `Message`, `Help`) pour le flux Entrée / Échap.

**Structure cible** (un écran = un but, plus aucun `TabView`) :

| Écran | Contenu | Remplace |
|---|---|---|
| **Accueil** | barre de titre `ZeroKiwix` + info à droite (ex. `Serveur : ON` ou espace libre) ; menu : *Ma bibliothèque (n)*, *Télécharger*, *Téléchargements*, *Serveur*, *Système*, *Aide* | l'onglet courant au démarrage |
| **Bibliothèque** | liste des ZIM, **taille à droite** ; Entrée = activer/désactiver pour le serveur (ex-case à cocher) | onglet Bibliothèque |
| **Télécharger** | catégories/langue → liste de résultats → détail ; la **recherche = écran de saisie dédié** (un seul champ) | onglet Catalogue (trop dense, E6) |
| **Téléchargements** | une ligne par téléchargement : nom, %, état ; Entrée = pause/reprise | onglet Téléch. |
| **Serveur** | état ON/OFF, IP:port, bascule | boutons de l'onglet Système |
| **Système** | réseaux Wi-Fi, point d'accès ; **« Éteindre » en dernière ligne, jamais sur l'Accueil**, avec la confirmation + surcouche mot de passe déjà en place | onglet Système |
| **Aide** (`H`) | comme aujourd'hui | surcouche d'aide |

**Règles d'interface** (chaque point est vérifiable sur les captures `--demo`) :
1. **Barre de titre** en haut (nom à gauche, info à droite, couleur selon l'état), 18 px, comme `widgets.rs::bar`.
2. **Bandeau d'aide en bas = pastilles de touches encadrées**, déplacement en premier : `F/X déplacer  Entrée choisir  H aide  Échap
   retour` (FR) / `F/X move  Enter select  H help  Esc back` (EN). Plus de texte simple entre crochets.
3. **Ligne sélectionnée** = fond `SELECTED_ROW` (`#16253d`) + **marqueur triangulaire** couleur accent ; valeur à droite en `DIM`.
4. **Palette et constantes de `zeromount`** dans `theme.rs` : `BACKGROUND #0e1116`, `SURFACE #161b24`, `BAR #0a0d12`, `BORDER #38445a`,
   `DIM #9aa5b8`, `SELECTED_ROW #16253d`, `INSET 4`, `BAR_H 18`, `FOOT_H 18`, `ROW_H 18` (remplacent `BG`/`SURFACE`/`MUTED` actuels,
   écart léger de valeurs). Le rose `#ff5fa2` reste la couleur primaire (titres, marqueur) ; texte/accent/warn/ok/err inchangés.
5. **Composants « Famicom »** : plus de cases à cocher blanches ni de boutons à contour bleu arrondi ; ni ombres ni arrondis marqués
   (le thème LVGL clair hérité en pose : tout effacer dans `theme.rs`, cf. §7).
6. **Navigation** : Z/C/F/X, `;` `.`, Entrée, Échap, `H` comme aujourd'hui (§10.4). Échap = écran précédent, **Accueil = quitte**.
7. **Groupe de focus limité à l'écran courant** (règle clé, règle aussi le POINT OUVERT du §5) : à chaque changement d'écran,
   `lv_group_remove_all_objs` puis ajouter **seulement** les objets interactifs de l'écran affiché ; aucun objet d'un autre écran ni
   aucun bouton d'onglet dans le groupe. Une ligne vide n'existe pas (ne pas la créer masquée).
8. Les écrans longs (listes) défilent ; aucun contenu coupé par le bandeau (mesurer au pixel comme au §9).

**Ce qui ne change pas** : backend (OPDS, téléchargement + reprise, `kiwix-serve`, système), `sudo.rs`, `i18n.rs` (FR/EN ; ajouter les
nouvelles chaînes, jamais de texte en dur), polices, logo, `.deb`. Le mode `--demo` est **adapté** aux nouveaux écrans (scènes :
`home`, `library`, `search`, `catalog`, `downloads`, `server`, `system`, `help`, `confirm`, `password`) × FR/EN —
**arbitrage** : la scène `detail` du cahier des charges est devenue `search` (l'écran de saisie dédié exigé par la table ;
l'Entrée sur une ligne du catalogue lance directement le téléchargement, pas d'écran de détail).

**Critères d'acceptation** (tous à noter dans le journal avec la mesure) — **état au 2026-12-02** :
1. ✅ Aucun `TabView`/onglet dans `src/ui/` ; la navigation est celle de l'enum d'écrans. *(vérifié : 0 occurrence)*
2. ✅ Captures `--demo` FR/EN **comparables à une capture de `zeromount`** : barre de titre, liste, pastilles, marqueur de sélection.
   *(20 captures dans `/tmp/opencode/zk-demo/`, contrôlées à l'œil + palette au pixel)*
3. ⏳ Un test (ou un diagnostic `ZK_DEBUG`) **prouve** que le groupe de focus ne contient que les objets de l'écran courant ; la séquence
   pause/reprise du §5 passe sous `ZK_KEYS` sans atteindre « Éteindre ». *(diagnostics `diag_nav`/`diag_system` prêts ; **device** :
   appareil parti avec l'opérateur)*
4. ⏳ RSS < 30 Mo mesuré sur l'appareil *(**device**) ; builds dev + aarch64 sans warning ✅ ; **les 25 tests actuels restent verts**
   ✅ *(27 verts : 24 anciens + 3 nouveaux)*.
5. ✅ `dist/*.deb` reconstruit après la refonte *(2026-12-02, 1,20 Mo)*.

**Méthode conseillée (économe)** : refaire d'abord le squelette (barre de titre, pastilles, une liste avec marqueur, changement d'écran
+ groupe de focus), valider sur une capture, **puis** porter les écrans un par un (Accueil, Système, Bibliothèque, Téléchargements,
Télécharger). Une capture par étape ; ne pas tout réécrire d'un coup. — **APPLIQUÉE (2026-12-02)** : squelette validé sur la
capture Accueil, puis écrans portés un par un, une capture FR/EN par étape.
