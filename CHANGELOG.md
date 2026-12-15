# Changelog

## 1.1.0 (2026-12-15)

Revue de code complète (`REVIEW.md`) : tout ce qu'elle relevait est traité.

- Au repos, l'application ne repeint plus ni ne recopie rien : le backend ne
  réveille l'interface que lorsqu'une valeur change, l'adresse IP n'est plus
  relue chaque seconde, la liste des téléchargements chaque seconde et demie
  que s'il y en a un en cours, et seul l'écran affiché est repeint.
- Effacer ou mettre en pause un téléchargement vérifie le travailleur avant de
  le tuer (SIGTERM puis SIGKILL) et n'efface plus rien sous un travailleur
  vivant : une ligne supprimée ne revient plus en erreur.
- La place libre est partagée : quatre téléchargements ne peuvent plus, ensemble,
  dépasser la carte ; la taille inconnue exige au moins la marge, et la place est
  recontrôlée pendant l'écriture.
- Cocher ou décocher un ZIM pendant que le serveur tourne relance le serveur sur
  la nouvelle sélection (la colonne ✓ dit enfin vrai) ; tout décocher l'arrête.
- Le serveur relancé sans systemd retrouve son crédit de relances après une
  minute de bon fonctionnement ou un ordre de l'utilisateur.
- Chaque écran a son journal (téléchargements, serveur, système) : une erreur
  Wi-Fi n'apparaît plus sur les téléchargements, et un message s'efface au bout
  de 20 s.
- Plus aucun détail d'erreur en français dans une phrase traduite ; tailles avec
  la virgule en français (« 1,5 Go »).
- Le catalogue décode `&amp;` et les caractères numériques, et ne mélange plus
  le texte d'un champ à celui du suivant.
- `parse_local_ip` ne s'arrête plus sur une ligne étrangère.
- Le mode démo (`--demo`, captures) n'est plus dans le paquet : `--features demo`.
- Interne : `ui/mod.rs` découpé en cinq fichiers, CI, `rustfmt.toml`, clippy
  sans avertissement, dépendance épinglée par commit, 60 → 87 tests.

## 1.0.3 (2026-12-03)

- Gh0st OS : l'écran peut s'éteindre sur la page des téléchargements (ils
  continuent) ; seule l'aide le garde allumé.
- Gh0st OS : les téléchargements arrêtés par la fermeture de l'application
  repartent seuls à la réouverture (il fallait `Entrée`).

## 1.0.2 (2026-12-03)

- Gh0st OS : en arrière-plan (Fn+K) ou écran éteint, les téléchargements et le
  serveur ne sont plus gelés. L'application parle le lien « shell », cesse de
  dessiner et de jouer sa musique, et le fichier `.desktop` déclare
  `X-Gh0st-Permissions=network` et `X-Gh0st-Background=true`.
- Gh0st OS : fermer l'application (Échap maintenu, SIGTERM) arrête proprement le
  serveur et les téléchargements qu'elle a lancés ; ils reprennent ensuite.
- Écran et clavier : ceux que désigne le lanceur, sinon la détection d'avant.
- Au repos, la boucle de l'interface se réveille bien moins souvent.
- Gh0st OS 0.6.0 no longer lets the `--sudo sudo` words of the `Exec` line take
  an app out of its sandbox, so they are gone. For shutdown, the access point
  and protected Wi-Fi, turn Isolation off in Settings > Apps > ZeroKiwix; the
  message and the README say so.

## 1.0.1 (2026-12-03)

- Downloads retry on their own after a network cut or a stalled connection, and
  show it; shorter error messages.
- The language can be changed from the System screen (and still from the
  catalog).

## 1.0.0 (2026-12-02)

- Colour code of the ZeroStack family (red frame, yellow corners) and a home
  screen made of icon tiles, navigated in all four directions.
- Store listing: `app-builder.json` and screenshots.
- Help text mentions the `Z`/`C` keys; the HTTP user agent carries the version.

## 0.9.0 (2026-12-02)

- First release: Kiwix catalog, resumable downloads that keep running after the
  app is closed, local library, `kiwix-serve`, Wi-Fi scan, access point and
  shutdown.
- French, English, Japanese and Simplified Chinese.
- Demoscene help screen and 3D download screen with chiptune music.
