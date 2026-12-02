//! Supervision du binaire `kiwix-serve` (limité en RAM pour le CM0).
//!
//! Le lanceur de la carte **gèle** (`SIGSTOP`) le groupe de processus d'une
//! application qui passe en arrière-plan : un `kiwix-serve` enfant gardait le
//! port ouvert sans plus répondre. Il tourne donc dans une unité systemd
//! **temporaire** de l'utilisateur, créée à la demande et arrêtée par
//! « Arrêter » ou en quittant l'application. Aucun service permanent. Si
//! l'application est tuée autrement, elle retrouve le serveur à sa
//! réouverture. Sans systemd : un enfant dans un groupe à part.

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

enum Process {
    /// Unité systemd, suivie par le PID de son processus principal.
    Unit { pid: u32 },
    Child(Child),
}

pub struct KiwixServer {
    process: Option<Process>,
    state: Arc<ServerState>,
    binary: PathBuf,
    port: u16,
    threads: usize,
    zims: Vec<PathBuf>,
}

fn unit_name(port: u16) -> String {
    format!("zerokiwix-serve-{port}.service")
}

async fn systemctl(args: &[&str]) -> Option<String> {
    let out = Command::new("systemctl").arg("--user").args(args).stdin(Stdio::null()).output().await.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// PID principal de l'unité si elle tourne (ou redémarre).
async fn unit_pid(unit: &str) -> Option<u32> {
    let state = systemctl(&["show", "--property=ActiveState", "--value", unit]).await?;
    if !matches!(state.as_str(), "active" | "activating" | "reloading") {
        return None;
    }
    let pid = systemctl(&["show", "--property=MainPID", "--value", unit]).await?;
    Some(pid.parse().unwrap_or(0))
}

fn alive(pid: u32) -> bool {
    pid > 0 && Path::new(&format!("/proc/{pid}")).exists()
}

/// Les fichiers `.zim` d'une ligne de commande (`/proc/<pid>/cmdline`).
fn zim_args(cmdline: &[u8]) -> Vec<PathBuf> {
    cmdline
        .split(|b| *b == 0)
        .map(|a| PathBuf::from(String::from_utf8_lossy(a).into_owned()))
        .filter(|p| p.extension().is_some_and(|e| e == "zim"))
        .collect()
}

impl KiwixServer {
    pub fn new(binary: impl Into<PathBuf>, port: u16, threads: usize, state: Arc<ServerState>) -> Self {
        Self {
            process: None,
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

    fn args(&self) -> Vec<std::ffi::OsString> {
        // `--nolocalpages` n'existe plus : kiwix-tools 3.7 l'a retiré
        // (inconnu → exit 2 immédiat → serveur fantôme).
        let mut args: Vec<std::ffi::OsString> =
            vec![format!("--port={}", self.port).into(), format!("--threads={}", self.threads).into()];
        args.extend(self.zims.iter().map(|z| std::path::absolute(z).unwrap_or_else(|_| z.clone()).into()));
        args
    }

    fn set(&mut self, process: Option<Process>) {
        self.state.running.store(process.is_some(), Ordering::Relaxed);
        self.process = process;
    }

    /// Retrouve un serveur laissé en route ; rend les fichiers qu'il sert.
    pub async fn adopt(&mut self) -> Option<Vec<PathBuf>> {
        let pid = unit_pid(&unit_name(self.port)).await?;
        let zims = std::fs::read(format!("/proc/{pid}/cmdline")).map(|c| zim_args(&c)).unwrap_or_default();
        self.zims = zims.clone();
        self.state.port.store(self.port, Ordering::Relaxed);
        self.set(Some(Process::Unit { pid }));
        Some(zims)
    }

    async fn start_unit(&self) -> Option<u32> {
        let unit = unit_name(self.port);
        // Un reste d'une unité en échec empêcherait d'en recréer une.
        let _ = systemctl(&["reset-failed", &unit]).await;
        let started = Command::new("systemd-run")
            .args(["--user", "--collect", "--quiet", "--description=Zerokiwix : kiwix-serve"])
            .arg(format!("--unit={unit}"))
            .args(["--property=Restart=on-failure", "--property=RestartSec=2"])
            .args(["--property=StartLimitBurst=5", "--property=StartLimitIntervalSec=60"])
            .arg("--")
            .arg(&self.binary)
            .args(self.args())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());
        if !started {
            return None;
        }
        Some(unit_pid(&unit).await.unwrap_or(0))
    }

    /// Démarre `kiwix-serve` sur les ZIM sélectionnés.
    pub async fn start(&mut self) -> Result<()> {
        if self.process.is_some() {
            return Ok(());
        }
        if !self.binary.exists() {
            anyhow::bail!("lancement {} : introuvable", self.binary.display());
        }
        let process = match self.start_unit().await {
            Some(pid) => Process::Unit { pid },
            None => Process::Child(
                Command::new(&self.binary)
                    .args(self.args())
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .process_group(0)
                    .kill_on_drop(true)
                    .spawn()
                    .with_context(|| format!("lancement {}", self.binary.display()))?,
            ),
        };
        self.state.port.store(self.port, Ordering::Relaxed);
        self.set(Some(process));
        Ok(())
    }

    /// Arrêt propre.
    pub async fn stop(&mut self) -> Result<()> {
        match self.process.take() {
            Some(Process::Unit { .. }) => {
                let _ = systemctl(&["stop", &unit_name(self.port)]).await;
            }
            Some(Process::Child(mut child)) => {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(std::time::Duration::from_secs(3), child.wait()).await;
            }
            None => {}
        }
        self.set(None);
        Ok(())
    }

    fn report_crash() {
        // Rendu visible (sinon le bouton repasse à « OFF » sans explication).
        crate::state::push_msg(crate::state::UiMsg::Log(crate::i18n::server_crashed().into()));
    }

    /// Suit la vie du serveur (appelé périodiquement). Une unité est relancée
    /// par systemd ; un enfant l'est ici, cinq fois au plus.
    pub async fn supervise(&mut self) -> Result<()> {
        match self.process.as_mut() {
            Some(Process::Unit { pid }) if !alive(*pid) => match unit_pid(&unit_name(self.port)).await {
                Some(new) => *pid = new,
                None => {
                    self.set(None);
                    Self::report_crash();
                }
            },
            Some(Process::Child(child)) => match child.try_wait() {
                Ok(Some(status)) => {
                    self.set(None);
                    if !status.success() {
                        if self.state.restarts.fetch_add(1, Ordering::Relaxed) < 5 {
                            self.start().await?;
                        } else {
                            Self::report_crash();
                        }
                    }
                }
                Ok(None) => {}
                Err(_) => self.set(None),
            },
            _ => {}
        }
        Ok(())
    }

    pub fn is_running(&self) -> bool {
        self.process.is_some()
    }

    pub fn binary_path() -> PathBuf {
        Path::new("/usr/bin/kiwix-serve").to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_served_files_are_read_back_from_the_command_line() {
        let line = b"/usr/bin/kiwix-serve\0--port=8080\0--threads=2\0/data/a b.zim\0/data/c.zim\0";
        assert_eq!(zim_args(line), [PathBuf::from("/data/a b.zim"), PathBuf::from("/data/c.zim")]);
        assert_eq!(unit_name(8080), "zerokiwix-serve-8080.service");
    }
}
