//! Les téléchargements qui **survivent à l'application**.
//!
//! Chaque fichier est pris en charge par un processus à part (`zerokiwix
//! --worker <destination>`), lancé comme unité systemd **temporaire** de
//! l'utilisateur : fermer l'application (ou redémarrer le lanceur) ne le tue
//! pas, et il disparaît dès que le fichier est fini. Aucun service permanent.
//!
//! Tout l'état est dans des fichiers à côté de la destination `X.zim` :
//!
//! | Fichier | Écrit par | Contenu |
//! |---|---|---|
//! | `X.zim.part` | travailleur | les données reçues |
//! | `X.zim.job` | application | adresse et taille annoncée (pour reprendre) |
//! | `X.zim.status` | travailleur | état, octets, vitesse, message |
//! | `X.zim.lock` | travailleur | verrou tenu tant qu'il vit, et son PID |
//!
//! Après une coupure réseau, le travailleur reste en vie et réessaie seul
//! (état `retry`), voir [`Retries`].
//!
//! Pause = arrêter le travailleur ; reprise = en relancer un, qui repart de la
//! taille du `.part` (`Range`).

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use super::manager::{Download, Failure, NoSpace, Progress};
use super::space::RESERVE;
use crate::i18n::{self, Step};
use crate::library::human_size;
use crate::state::DlInfo;

/// Travailleurs simultanés au plus (RAM et carte SD).
pub const MAX_RUNNING: usize = 4;
/// Lignes de la liste (en cours, en pause, en échec, terminés).
pub const MAX_LISTED: usize = 8;
/// Délai laissé à un travailleur pour prendre son verrou.
const STARTING: Duration = Duration::from_secs(8);
/// Échecs d'affilée, sans rien recevoir, avant d'abandonner (~16 minutes).
const MAX_FAILURES: u32 = 20;
/// Octets nouveaux qui remettent le compte des échecs à zéro.
const GAINED: u64 = 1024 * 1024;
/// Attente maximale d'une connexion, puis d'un paquet sur un flux ouvert.
const CONNECT: Duration = Duration::from_secs(20);
const SILENCE: Duration = Duration::from_secs(60);
const SUFFIXES: [&str; 3] = [".part", ".job", ".status"];
/// Marque un téléchargement arrêté par la fermeture de l'application : il repartira seul.
const RESUME: &str = ".resume";

pub(super) fn beside(dest: &Path, suffix: &str) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Écriture atomique : un lecteur ne voit jamais un fichier à moitié écrit.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    let tmp = beside(path, ".tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
}

fn number(text: &str, key: &str) -> u64 {
    field(text, key).and_then(|v| v.parse().ok()).unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub url: String,
    pub size: Option<u64>,
}

pub fn write_job(dest: &Path, job: &Job) -> io::Result<()> {
    let url = job.url.replace(['\n', '\r'], "");
    replace(&beside(dest, ".job"), &format!("url={url}\nsize={}\n", job.size.unwrap_or(0)))
}

pub fn read_job(dest: &Path) -> Option<Job> {
    let text = std::fs::read_to_string(beside(dest, ".job")).ok()?;
    let url = field(&text, "url").filter(|u| !u.is_empty())?.to_string();
    Some(Job { url, size: Some(number(&text, "size")).filter(|n| *n > 0) })
}

fn write_status(dest: &Path, state: &str, done: u64, total: u64, speed: u64, message: &str) -> io::Result<()> {
    let message = message.replace(['\n', '\r'], " ");
    replace(
        &beside(dest, ".status"),
        &format!("state={state}\ndone={done}\ntotal={total}\nspeed={speed}\nmessage={message}\n"),
    )
}

/// Un travailleur tient le verrou de `dest`.
pub fn running(dest: &Path) -> bool {
    let Ok(f) = File::open(beside(dest, ".lock")) else { return false };
    // Verrou partagé refusé : quelqu'un le tient en exclusivité.
    f.try_lock_shared().is_err()
}

