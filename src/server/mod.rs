//! Supervision du binaire `kiwix-serve` (limité en RAM pour le CM0).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};

use anyhow::{Context, Result};
use tokio::process::{Child, Command};

/// État partagé du serveur (lu par l'UI).
#[derive(Default)]
pub struct ServerState {
    pub running: AtomicBool,
    pub port: AtomicU16,
    pub restarts: AtomicU16,
}

pub struct KiwixServer {
    child: Option<Child>,
    state: Arc<ServerState>,
    binary: PathBuf,
    port: u16,
    threads: usize,
    zims: Vec<PathBuf>,
}

impl KiwixServer {
    pub fn new(binary: impl Into<PathBuf>, port: u16, threads: usize, state: Arc<ServerState>) -> Self {
        Self {
            child: None,
            state,
            binary: binary.into(),
            port,
            threads,
            zims: Vec::new(),
        }
    }

    pub fn set_zims(&mut self, zims: Vec<PathBuf>) {
        self.zims = zims;
    }

    /// Démarre `kiwix-serve` sur les ZIM sélectionnés.
    pub async fn start(&mut self) -> Result<()> {
        if self.child.is_some() {
            return Ok(());
        }
        let mut cmd = Command::new(&self.binary);
        cmd.arg(format!("--port={}", self.port))
            .arg(format!("--threads={}", self.threads))
            // `--nolocalpages` n'existe plus : kiwix-tools 3.7 l'a retiré
            // (inconnu → exit 2 immédiat, stderr dédié → serveur fantôme).
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for z in &self.zims {
            cmd.arg(z);
        }
        let child = cmd
            .spawn()
            .with_context(|| format!("lancement {}", self.binary.display()))?;
        self.child = Some(child);
        self.state.running.store(true, Ordering::Relaxed);
        self.state.port.store(self.port, Ordering::Relaxed);
        Ok(())
    }

    /// Arrêt propre : `SIGTERM`, puis `SIGKILL` si nécessaire.
    pub async fn stop(&mut self) -> Result<()> {
        if let Some(mut child) = self.child.take() {
            // SIGTERM (unix) via start_kill + wait, kill_on_drop en secours.
            let _ = child.start_kill();
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(3),
                child.wait(),
            )
            .await;
        }
        self.state.running.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// Redémarre si le processus est mort (appelé périodiquement).
    pub async fn supervise(&mut self) -> Result<()> {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    // Crash : redémarrage limité.
                    self.child = None;
                    self.state.running.store(false, Ordering::Relaxed);
                    if status.success() {
                        return Ok(());
                    }
                    let r = self.state.restarts.fetch_add(1, Ordering::Relaxed);
                    if r < 5 {
                        self.start().await?;
                    } else {
                        // Rendu visible dans le journal (sinon le bouton
                        // repasse à « Serveur: OFF » sans aucune explication).
                        crate::state::push_msg(crate::state::UiMsg::Log(
                            "Serveur : kiwix-serve a planté (5 tentatives)".into(),
                        ));
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    self.child = None;
                    self.state.running.store(false, Ordering::Relaxed);
                }
            }
        }
        Ok(())
    }

    pub fn is_running(&self) -> bool {
        self.child.is_some()
    }

    pub fn binary_path() -> PathBuf {
        Path::new("/usr/bin/kiwix-serve").to_path_buf()
    }
}
