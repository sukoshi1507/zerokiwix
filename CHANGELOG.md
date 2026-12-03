# Changelog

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
