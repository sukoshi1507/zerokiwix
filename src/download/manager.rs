//! Téléchargement de fichiers `.zim` en streaming avec reprise (HTTP `Range`).
//!
//! Écrit directement sur la carte SD par blocs de 32 Ko : la RAM utilisée
//! reste constante quel que soit la taille du fichier.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::{Context, Result};
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

/// Taille d'écriture sur la carte SD.
const CHUNK: usize = 32 * 1024;

/// État partagé d'une tâche de téléchargement (lu par l'UI).
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    /// Vitesse instantanée en octets/s (calculée côté UI).
    pub speed: AtomicU64,
    pub paused: AtomicBool,
    pub cancelled: AtomicBool,
    pub finished: AtomicBool,
    pub error: AtomicBool,
}

impl Progress {
    pub fn percent(&self) -> u8 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0;
        }
        ((self.done.load(Ordering::Relaxed) * 100) / total).min(100) as u8
    }
}

/// Une tâche de téléchargement.
pub struct Download {
    pub url: String,
    pub dest: PathBuf,
    pub progress: Arc<Progress>,
}

impl Download {
    pub fn new(url: impl Into<String>, dest: impl Into<PathBuf>) -> Self {
        Self {
            url: url.into(),
            dest: dest.into(),
            progress: Arc::new(Progress::default()),
        }
    }

    /// Lance le téléchargement (à exécuter dans une task tokio).
    ///
    /// Reprend là où le fichier s'arrêtait : la taille existante sert de
    /// point de départ pour l'en-tête `Range: bytes=<n>-`.
    pub async fn run(self, http: reqwest::Client) -> Result<()> {
        let dest = self.dest.clone();
        let prog = Arc::clone(&self.progress);

        // Taille déjà présente sur la carte SD (reprise).
        let existing = tokio::fs::metadata(&dest).await.map(|m| m.len()).unwrap_or(0);
        let mut req = http.get(&self.url);
        if existing > 0 {
            req = req.header("Range", format!("bytes={existing}-"));
        }

        let resp = req.send().await.context("requête HTTP")?;
        let status = resp.status();
        let append = status == reqwest::StatusCode::PARTIAL_CONTENT;
        if !append && !status.is_success() {
            prog.error.store(true, Ordering::Relaxed);
            anyhow::bail!("HTTP {status}");
        }

        let total = resp
            .content_length()
            .map(|l| l + if append { existing } else { 0 })
            .unwrap_or(0);
        prog.total.store(total, Ordering::Relaxed);
        prog.done.store(existing, Ordering::Relaxed);

        let mut file = if append {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&dest)
                .await
                .with_context(|| format!("ouverture {}", dest.display()))?
        } else {
            ensure_parent(&dest).await?;
            tokio::fs::File::create(&dest)
                .await
                .with_context(|| format!("création {}", dest.display()))?
        };

        let mut stream = resp.bytes_stream();
        let mut last_tick = std::time::Instant::now();
        let mut last_bytes = existing;

        while let Some(chunk) = stream.next().await {
            if prog.cancelled.load(Ordering::Relaxed) {
                prog.error.store(true, Ordering::Relaxed);
                anyhow::bail!("annulé");
            }
            while prog.paused.load(Ordering::Relaxed) {
                if prog.cancelled.load(Ordering::Relaxed) {
                    prog.error.store(true, Ordering::Relaxed);
                    anyhow::bail!("annulé");
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }

            let bytes = chunk.context("flux interrompu")?;
            file.write_all(&bytes).await.context("écriture SD")?;
            let done = prog.done.fetch_add(bytes.len() as u64, Ordering::Relaxed) + bytes.len() as u64;

            // Vitesse mise à jour ~2 fois par seconde.
            if last_tick.elapsed().as_millis() >= 500 {
                let dt = last_tick.elapsed().as_secs_f64().max(1e-3);
                let speed = ((done - last_bytes) as f64 / dt) as u64;
                prog.speed.store(speed, Ordering::Relaxed);
                last_tick = std::time::Instant::now();
                last_bytes = done;
            }
        }

        file.flush().await?;
        prog.finished.store(true, Ordering::Relaxed);
        prog.speed.store(0, Ordering::Relaxed);
        Ok(())
    }
}

/// Retourne le chemin de destination pour un nom de fichier donné.
pub fn dest_for(library_dir: &Path, name: &str) -> PathBuf {
    library_dir.join(name)
}

/// Crée le répertoire parent du fichier de destination (répertoire de la
/// bibliothèque absent sur une installation fraîche : `create_dir_all`
/// ne marche que si le parent est inscriptible — cf. `default_lib_dir`).
async fn ensure_parent(dest: &Path) -> Result<()> {
    let Some(parent) = dest.parent() else { return Ok(()) };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    tokio::fs::create_dir_all(parent)
        .await
        .with_context(|| format!("création {}", parent.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le répertoire parent manquant est créé avant l'écriture du fichier
    /// (bibliothèque absente sur une installation fraîche).
    #[tokio::test]
    async fn creates_the_missing_parent_directory() {
        let base = std::env::temp_dir().join(format!("zk-dl-test-{}", std::process::id()));
        let dest = base.join("sous/repertoire").join("a.zim");
        ensure_parent(&dest).await.unwrap();
        assert!(dest.parent().unwrap().is_dir());
        // Créé deux fois : pas d'erreur (create_dir_all est idempotent).
        ensure_parent(&dest).await.unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }
}
