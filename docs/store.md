# Publication sur le CardputerZero AppStore

**1.1.0 soumise le 2026-12-15** (PR CardputerZero/packages n°1639), vidéo jointe à la release
GitHub `v1.1.0`. Les mises à jour d'un paquet déjà publié sont fusionnées
automatiquement si la validation passe ; les versions précédentes disparaissent
du store au déploiement. `czdev publish` n'est lancé que sur décision du
propriétaire.

## Ce qui est prêt

| Élément | Fichier |
|---|---|
| Fiche (résumé, description, catégorie, permissions, langues) | `app-builder.json` |
| Captures 320×170 de la fiche (6, en anglais) | `screenshots/*-en.png` |
| Les mêmes en français | `screenshots/*-fr.png` |
| Icône 260×260 | `packaging/icon.png` |
| Paquet arm64 | `sh packaging/build-deb.sh` → `dist/` |

Les captures viennent du mode démo (données fictives) et se refont avec
`sh tools/screenshots.sh`.

Nom de paquet `zerokiwix` et code de partage `ZKWX` : libres dans
`CardputerZero/packages` au 2026-12-02. À revérifier au moment de publier.

## À décider avant de publier

1. **`background_service: true`.** Aucun service n'est installé, mais les
   téléchargements et le serveur continuent hors de l'application. Déclaré à
   `true` par prudence.
2. **Point d'accès ouvert** et serveur sans authentification : c'est écrit dans
   la description. Un mot de passe avant publication serait préférable.
3. **Nom** : « ZeroKiwix » sur la fiche et dans le lanceur, « Zerokiwix » dans
   la barre de titre.

## La vidéo (obligatoire pour une première publication)

Une courte vidéo de l'application **sur l'appareil réel**, à poster en
commentaire de la PR. Un mainteneur la regarde avant de fusionner.

### Préparer

- Installer le paquet qui sera publié.
- Avoir un petit `.zim` déjà complet dans la bibliothèque, et un fichier assez
  gros à télécharger pour voir la progression.
- Monter le son (touche `M` si la musique est coupée).
- Brancher le chargeur, nettoyer l'écran, filmer de face sans reflet.
- Ne pas filmer l'écran **Système après un scan** (noms des réseaux voisins),
  ni la saisie du mot de passe. L'accueil affiche l'adresse IP locale.

Un téléphone inscrit la position GPS dans le fichier : publier une copie sans
métadonnées (GitHub limite la pièce jointe à 10 Mo avec un compte gratuit) :

```sh
ffmpeg -i video.MOV -map 0:v:0 -map 0:a:0 -map_metadata -1 -map_chapters -1 \
  -vf "zscale=t=linear:npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,scale=1280:-2,format=yuv420p" \
  -c:v libx264 -crf 25 -maxrate 2000k -bufsize 4000k -c:a aac -b:a 96k dist/zerokiwix-demo.mp4
```

(la chaîne `zscale`/`tonemap` convertit une vidéo HDR ; l'enlever sinon.)

### Plan proposé (60 à 90 secondes)

| Durée | À montrer |
|---|---|
| 5 s | lancement depuis APPLaunch |
| 10 s | accueil : parcourir les tuiles avec `Z`/`C` et `F`/`X` |
| 15 s | `H` : l'aide en démo, avec le son ; `Échap` |
| 15 s | Télécharger : recherche, catalogue, `Entrée` sur un fichier |
| 15 s | page des téléchargements en 3D ; `Entrée` pause puis reprise |
| 10 s | bibliothèque : cocher le fichier prêt ; démarrer le serveur |
| 15 s | un téléphone ouvre l'adresse affichée et lit un article |

Le fichier vidéo ne va pas dans le dépôt (`*.mp4` et `*.mov` sont ignorés) ; il
peut être joint à la release GitHub.

## Publier (par le propriétaire)

Version à publier : la **1.1.0** (revue de code complète). Une fois la vidéo prête, ces commandes
(procédure reprise des applications sœurs) :

```sh
# 1. paquet de la version à publier
sh packaging/build-deb.sh

# 2. mettre à jour AppBuilder et le fork du store
git -C ~/AppBuilder pull
gh repo sync sukoshi1507/packages

# 3. depuis la racine du dépôt
GIT_CONFIG_COUNT=1 \
GIT_CONFIG_KEY_0=url.https://github.com/.insteadOf \
GIT_CONFIG_VALUE_0=git@github.com: \
~/AppBuilder/czdev publish --deb dist/Zerokiwix_1.1.0_rev1_arm64.deb
```

Puis poster la vidéo dans la PR ouverte sur `CardputerZero/packages`. Les
versions suivantes sont fusionnées automatiquement si la validation passe.

`czdev` contrôle la fiche avant d'envoyer quoi que ce soit. Le store refuse
notamment les services système lancés en root, les fichiers installés hors des
emplacements prévus et les scripts d'installation dangereux ; le paquet n'a ni
service ni script d'installation.