/// Prend le verrou (côté travailleur) et y inscrit le PID. `None` : un autre
/// travailleur s'occupe déjà de ce fichier.
pub(super) fn acquire(dest: &Path) -> io::Result<Option<File>> {
    let f = OpenOptions::new().create(true).read(true).write(true).truncate(false).open(beside(dest, ".lock"))?;
    // Quelques essais : l'application sonde le verrou un très bref instant.
    for _ in 0..20 {
        if f.try_lock().is_ok() {
            // Largeur fixe, d'un seul `write` et sans troncature : un lecteur
            // voit toujours un nombre entier, jamais un fichier à moitié écrit.
            f.write_all_at(format!("{:011}\n", std::process::id()).as_bytes(), 0)?;
            return Ok(Some(f));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Ok(None)
}

/// Ce PID est-il bien un travailleur de `dest` (`--worker <dest>`) ? Le PID du
/// verrou peut être celui d'un travailleur mort depuis, et réattribué.
fn belongs(pid: i32, dest: &Path) -> bool {
    let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else { return false };
    let dest = std::path::absolute(dest).unwrap_or_else(|_| dest.to_path_buf());
    let args: Vec<&[u8]> = cmdline.split(|b| *b == 0).collect();
    args.contains(&&b"--worker"[..]) && args.contains(&dest.as_os_str().as_bytes())
}

/// Le PID du travailleur qui tient le verrou de `dest`, vérifié. On patiente un
/// instant : un travailleur qui vient de naître n'a pas encore inscrit le sien.
fn worker_pid(dest: &Path) -> Option<i32> {
    for _ in 0..20 {
        let text = std::fs::read_to_string(beside(dest, ".lock")).unwrap_or_default();
        if let Some(pid) = text.trim().parse::<i32>().ok().filter(|p| *p > 1) {
            if belongs(pid, dest) {
                return Some(pid);
            }
        }
        if !running(dest) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    None
}

/// Arrête le travailleur de `dest`, s'il y en a un, et attend qu'il parte :
/// `SIGTERM`, puis `SIGKILL` s'il tarde. Rend `false` si le travailleur tient
/// encore son verrou (ou n'a pas pu être identifié) : l'appelant ne doit alors
/// rien effacer.
pub fn stop(dest: &Path) -> bool {
    if !running(dest) {
        return true;
    }
    let Some(pid) = worker_pid(dest) else { return false };
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        // SAFETY : `belongs` a vérifié que ce PID est le travailleur de `dest`.
        unsafe { libc::kill(pid, signal) };
        for _ in 0..50 {
            if !running(dest) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    !running(dest)
}

/// Supprime tout ce qui concerne un téléchargement **non terminé**. Un `.zim`
/// complet n'est jamais touché, et rien n'est effacé sous un travailleur vivant
/// (rend alors `false`) : il réécrirait son `.status` et la ligne reviendrait.
pub fn discard(dest: &Path) -> bool {
    if !stop(dest) {
        return false;
    }
    for suffix in [".part", ".job", ".status", ".lock", RESERVE, RESUME] {
        let _ = std::fs::remove_file(beside(dest, suffix));
    }
    true
}

/// Les travailleurs lancés par ce processus même (sans systemd).
static OWN_WORKERS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Arrête ces travailleurs : les téléchargements reprendront au prochain lancement.
pub fn stop_own_workers() {
    let own = OWN_WORKERS.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
    for dest in own {
        stop_to_resume(&dest);
    }
}

/// Arrête le travailleur de `dest` et note qu'il faudra le relancer.
fn stop_to_resume(dest: &Path) {
    if running(dest) {
        let marker = beside(dest, RESUME);
        let _ = std::fs::write(&marker, "");
        if !stop(dest) {
            let _ = std::fs::remove_file(marker);
        }
    }
}

/// Lance un travailleur détaché pour `dest`.
pub fn spawn_worker(dest: &Path) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let dest = std::path::absolute(dest)?;
    // Unité temporaire : hors du groupe de processus (cgroup) du lanceur.
    let mut unit = Command::new("systemd-run");
    unit.args(["--user", "--collect", "--quiet"]);
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    unit.arg(format!("--description=Zerokiwix : {name}"));
    for key in ["ZK_CONFIG", "ZK_DEBUG"] {
        if let Ok(v) = std::env::var(key) {
            unit.arg(format!("--setenv={key}={v}"));
        }
    }
    unit.arg("--").arg(&exe).arg("--worker").arg(&dest);
    if unit.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) {
        return Ok(());
    }
    // Sans systemd : au moins un groupe de processus à part.
    if let Ok(mut own) = OWN_WORKERS.lock() {
        own.push(dest.clone());
    }
    let mut child = Command::new(exe)
        .arg("--worker")
        .arg(&dest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Les nouveaux essais après une coupure.
struct Retries {
    /// Le plus d'octets jamais obtenus : seul un vrai progrès au-delà rend
    /// du crédit (un serveur qui repart toujours de zéro finit par lasser).
    best: u64,
    failures: u32,
}

impl Retries {
    fn new(have: u64) -> Retries {
        Retries { best: have, failures: 0 }
    }

    /// Délai avant le prochain essai, ou `None` pour abandonner.
    fn after_failure(&mut self, have: u64) -> Option<Duration> {
        if have >= self.best.saturating_add(GAINED) {
            self.best = have;
            self.failures = 0;
        }
        self.failures += 1;
        (self.failures <= MAX_FAILURES).then(|| Duration::from_secs((1u64 << self.failures.min(6)).min(60)))
    }
}

fn received(dest: &Path) -> u64 {
    std::fs::metadata(beside(dest, ".part")).map(|m| m.len()).unwrap_or(0)
}

/// Message d'échec définitif, assez court pour l'écran.
fn failure_message(err: &anyhow::Error) -> String {
    if let Some(n) = err.downcast_ref::<NoSpace>() {
        return i18n::no_space(&human_size(n.need), &human_size(n.free));
    }
    match Failure::of(err) {
        Failure::Network => i18n::err_network().to_string(),
        Failure::Server(code) => i18n::err_http(code),
        Failure::Local => i18n::err_download(&format!("{err:#}")),
    }
}

/// Corps du processus travailleur.
pub async fn work(dest: &Path) -> Result<()> {
    let Some(_lock) = acquire(dest).context(Step::Lock)? else { return Ok(()) };
    let job = read_job(dest).context(Step::MissingJob)?;
    let http = reqwest::Client::builder()
        .user_agent(concat!("zerokiwix/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(CONNECT)
        .read_timeout(SILENCE)
        .build()?;
    let prog = std::sync::Arc::new(Progress::default());
    let report = |state: &str, message: &str| {
        write_status(
            dest,
            state,
            prog.done.load(Ordering::Relaxed),
            prog.total.load(Ordering::Relaxed),
            prog.speed.load(Ordering::Relaxed),
            message,
        )
    };
    let mut retries = Retries::new(received(dest));
    loop {
        let resume_at = received(dest);
        let mut dl = Download::new(job.url.clone(), dest);
        dl.expected = job.size;
        dl.progress = std::sync::Arc::clone(&prog);
        let task = dl.run(http.clone());
        tokio::pin!(task);
        let mut every = tokio::time::interval(Duration::from_secs(1));
        let result = loop {
            tokio::select! {
                r = &mut task => break r,
                _ = every.tick() => {
                    // Après un échec, « en cours » seulement quand des octets arrivent.
                    let waiting = retries.failures > 0 && prog.done.load(Ordering::Relaxed) <= resume_at;
                    let _ = report(if waiting { "retry" } else { "running" }, "");
                }
            }
        };
        let Err(err) = result else {
            report("done", "")?;
            let _ = std::fs::remove_file(beside(dest, ".job"));
            return Ok(());
        };
        let have = received(dest);
        let delay = if Failure::of(&err).transient() { retries.after_failure(have) } else { None };
        prog.speed.store(0, Ordering::Relaxed);
        let Some(delay) = delay else {
            report("error", &failure_message(&err))?;
            return Ok(());
        };
        prog.done.store(have, Ordering::Relaxed);
        report("retry", "")?;
        tokio::time::sleep(delay).await;
    }
}

// --- La liste --------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Ce fichier est déjà en cours.
    Busy,
    /// [`MAX_RUNNING`] travailleurs tournent déjà.
    TooMany,
    /// [`MAX_LISTED`] lignes sont occupées : il faut en supprimer.
    ListFull,
}

#[derive(Debug)]
struct Entry {
    info: DlInfo,
    /// Travailleur demandé, pas encore verrouillé.
    starting: Option<Instant>,
}

/// Ce qui vient de changer.
#[derive(Debug, Default)]
pub struct News {
    /// Un fichier vient d'être terminé : la bibliothèque est à relire.
    pub finished: bool,
    /// Messages des échecs nouveaux.
    pub failures: Vec<String>,
}

/// La liste des téléchargements, reconstruite depuis le dossier.
pub struct Board {
    dir: PathBuf,
    entries: Vec<Entry>,
    spawn: fn(&Path) -> io::Result<()>,
}

impl Board {
    pub fn new(dir: &Path, spawn: fn(&Path) -> io::Result<()>) -> Board {
        Board { dir: dir.to_path_buf(), entries: Vec::new(), spawn }
    }

    pub fn infos(&self) -> Vec<DlInfo> {
        self.entries.iter().map(|e| e.info.clone()).collect()
    }

    pub fn get(&self, i: usize) -> Option<&DlInfo> {
        self.entries.get(i).map(|e| &e.info)
    }

    pub fn dest(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn names_on_disk(&self) -> Vec<String> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| {
                let file = e.file_name().into_string().ok()?;
                let name = SUFFIXES.iter().find_map(|s| file.strip_suffix(s))?;
                name.ends_with(".zim").then(|| name.to_string())
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// L'état d'un nom d'après ses fichiers.
    fn look(&self, name: &str, starting: bool) -> (DlInfo, String) {
        let dest = self.dest(name);
        let status = std::fs::read_to_string(beside(&dest, ".status")).unwrap_or_default();
        let state = field(&status, "state").unwrap_or("");
        let job = read_job(&dest);
        let part = std::fs::metadata(beside(&dest, ".part")).map(|m| m.len()).ok();
        let alive = running(&dest);
        let finished = !alive && state == "done" && dest.exists();
        let error = !alive && !starting && state == "error";
        let mut done = part.unwrap_or_else(|| number(&status, "done"));
        let mut total = number(&status, "total");
        if total == 0 {
            total = job.as_ref().and_then(|j| j.size).unwrap_or(0);
        }
        if finished {
            total = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(total);
            done = total;
        }
        let percent = done.saturating_mul(100).checked_div(total).map_or(0, |p| p.min(100) as u8);
        let info = DlInfo {
            name: name.to_string(),
            percent,
            speed: if alive { number(&status, "speed") } else { 0 },
            done,
            total,
            paused: !alive && !starting && !finished && !error,
            finished,
            error,
            retrying: alive && state == "retry",
        };
        (info, field(&status, "message").unwrap_or("").to_string())
    }

    /// Relit le dossier. L'ordre des lignes est stable ; les terminés restent
    /// affichés jusqu'à la fermeture.
    pub fn refresh(&mut self) -> News {
        let mut news = News::default();
        let mut found = self.names_on_disk();
        let mut kept = Vec::new();
        for mut e in std::mem::take(&mut self.entries) {
            let present = found.iter().position(|n| *n == e.info.name).map(|i| found.remove(i));
            if present.is_none() {
                if e.info.finished {
                    kept.push(e);
                }
                continue;
            }
            let alive = running(&self.dest(&e.info.name));
            if alive || e.starting.is_some_and(|s| s.elapsed() > STARTING) {
                e.starting = None;
            }
            let (info, message) = self.look(&e.info.name, e.starting.is_some());
            if info.finished && !e.info.finished {
                news.finished = true;
            }
            if info.error && !e.info.error {
                news.failures.push(message);
            }
            e.info = info;
            kept.push(e);
        }
        for name in found {
            let (info, message) = self.look(&name, false);
            news.finished |= info.finished;
            if info.error {
                news.failures.push(message);
            }
            kept.push(Entry { info, starting: None });
        }
        // La fin est notée : les fichiers de suivi n'ont plus d'utilité.
        for e in kept.iter().filter(|e| e.info.finished) {
            let dest = self.dest(&e.info.name);
            for suffix in [".status", ".lock", ".job", RESERVE] {
                let _ = std::fs::remove_file(beside(&dest, suffix));
            }
        }
        self.entries = kept;
        news
    }

    /// Un téléchargement tourne ou démarre : la liste change d'une seconde à l'autre.
    pub fn busy(&self) -> bool {
        self.entries.iter().any(|e| e.starting.is_some() || !(e.info.paused || e.info.finished || e.info.error))
    }

    /// Sort la liste de `self` (qui reste vide) : pour la confier à un fil bloquant.
    pub fn take(&mut self) -> Board {
        Board { dir: self.dir.clone(), entries: std::mem::take(&mut self.entries), spawn: self.spawn }
    }

    fn active(&self) -> usize {
        self.entries.iter().filter(|e| !(e.info.paused || e.info.finished || e.info.error)).count()
    }

    /// Relance ce que la dernière fermeture de l'application a arrêté.
    pub fn resume_stopped(&mut self) {
        for name in self.names_on_disk() {
            let dest = self.dest(&name);
            if std::fs::remove_file(beside(&dest, RESUME)).is_ok() {
                if let Some(job) = read_job(&dest) {
                    if let Err(err) = self.start(&name, &job) {
                        crate::zlog!("[zk] reprise de {name} : {err}");
                    }
                }
            }
        }
    }

    /// Démarre ou reprend `name`.
    pub fn start(&mut self, name: &str, job: &Job) -> io::Result<Result<(), Refusal>> {
        self.refresh();
        let at = self.entries.iter().position(|e| e.info.name == name);
        if let Some(e) = at.map(|i| &self.entries[i]) {
            if !(e.info.paused || e.info.finished || e.info.error) {
                return Ok(Err(Refusal::Busy));
            }
        }
        if self.active() >= MAX_RUNNING {
            return Ok(Err(Refusal::TooMany));
        }
        if at.is_none() && self.entries.len() >= MAX_LISTED {
            // Une ligne terminée cède sa place.
            match self.entries.iter().position(|e| e.info.finished) {
                Some(i) => drop(self.entries.remove(i)),
                None => return Ok(Err(Refusal::ListFull)),
            }
        }
        let dest = self.dest(name);
        std::fs::create_dir_all(&self.dir)?;
        let _ = std::fs::remove_file(beside(&dest, ".status"));
        write_job(&dest, job)?;
        (self.spawn)(&dest)?;
        let info = DlInfo { total: job.size.unwrap_or(0), name: name.to_string(), ..DlInfo::default() };
        match self.entries.iter_mut().find(|e| e.info.name == name) {
            Some(e) => {
                e.info.paused = false;
                e.info.error = false;
                e.info.finished = false;
                e.info.retrying = false;
                e.starting = Some(Instant::now());
            }
            None => self.entries.push(Entry { info, starting: Some(Instant::now()) }),
        }
        Ok(Ok(()))
    }

    /// Met en pause la ligne `i` si elle tourne. `false` : le travailleur ne
    /// s'est pas arrêté, la ligne reste en cours.
    pub fn pause(&mut self, i: usize) -> bool {
        let Some(name) = self.get(i).map(|d| d.name.clone()) else { return true };
        let stopped = stop(&self.dest(&name));
        if stopped {
            if let Some(e) = self.entries.get_mut(i) {
                e.starting = None;
            }
        }
        self.refresh();
        stopped
    }

    /// Retire la ligne `name` ; un téléchargement non terminé est effacé.
    /// `false` : son travailleur tourne encore, rien n'est effacé ni retiré.
    pub fn remove(&mut self, name: &str) -> bool {
        let Some(i) = self.entries.iter().position(|e| e.info.name == name) else { return true };
        if !self.entries[i].info.finished && !discard(&self.dest(name)) {
            return false;
        }
        self.entries.remove(i);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zk-jobs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn no_spawn(_: &Path) -> io::Result<()> {
        Ok(())
    }

    fn job() -> Job {
        Job { url: "http://127.0.0.1:1/x.zim".into(), size: Some(1000) }
    }

    #[test]
    fn unfinished_files_are_listed_again_after_a_restart() {
        let dir = temp("restart");
        std::fs::write(dir.join("a.zim.part"), vec![0; 250]).unwrap();
        write_job(&dir.join("a.zim"), &job()).unwrap();
        std::fs::write(dir.join("old.zim.part"), b"123").unwrap();
        std::fs::write(dir.join("library.zim"), b"complete").unwrap();
        let mut b = Board::new(&dir, no_spawn);
        b.refresh();
        let list = b.infos();
        assert_eq!(list.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["a.zim", "old.zim"]);
        assert!(list.iter().all(|d| d.paused && !d.finished));
        assert_eq!((list[0].percent, list[0].total, list[1].total, list[1].done), (25, 1000, 0, 3));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_what_closing_stopped_starts_again_and_only_once() {
        let dir = temp("resume");
        for name in ["a.zim", "b.zim"] {
            std::fs::write(dir.join(format!("{name}.part")), b"123").unwrap();
            write_job(&dir.join(name), &job()).unwrap();
        }
        std::fs::write(dir.join("a.zim.resume"), "").unwrap();
        let mut b = Board::new(&dir, no_spawn);
        b.resume_stopped();
        let paused: Vec<_> = b.infos().iter().map(|d| (d.name.clone(), d.paused)).collect();
        assert_eq!(paused, [("a.zim".to_string(), false), ("b.zim".to_string(), true)]);
        assert!(!dir.join("a.zim.resume").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_held_lock_means_running_and_a_second_worker_gives_up() {
        let dir = temp("lock");
        let dest = dir.join("a.zim");
        assert!(!running(&dest));
        let held = acquire(&dest).unwrap().unwrap();
        assert!(running(&dest));
        assert!(acquire(&dest).unwrap().is_none());
        write_status(&dest, "running", 10, 100, 5, "").unwrap();
        std::fs::write(dir.join("a.zim.part"), vec![0; 10]).unwrap();
        let mut b = Board::new(&dir, no_spawn);
        b.refresh();
        assert!(!b.infos()[0].paused);
        assert_eq!(b.infos()[0].speed, 5);
        assert_eq!(b.start("a.zim", &job()).unwrap(), Err(Refusal::Busy));
        drop(held);
        b.refresh();
        assert!(b.infos()[0].paused, "travailleur parti : en pause");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_end_and_the_failures_are_announced_once() {
        let dir = temp("end");
        let mut b = Board::new(&dir, no_spawn);
        b.start("a.zim", &job()).unwrap().unwrap();
        b.start("b.zim", &job()).unwrap().unwrap();
        assert!(b.infos().iter().all(|d| !d.paused), "en cours de démarrage");
        b.entries.iter_mut().for_each(|e| e.starting = None);
        std::fs::write(dir.join("a.zim"), b"data").unwrap();
        write_status(&dir.join("a.zim"), "done", 4, 4, 0, "").unwrap();
        let _ = std::fs::remove_file(dir.join("a.zim.job"));
        write_status(&dir.join("b.zim"), "error", 0, 0, 0, "plus de place").unwrap();
        let news = b.refresh();
        assert!(news.finished);
        assert_eq!(news.failures, ["plus de place"]);
        let again = b.refresh();
        assert!(!again.finished && again.failures.is_empty());
        assert!(b.infos()[0].finished && b.infos()[1].error);
        assert!(b.remove("a.zim"));
        assert!(dir.join("a.zim").exists(), "un .zim complet n'est jamais effacé");
        assert!(b.remove("b.zim"));
        assert!(!dir.join("b.zim.job").exists() && b.infos().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn retries_back_off_and_progress_restores_the_credit() {
        let mut r = Retries::new(0);
        let delays: Vec<u64> = (0..7).map(|_| r.after_failure(0).unwrap().as_secs()).collect();
        assert_eq!(delays, [2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(r.after_failure(GAINED).unwrap().as_secs(), 2);
        assert_eq!(r.after_failure(10).unwrap().as_secs(), 4, "repartir de zéro ne compte pas");
        for _ in 2..MAX_FAILURES {
            assert!(r.after_failure(0).is_some());
        }
        assert!(r.after_failure(0).is_none());
    }

    /// Un serveur local coupe au milieu du fichier : le travailleur reprend
    /// seul, là où il s'était arrêté.
    #[tokio::test]
    async fn a_cut_connection_is_resumed_without_help() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = temp("cut");
        let dest = dir.join("a.zim");
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/a.zim", listener.local_addr().unwrap());
        write_job(&dest, &Job { url, size: None }).unwrap();
        let served = data.clone();
        let server = tokio::spawn(async move {
            let mut ranges = Vec::new();
            for turn in 0..2 {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).await.unwrap();
                let request = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let from: usize = request
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes=")?.trim_end_matches('-').parse().ok())
                    .unwrap_or(0);
                ranges.push(from);
                let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    served.len() - from
                );
                s.write_all(head.as_bytes()).await.unwrap();
                let to = if turn == 0 { served.len() / 2 } else { served.len() };
                s.write_all(&served[from..to]).await.unwrap();
                s.shutdown().await.unwrap();
            }
            ranges
        });
        work(&dest).await.unwrap();
        assert_eq!(server.await.unwrap(), [0, data.len() / 2]);
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn running_workers_and_lines_are_limited() {
        let dir = temp("limits");
        let mut b = Board::new(&dir, no_spawn);
        for i in 0..MAX_RUNNING {
            b.start(&format!("{i}.zim"), &job()).unwrap().unwrap();
        }
        assert_eq!(b.start("x.zim", &job()).unwrap(), Err(Refusal::TooMany));
        b.entries.iter_mut().for_each(|e| e.starting = None);
        b.refresh();
        for i in 0..MAX_LISTED - MAX_RUNNING {
            std::fs::write(dir.join(format!("p{i}.zim.part")), b"1").unwrap();
        }
        assert_eq!(b.start("x.zim", &job()).unwrap(), Err(Refusal::ListFull));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Le PID d'un verrou n'est jamais cru sur parole : ici c'est celui de ce
    /// test, qui n'est le travailleur de personne. Rien n'est tué, rien effacé,
    /// et la ligne reste.
    #[test]
    fn a_lock_whose_pid_is_not_a_worker_is_left_alone() {
        let dir = temp("foreign");
        let dest = dir.join("a.zim");
        let _held = acquire(&dest).unwrap().unwrap();
        std::fs::write(dir.join("a.zim.part"), b"123").unwrap();
        assert!(!belongs(std::process::id() as i32, &dest));
        assert!(!stop(&dest));
        assert!(!discard(&dest));
        assert!(dir.join("a.zim.part").exists());
        let mut b = Board::new(&dir, no_spawn);
        b.refresh();
        assert!(!b.remove("a.zim"), "le travailleur tourne : on n'efface pas sous lui");
        assert_eq!(b.infos().len(), 1);
        assert!(dir.join("a.zim.part").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Un vrai processus qui porte `--worker <destination>` : `stop` le tue, attend
    /// son verrou, et `discard` n'efface qu'ensuite.
    #[test]
    fn stop_ends_the_worker_named_by_the_lock_and_discard_follows() {
        let dir = temp("kill");
        let dest = std::path::absolute(dir.join("a.zim")).unwrap();
        std::fs::write(dir.join("a.zim.part"), b"123").unwrap();
        let mut child = Command::new("sh")
            .args(["-c", "while :; do sleep 1; done", "--worker"])
            .arg(&dest)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        // Même si une assertion échoue plus bas, le faux travailleur ne survit pas au test.
        struct Reaper(i32);
        impl Drop for Reaper {
            fn drop(&mut self) {
                // SAFETY : le PID est celui d'un enfant de ce test.
                unsafe { libc::kill(self.0, libc::SIGKILL) };
            }
        }
        let _reaper = Reaper(pid);
        // Le nom du processus n'apparaît dans /proc qu'une fois l'exec fini.
        let started = Instant::now();
        while !belongs(pid, &dest) && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(belongs(pid, &dest));
        assert!(!belongs(pid, &dir.join("other.zim")));
        let held = acquire(&dest).unwrap().unwrap();
        held.write_all_at(format!("{pid:011}\n").as_bytes(), 0).unwrap();
        assert_eq!(worker_pid(&dest), Some(pid));
        // Le verrou tombe avec le travailleur, comme pour un vrai processus.
        let waiter = std::thread::spawn(move || {
            let _ = child.wait();
            drop(held);
        });
        assert!(stop(&dest));
        waiter.join().unwrap();
        assert!(!running(&dest));
        assert!(discard(&dest));
        assert!(!dir.join("a.zim.part").exists() && !dir.join("a.zim.lock").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Le PID est écrit d'un bloc : aucun instant où le fichier est vide.
    #[test]
    fn the_pid_is_written_whole_over_the_previous_one() {
        let dir = temp("pid");
        let dest = dir.join("a.zim");
        std::fs::write(dir.join("a.zim.lock"), "99999999999\n").unwrap();
        let _held = acquire(&dest).unwrap().unwrap();
        let text = std::fs::read_to_string(dir.join("a.zim.lock")).unwrap();
        assert_eq!(text.trim().parse::<u32>().unwrap(), std::process::id());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
