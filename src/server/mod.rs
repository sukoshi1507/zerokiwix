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
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tokio::process::{Child, Command};

use crate::i18n::{self, Step};

/// Un enfant qui a vécu au moins ceci n'a pas « planté en boucle » : le compte
/// des relances repart de zéro (même idée que `StartLimitIntervalSec`).
const STABLE: Duration = Duration::from_secs(60);
/// Relances d'un enfant (sans systemd) avant d'y renoncer.
const MAX_RESTARTS: u16 = 5;

/// État partagé du serveur (lu par l'UI).
#[derive(Default)]
pub struct ServerState {
    pub running: AtomicBool,
    pub port: AtomicU16,
    pub restarts: AtomicU16,
}

enum Process {
    /// Unité systemd, suivie par le PID de son processus principal.
    Unit {
        pid: u32,
    },
    Child(Child),
}

pub struct KiwixServer {
    process: Option<Process>,
    state: Arc<ServerState>,
    binary: PathBuf,
    port: u16,
    threads: usize,
    /// Les fichiers à servir au prochain démarrage.
    zims: Vec<PathBuf>,
    /// Les fichiers que le processus en cours sert vraiment.
    served: Vec<PathBuf>,
    /// Depuis quand le processus en cours tourne.
    since: Instant,
}

/// Compte une mort d'enfant : faut-il le relancer ? Un serveur resté debout
/// `STABLE` a rendu son crédit.
fn may_restart(restarts: &AtomicU16, lived: Duration) -> bool {
    if lived >= STABLE {
        restarts.store(0, Ordering::Relaxed);
    }
    restarts.fetch_add(1, Ordering::Relaxed) < MAX_RESTARTS
}

/// Les deux listes désignent-elles les mêmes fichiers (dans n'importe quel ordre) ?
fn same_files(a: &[PathBuf], b: &[PathBuf]) -> bool {
    let key = |l: &[PathBuf]| {
        let mut v: Vec<PathBuf> = l.iter().map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone())).collect();
        v.sort();
        v.dedup();
        v
    };
    key(a) == key(b)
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
            served: Vec::new(),
            since: Instant::now(),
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
        self.served = zims.clone();
        self.since = Instant::now();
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

    /// Les fichiers demandés ne sont pas ceux que le serveur en cours sert.
    pub fn needs_restart(&self) -> bool {
        self.process.is_some() && !same_files(&self.zims, &self.served)
    }

    /// Démarre `kiwix-serve` sur les ZIM sélectionnés ; s'il tourne déjà sur
    /// d'autres fichiers, il est relancé sur ceux-ci. C'est un ordre de
    /// l'utilisateur : le compte des relances automatiques repart de zéro.
    pub async fn start(&mut self) -> Result<()> {
        self.state.restarts.store(0, Ordering::Relaxed);
        if self.process.is_some() {
            if !self.needs_restart() {
                return Ok(());
            }
            self.stop().await?;
        }
        self.spawn().await
    }

    async fn spawn(&mut self) -> Result<()> {
        if !self.binary.exists() {
            let what = self.binary.display().to_string();
            return Err(anyhow::anyhow!(i18n::not_found(&what)).context(Step::Launch));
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
                    .context(Step::Launch)?,
            ),
        };
        self.state.port.store(self.port, Ordering::Relaxed);
        self.served = self.zims.clone();
        self.since = Instant::now();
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
        crate::state::log_server(i18n::server_crashed());
    }

    /// Suit la vie du serveur (appelé périodiquement). Une unité est relancée
    /// par systemd ; un enfant l'est ici, cinq fois de suite au plus.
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
                    let lived = self.since.elapsed();
                    self.set(None);
                    if !status.success() {
                        if may_restart(&self.state.restarts, lived) {
                            self.spawn().await?;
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

    #[test]
    fn the_same_files_in_any_order_need_no_restart() {
        let (a, b) = (PathBuf::from("/d/a.zim"), PathBuf::from("/d/b.zim"));
        assert!(same_files(&[a.clone(), b.clone()], &[b.clone(), a.clone()]));
        assert!(!same_files(std::slice::from_ref(&a), &[a.clone(), b.clone()]));
        assert!(!same_files(&[a], &[b]));
        assert!(same_files(&[], &[]));
    }

    #[test]
    fn five_quick_crashes_give_up_and_a_long_life_gives_the_credit_back() {
        let n = AtomicU16::new(0);
        let quick = Duration::from_secs(1);
        let relaunches: Vec<bool> = (0..7).map(|_| may_restart(&n, quick)).collect();
        assert_eq!(relaunches, [true, true, true, true, true, false, false]);
        // Il a tenu une minute avant de mourir : on repart de zéro.
        assert!(may_restart(&n, STABLE));
        assert_eq!(n.load(Ordering::Relaxed), 1);
        // Un ordre de l'utilisateur (`start`) rend aussi tout le crédit.
        n.store(0, Ordering::Relaxed);
        assert!(may_restart(&n, quick));
    }
}
