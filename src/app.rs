//! Backend tokio : exécute les [`Cmd`] émis par l'UI et publie des [`UiMsg`].
//!
//! Cette tâche **ne touche jamais à LVGL** (règle du token) : elle ne fait
//! que de l'I/O (fichiers, HTTP, `nmcli`) et écrit dans les files de
//! [`crate::state`]. Toute mutation d'interface passe par `ui::refresh`.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::catalog::opds::{CatalogItem, OpdsClient};
use crate::download::jobs::{self, Board, Job, Refusal};
use crate::i18n;
use crate::library::{self, ZimEntry};
use crate::server::{KiwixServer, ServerState};
use crate::settings;
use crate::state::{
    self, Cmd, DlInfo, RootPending, UiMsg, CATALOG, IP, LANG, LAST_QUERY, LIBRARY, MEM_KB, PAGE, ROOT_PENDING,
    SERVER_RUNNING, WIFI_NETS,
};
use crate::sudo;
use crate::system;

/// Catalogue OPDS public de Kiwix.
const OPDS_BASE: &str = "https://library.kiwix.org";
/// Résultats par page (`count=10`, imposé par le cahier des charges).
const PAGE_SIZE: usize = 10;
/// Délai pour confirmer une suppression par un second appui.
const CONFIRM_DELETE: Duration = Duration::from_secs(5);
/// L'adresse IP est relue toutes les 30 s (5 s tant qu'il n'y en a pas), et
/// aussitôt après ce qui peut la changer (Wi-Fi, point d'accès, serveur).
const IP_EVERY: Duration = Duration::from_secs(30);
const IP_EVERY_WITHOUT: Duration = Duration::from_secs(5);
/// La liste des téléchargements est relue deux fois par seconde tant que l'un
/// tourne, toutes les 5 s sinon (un fichier ne change pas tout seul).
const SYNC_BUSY: Duration = Duration::from_millis(500);
const SYNC_IDLE: Duration = Duration::from_secs(5);
/// Délai après la dernière case cochée avant de relancer le serveur dessus.
const ZIM_SETTLE: Duration = Duration::from_millis(1500);

/// Répertoire des `.zim` par défaut (`ZK_LIB` le remplace).
///
/// Chemin utilisateur (modèle `zeromount` : ses données vivent aussi sous
/// le home) : l'app tourne comme utilisateur normal (APPLaunch §10.6) et
/// `/var/lib` appartient à root — un `/var/lib/zerokiwix` système ne
/// serait jamais créable, tous les téléchargements échoueraient.
fn default_lib_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".local/share/zerokiwix"))
        .unwrap_or_else(|| PathBuf::from("/tmp/zerokiwix-lib"))
}

/// Écrit `value` dans `slot` et dit si elle a changé : l'UI n'est réveillée
/// que pour ce qui bouge vraiment.
fn note<T: PartialEq>(slot: &mut T, value: T) -> bool {
    if *slot == value {
        return false;
    }
    *slot = value;
    true
}

