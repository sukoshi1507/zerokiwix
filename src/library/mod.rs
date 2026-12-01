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
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        out.push(ZimEntry { path, name, size, selected: false });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Formatage lisible d'une taille en octets.
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["o", "Ko", "Mo", "Go", "To"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} {}", UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}
