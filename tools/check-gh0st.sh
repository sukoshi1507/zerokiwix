#!/bin/sh
# SPDX-License-Identifier: MIT
# `src/gh0st.rs` est recopié à l'identique dans les applications ZeroStack voisines : rien ne
# l'impose. Ce script compare cette copie à celles des dépôts frères (même dossier parent) et
# sort en erreur si l'une diffère.  sh tools/check-gh0st.sh
set -eu
cd "$(dirname "$0")/.."
status=0
for other in ../*/src/gh0st.rs; do
    [ -f "$other" ] || continue
    case "$other" in ../zerokiwix/*) continue ;; esac
    if cmp -s src/gh0st.rs "$other"; then
        echo "identique : $other"
    else
        echo "DIFFÈRE   : $other"
        diff -u src/gh0st.rs "$other" | head -n "${LINES_SHOWN:-20}" || true
        status=1
    fi
done
exit $status