/// Point d'entrée de la tâche backend (spawnée par `main`).
pub async fn run() {
    let opds = OpdsClient::new(OPDS_BASE).ok();
    let lib_dir: PathBuf = std::env::var("ZK_LIB").map_or_else(|_| default_lib_dir(), PathBuf::from);
    // Créé dès le démarrage (installation fraîche : il n'existe pas encore).
    if let Err(err) = std::fs::create_dir_all(&lib_dir) {
        let detail = format!("{err} ({})", lib_dir.display());
        state::log_sys(i18n::err_library(&detail));
    }

    let server_state = Arc::new(ServerState::default());
    let port = port();
    state::PORT.store(port, Ordering::Relaxed);
    let mut server = KiwixServer::new(KiwixServer::binary_path(), port, 2, Arc::clone(&server_state));
    // Les téléchargements laissés en route (ou toujours actifs) reviennent.
    let mut dl = Downloads::new(&lib_dir);
    dl.blocking(|b| b.resume_stopped()).await;

    // État initial : bibliothèque locale + première page du catalogue.
    refresh_library(&lib_dir);
    dl.sync().await;
    // Un serveur laissé en route est repris, avec ses fichiers cochés.
    if let Some(served) = server.adopt().await {
        if let Ok(mut lib) = LIBRARY.lock() {
            for e in lib.iter_mut() {
                e.selected = served.contains(&e.path);
            }
        }
        SERVER_RUNNING.store(true, Ordering::Relaxed);
        state::changed();
    }
    if let Some(opds) = &opds {
        do_search(opds, 0).await;
    }

    // Les dernières valeurs publiées : on ne réveille l'UI que si elles changent.
    let (mut last_mem, mut last_running, mut last_ip) = (0u64, false, String::new());
    let mut ip_checked: Option<Instant> = None;
    let mut ip_dirty = true;
    let mut zims_changed: Option<Instant> = None;
    let mut last_slow = Instant::now();
    let mut last_fast = Instant::now();

    loop {
        for cmd in state::drain_cmds() {
            match cmd {
                Cmd::RefreshLibrary => refresh_library(&lib_dir),
                Cmd::ToggleZim(i) => {
                    if let Ok(mut lib) = LIBRARY.lock() {
                        if let Some(e) = lib.get_mut(i as usize) {
                            e.selected = !e.selected;
                        }
                    }
                    state::changed();
                    // Le serveur en marche ne sert que ce qu'il a reçu au départ :
                    // la sélection finie, il est relancé dessus.
                    if SERVER_RUNNING.load(Ordering::Relaxed) {
                        zims_changed = Some(Instant::now());
                    }
                }
                Cmd::StartServer => {
                    zims_changed = None;
                    start_server(&mut server).await;
                    ip_dirty = true;
                }
                Cmd::StopServer => {
                    zims_changed = None;
                    stop_server(&mut server).await;
                    ip_dirty = true;
                }
                Cmd::Search(q) => {
                    if let Ok(mut lq) = LAST_QUERY.lock() {
                        lq.0 = q;
                    }
                    if let Some(opds) = &opds {
                        do_search(opds, 0).await;
                    }
                }
                Cmd::PagePrev => {
                    let p = PAGE.load(Ordering::Relaxed).saturating_sub(1) as usize;
                    if let Some(opds) = &opds {
                        do_search(opds, p).await;
                    }
                }
                Cmd::PageNext => {
                    let p = PAGE.load(Ordering::Relaxed) as usize + 1;
                    if let Some(opds) = &opds {
                        do_search(opds, p).await;
                    }
                }
                Cmd::ToggleLang => {
                    let lang = (LANG.load(Ordering::Relaxed) + 1) % i18n::Lang::ALL.len() as u8;
                    state::set_lang(lang);
                    state::changed();
                    if let Some(Err(err)) = settings::path().map(|p| settings::save_lang(&p, lang)) {
                        state::log_sys(i18n::settings_failed(&err.to_string()));
                    }
                    // Autre langue, autre liste : on repart de la première page.
                    if let Some(opds) = &opds {
                        do_search(opds, 0).await;
                    }
                }
                Cmd::DownloadRow(i) => dl.start_row(i as usize).await,
                Cmd::TogglePause(i) => dl.toggle(opds.as_ref(), i as usize).await,
                Cmd::DeleteDownload(i) => dl.delete(i as usize).await,
                Cmd::WifiScan => wifi_scan().await,
                Cmd::WifiConnect(i) => {
                    wifi_connect(i as usize).await;
                    ip_dirty = true;
                }
                Cmd::PowerOff => power_off().await,
                Cmd::RootRun => {
                    root_run().await;
                    ip_dirty = true;
                }
                Cmd::Hotspot => {
                    hotspot().await;
                    ip_dirty = true;
                }
            }
        }

        if zims_changed.is_some_and(|t| t.elapsed() >= ZIM_SETTLE) {
            zims_changed = None;
            apply_selection(&mut server).await;
        }

        // Tique lent (1 s) : mémoire, supervision du serveur, adresse IP.
        if last_slow.elapsed() >= Duration::from_secs(1) {
            last_slow = Instant::now();
            let mut changed = false;
            if let Ok(kb) = system::mem_free_kb() {
                MEM_KB.store(kb, Ordering::Relaxed);
                // L'écran affiche des Mo.
                changed |= note(&mut last_mem, kb / 1024);
            }
            if let Err(err) = server.supervise().await {
                state::log_server(i18n::err_server(&format!("{err:#}")));
            }
            let running = server.is_running();
            SERVER_RUNNING.store(running, Ordering::Relaxed);
            changed |= note(&mut last_running, running);
            let every = if last_ip.is_empty() { IP_EVERY_WITHOUT } else { IP_EVERY };
            if ip_dirty || ip_checked.is_none_or(|t| t.elapsed() >= every) {
                ip_dirty = false;
                ip_checked = Some(Instant::now());
                let ip = system::local_ip(None).await.unwrap_or_default();
                if note(&mut last_ip, ip) {
                    if let Ok(mut g) = IP.lock() {
                        g.clone_from(&last_ip);
                    }
                    changed = true;
                }
            }
            if changed {
                state::changed();
            }
        }

        // Tique rapide : avancement des téléchargements.
        let period = if dl.board.busy() { SYNC_BUSY } else { SYNC_IDLE };
        if last_fast.elapsed() >= period {
            last_fast = Instant::now();
            dl.sync().await;
        }

        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Port HTTP de `kiwix-serve` (`ZK_PORT`, défaut 8080).
fn port() -> u16 {
    std::env::var("ZK_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(8080)
}

/// Garde les cases cochées d'une liste précédente : un fichier disparu perd sa
/// coche, et ne la retrouve pas s'il revient (la liste précédente ne le connaît plus).
fn merge_selection(prev: &[(PathBuf, bool)], entries: &mut [ZimEntry]) {
    for e in entries {
        e.selected = prev.iter().any(|(p, s)| *s && *p == e.path);
    }
}

/// Rescane le répertoire des ZIM en conservant les cases déjà cochées.
fn refresh_library(dir: &Path) {
    let prev: Vec<(PathBuf, bool)> =
        LIBRARY.lock().map(|l| l.iter().map(|e| (e.path.clone(), e.selected)).collect()).unwrap_or_default();

    match library::scan(dir) {
        Ok(mut entries) => {
            merge_selection(&prev, &mut entries);
            if let Ok(mut lib) = LIBRARY.lock() {
                *lib = entries;
            }
            state::changed();
        }
        Err(err) => state::log_sys(i18n::err_library(&format!("{err:#}"))),
    }
}

/// Interroge le catalogue OPDS (streaming, pagination).
async fn do_search(opds: &OpdsClient, page: usize) {
    let (q, lang_code) = LAST_QUERY.lock().map(|g| g.clone()).unwrap_or_default();
    let lang = i18n::Lang::from_index(lang_code).catalog();
    let query = if q.trim().is_empty() { None } else { Some(q.as_str()) };

    match opds.search(query, Some(lang), page * PAGE_SIZE, PAGE_SIZE).await {
        Ok(items) => {
            PAGE.store(page as u32, Ordering::Relaxed);
            if let Ok(mut cat) = CATALOG.lock() {
                *cat = items;
            }
            state::changed();
        }
        Err(err) => state::log_dl(i18n::err_catalog(&format!("{err:#}"))),
    }
}

/// Suppression en deux appuis sur la même ligne : vrai au second.
fn confirm_delete(doomed: &mut Option<(String, Instant)>, name: &str, now: Instant) -> bool {
    let confirmed =
        doomed.take().is_some_and(|(n, at)| n == name && now.saturating_duration_since(at) < CONFIRM_DELETE);
    if !confirmed {
        *doomed = Some((name.to_string(), now));
    }
    confirmed
}

/// La liste des téléchargements et ce que le backend en publie.
struct Downloads {
    board: Board,
    lib_dir: PathBuf,
    /// Dernière liste publiée à l'UI : rien n'est renvoyé tant qu'elle ne change pas.
    last: Vec<DlInfo>,
    /// La ligne dont le premier appui sur D attend sa confirmation.
    doomed: Option<(String, Instant)>,
}

impl Downloads {
    fn new(lib_dir: &Path) -> Downloads {
        Downloads {
            board: Board::new(lib_dir, jobs::spawn_worker),
            lib_dir: lib_dir.to_path_buf(),
            last: Vec::new(),
            doomed: None,
        }
    }

    /// Exécute `f` sur la liste dans un fil bloquant : lire le dossier, lancer
    /// `systemd-run` ou attendre la mort d'un travailleur n'arrêtent ni
    /// l'interface ni les autres tâches (le runtime n'a qu'un fil).
    async fn blocking<R: Send + 'static>(&mut self, f: impl FnOnce(&mut Board) -> R + Send + 'static) -> Option<R> {
        let mut taken = self.board.take();
        match tokio::task::spawn_blocking(move || {
            let r = f(&mut taken);
            (taken, r)
        })
        .await
        {
            Ok((board, r)) => {
                self.board = board;
                Some(r)
            }
            // Le fil a paniqué : la liste se reconstruit depuis le dossier.
            Err(_) => None,
        }
    }

    /// Relit les téléchargements et en informe l'interface, s'il y a du nouveau.
    async fn sync(&mut self) {
        let Some(news) = self.blocking(|b| b.refresh()).await else { return };
        if news.finished {
            // Un fichier est complet : la bibliothèque s'actualise seule.
            refresh_library(&self.lib_dir);
        }
        for message in news.failures {
            state::log_dl(message);
        }
        let infos = self.board.infos();
        if note(&mut self.last, infos.clone()) {
            state::push_msg(UiMsg::Downloads(infos));
        }
    }

    async fn launch(&mut self, name: String, job: Job) {
        let asked = name.clone();
        let started = self.blocking(move |b| b.start(&asked, &job)).await;
        let message = match started {
            Some(Ok(Ok(()))) => None,
            Some(Ok(Err(Refusal::Busy))) => Some(i18n::already_running(&name)),
            Some(Ok(Err(Refusal::TooMany))) => Some(i18n::max_downloads().to_string()),
            Some(Ok(Err(Refusal::ListFull))) => Some(i18n::list_full().to_string()),
            Some(Err(err)) => Some(i18n::err_download(&err.to_string())),
            None => Some(i18n::err_download("?")),
        };
        self.sync().await;
        if let Some(m) = message {
            state::log_dl(m);
        }
    }

    /// Lance le téléchargement de la ligne `row` des résultats affichés.
    async fn start_row(&mut self, row: usize) {
        let item: Option<CatalogItem> = CATALOG.lock().ok().and_then(|c| c.get(row).cloned());
        let Some(item) = item else {
            state::log_dl(i18n::result_missing());
            return;
        };
        let job = Job { url: item.download_url.clone(), size: item.size };
        self.launch(zim_name(&item), job).await;
    }

    /// Entrée sur une ligne : pause si elle tourne, reprise sinon.
    async fn toggle(&mut self, opds: Option<&OpdsClient>, i: usize) {
        let Some(d) = self.board.get(i).cloned() else { return };
        if d.finished {
            return;
        }
        if !(d.paused || d.error) {
            if self.blocking(move |b| b.pause(i)).await == Some(false) {
                state::log_dl(i18n::cannot_stop(&d.name));
            }
            self.sync().await;
            return;
        }
        let job = match jobs::read_job(&self.board.dest(&d.name)) {
            Some(job) => Some(job),
            // Fichier entamé sans fiche (version précédente) : le catalogue.
            None => match opds {
                Some(opds) => find_in_catalog(opds, &d.name).await,
                None => None,
            },
        };
        match job {
            Some(job) => self.launch(d.name, job).await,
            None => state::log_dl(i18n::not_in_catalog()),
        }
    }

    /// D : efface la ligne `i` au second appui.
    async fn delete(&mut self, i: usize) {
        let Some(name) = self.board.get(i).map(|d| d.name.clone()) else { return };
        if !confirm_delete(&mut self.doomed, &name, Instant::now()) {
            state::log_dl(i18n::press_again_to_delete(&name));
            return;
        }
        let target = name.clone();
        let removed = self.blocking(move |b| b.remove(&target)).await;
        self.sync().await;
        if removed == Some(true) {
            state::log_dl(i18n::deleted(&name));
        } else {
            state::log_dl(i18n::cannot_stop(&name));
        }
    }
}

/// Les noms de contenu possibles pour un fichier `contenu[_variante]_date.zim`.
fn content_names(file: &str) -> Vec<&str> {
    let stem = file.strip_suffix(".zim").unwrap_or(file);
    let Some((undated, _)) = stem.rsplit_once('_') else { return vec![stem] };
    std::iter::once(undated).chain(undated.rsplit_once('_').map(|(n, _)| n)).collect()
}

async fn find_in_catalog(opds: &OpdsClient, file: &str) -> Option<Job> {
    for name in content_names(file) {
        let Ok(items) = opds.by_name(name).await else { continue };
        if let Some(item) = items.into_iter().find(|i| zim_name(i) == file) {
            return Some(Job { url: item.download_url, size: item.size });
        }
    }
    None
}

/// Nom de fichier local déduit de l'URL du catalogue.
fn zim_name(item: &CatalogItem) -> String {
    let raw = item.download_url.rsplit('/').next().unwrap_or("");
    let mut name = raw.split(['?', '#']).next().unwrap_or("").to_string();
    if name.is_empty() {
        name = sanitize(&item.title);
        if !name.is_empty() {
            name.push_str(".zim");
        }
    }
    if !name.to_lowercase().ends_with(".zim") {
        name.push_str(".zim");
    }
    name
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).take(60).collect()
}

/// Les ZIM cochés dans la bibliothèque.
fn selected_zims() -> Vec<PathBuf> {
    LIBRARY.lock().map(|l| l.iter().filter(|e| e.selected).map(|e| e.path.clone()).collect()).unwrap_or_default()
}

/// Démarre `kiwix-serve` sur les ZIM cochés (ou le relance, s'il en sert d'autres).
async fn start_server(server: &mut KiwixServer) {
    let zims = selected_zims();
    if zims.is_empty() {
        state::log_server(i18n::no_zim_selected());
        return;
    }
    server.set_zims(zims);
    match server.start().await {
        Ok(()) => {
            SERVER_RUNNING.store(true, Ordering::Relaxed);
            state::changed();
        }
        Err(err) => state::log_server(i18n::err_start(&format!("{err:#}"))),
    }
}

/// La sélection a changé pendant que le serveur tourne : il suit les cases.
async fn apply_selection(server: &mut KiwixServer) {
    if selected_zims().is_empty() {
        stop_server(server).await;
        state::log_server(i18n::server_stopped_empty());
    } else {
        start_server(server).await;
    }
}

async fn stop_server(server: &mut KiwixServer) {
    if let Err(err) = server.stop().await {
        state::log_server(i18n::err_stop(&format!("{err:#}")));
    }
    SERVER_RUNNING.store(false, Ordering::Relaxed);
    state::changed();
}

/// Scan Wi-Fi (`nmcli` bloque : exécuté sur un thread dédié).
async fn wifi_scan() {
    match tokio::task::spawn_blocking(system::wifi_scan).await {
        Ok(Ok(nets)) => {
            if let Ok(mut g) = WIFI_NETS.lock() {
                *g = nets.clone();
            }
            state::changed();
        }
        Ok(Err(err)) => state::log_sys(i18n::err_wifi_scan(&format!("{err:#}"))),
        Err(err) => state::log_sys(i18n::err_wifi_scan(&err.to_string())),
    }
}

async fn wifi_connect(index: usize) {
    let net = WIFI_NETS.lock().ok().and_then(|n| n.get(index).cloned());
    let Some((ssid, _)) = net else { return };
    let call = ssid.clone();
    let res = tokio::task::spawn_blocking(move || system::wifi_connect(&call, "")).await;

    // Refus de droits (polkit) : il faut root (§10.5) — on demande le
    // mot de passe plutôt que d'afficher un échec incompréhensible.
    let denied = match &res {
        Ok(Err(err)) => {
            let msg = format!("{err:#}");
            system::is_auth_error(&msg) && !system::is_root() && !sudo::no_new_privs()
        }
        _ => false,
    };
    if denied {
        if let Ok(mut p) = ROOT_PENDING.lock() {
            *p = Some(RootPending::Wifi(ssid));
        }
        state::push_msg(UiMsg::NeedPassword(String::new()));
        return;
    }

    let msg = match res {
        Ok(Ok(())) => i18n::connected(&ssid),
        Ok(Err(err)) => i18n::err_wifi(&format!("{err:#}")),
        Err(err) => i18n::err_wifi(&err.to_string()),
    };
    state::log_sys(msg);
}

/// Demande d'arrêt (§10.5) : `poweroff` exige root. Déjà root → on
/// exécute directement ; sinon on demande le mot de passe à l'UI — sauf
/// si la sandbox bwrap interdit déjà l'élévation (inutile de demander un
/// mot de passe qui ne servira à rien).
async fn power_off() {
    if system::is_root() {
        match tokio::task::spawn_blocking(system::poweroff).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => state::log_sys(i18n::err_stop(&format!("{err:#}"))),
            Err(err) => state::log_sys(i18n::err_stop(&err.to_string())),
        }
        return;
    }
    if sudo::no_new_privs() {
        state::log_sys(i18n::pw_sandbox().to_string());
        return;
    }
    if let Ok(mut p) = ROOT_PENDING.lock() {
        *p = Some(RootPending::PowerOff);
    }
    state::push_msg(UiMsg::NeedPassword(String::new()));
}

