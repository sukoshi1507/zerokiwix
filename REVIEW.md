# Revue de code — ZeroKiwix 1.0.3

Revue du 2026-12-15, faite sur la 1.0.3. **Tous les points ont été traités dans la 1.1.0** (voir `CHANGELOG.md`) ;
le texte ci-dessous est conservé tel qu'il a été écrit, avec les lignes de la 1.0.3.
Écarts constatés en corrigeant : §6.3 (les `drop` volontaires n'étaient pas nécessaires, NLL compile sans) ; §2.1
(un compteur statique ne peut pas servir : les travailleurs sont des processus distincts, d'où les fichiers
`.reserve` sous verrou du dossier) ; §1.4 (`restarts` ne joue que pour le serveur lancé sans systemd) ; §1.5 (le
vrai défaut : les cases cochées n'étaient pas appliquées à un serveur en marche). Non vérifiés : la CI
(`.github/workflows/ci.yml`, elle ne tourne pas en local) et le clavier physique.

**Portée** : la crate unique (`Cargo.toml` déclare un workspace d'un seul membre), les 30 fichiers `.rs` de `src/`,
`.cargo/config.toml`, `lv_conf/`, `app-builder.json`, `packaging/`, `docs/store.md`.

**Méthode** : lecture du source, puis vérification par l'outillage sur la machine de dev :

| Mesure | Résultat |
|---|---|
| `cargo test --offline` | **60 tests, tous verts**, en 2 s |
| `cargo clippy --all-targets --offline` | 37 avertissements, tous mécaniques (voir §6.3) |
| `cargo fmt --check` | **265 diffs sur 25 des 30 fichiers** — pas de `rustfmt.toml`, code mis en forme à la main |
| Lignes > 120 colonnes | 18 |
| Volume | 30 fichiers `.rs`, 9 651 lignes (dont `ui/mod.rs` 2 068 et `i18n.rs` 814) |
| CI | aucune (`.github/` absent, pas de `rust-toolchain`) |

Ce qui est déjà prévu par le propriétaire n'est pas répété ici : les règles de `coordination.md` §6, les pièges
du §7, les « Limites connues » du `README.md` et le journal du `CHANGELOG.md`. Les renvois sont explicites.

---

## Tableau récapitulatif

| # | Gravité | Point | Où |
|---|---|---|---|
| 1.1 | **haute** | Le rendu tourne en permanence et clone/formate à chaque passage (règle §6 « aucune allocation par frame ») | `app.rs:150,161,231` ; `ui/mod.rs:1842-1887,1894-1997` |
| 1.2 | **haute** | `stop()` lit le PID sans le vérifier, `.lock` est écrit en deux temps, `discard()` efface sous un worker vivant — la ligne supprimée réapparaît | `jobs.rs:110-152` ; `509-525` |
| 1.3 | moyenne | I/O bloquante dans la tâche tokio mono-thread : `systemd-run … .status()`, `ip` toutes les secondes, scan SD deux fois par seconde | `jobs.rs:188` ; `system/mod.rs:42-48` ; `jobs.rs:356-403` |
| 1.4 | moyenne | `restarts` jamais remis à zéro : après 5 plantages cumulés, plus aucune relance, même après un redémarrage manuel réussi | `server/mod.rs:197-207` |
| 1.5 | moyenne | Cocher un ZIM pendant que le serveur tourne ne change pas ce qui est servi, sans le dire ; « Démarrer » est un no-op silencieux | `app.rs:93-99,339-348` ; `server/mod.rs:139-142` |
| 1.6 | basse | `parse_local_ip` : un `?` dans la boucle abandonne tout le parsing sur une ligne courte | `system/mod.rs:55-73` |
| 2.1 | moyenne | Espace libre vérifié par worker et non globalement : 4 téléchargements peuvent dépasser ensemble la carte ; aucun contrôle si la taille est inconnue | `manager.rs:77-84,181-192` ; `jobs.rs:39` |
| 2.2 | moyenne | Un seul `ui.log` : chaque message écrase le précédent, et les erreurs Système s'affichent sur Téléchargements | `ui/mod.rs:882,1853-1857,1969,2002` |
| 2.3 | basse | Pause/annulation coopératives mortes dans `Progress` (`paused`, `cancelled`, `percent()`) | `manager.rs:93-94,99-107,214-224` |
| 2.4 | basse | `gh0st.rs` recopié à l'identique entre applications ZeroStack | `gh0st.rs:1-6` |
| 2.5 | basse | `#[allow(dead_code)]` sur cinq modules entiers dans `main.rs` | `main.rs:4-22` |
| 3.1 | moyenne | Contextes d'erreur en français au milieu d'une phrase traduite (déjà noté au README, inventaire ci-dessous) | `manager.rs:30,153-251` ; `jobs.rs:249-250` |
| 3.2 | basse | `human_size` : point décimal en français, unités FR seulement | `library/mod.rs:38-54` |
| 3.3 | basse | `label_text` compare sur 512 octets : au-delà, `set_text` à chaque rendu | `ui/mod.rs:123-134` |
| 4.1 | moyenne | `ui/mod.rs` : 2 068 lignes pour cinq responsabilités | `ui/mod.rs` |
| 4.2 | basse | `demo.rs` (532 l.) compilé dans le binaire de série | `main.rs:73-75` ; `demo.rs` |
| 4.3 | basse | `[workspace] members = ["."]` sans commentaire | `Cargo.toml` |
| 5.1 | moyenne | `app.rs` (571 l.) : un seul test, sur une fonction accessoire | `app.rs:565-567` |
| 5.2 | moyenne | La navigation (pile, groupe, Échap) n'a aucun test alors que c'est la règle qui a le plus cassé | `ui/mod.rs:1470-1524,1786-1803` |
| 5.3 | basse | OPDS : un seul échantillon pour le seul parseur qui lit des données distantes | `catalog/opds.rs:350-352` |
| 6.1 | **haute** | Aucune CI alors que tests verts, clippy quasi propre, 265 diffs de `fmt` | racine |
| 6.2 | moyenne | Pas de `rustfmt.toml` : `cargo fmt` réécrirait 25 fichiers | racine |
| 6.3 | basse | 37 avertissements clippy, dont 14 `drop_non_drop` qui sont **volontaires** | `ui/mod.rs` (14 blocs) |
| 6.4 | basse | `IMG_2771.MOV` (55 Mo) dans l'arbre, ignoré donc invisible | racine |
| 6.5 | basse | Dépendance `zerostack-cardputer3d` épinglée par tag | `Cargo.toml` |

---

## 1. Robustesse et performance

### 1.1 Le rendu tourne en permanence, et il alloue à chaque passage — **priorité 1**

Trois envois inconditionnels depuis la tâche backend :

```rust
// app.rs:146-161 — tique lent, 1 s : la valeur est poussée même si elle n'a pas changé
state::push_msg(UiMsg::Mem(kb));
…
state::push_msg(UiMsg::Server { running, ip });

// app.rs:231 — sync_downloads, appelé toutes les 500 ms (app.rs:165-168)
state::push_msg(UiMsg::Downloads(board.infos()));
```

`refresh` sort immédiatement quand la file est vide (`ui/mod.rs:1842-1845`), donc en pratique elle ne sort
jamais : `render` est appelé au moins deux fois par seconde, en permanence, écran immobile, même sans
téléchargement en cours. Et `render` commence par recopier six structures :

```rust
// ui/mod.rs:1880-1887
let lib   = LIBRARY.lock().map(|g| g.clone()).unwrap_or_default();
let ip    = IP.lock().map(|g| g.clone()).unwrap_or_default();
let cat   = CATALOG.lock().map(|g| g.clone()).unwrap_or_default();
let wifi  = WIFI_NETS.lock().map(|g| g.clone()).unwrap_or_default();
let slots = ui.slots.lock().map(|g| g.clone()).unwrap_or_default();  // déjà copié par refresh (1849-1851)
let log   = ui.log.lock().map(|g| g.clone()).unwrap_or_default();    // idem (1853-1856)
```

puis formate une trentaine de `String` : `human_size` par ligne de bibliothèque (1915) et par résultat de
catalogue (1934), `dl_status` par slot (1961, qui formate encore `human_size` en 817-819), `i18n::sys_info`
(1991), `wifi_row` par réseau (1997), plus les quatre tuiles de l'accueil (1894-1897). Toutes sont jetées
aussitôt : `label_text` compare et n'écrit que si le texte diffère (123-134), donc le travail est entièrement
perdu.

C'est exactement ce que la règle du §6 de `coordination.md` interdit (« **aucune allocation par frame** dans la
boucle UI »). Sur un CM0, à deux rendus par seconde, cela fait une soixantaine d'allocations et une douzaine de
verrous de mutex par seconde, plus la copie intégrale de `LIBRARY` (un `PathBuf` et un `String` par fichier), de
`CATALOG` (10 entrées × 4 `String`) et de `WIFI_NETS`. Le sommeil long de `main.rs:202-203` ne compense pas : il
réduit le travail des timers LVGL, pas celui de `refresh`.

Correctifs, par ordre de rendement :

1. **Ne pousser que ce qui change** : garder la dernière valeur poussée (`MEM_KB`, `SERVER_RUNNING`, `IP`) et
   comparer avant `push_msg` ; pour les téléchargements, comparer `board.infos()` à la valeur précédente
   (`DlInfo` peut dériver `PartialEq`). `UiMsg::Mem` et `UiMsg::Server` ne servent d'ailleurs qu'à réveiller
   `refresh` — les données sont relues dans les statiques — donc un seul `UiMsg::Tick` suffirait.
2. **Rendre par écran** : les pages non courantes sont masquées, donc les boucles 1908-1968 et 1992-2000
   peuvent être conditionnées par `ui.current_screen()`.
3. **Supprimer les clones** : `ui.slots` et `ui.log` sont déjà dans `Ui` (recopiés par `refresh`) ; `LIBRARY` et
   `CATALOG` peuvent être lus sous verrou le temps de la boucle qui les utilise.

### 1.2 `stop()` et `discard()` : le PID n'est pas vérifié, les fichiers partent sous un worker vivant

```rust
// jobs.rs:126-143
pub fn stop(dest: &Path) {
    if !running(dest) { return; }
    let mut text = String::new();
    let read = File::open(beside(dest, ".lock")).and_then(|mut f| f.read_to_string(&mut text));
    let Some(pid) = read.ok().and_then(|_| text.trim().parse::<i32>().ok()).filter(|p| *p > 1) else {
        return;                                  // ← sort sans rien faire, sans le dire
    };
    unsafe { libc::kill(pid, libc::SIGTERM) };
    for _ in 0..50 { if !running(dest) { break; } std::thread::sleep(Duration::from_millis(20)); }
}
```

Trois défauts qui se composent :

- **L'écriture du `.lock` n'est pas atomique** (`jobs.rs:115-116` : `f.set_len(0)?` puis `write!(f, "{}", pid)`).
  Un lecteur qui ouvre entre les deux lit une chaîne vide, `parse` échoue, et `stop` **retourne sans rien
  faire** (132-134). `pause()` (509-516) affiche alors la ligne en pause alors que le worker continue à
  télécharger.
- **Le PID est cru sur parole** : aucun contrôle qu'il appartient encore au worker (pas de comparaison avec
  `/proc/<pid>/stat`, pas de `kill(pid, 0)`), alors que le commentaire SAFETY (135) raisonne sur le verrou, pas
  sur la fraîcheur du PID.
- **Aucun repli** : si le worker n'est pas parti au bout d'une seconde, `stop` rend la main quand même et
  l'appelant agit comme s'il était mort.

Conséquence concrète, via `remove()` (519-525) → `discard()` (147-152) qui efface `.part`, `.job`, `.status`,
`.lock` sans vérifier que le worker est parti : le worker vivant réécrit son `.status` (`write_status`, 93-99) ;
or `names_on_disk` retire le suffixe `.status` (51, 362), donc **la ligne supprimée réapparaît** au `refresh`
suivant, en erreur, et ne peut plus être supprimée. C'est le seul défaut de cette revue qui peut faire
réapparaître un fichier que l'utilisateur a effacé.

Correctifs :

1. Écrire le PID de façon atomique (`std::fs::write` sur un `.pid.tmp` puis `rename`), ou ne pas le lire du tout.
2. Avant de tuer : relire `/proc/<pid>/cmdline` et vérifier qu'il contient `--worker` et le chemin de `dest` —
   c'est un test d'appartenance bon marché et robuste.
3. `SIGTERM`, attendre le verrou 1 s, puis `SIGKILL`, attendre encore ; faire rendre un `bool` à `stop`/`discard`
   et ne retirer la ligne que si le worker est réellement parti.

### 1.3 De l'I/O bloquante dans la tâche tokio mono-thread

Le runtime est `new_current_thread` (`main.rs:52-54`) : tout appel bloquant y arrête **toutes** les autres
tâches (téléchargement HTTP, supervision du serveur, requêtes OPDS).

- `jobs.rs:188` : `systemd-run … .status()` avec `std::process::Command`, donc bloquant jusqu'au retour de
  `systemd-run` (fork, exec, aller-retour D-Bus). `Board::start` est appelé depuis `Cmd::DownloadRow`
  (`app.rs:134`) : un appui sur une ligne du catalogue peut figer le backend pendant la durée du lancement.
  Incohérence à noter : `server/mod.rs:47,118` utilise bien `tokio::process::Command` pour la même famille
  d'appels.
- `system/mod.rs:42-48` : `local_ip` fait `std::process::Command::output()` (bloquant) et est appelé **toutes
  les secondes** par la tique lente (`app.rs:157`), plus à chaque démarrage/arrêt du serveur (352, 367). Un
  fork+exec de `ip` par seconde est, après le rendu, la dépense la plus inutile de la boucle inactive : l'adresse
  ne change pas toutes les secondes.
- `jobs.rs:356-403` : toute la comptabilité des téléchargements est en `std::fs` — `names_on_disk` fait un
  `read_dir` complet, puis `look` lit `.status`, `metadata(.part)` et tente le verrou, **par entrée** (jusqu'à
  8), deux fois par seconde (`app.rs:165-168`). Sur carte SD, c'est de l'I/O continu.

Correctifs : `tokio::process::Command` pour `systemd-run` ; mettre `local_ip` en cache (recalcul sur
`WifiConnect`/`Hotspot`/`StartServer` et toutes les 30 s) ; passer le scan du `Board` en `spawn_blocking` ou en
`tokio::fs`, et ne le refaire que si un `.status` a bougé.

### 1.4 `restarts` ne redescend jamais

```rust
// server/mod.rs:197-207
Ok(Some(status)) => {
    self.set(None);
    if !status.success() {
        if self.state.restarts.fetch_add(1, Ordering::Relaxed) < 5 {
            self.start().await?;
        } else {
            Self::report_crash();
        }
    }
}
```

Le compteur est incrémenté à chaque plantage et **jamais remis à zéro** : cinq `kiwix-serve` morts au cours de
la vie du processus (un ZIM effacé, un port pris, un OOM) et l'application ne relance plus jamais le serveur,
même après un « Arrêter » puis « Démarrer » qui, lui, a fonctionné. Cinq relances, donc, pour toute la vie du
processus : un utilisateur qui laisse l'application ouverte une journée y arrive.

Correctif : remettre `restarts` à 0 dans `start()` en cas de succès, ou remplacer le compteur par une fenêtre
temporelle — le modèle est déjà écrit trois lignes plus haut, dans les propriétés systemd
(`StartLimitBurst=5`, `StartLimitIntervalSec=60`, `server/mod.rs:121-122`).

### 1.5 Cocher un ZIM pendant que le serveur tourne ne change rien, sans le dire

`Cmd::ToggleZim` (`app.rs:93-99`) bascule `e.selected` dans `LIBRARY`, et le seul consommateur est
`start_server` (339-348). Or `KiwixServer::start` retourne immédiatement si un processus tourne déjà
(`server/mod.rs:139-142`) :

```rust
if self.process.is_some() { return Ok(()); }
```

Donc, serveur en marche : cocher un ZIM met à jour la colonne ✓ et la tuile « N fichiers » de l'accueil, sans
changer ce qui est réellement servi ; décocher de même ; et « Démarrer » ne fait rien du tout, sans message. La
colonne ✓ devient un mensonge, sur l'écran dont c'est la fonction principale.

Correctif : dans `start()`, si un processus tourne et que `self.zims` diffère de la nouvelle liste, arrêter puis
relancer ; à défaut, refuser explicitement avec un message (`i18n`) et laisser la ligne en attente.

### 1.6 `parse_local_ip` abandonne sur une ligne courte

```rust
// system/mod.rs:55-73
for line in text.lines() {
    let mut it = line.split_whitespace();
    let name = it.nth(1)?;          // ← sort de la fonction, pas de la boucle
    …
    if let Some(rest) = line.split("inet ").nth(1) {
        let ip = rest.split('/').next()?.to_string();
```

Un `?` sur un `Option` dans une fonction qui rend `Option` termine **toute** la fonction : une ligne d'en-tête,
une ligne vide ou un avertissement que `ip` écrirait sur stdout suffit à faire rendre `None` alors qu'une
interface valide suit. Les tests (277-295) ne donnent que des sorties `ip -o` bien formées.

Correctif : `let Some(name) = it.nth(1) else { continue };`, idem pour l'adresse.

---

## 2. Interfaces internes

### 2.1 L'espace libre est vérifié par worker, jamais globalement

`manager.rs:181-192` :

```rust
if let (Some(remaining), Some(free)) = (remaining, free_bytes(parent)) {
    let reclaimed = if !append && source == &part { existing } else { 0 };
    check_room(remaining, reclaimed, free)?;
}
```

`MAX_RUNNING` vaut 4 (`jobs.rs:39`) et chaque worker refait ce calcul indépendamment, sur le **même** espace
libre. Quatre téléchargements approuvés dans la même seconde concluent chacun qu'il y a la place pour leur
propre `remaining + 64 Mo` ; deux ZIM de 20 Go sur une carte de 32 Go passent tous les deux. La `MARGIN`
(`manager.rs:19`) couvre les besoins de la carte SD, pas les trois autres workers.

Second cas, plus simple : quand la taille est inconnue — ni `Content-Length`, ni `expected` du catalogue
(181-183) — le `if let (Some, Some)` **saute entièrement le contrôle**, et le téléchargement va jusqu'à remplir
la carte. L'erreur d'écriture remonte alors en `Failure::Local` (63-67), donc « pas la peine de réessayer »,
ce qui est au moins correct.

Correctif : une réservation globale (`static RESERVED: AtomicU64`) incrémentée à l'approbation et décrémentée à
la fin, puis `check_room(remaining, reclaimed, free.saturating_sub(reserved))` ; quand la taille est inconnue,
refuser sous `MARGIN + minimum` et re-vérifier tous les N Mo écrits.

### 2.2 Un seul `ui.log` pour deux écrans

`Ui` n'a qu'un `log: Mutex<String>` (`ui/mod.rs:882`). `refresh` l'écrase à chaque `UiMsg::Log`
(1853-1857 : `*l = s;`), et `render` affiche la **même** chaîne sur deux écrans : Téléchargements (1969) et
Système (2002). Trois conséquences visibles :

1. seul le dernier message existe — un échec de téléchargement est remplacé par « supprimé », puis par l'échec
   suivant, avant qu'on ait pu le lire ;
2. une erreur Système (Wi-Fi, `sudo`) s'affiche aussi sur Téléchargements, et réciproquement ;
3. rien n'efface jamais le message : dix minutes plus tard, il est toujours là quand on revient sur l'écran.

Correctif : deux champs (`dl.log`, `sys.log`) ou une petite file par écran (`VecDeque<String>` plafonnée à 3),
avec une péremption (effacement à la sortie de l'écran ou après N secondes).

### 2.3 La pause coopérative est morte

`manager.rs:93-94` déclare `paused` et `cancelled` dans `Progress`, et 214-224 boucle dessus :

```rust
while prog.paused.load(Ordering::Relaxed) { … sleep(200ms).await }
```

Or aucun `store(true)` n'existe pour ces deux champs dans le dépôt. `Progress::percent` (99-107) n'est pas
appelé non plus. La pause réelle est un `kill` du worker (`jobs.rs:509-516`), la reprise un `Range`. Le chemin
coopératif est donc du code mort qui *ressemble* à une fonctionnalité : le prochain lecteur croira que la pause
est coopérative et branchera quelque chose dessus.

Correctif : supprimer les deux champs, `percent()` et les deux boucles — ou les brancher, mais il n'existe aucun
canal UI → worker pour le faire aujourd'hui.

### 2.4 `gh0st.rs` recopié entre applications

Le fichier le dit lui-même (`gh0st.rs:1-6`) : « The same file is used by the ZeroStack apps », avec
`#![allow(dead_code)]`. Même convention que `zerocart` et `zeromount`. Le risque est la dérive silencieuse : la
liste de signaux (19-24), `BEHIND_STEP`, le protocole du lien doivent rester identiques dans trois copies.
`zerostack-cardputer3d` est déjà une crate commune épinglée par tag — `gh0st` y a sa place. Pas urgent (le
fichier est petit et stable), mais c'est une décision à prendre, pas un état à subir.

### 2.5 `#[allow(dead_code)]` sur cinq modules entiers

`main.rs:4-22` pose l'attribut sur `catalog`, `download`, `library`, `server` et `system`, « parce que `main` ne
les utilise pas directement ». L'analyse `dead_code` de rustc est à l'échelle de la crate : ces modules **sont**
utilisés (par `app.rs`, `ui/`, `download/`), donc les attributs ne servent à rien — ils sont un reste du temps
où les modules n'étaient pas branchés. En revanche ils masquent les morts réels : c'est pour cela que
`Progress::percent` (§2.3) a survécu.

Correctif : les retirer et traiter ce que le compilateur signale alors.

---

## 3. Internationalisation

### 3.1 Les contextes d'erreur restent en français

Le `README.md` le note déjà (« Quelques détails techniques d'erreur restent en français ») ; voici l'inventaire
exact, pour que la limite puisse être levée :

- `download/manager.rs:30` (`Display` de `NoSpace`), `153` « requête HTTP », `160`/`196`/`251` « renommage »,
  `202` « ouverture {part} », `206` « création {part} », `232` « flux interrompu », `235`/`249` « écriture SD » ;
- `download/jobs.rs:249` « verrou », `250` « fiche de téléchargement absente » ;
- `system/mod.rs:238` « commande échouée ».

Ces chaînes remontent dans `i18n::err_download(&format!("{err:#}"))` (`jobs.rs:243`) ou dans
`i18n::err_wifi_scan` (`app.rs:380`), c'est-à-dire **au milieu d'une phrase traduite** : un utilisateur japonais
lit « Erreur de téléchargement : écriture SD : No space left on device ».

Correctif : un petit `enum Step { Rename, Open, Create, Write, Flush, Request }` avec `i18n::step()`, et
`.context(Step::Rename)` ; `anyhow` accepte n'importe quel `Display`.

À noter, et c'est le bon côté : `t([..; 4])` (`i18n.rs:7-9`) rend une traduction manquante **impossible à
compiler**. C'est le même mécanisme que le `loc!` de `zerocart`, et c'est ce qui permet de dire « 4 langues »
sans pari.

### 3.2 `human_size` : point décimal et unités

`library/mod.rs:38-54` :

```rust
let units: [&str; 5] = match crate::i18n::lang() {
    crate::i18n::Lang::Fr => ["o", "Ko", "Mo", "Go", "To"],
    _ => ["B", "KB", "MB", "GB", "TB"],
};
…
format!("{v:.1} {}", units[i])
```

En français, le séparateur décimal est la virgule : la carte affiche « 1.5 Go ». Et le `_ =>` donne des unités
anglaises aux trois autres langues (correct pour EN/JA/ZH), mais écrit comme un attrape-tout : une cinquième
langue hériterait silencieusement de l'anglais. Correctif : `format!("{v:.1}")` puis remplacement du `.` par `,`
si `Lang::Fr`, et une branche explicite par langue.

### 3.3 `label_text` compare sur 512 octets

```rust
// ui/mod.rs:123-134
let mut buf = [0u8; 512];
if let Ok(Some(cur)) = l.get_text_into(&mut buf) {
    if cur.to_bytes() == s.as_bytes() { return; }
}
l.set_text(Some(&cstr(s)));
```

Au-delà de 511 octets, la comparaison ne peut jamais réussir (texte tronqué ou `Err`), donc `set_text` et son
`CString` ont lieu **à chaque rendu** — précisément le cas que la fonction existe pour éviter. Aujourd'hui c'est
latent (les plus longues chaînes sont des titres OPDS d'une soixantaine de caractères et la ligne de log), mais
le jour où un titre ou un message dépasse la taille, la régression est invisible et permanente.

Correctif : comparer d'abord les longueurs, ou dimensionner le tampon sur le maximum réel de LVGL, ou garder le
dernier texte écrit par handle dans une table — le motif existe déjà deux fonctions plus bas, avec
`LAST_COLORS` (164-182).

---

## 4. Structure

### 4.1 `ui/mod.rs` : 2 068 lignes, cinq responsabilités

Le fichier contient la construction des widgets (1000-1460), les handlers (474-800), la navigation
(1465-1560), le rendu (1875-2004) et les diagnostics (2010-2066), plus la structure `Ui` et ses accesseurs. La
famille a déjà découpé le reste : `theme.rs`, `font.rs`, `home.rs`, `icons.rs`, `intro.rs`, `dlshow.rs`,
`stage.rs`. Le même découpage donnerait `ui/build.rs`, `ui/handlers.rs`, `ui/nav.rs`, `ui/render.rs`.

Pas urgent — le code est clair, commenté, et le module compile vite — mais 2 000 lignes est le seuil où un
fichier cesse d'être relisible en entier, et `coordination.md` §13.1 montre qu'il a déjà été réécrit une fois.

### 4.2 `demo.rs` est dans le binaire de série

532 lignes atteignables seulement par `--demo`/`--png` (`main.rs:73-75`), compilées dans le binaire livré avec
`opt-level="z"`, `lto` et `strip`. L'outil est réellement utile (les captures de `screenshots/` en viennent, et
`tools/screenshots.sh` le pilote) : la question est seulement de savoir s'il doit coûter quelques dizaines de Ko
dans le `.deb`. Un `#[cfg(feature = "demo")]` (ou un second binôme `required-features`) le rend gratuit au prix
d'une commande de plus dans le script de captures.

À ne pas confondre : `dlshow.rs`, `stage.rs` et `music.rs` ne sont **pas** dans ce cas — la démo est une
fonctionnalité du produit (écran d'aide, écran Téléchargements), pas un outil de développement.

### 4.3 Un workspace d'un seul membre

`Cargo.toml` se termine par `[workspace] members = ["."]`, sans doute pour empêcher Cargo de rattacher la crate
à un workspace parent. Une ligne de commentaire éviterait au prochain lecteur de se demander pourquoi
`cargo metadata` annonce un workspace qui ne contient qu'un paquet.

---

## 5. Tests

### 5.1 `app.rs` : un test sur 571 lignes

Le seul test est `the_content_name_is_guessed_from_the_file_name` (565-567). Or plusieurs fonctions pures ou
presque y sont testables sans I/O :

- `zim_name` (316-329) : URL → nom de fichier, suffixe `.zim`, chaîne de requête, repli sur `sanitize` ;
- `refresh_library` (183-201) : la fusion qui conserve les ✓ à travers un rescan — un ZIM disparu doit perdre sa
  coche, un ZIM revenu ne doit pas la retrouver silencieusement ;
- `delete_download` (302-313) : la fenêtre de confirmation (`CONFIRM_DELETE`, 5 s) et la règle « un autre nom
  annule la confirmation » ;
- `sync_downloads` (222-232) : le passage `finished` → rescan de la bibliothèque ;
- la boucle de commandes (89-143) : `Board` accepte déjà un double de `spawn` (`fn` pointeur, `jobs.rs:336`), donc
  un faux lanceur permettrait de dérouler `start`/`pause`/`remove` sans processus.

### 5.2 La navigation n'a aucun test

`nav_back` (1504-1524), `overlay_open` (1470-1474), `rebuild_group` (1600-1710) et `group_signature`
(1786-1803) codent les règles 6 et 7 de la famille — Échap = écran précédent, groupe = écran courant seul —
c'est-à-dire précisément ce qui a le plus cassé d'après `coordination.md` §7. `ui::home` a deux tests,
`ui::intro` trois, mais rien n'exerce la pile : qu'Échap sur l'Accueil quitte, qu'Échap avec une surcouche
ouverte laisse la pile intacte (1508-1510), qu'une ligne masquée sorte du groupe.

Ces tests ont besoin de LVGL, donc leur place est le mode démo : `demo.rs` construit déjà toute l'interface hors
matériel et `ZK_KEYS` injecte des touches. Un test qui lance la séquence de touches et vérifie `ui.stack` (et le
contenu du groupe) couvrirait l'ensemble des règles.

### 5.3 OPDS : un seul échantillon

`catalog/opds.rs` (371 lignes) n'a qu'un test (350-352) sur un unique `SAMPLE`. Ne sont pas couverts : une
`entry` sans lien `open-access` (139-146), un `.zim.meta4` (le code le traite explicitement), une entrée sans
`size`, un XML tronqué (le streaming ne doit pas paniquer), un préfixe de namespace différent, un flux vide.
C'est le seul endroit du programme qui lit des données distantes non fiables : il mérite le même traitement que
le faux serveur HTTP de `manager.rs`.

---

## 6. Outillage, CI, paquets

### 6.1 Aucune CI — **priorité 1**

Pas de `.github/`, pas de `rust-toolchain`, pas de `rustfmt.toml`. Mesuré :

- `cargo fmt --check` → **265 diffs sur 25 des 30 fichiers** ; le style manuel est cohérent (18 lignes
  dépassent 120 colonnes) mais tout `cargo fmt` produit maintenant un commit de 265 hunks ;
- `cargo clippy --all-targets` → 37 avertissements, tous mécaniques ;
- `cargo test --offline` → 60 tests verts en 2 s.

Tout est donc vert sauf les trois choses qu'une CI vérifierait. Un workflow d'une vingtaine de lignes
(`fmt --check`, `clippy -D warnings`, `test --offline`, `build --target aarch64-unknown-linux-gnu`) transforme
le reste de ce document en choses que la machine attrape. Même constat que `zerocart` §6.1.

### 6.2 Pas de `rustfmt.toml`

Le style à la main est proche de rustfmt avec `max_width = 120`. Ajouter `rustfmt.toml`
(`max_width = 120`, `use_small_heuristics = "Max"`), lancer `cargo fmt` une fois : 265 hunks de pur formatage.
Faire ce commit maintenant, c'est le faire seul ; plus tard, c'est le faire par-dessus du travail.

### 6.3 Les 37 avertissements clippy

Par lint : `drop_non_drop` ×14, `needless_question_mark` ×5, `manual_is_multiple_of` ×4 (`main.rs:205,208`…),
`needless_borrow` ×2, `redundant_closure` ×2, `doc_lazy_continuation` ×2, `type_complexity` ×1
(`theme.rs:357`), `useless_conversion` ×1, `map_or` ×1, `io_other_error` ×1, `needless_range_loop` ×2
(`ui/mod.rs:1908,1946`), `manual_checked_div` ×1, `sort_by_key` ×1 (`system/mod.rs:90`).

Le groupe `drop_non_drop` est le seul intéressant : ces `drop(b)` sont **volontaires** — ils relâchent un
emprunt `ObjMut` avant l'appel LVGL suivant (par exemple `ui/mod.rs:443-453`). Les supprimer casserait la
compilation ; le bon correctif est un `#[allow(clippy::drop_non_drop)]` commenté sur le bloc ou sur un helper.
Même remarque pour `needless_range_loop` en 1908/1946 : la boucle indexe `rows` et `lib`/`slots` en même temps,
la suggestion de clippy (`.iter().enumerate()`) ne s'applique pas.

### 6.4 `IMG_2771.MOV`

55 Mo non suivis à la racine, invisibles parce que `*.MOV` est dans `.gitignore`. Ils sont donc dans l'arbre, se
font copier par n'importe quelle sauvegarde, et finiraient dans le `.deb` si `packaging/` venait à globber la
racine. À déplacer hors du dépôt (ou dans `dist/`, déjà ignoré).

### 6.5 Dépendance épinglée par tag

`zerostack-cardputer3d` est épinglée par tag (`v0.3.0`). Un tag peut être déplacé ; `Cargo.lock` protège cette
arborescence, pas une reconstruction après `cargo update`. Épingler par `rev` si le dépôt distant peut bouger
(même remarque que `zerocart` §6.6). À noter au crédit du projet : la version est cohérente partout et un test
la vérifie (`main.rs:221-226` lit `app-builder.json`).

---

## 7. Ce qui est déjà bon (à ne pas casser)

- **La discipline du token LVGL** : le backend ne touche jamais LVGL (`app.rs:3-5`), la thread evdev ne pose que
  des atomiques (`hal/keyboard.rs:61-72`), `refresh` est le seul endroit qui mute des widgets, et
  `LvglAccess` (`Guard`, `main.rs:46-48`) le fait respecter par le type. C'est l'invariant le plus dur de la
  famille et il tient.
- **Les écritures LVGL inutiles sont évitées** : `label_text`, `text_color`, `set_hidden`, `sync_language` ont
  tous un cache de dernière valeur, et `group_signature` (1865-1868) ne reconstruit le groupe que si la
  structure change — c'est le correctif d'un vrai bug (le focus sautait à chaque message).
- **La chaîne de téléchargement** : `.part` → renommage, reprise `Range`, traitement du 416, `Retries` qui
  n'accorde du crédit qu'à un vrai progrès (`jobs.rs:207-229`), backoff plafonné à 60 s, `MARGIN` vérifiée
  **avant** de toucher au moindre fichier. C'est la partie qui a visiblement vécu sur l'appareil.
- **La supervision de `kiwix-serve`** : unité utilisateur temporaire, `adopt()` à la réouverture, `reset-failed`
  avant démarrage, suppression de `--nolocalpages` documentée (`server/mod.rs:91-92,116-122`). Chacun de ces
  points est un bug qui a coûté une session sur carte.
- **`sudo`** : mot de passe sur `stdin` seulement, vidé, aucune règle sudoers, détection `NoNewPrivs`
  (`sudo.rs:1-13,45`) — et 7 tests, dont « a hung helper times out ».
- **60 tests hors ligne en 2 s**, avec un faux serveur HTTP, un faux `sudo`, un chiptune déterministe
  (`music.rs`) et une validation du pixel art (`icons.rs`).
- **`zlog!`** derrière un `OnceLock` sur `ZK_DEBUG` (`main.rs:36-44`) : le journal est muet en production sans
  coût par appel.
- **Documentation** : `coordination.md` est d'une utilité rare (pièges, diagnostic CPU, justification de la
  refonte UI) ; les « Limites connues » du README sont honnêtes et à jour.

---

## 8. Ordre suggéré

1. **§6.1/6.2/6.3** — CI, `rustfmt.toml`, `cargo fmt`, les 37 avertissements. Une session, et tout le reste
   devient vérifiable automatiquement.
2. **§1.2** (`stop`/`discard`) — le seul point qui peut perdre un fichier ou faire réapparaître une ligne
   effacée. C'est aussi le plus petit diff de la liste.
3. **§1.1** (rendu permanent) — la règle que le propriétaire a lui-même écrite ; le plus gros gain de CPU, de
   chaleur et d'autonomie sur un CM0, et il rend §3.3 sans objet.
4. **§1.5 et §1.4** (vérité du serveur) — deux mensonges visibles : une coche qui ne sert rien, un serveur qui
   cesse de se relancer.
5. **§2.1** (espace libre) — une carte pleine en plein téléchargement est le pire échec possible du produit.
6. **§1.3** (I/O bloquante) — invisible aujourd'hui, mais le scan SD deux fois par seconde se verra sur la
   batterie.
7. **§2.2** (log) et **§3.1** (i18n des erreurs) — petits diffs, qualité visible.
8. **§5.1/5.2** (tests de `app.rs` et de la navigation) avec **§4.1** (découpage de `ui/mod.rs`) : les deux vont
   ensemble, le découpage rend les tests possibles.
