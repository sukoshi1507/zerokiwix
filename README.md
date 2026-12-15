# Zerokiwix

**Le savoir, même hors ligne.** Zerokiwix télécharge, range et sert des
encyclopédies [Kiwix](https://kiwix.org) (fichiers `.zim` : Wikipédia,
Wiktionnaire, Gutenberg, TED…) sur un **M5Stack Cardputer Zero** (Raspberry Pi
CM0, 512 Mo de RAM, écran 320×170, clavier physique), **sans X11 ni Wayland**.
Il fait partie de la famille d'applications **ZeroStack**.

![Écrans de Zerokiwix](docs/ecrans.png)

*Accueil, bibliothèque, catalogue, téléchargements, serveur et aide (captures
produites par le mode démo, avec des données fictives).*

- [Fonctions](#fonctions)
- [Installation](#installation)
- [Prise en main](#prise-en-main)
- [Écrans et touches](#écrans-et-touches)
- [Fonctionnement](#fonctionnement)
- [Compilation](#compilation)
- [Développement et tests](#développement-et-tests)
- [Arborescence](#arborescence)
- [Dépannage](#dépannage)
- [Limites connues](#limites-connues)
- [Licence](#licence)

## Fonctions

- **Catalogue Kiwix** en ligne (OPDS) : recherche, pagination, filtre de langue.
- **Téléchargements** de `.zim` avec reprise (HTTP `Range`), vérification de la
  place libre (64 Mo de marge), 4 à la fois. Ils **continuent hors de
  l'application** (sous Gh0st OS : tant qu'on ne la ferme pas), et les fichiers
  incomplets sont relistés à l'ouverture.
- **Bibliothèque locale** : on coche les fichiers à servir.
- **Serveur** `kiwix-serve` : lisez depuis le navigateur d'un téléphone ou d'un
  ordinateur du même réseau. Il répond aussi quand l'écran de Zerokiwix est
  quitté.
- **Système** : réseaux Wi-Fi, point d'accès `ZeroKiwix`, extinction.
- **Quatre langues** : français, anglais, japonais, chinois simplifié (choix
  mémorisé).
- **Aide façon demoscene** avec musique, et **page des téléchargements en 3D**
  avec sa propre musique chiptune.
- **Sobre** : rendu direct dans le framebuffer (LVGL 9), environ 6 Mo de RAM sur
  les écrans courants, 10 à 13 Mo avec les démos ou les polices chinoises.

## Installation

Sur le Cardputer Zero (Debian ARM64, Gh0st OS avec APPLaunch) :

1. Téléchargez le paquet `.deb` depuis la page
   [Releases](https://github.com/sukoshi1507/zerokiwix/releases).
2. Copiez-le sur la carte, par exemple avec `scp`.
3. Installez-le avec ses dépendances :

```sh
sudo apt install ./Zerokiwix_1.1.0_rev1_arm64.deb
```

Zerokiwix apparaît alors dans le lanceur.

| Dépendance | Rôle |
|---|---|
| `kiwix-tools` | `kiwix-serve` |
| `fonts-noto-cjk` | polices des quatre langues |
| `network-manager` | Wi-Fi et point d'accès |
| `curl`, `sudo` | outils système |
| `pipewire-bin`, `alsa-utils` (recommandés) | musique ; sans eux, l'application est muette |

Désinstallation : `sudo apt remove zerokiwix`. Vos fichiers restent dans
`~/.local/share/zerokiwix/`.

## Prise en main

1. **Télécharger** : tapez une recherche (ou rien) puis `Entrée` ; dans le
   catalogue, choisissez la langue en haut, puis `Entrée` sur un fichier.
2. **Ma bibliothèque** : une fois le fichier complet, cochez-le avec `Entrée`.
3. **Serveur** : démarrez-le, puis ouvrez l'adresse affichée
   (`http://<adresse-de-la-carte>:8080`) dans un navigateur du même réseau.
4. Sans réseau Wi-Fi sous la main : **Système → point d'accès**, puis
   connectez votre téléphone au réseau `ZeroKiwix`.

> ⚠ Le point d'accès `ZeroKiwix` est **ouvert** (sans mot de passe), et
> `kiwix-serve` n'a pas d'authentification : toute personne à portée peut s'y
> connecter et lire les fichiers servis.

## Écrans et touches

Les flèches du Cardputer sont sur la couche `Fn` : des alias évitent de s'en
servir. Dans un champ de saisie, toutes les lettres redeviennent des lettres.

| Touche | Action |
|---|---|
| `F` ou `;` | ligne précédente |
| `X` ou `.` | ligne suivante |
| `Z` / `C` | gauche / droite |
| `Entrée` | choisir |
| `Échap` | écran précédent ; depuis l'accueil : quitter |
| `H` | aide |

| Écran | Particularités |
|---|---|
| **Accueil** | six tuiles à icônes : `Z`/`C` et `F`/`X` s'y déplacent dans les quatre sens ; sous chaque tuile, l'essentiel (fichiers, téléchargements à finir, serveur, mémoire) |
| **Bibliothèque** | `Entrée` coche un fichier ; « Rafraîchir » relit le dossier |
| **Recherche / Catalogue** | langue en première ligne ; « Précédent » et « Suivant » en bas |
| **Téléchargements** | après une coupure réseau, nouvel essai automatique (« Réseau… »), abandon après environ 16 minutes sans rien recevoir ; `Entrée` pause ou reprise ; `D` **deux fois** efface un fichier incomplet (sur une ligne terminée, la retire seulement) ; `M` son. Le cube rebondit quand ça télécharge, se pose en pause, passe au vert à la fin |
| **Serveur** | démarrer, arrêter, adresse à ouvrir |
| **Système** | langue en première ligne ; analyse Wi-Fi, connexion, point d'accès, extinction |
| **Aide** | `Z`/`C` changent de scène, `M` son, `Échap` ferme |

## Fonctionnement

### Fichiers

Tout est dans `~/.local/share/zerokiwix/` :

| Fichier | Contenu |
|---|---|
| `nom.zim` | fichier complet, visible dans la bibliothèque |
| `nom.zim.part` | données déjà reçues |
| `nom.zim.job` | adresse et taille, pour reprendre |
| `nom.zim.status`, `nom.zim.lock` | suivi du processus de téléchargement |
| `settings` | langue choisie |

Un `.zim` n'apparaît qu'une fois complet : le serveur ne sert jamais un fichier
tronqué.

### Ce qui reste actif quand on s'en va

Le lanceur **gèle** une application passée en arrière-plan. Les téléchargements
et le serveur tournent donc à part, dans des **unités systemd temporaires** de
l'utilisateur. Aucun service permanent n'est installé.

| Action | Téléchargements | Serveur |
|---|---|---|
| Passer à une autre application | continuent | continue |
| Quitter (`Échap` depuis l'accueil) | continuent | s'arrête |
| Fermeture forcée | continuent | continue, retrouvé à la réouverture |
| Redémarrage de la carte | en pause, à relancer avec `Entrée` | arrêté |

**Sous Gh0st OS** (application isolée, sans unités systemd) : passer à une autre
application (`Fn+K`) ou laisser l'écran s'éteindre laisse tourner téléchargements
et serveur ; **quitter** l'application les arrête, et les téléchargements
repartent seuls, là où ils en étaient, à la réouverture.

Pour les voir en ligne de commande :

```sh
systemctl --user list-units 'run-*' 'zerokiwix-*'
```

### Droits et sécurité

- L'application tourne en utilisateur normal. `kiwix-serve` n'est jamais lancé
  avec `sudo`.
- Seules les opérations qui l'exigent (extinction, point d'accès, Wi-Fi selon
  la configuration) demandent le mot de passe, **saisi sur l'appareil**, gardé en
  mémoire le temps de l'opération puis effacé.
- **Aucune règle sudoers** n'est ajoutée.

## Compilation

Il faut Rust (édition 2024), un compilateur C, `libclang` (génération des
liaisons LVGL) et, pour la carte, la cible `aarch64-unknown-linux-gnu` avec
`aarch64-linux-gnu-gcc`. `dpkg-deb` sert à construire le paquet.

```sh
rustup target add aarch64-unknown-linux-gnu

cargo build                                                  # sur le PC
cargo test                                                   # tests hors-ligne
cargo build --release --target aarch64-unknown-linux-gnu     # pour la carte
./packaging/build-deb.sh                                     # → dist/*.deb
```

- La carte a une glibc **2.41** : `build-deb.sh` refuse un binaire qui exigerait
  plus récent (voir `src/compat.rs`).
- Si `cargo` passe par un gestionnaire de versions qui échoue, mettez
  `~/.cargo/bin` en tête du `PATH`.
- L'icône `packaging/icon.png` est versionnée. La régénérer
  (`tools/make_logo.py`) demande `rsvg-convert` et le dossier de logos de la
  famille à côté du dépôt.

## Développement et tests

`cargo test` ne touche ni au matériel ni à Internet. Ce que la CI vérifie
(`.github/workflows/ci.yml`) et qu'il faut passer avant d'envoyer :

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                      # et : cargo test --features demo
```

### Mode démo, sans matériel

Absent du paquet livré : il demande `--features demo`.

```sh
cargo build --features demo
./target/debug/zerokiwix --demo system --lang ja --png /tmp/systeme.png
./target/debug/zerokiwix --demo help --at 24 --png /tmp/aide.png
```

Scènes : `home`, `library`, `search`, `catalog`, `downloads`, `server`,
`system`, `help`, `confirm`, `password`. `--lang fr|en|ja|zh` choisit la langue,
`--at <secondes>` fige les animations, `--help` liste tous les arguments.

### Variables d'environnement (inactives en usage normal)

| Variable | Rôle |
|---|---|
| `ZK_DEBUG=1` | traces |
| `ZK_KEYS=9,9,10` | injecte des codes de touches LVGL |
| `ZK_TAB=0..6` | ouvre directement un écran |
| `ZK_FB` | framebuffer (défaut `/dev/fb0`) |
| `ZK_LIB` | dossier des `.zim` |
| `ZK_PORT` | port du serveur (défaut 8080) |
| `ZK_CONFIG` | fichier des réglages |

### Architecture

```
clavier (evdev) ─▶ LVGL ─▶ file de commandes ─▶ tâche tokio (app.rs)
                    ▲                               │
                    └────── file de messages ◀──────┤
                                                    ├─▶ zerokiwix --worker (un par fichier)
                                                    └─▶ kiwix-serve (unité temporaire)
```

Seul `ui::refresh` modifie les widgets. Tous les textes passent par `i18n.rs`,
toutes les couleurs par `ui/theme.rs`.

Le moteur 3D, les effets et le synthétiseur viennent de la crate commune
[`zerostack-cardputer3d`](https://github.com/sukoshi1507/zerostack-cardputer3d)
(`v0.3.0`). Un effet réutilisable doit y être ajouté, pas ici.

`coordination.md` est le journal du projet : choix techniques, règles de la
famille, pièges connus et ce qui a été vérifié sur l'appareil.

## Publication sur le store

La préparation (fiche, captures, vidéo, procédure) est dans
[`docs/store.md`](docs/store.md).

## Arborescence

```
zerokiwix/
├── Cargo.toml
├── rustfmt.toml              # 120 colonnes
├── .github/workflows/ci.yml  # fmt, clippy, tests, build aarch64
├── .cargo/config.toml        # configuration LVGL et éditeur de liens ARM
├── lv_conf/lv_conf.h         # options de LVGL
├── coordination.md           # journal et règles du projet
├── app-builder.json          # fiche du CardputerZero AppStore
├── screenshots/              # captures 320×170 (tools/screenshots.sh)
├── docs/                     # planche d'écrans, préparation du store
├── packaging/                # build-deb.sh, icône
├── tools/make_logo.py        # logo de la famille
├── tools/check-gh0st.sh      # compare gh0st.rs à celui des applications sœurs
└── src/
    ├── main.rs               # démarrage, boucle LVGL, mode --worker
    ├── app.rs                # tâche de fond : commandes, suivi, système
    ├── state.rs              # commandes, messages, état partagé
    ├── i18n.rs               # tous les textes (FR, EN, JA, ZH)
    ├── settings.rs           # réglages mémorisés
    ├── demo.rs               # captures sans matériel
    ├── music.rs              # partition du morceau des téléchargements
    ├── compat.rs             # compatibilité glibc de la carte
    ├── sudo.rs               # élévation ponctuelle
    ├── catalog/opds.rs       # catalogue Kiwix lu en flux
    ├── download/manager.rs   # transfert HTTP et reprise
    ├── download/jobs.rs      # processus détachés et liste
    ├── download/space.rs     # place libre partagée entre les travailleurs
    ├── library/              # fichiers .zim locaux
    ├── server/               # kiwix-serve
    ├── system/               # mémoire, Wi-Fi, point d'accès, extinction
    ├── hal/                  # framebuffer et clavier
    └── ui/
        ├── mod.rs            # types, état et constantes de l'interface
        ├── build.rs          # construction des widgets
        ├── widgets.rs        # lignes de liste, étiquettes
        ├── handlers.rs       # événements, surcouches
        ├── nav.rs            # pile d'écrans, titre, groupe de focus
        ├── render.rs         # messages du backend et rendu de l'écran courant
        ├── theme.rs          # palette et styles
        ├── font.rs           # Noto Sans CJK
        ├── stage.rs          # canevas plein écran et bande-son
        ├── intro.rs          # aide en démo
        └── dlshow.rs         # téléchargements en 3D
```

## Dépannage

| Symptôme | Piste |
|---|---|
| Le serveur est « ON » mais la page ne répond pas | même réseau ? adresse et port affichés sur l'écran Serveur ; une ancienne version restée ouverte peut occuper le port 8080 |
| « Cette édition n'est plus au catalogue » | un vieux fichier incomplet a été remplacé par une édition plus récente : `D` deux fois, puis retéléchargez |
| Téléchargement refusé | place insuffisante sur la carte SD (64 Mo de marge exigés, et la place que les autres téléchargements en cours attendent encore), ou 4 déjà actifs |
| Pas de son | touche `M` ; vérifiez `pw-cat` ou `aplay` et le volume du système |
| Le mot de passe ne sert à rien | Gh0st OS 0.6.0 lance l'application dans une sandbox qui interdit `sudo` : Réglages > Apps > ZeroKiwix, désactivez Isolation, puis relancez |

## Limites connues

- La connexion Wi-Fi depuis l'écran Système ne demande pas de clé : seuls les
  réseaux ouverts ou déjà enregistrés fonctionnent.
- La saisie en japonais ou en chinois n'est pas prise en charge.
- Les téléchargements ne reprennent pas seuls après un redémarrage.
- Testé sur un seul appareil.

## Licence

[MIT](LICENSE) © 2026 sukoshi1507. Les contenus téléchargés (Wikipédia et
autres) restent sous leurs propres licences. Zerokiwix n'est pas affilié au
projet Kiwix.
