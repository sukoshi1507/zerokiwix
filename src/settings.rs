//! Réglages mémorisés d'un lancement à l'autre (§10.3 : la langue choisie).
//!
//! Un petit fichier texte `clé=valeur` : une seule clé ne justifie pas une
//! dépendance de sérialisation.

use std::io;
use std::path::{Path, PathBuf};

use crate::i18n::Lang;

/// Emplacement du fichier : `ZK_CONFIG`, sinon
/// `~/.local/share/zerokiwix/settings` (même racine que la bibliothèque).
pub fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("ZK_CONFIG").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".local/share/zerokiwix/settings"))
}

/// Langue mémorisée (index de [`Lang`]) ; français si le fichier manque ou
/// ne se comprend pas.
pub fn load_lang(path: &Path) -> u8 {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .find_map(|l| l.trim().strip_prefix("lang="))
        .and_then(Lang::parse)
        .unwrap_or(Lang::Fr) as u8
}

/// Écrit la langue (fichier temporaire puis renommage : jamais à moitié écrit).
pub fn save_lang(path: &Path, lang: u8) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, format!("lang={}\n", Lang::from_index(lang).code()))?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_survives_a_restart() {
        let base = std::env::temp_dir().join(format!("zk-set-test-{}", std::process::id()));
        let file = base.join("sous/settings");
        assert_eq!(load_lang(&file), 0, "fichier absent");
        for l in Lang::ALL {
            save_lang(&file, l as u8).unwrap();
            assert_eq!(load_lang(&file), l as u8);
        }
        save_lang(&file, 0).unwrap();
        assert_eq!(load_lang(&file), 0);
        std::fs::write(&file, "n'importe quoi").unwrap();
        assert_eq!(load_lang(&file), 0, "fichier illisible");
        let _ = std::fs::remove_dir_all(&base);
    }
}