/// Point d'accès Wi-Fi (étape 4) : bascule le profil NetworkManager
/// partagé. Le processus n'a presque jamais root (nmcli écrit dans
/// `/etc/NetworkManager`), donc on prépare la séquence exacte **avant**
/// la saisie (voir [`RootPending::Seq`]) et on la rejoue sous `sudo`.
async fn hotspot() {
    let active = system::hotspot_active().unwrap_or(false);
    let seq = if active { vec![system::hotspot_down_args()] } else { system::hotspot_up_seq() };

    if system::is_root() {
        let res = tokio::task::spawn_blocking(move || system::run_seq(&seq)).await;
        report_hotspot(res, !active);
        return;
    }
    if sudo::no_new_privs() {
        state::log_sys(i18n::pw_sandbox().to_string());
        return;
    }
    if let Ok(mut p) = ROOT_PENDING.lock() {
        *p = Some(RootPending::Seq(seq));
    }
    state::push_msg(UiMsg::NeedPassword(String::new()));
}

/// Journal d'une activation/désactivation faite sans sudo. `up` dit si
/// la séquence venait d'activer le point d'accès (sinon : désactivation).
fn report_hotspot(res: Result<Result<(), anyhow::Error>, tokio::task::JoinError>, up: bool) {
    let msg = match res {
        Ok(Ok(())) if up => i18n::hotspot_on(system::HOTSPOT_SSID),
        Ok(Ok(())) => i18n::hotspot_off().to_string(),
        Ok(Err(err)) => i18n::pw_failed(&format!("{err:#}")),
        Err(err) => i18n::pw_failed(&err.to_string()),
    };
    state::log_sys(msg);
}

