#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Logo Zerokiwix dans le style de la famille ZeroStack (tuile, zéro barré, une couleur d'accent) :
un livre ouvert sur lequel repose le zéro barré (thème Kiwix : le savoir hors-ligne).
Réutilise les helpers `tile()` et `zero()` de ../../zerostack-logos/make_logos.py sans l'exécuter.

usage: make_logo.py   -> assets/logo/zerokiwix.svg, assets/images/zerokiwix{,_100,_80}.png, packaging/icon.png
besoin de rsvg-convert."""
import os
import subprocess

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
FAMILY = os.path.join(ROOT, "..", "zerostack-logos", "make_logos.py")
src = open(FAMILY).read().split("# ---- ZeroCart")[0]
ns = {}
exec(compile(src, FAMILY, "exec"), ns)  # définit zero() et tile() ; n'écrit rien
zero, tile = ns["zero"], ns["tile"]
# Rose : dernière couleur de la famille libre (§10.1), distincte et lisible sur fond sombre.
PINK = "#ff5fa2"


def kiwix(c):
    """Livre ouvert (2 pages + dos) surmonté du zéro barré de la famille."""
    body = f'''<path d="M256 326c-26-18-72-28-122-24v118c50-4 96 6 122 24" stroke-width="12"/>
<path d="M256 326c26-18 72-28 122-24v118c-50-4-96 6-122 24" stroke-width="12"/>
<path d="M256 326v118" stroke-width="10"/>
<g stroke-width="6" stroke-opacity=".5">
 <path d="M176 344h44"/><path d="M176 366h52"/><path d="M176 388h38"/>
 <path d="M292 344h44"/><path d="M292 366h52"/><path d="M292 388h38"/>
</g>
{zero(c, 256, 216, 66, 116, 13)}
<g fill="{c}" stroke="none"><rect x="128" y="286" width="20" height="20" rx="5"/><rect x="364" y="286" width="20" height="20" rx="5"/></g>'''
    return tile(c, "ZeroKiwix", body)


svg_path = os.path.join(ROOT, "assets", "logo", "zerokiwix.svg")
os.makedirs(os.path.dirname(svg_path), exist_ok=True)
open(svg_path, "w").write(kiwix(PINK))


def render(size, path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size), svg_path, "-o", path], check=True)


for name, size in (("zerokiwix.png", 100), ("zerokiwix_100.png", 100), ("zerokiwix_80.png", 80)):
    render(size, os.path.join(ROOT, "assets", "images", name))
render(260, os.path.join(ROOT, "packaging", "icon.png"))
print("logo written")
