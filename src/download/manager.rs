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

use crate::system::free_bytes;

/// Taille d'écriture sur la carte SD.
const CHUNK: usize = 32 * 1024;
/// Marge toujours laissée libre sur la carte SD (§10.7).
const MARGIN: u64 = 64 * 1024 * 1024;

/// La carte SD n'a pas la place pour le téléchargement (marge comprise).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSpace {
    pub need: u64,
    pub free: u64,
}

impl std::fmt::Display for NoSpace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "espace insuffisant : {} requis, {} libres", self.need, self.free)
    }
}

impl std::error::Error for NoSpace {}

/// Le serveur a répondu par un statut d'échec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpStatus(pub u16);

impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}", self.0)
    }
}

impl std::error::Error for HttpStatus {}

/// D'où vient un échec : décide s'il vaut la peine de réessayer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Connexion impossible, coupée ou muette.
    Network,
    /// Statut HTTP d'échec.
    Server(u16),
    /// Carte SD, adresse invalide… : réessayer ne changerait rien.
    Local,
}

impl Failure {
    pub fn of(err: &anyhow::Error) -> Failure {
        if let Some(s) = err.downcast_ref::<HttpStatus>() {
            Failure::Server(s.0)
        } else if err.downcast_ref::<reqwest::Error>().is_some_and(|e| !e.is_builder()) {
            Failure::Network
        } else {
            Failure::Local
        }
    }

    pub fn transient(self) -> bool {
        matches!(self, Failure::Network | Failure::Server(408 | 429 | 500..=599))
    }
}

/// `remaining` octets restent à écrire, `reclaimed` seront libérés par
/// l'écrasement d'un fichier existant, `free` sont libres aujourd'hui.
fn check_room(remaining: u64, reclaimed: u64, free: u64) -> Result<(), NoSpace> {
    let need = remaining.saturating_add(MARGIN);
    let free = free.saturating_add(reclaimed);
    if free < need {
        return Err(NoSpace { need, free });
    }
    Ok(())
}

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
    /// Taille annoncée par le catalogue, utilisée si le serveur ne donne pas
    /// de `Content-Length`.
    pub expected: Option<u64>,
    pub progress: Arc<Progress>,
}

impl Download {
    pub fn new(url: impl Into<String>, dest: impl Into<PathBuf>) -> Self {
        Self {
            url: url.into(),
            dest: dest.into(),
            expected: None,
            progress: Arc::new(Progress::default()),
        }
    }

    /// Lance le téléchargement (à exécuter dans une task tokio).
    ///
    /// Les octets vont dans `<nom>.zim.part`, renommé en `.zim` une fois
    /// complet : la bibliothèque ne montre jamais un fichier tronqué. La
    /// taille déjà écrite sert de point de reprise (`Range: bytes=<n>-`).
    /// Un `.zim` déjà présent n'est jamais détruit sur une réponse douteuse.
    pub async fn run(self, http: reqwest::Client) -> Result<()> {
        let dest = self.dest.clone();
        let part = part_path(&dest);
        let prog = Arc::clone(&self.progress);

        // Source de la reprise : le `.part`, sinon un `.zim` déjà là (complet,
        // ou tronqué laissé par une version antérieure — le serveur tranche).
        let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
        let (source, existing) = match (size(&part), size(&dest)) {
            (Some(n), _) => (&part, n),
            (None, Some(n)) => (&dest, n),
            (None, None) => (&part, 0),
        };
        let mut req = http.get(&self.url);
        if existing > 0 {
            req = req.header("Range", format!("bytes={existing}-"));
        }

        let resp = req.send().await.context("requête HTTP")?;
        let status = resp.status();
        // Rien après `existing` et la taille concorde : déjà complet.
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE
            && full_size(&resp) == Some(existing)
        {
            if source == &part {
                tokio::fs::rename(&part, &dest).await.context("renommage")?;
            }
            prog.total.store(existing, Ordering::Relaxed);
            prog.done.store(existing, Ordering::Relaxed);
            prog.finished.store(true, Ordering::Relaxed);
            return Ok(());
        }
        let append = status == reqwest::StatusCode::PARTIAL_CONTENT;
        if !append && !status.is_success() {
            prog.error.store(true, Ordering::Relaxed);
            return Err(HttpStatus(status.as_u16()).into());
        }
        // Réponse complète (200) : on repart de zéro.
        let start = if append { existing } else { 0 };

        let total = resp.content_length().map(|l| l + start).unwrap_or(0);
        prog.total.store(total, Ordering::Relaxed);
        prog.done.store(start, Ordering::Relaxed);

        // Place disponible vérifiée **avant** de toucher au moindre fichier.
        ensure_parent(&dest).await?;
        let remaining = resp
            .content_length()
            .or_else(|| self.expected.map(|t| t.saturating_sub(start)));
        let parent = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        if let (Some(remaining), Some(free)) = (remaining, free_bytes(parent)) {
            // Seul un `.part` écrasé rend sa place.
            let reclaimed = if !append && source == &part { existing } else { 0 };
            check_room(remaining, reclaimed, free)?;
        }

        let mut file = if append {
            if source == &dest {
                tokio::fs::rename(&dest, &part).await.context("renommage")?;
            }
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&part)
                .await
                .with_context(|| format!("ouverture {}", part.display()))?
        } else {
            tokio::fs::File::create(&part)
                .await
                .with_context(|| format!("création {}", part.display()))?
        };

