#!/bin/sh
# SPDX-License-Identifier: MIT
# Captures 320×170 de la fiche du store et du README, par le mode démo (aucun
# matériel, données fictives).  sh tools/screenshots.sh
# La planche du README demande ImageMagick (`montage`).
set -eu
cd "$(dirname "$0")/.."
CARGO=${CARGO:-cargo}
"$CARGO" build --quiet --features demo
Z=target/debug/zerokiwix
mkdir -p screenshots docs
shot() { # <scène> <langue> <instant>
    "$Z" --demo "$1" --lang "$2" --at "$3" --png "screenshots/$1-$2.png" >/dev/null
}
for lang in en fr; do
    for scene in home library catalog server; do shot "$scene" "$lang" 2; done
    shot downloads "$lang" 4.3
    shot help "$lang" 15
done
if command -v montage >/dev/null 2>&1; then
    montage screenshots/home-fr.png screenshots/library-fr.png screenshots/catalog-fr.png \
        screenshots/downloads-fr.png screenshots/server-fr.png screenshots/help-fr.png \
        -tile 3x -geometry 320x170+6+6 -background '#4a3a3c' docs/ecrans.png
fi
echo "== captures : screenshots/ et docs/ecrans.png"
