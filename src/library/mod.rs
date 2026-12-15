//! Bibliothèque locale : scan des fichiers `.zim` sur la carte SD.

use std::path::{Path, PathBuf};

use anyhow::Result;

/// Un fichier ZIM présent localement.
#[derive(Debug, Clone)]
pub struct ZimEntry {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    /// Coché = servi par `kiwix-serve`.
    pub selected: bool,
}

/// Liste les `.zim` d'un répertoire (non récursif, tri par nom).
pub fn scan(dir: &Path) -> Result<Vec<ZimEntry>> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(out) };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("zim") {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        out.push(ZimEntry { path, name, size, selected: false });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Formatage lisible d'une taille en octets : unités et séparateur décimal de
/// la langue (virgule en français).
pub fn human_size(bytes: u64) -> String {
    use crate::i18n::Lang;
    let lang = crate::i18n::lang();
    let units: [&str; 5] = match lang {
        Lang::Fr => ["o", "Ko", "Mo", "Go", "To"],
        Lang::En | Lang::Ja | Lang::Zh => ["B", "KB", "MB", "GB", "TB"],
    };
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        return format!("{bytes} {}", units[i]);
    }
    let number = format!("{v:.1}");
    let number = if lang == Lang::Fr { number.replace('.', ",") } else { number };
    format!("{number} {}", units[i])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::LANG;
    use std::sync::atomic::Ordering;

    #[test]
    fn sizes_use_the_decimal_mark_and_units_of_the_language() {
        let _lock = crate::i18n::tests::lang_lock();
        let size = 3 * 1024 * 1024 * 1024 / 2;
        for (lang, want) in [(0, "1,5 Go"), (1, "1.5 GB"), (2, "1.5 GB"), (3, "1.5 GB")] {
            LANG.store(lang, Ordering::Relaxed);
            assert_eq!(human_size(size), want);
        }
        LANG.store(0, Ordering::Relaxed);
        assert_eq!(human_size(512), "512 o");
        LANG.store(1, Ordering::Relaxed);
        assert_eq!(human_size(512), "512 B");
        LANG.store(0, Ordering::Relaxed);
    }
}
