#!/bin/sh
# SPDX-License-Identifier: MIT
# Construit le paquet Debian (arm64).  packaging/build-deb.sh [--revision rev1]
# Nécessite la cible Rust aarch64 et aarch64-linux-gnu-gcc (voir .cargo/config.toml).
# Sortie : dist/Zerokiwix_<version>_<revision>_arm64.deb
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
CARGO=${CARGO:-cargo}
REVISION=rev1
while [ $# -gt 0 ]; do
    case "$1" in
        --revision) shift; REVISION=$1 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
[ -n "$VERSION" ] || { echo "cannot read the version from Cargo.toml" >&2; exit 1; }
NAME=Zerokiwix_${VERSION}_${REVISION}_arm64
STAGE="$ROOT/dist/deb/$NAME"
OUT="$ROOT/dist/$NAME.deb"

"$CARGO" build --release --target aarch64-unknown-linux-gnu
TARGET="$ROOT/target/aarch64-unknown-linux-gnu/release"
[ -x "$TARGET/zerokiwix" ] || { echo "missing $TARGET/zerokiwix" >&2; exit 1; }

# L'icône vient du générateur §10.1 (tools/make_logo.py) : sans elle, pas d'entrée
# lisible dans APPLaunch. On régénère plutôt que d'échouer silencieusement.
if [ ! -f "$ROOT/packaging/icon.png" ]; then
    python3 "$ROOT/tools/make_logo.py"
fi

# La glibc de l'appareil est la 2.41 : un symbole plus récent (la chaîne croisée
# de l'hôte l'est souvent) donnerait un paquet qui ne démarre pas.
OBJDUMP="${OBJDUMP:-aarch64-linux-gnu-objdump}"
SYMS="$("$OBJDUMP" -T "$TARGET/zerokiwix")"
if printf '%s\n' "$SYMS" | grep -E 'GLIBC_2\.(4[2-9]|[5-9][0-9])'; then
    echo "the binary needs a glibc newer than the device's 2.41 (see src/compat.rs)" >&2; exit 1
fi

rm -rf "$STAGE"
install -d -m 755 "$STAGE/DEBIAN" "$STAGE/usr/bin" \
    "$STAGE/usr/share/APPLaunch/applications" "$STAGE/usr/share/APPLaunch/share/images" \
    "$STAGE/usr/share/doc/zerokiwix"
install -m 755 "$TARGET/zerokiwix" "$STAGE/usr/bin/zerokiwix"
install -m 644 "$ROOT/packaging/icon.png" "$STAGE/usr/share/APPLaunch/share/images/zerokiwix.png"

cat > "$STAGE/usr/share/APPLaunch/applications/zerokiwix.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=ZeroKiwix
Comment=Read offline Kiwix archives (ZIM)
Exec=/usr/bin/zerokiwix --sudo sudo
Icon=share/images/zerokiwix.png
Terminal=false
Categories=Education;Utility;
StartupNotify=false
DESKTOP
chmod 644 "$STAGE/usr/share/APPLaunch/applications/zerokiwix.desktop"

# L'app a besoin de sudo (§10.5) et Gh0st OS ne la lance hors de son bwrap (où
# sudo ne peut rien donner) que si un mot de la ligne `Exec` est `sudo` :
# `--sudo sudo` nomme la commande réellement utilisée. Échouer si c'est perdu.
grep -Eq '^Exec=.*[[:space:]]sudo([[:space:]]|$)' "$STAGE/usr/share/APPLaunch/applications/zerokiwix.desktop" || {
    echo "the Exec line must contain a sudo word (see the comment above)" >&2; exit 1; }

install -m 644 "$ROOT/README.md" "$STAGE/usr/share/doc/zerokiwix/README.md"
if [ -f "$ROOT/LICENSE" ]; then
    install -m 644 "$ROOT/LICENSE" "$STAGE/usr/share/doc/zerokiwix/copyright"
else
    # LICENSE (MIT) est à ajouter par le propriétaire (§11) : on publie quand
    # même une notice honnête plutôt que de faire échouer le build.
    echo "warning: LICENSE missing, writing a placeholder copyright (owner adds it, §11)" >&2
    cat > "$STAGE/usr/share/doc/zerokiwix/copyright" <<'NOTICE'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: zerokiwix

Files: *
Copyright: 2026 sukoshi1507
License: MIT
 The full MIT license text is shipped upstream as LICENSE.
NOTICE
fi

SIZE=$(du -sk --exclude=DEBIAN "$STAGE" | cut -f1)
cat > "$STAGE/DEBIAN/control" <<CONTROL
Package: zerokiwix
Version: ${VERSION}-${REVISION}
Architecture: arm64
Maintainer: sukoshi1507 <17269210+sukoshi1507@users.noreply.github.com>
Installed-Size: ${SIZE}
Section: education
Priority: optional
Depends: fonts-noto-cjk, kiwix-tools, curl, network-manager, sudo
Recommends: pipewire-bin, alsa-utils
Description: Offline Kiwix reader and server for the Cardputer Zero
 Reads and serves Kiwix archives (ZIM) on a Cardputer Zero / Raspberry Pi CM0
 without X11 or Wayland: browse a catalog, download archives with resume,
 manage a library and run kiwix-serve, driven entirely from the built-in
 keyboard. Small framebuffer UI (LVGL), no desktop session required.
CONTROL
mkdir -p "$ROOT/dist"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT"
echo "== done: $OUT"
