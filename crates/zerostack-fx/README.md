# zerostack-fx

Effets et son « demoscene » réutilisables par les applications ZeroStack, nés
dans Zerokiwix. Aucun lien avec une interface graphique ni avec une
application : tout se dessine sur la `Surface` de
[`zerostack-cardputer3d`](https://github.com/sukoshi1507/zerostack-cardputer3d),
et les couleurs sont toujours passées par l'appelant.

| Module | Contenu |
|---|---|
| `rgb565` | un tampon RGB565 (framebuffer, canevas) vu comme une `Surface` |
| `starfield` | champ d'étoiles en perspective, avec traînées |
| `bounce` | cubes 3D qui rebondissent en rythme, sol quadrillé et ombres |
| `synth` | voix chiptune (impulsion, basse triangle, batterie), écho, mixage |
| `player` | lecture en boucle d'un morceau PCM par `pw-cat` ou `aplay` |
| `text` | raccourcir un texte à une largeur en pixels |

Depuis un autre dépôt :

```toml
zerostack-fx = { git = "https://github.com/sukoshi1507/zerokiwix", branch = "main" }
```

(à épingler sur un `rev` ou un tag). Licence MIT, comme Zerokiwix.

Attention, binaire croisé avec une glibc plus récente que celle de la carte :
`atan2f` (utilisé par le tunnel de `zerostack-cardputer3d`) peut empêcher le
démarrage, voir `src/compat.rs` de Zerokiwix.