/// Exécute l'opération en attente avec le mot de passe saisi dans la
/// surcouche (§10.5 : `sudo -S -k -p ""`, mot de passe sur `stdin`).
async fn root_run() {
    let Some(pending) = ROOT_PENDING.lock().ok().and_then(|p| p.clone()) else {
        return;
    };
    let mut pw = sudo::take_password();
    if pw.is_empty() {
        // Champ vide : on redemande sans dépenser une tentative PAM.
        state::push_msg(UiMsg::NeedPassword(i18n::pw_empty().to_string()));
        return;
    }
    // Une commande unique, ou une séquence (point d'accès : création du
    // profil puis activation). Le mot de passe doit servir à **chaque**
    // `sudo -k` : on le garde dans le closure et on le vidange à la fin.
    let seq: Vec<Vec<String>> = match &pending {
        RootPending::PowerOff => vec![vec!["poweroff".into()]],
        RootPending::Wifi(ssid) => vec![system::wifi_connect_args(ssid, "")],
        RootPending::Seq(v) => v.clone(),
    };
    // `con up` vs `con down` : dit si la séquence active le point d'accès.
    let seq_up = seq.iter().flatten().any(|s| s == "up");
    let res = tokio::task::spawn_blocking(move || {
        let mut outcome = sudo::Outcome::Failed(i18n::no_answer().into());
        for argv in &seq {
            let mut step = pw.clone();
            let refs: Vec<&str> = argv.iter().map(|s| s.as_str()).collect();
            let mut job = sudo::spawn(&mut step, &refs, Duration::from_secs(30));
            while !job.poll() {
                std::thread::sleep(Duration::from_millis(50));
            }
            outcome = job.result.unwrap_or_else(|| sudo::Outcome::Failed(i18n::no_answer().into()));
            if !matches!(outcome, sudo::Outcome::Ok) {
                break;
            }
        }
        sudo::wipe(&mut pw);
        outcome
    })
    .await;
    let outcome = match res {
        Ok(o) => o,
        Err(err) => sudo::Outcome::Failed(err.to_string()),
    };
    match outcome {
        sudo::Outcome::Ok => {
            let msg = match pending {
                RootPending::Wifi(ssid) => i18n::connected(&ssid),
                RootPending::Seq(_) if seq_up => i18n::hotspot_on(system::HOTSPOT_SSID),
                RootPending::Seq(_) => i18n::hotspot_off().to_string(),
                RootPending::PowerOff => String::new(),
            };
            if !msg.is_empty() {
                state::log_sys(msg);
            }
            // PowerOff : la machine s'éteint, rien à signaler.
        }
        // Le pending reste en place : on rouvre la saisie avec le motif.
        sudo::Outcome::PasswordRefused => {
            state::push_msg(UiMsg::NeedPassword(i18n::pw_refused().to_string()));
        }
        sudo::Outcome::Sandboxed => {
            clear_pending();
            state::log_sys(i18n::pw_sandbox().to_string());
        }
        sudo::Outcome::Failed(msg) => {
            clear_pending();
            state::log_sys(i18n::pw_failed(&msg));
        }
    }
}