        let mut stream = resp.bytes_stream();
        let mut last_tick = std::time::Instant::now();
        let mut last_bytes = start;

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

            let bytes = match chunk {
                Ok(bytes) => bytes,
                Err(err) => {
                    // Les écritures de tokio sont différées : on les termine
                    // pour que la reprise parte de tout ce qui a été reçu.
                    let _ = file.flush().await;
                    return Err(err).context("flux interrompu");
                }
            };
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
        file.sync_all().await.context("écriture SD")?;
        drop(file);
        tokio::fs::rename(&part, &dest).await.context("renommage")?;
        prog.finished.store(true, Ordering::Relaxed);
        prog.speed.store(0, Ordering::Relaxed);
        Ok(())
    }
}

/// Retourne le chemin de destination pour un nom de fichier donné.
pub fn dest_for(library_dir: &Path, name: &str) -> PathBuf {
    library_dir.join(name)
}

/// Fichier de travail d'un téléchargement : `<destination>.part`.
fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

/// Taille complète annoncée par un `Content-Range: bytes */<n>`.
fn full_size(resp: &reqwest::Response) -> Option<u64> {
    let range = resp.headers().get("content-range")?.to_str().ok()?;
    range.rsplit('/').next()?.trim().parse().ok()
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

    #[test]
    fn room_includes_the_margin_and_reclaimed_bytes() {
        assert!(check_room(100, 0, 100 + MARGIN).is_ok());
        assert_eq!(
            check_room(100, 0, 99 + MARGIN),
            Err(NoSpace { need: 100 + MARGIN, free: 99 + MARGIN })
        );
        // Le fichier écrasé rend sa place.
        assert!(check_room(100, 1, 99 + MARGIN).is_ok());
        // Une taille absurde ne déborde pas.
        assert!(check_room(u64::MAX, 0, 1).is_err());
    }

    /// Un serveur annonce plus que la carte ne peut contenir : le
    /// téléchargement est refusé et le fichier existant reste intact.
    #[tokio::test]
    async fn refuses_a_file_that_does_not_fit_and_keeps_the_old_one() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a.zim", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 1000000000000000000\r\n\r\n",
            );
        });
        let base = std::env::temp_dir().join(format!("zk-room-test-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let dest = base.join("a.zim");
        std::fs::write(&dest, b"ancien").unwrap();

        let http = reqwest::Client::new();
        let err = Download::new(url, &dest).run(http).await.unwrap_err();

        assert!(err.downcast_ref::<NoSpace>().is_some(), "{err:#}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"ancien");
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Serveur d'une seule requête : renvoie `response` puis ferme.
    fn serve_once(response: &'static str) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a.zim", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let _ = s.write_all(response.as_bytes());
            String::from_utf8_lossy(&buf[..n]).to_lowercase()
        });
        (url, handle)
    }

    async fn fetch(response: &'static str, dest: &Path) -> (Result<()>, String) {
        let (url, server) = serve_once(response);
        let res = Download::new(url, dest).run(reqwest::Client::new()).await;
        (res, server.join().unwrap())
    }

    /// Un flux coupé ne laisse qu'un `.part` ; la reprise le complète et le
    /// renomme ; redemander un fichier complet ne le touche pas.
    #[tokio::test]
    async fn only_a_complete_file_gets_the_zim_name() {
        let base = std::env::temp_dir().join(format!("zk-part-test-{}", std::process::id()));
        let dest = base.join("a.zim");
        let part = part_path(&dest);

        let (res, _) = fetch("HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nabcd", &dest).await;
        assert!(res.is_err());
        assert!(!dest.exists());
        assert_eq!(std::fs::read(&part).unwrap(), b"abcd");

        let (res, req) = fetch(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\n\r\nefgh",
            &dest,
        )
        .await;
        res.unwrap();
        assert!(req.contains("range: bytes=4-"), "{req}");
        assert!(!part.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), b"abcdefgh");

        let done = "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */8\r\nContent-Length: 0\r\n\r\n";
        fetch(done, &dest).await.0.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"abcdefgh");

        // Un ancien `.zim` tronqué (avant les `.part`) se reprend aussi.
        std::fs::write(&dest, b"abcdef").unwrap();
        let (res, _) = fetch(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: 2\r\n\r\ngh",
            &dest,
        )
        .await;
        res.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"abcdefgh");
        let _ = std::fs::remove_dir_all(&base);
    }
}