fn clear_pending() {
    if let Ok(mut p) = ROOT_PENDING.lock() {
        *p = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_content_name_is_guessed_from_the_file_name() {
        assert_eq!(content_names("wikipedia_fr_all_nopic_2026-05.zim"), ["wikipedia_fr_all_nopic", "wikipedia_fr_all"]);
        assert_eq!(content_names("ted_mul_life_2026-09.zim"), ["ted_mul_life", "ted_mul"]);
        assert_eq!(content_names("x.zim"), ["x"]);
    }

    fn item(url: &str, title: &str) -> CatalogItem {
        CatalogItem { download_url: url.into(), title: title.into(), ..CatalogItem::default() }
    }

    #[test]
    fn the_local_name_comes_from_the_url() {
        assert_eq!(zim_name(&item("https://x.org/zim/a_fr_2026-01.zim", "A")), "a_fr_2026-01.zim");
        assert_eq!(zim_name(&item("https://x.org/zim/a.zim?x=1#top", "A")), "a.zim");
        assert_eq!(zim_name(&item("https://x.org/zim/a.ZIM", "A")), "a.ZIM");
        assert_eq!(zim_name(&item("https://x.org/zim/a", "A")), "a.zim");
        // Sans nom dans l'URL : le titre, assaini.
        assert_eq!(zim_name(&item("https://x.org/", "Wiki: été/2026")), "Wiki___t__2026.zim");
        assert_eq!(zim_name(&item("https://x.org/", "")), ".zim");
    }

    #[test]
    fn sanitize_keeps_ascii_words_and_caps_the_length() {
        assert_eq!(sanitize("a-b_c 1/é"), "a-b_c_1__");
        assert_eq!(sanitize(&"x".repeat(100)).len(), 60);
    }

    fn entry(path: &str, selected: bool) -> ZimEntry {
        ZimEntry { path: PathBuf::from(path), name: path.into(), size: 1, selected }
    }

    /// Un rescan garde les coches ; un fichier disparu perd la sienne et, s'il
    /// revient, ne la retrouve pas.
    #[test]
    fn a_rescan_keeps_the_checks_of_the_files_that_stay() {
        let mut lib = vec![entry("/d/a.zim", false), entry("/d/b.zim", false), entry("/d/c.zim", false)];
        merge_selection(&[(PathBuf::from("/d/a.zim"), true), (PathBuf::from("/d/b.zim"), false)], &mut lib);
        assert_eq!(lib.iter().map(|e| e.selected).collect::<Vec<_>>(), [true, false, false]);
        // a.zim disparaît du disque : la liste suivante ne le connaît plus.
        let mut after = vec![entry("/d/b.zim", false)];
        let prev: Vec<_> = lib.iter().map(|e| (e.path.clone(), e.selected)).collect();
        merge_selection(&prev, &mut after);
        assert!(!after[0].selected);
        // a.zim revient : la liste d'avant (sans lui) ne le coche pas.
        let prev: Vec<_> = after.iter().map(|e| (e.path.clone(), e.selected)).collect();
        let mut back = vec![entry("/d/a.zim", false), entry("/d/b.zim", false)];
        merge_selection(&prev, &mut back);
        assert!(back.iter().all(|e| !e.selected));
    }

    #[test]
    fn deleting_takes_two_presses_on_the_same_line_within_five_seconds() {
        let t0 = Instant::now();
        let mut doomed = None;
        assert!(!confirm_delete(&mut doomed, "a.zim", t0), "premier appui : on demande");
        assert!(confirm_delete(&mut doomed, "a.zim", t0 + Duration::from_secs(4)));
        assert!(doomed.is_none(), "la confirmation est consommée");
        assert!(!confirm_delete(&mut doomed, "a.zim", t0));
        assert!(!confirm_delete(&mut doomed, "b.zim", t0 + Duration::from_secs(1)), "un autre nom annule");
        assert!(!confirm_delete(&mut doomed, "b.zim", t0 + Duration::from_secs(7)), "trop tard : on redemande");
        assert!(confirm_delete(&mut doomed, "b.zim", t0 + Duration::from_secs(8)));
    }

    #[test]
    fn only_a_real_change_wakes_the_interface() {
        let mut last = 5u64;
        assert!(!note(&mut last, 5));
        assert!(note(&mut last, 6));
        assert_eq!(last, 6);
        let mut ip = String::new();
        assert!(!note(&mut ip, String::new()));
        assert!(note(&mut ip, "10.0.0.2".into()));
    }

    fn no_spawn(_: &Path) -> std::io::Result<()> {
        Ok(())
    }

    /// La liste est confiée à un fil bloquant puis rendue intacte ; rien n'est
    /// publié tant qu'elle ne change pas, et un fichier fini relance la bibliothèque.
    #[tokio::test]
    async fn the_board_goes_through_a_blocking_thread_and_only_changes_are_published() {
        let dir = std::env::temp_dir().join(format!("zk-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.zim.part"), b"123").unwrap();
        let mut dl = Downloads::new(&dir);
        dl.board = Board::new(&dir, no_spawn);
        let _ = state::drain_msgs();

        dl.sync().await;
        let first = state::drain_msgs();
        assert!(first.iter().any(|m| matches!(m, UiMsg::Downloads(l) if l.len() == 1)));
        assert!(dl.board.get(0).is_some_and(|d| d.paused), "la liste est revenue du fil bloquant");

        dl.sync().await;
        assert!(!state::drain_msgs().iter().any(|m| matches!(m, UiMsg::Downloads(_))), "rien de neuf, rien publié");

        // Reprise sans travailleur réel : la ligne passe « en démarrage ».
        let job = Job { url: "http://127.0.0.1:1/a.zim".into(), size: Some(10) };
        dl.launch("a.zim".into(), job).await;
        assert!(dl.board.busy());
        assert!(state::drain_msgs().iter().any(|m| matches!(m, UiMsg::Downloads(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
