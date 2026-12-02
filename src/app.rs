//! Backend tokio : exécute les [`Cmd`] émis par l'UI et publie des [`UiMsg`].
//!
//! Cette tâche **ne touche jamais à LVGL** (règle du token) : elle ne fait
//! que de l'I/O (fichiers, HTTP, `nmcli`) et écrit dans les files de
//! [`crate::state`]. Toute mutation d'interface passe par `ui::refresh`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::catalog::opds::{CatalogItem, OpdsClient};
use crate::download::manager::{Download, NoSpace, Progress, dest_for};
use crate::i18n;
use crate::library::{self, human_size};
use crate::server::{KiwixServer, ServerState};
use crate::settings;
use crate::state::{
    self, Cmd, RootPending, UiMsg, CATALOG, IP, LANG, LAST_QUERY, LIBRARY, MEM_KB, PAGE,
    ROOT_PENDING, SERVER_RUNNING, WIFI_NETS,
};
use crate::sudo;
use crate::system;

/// Catalogue OPDS public de Kiwix.
const OPDS_BASE: &str = "https://library.kiwix.org";
/// Résultats par page (`count=10`, imposé par le cahier des charges).
const PAGE_SIZE: usize = 10;
/// Slots de téléchargement affichés.
const DL_SLOTS: usize = 4;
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

/// Un téléchargement en cours (slot occupé).
struct Slot {
    name: String,
    prog: Arc<Progress>,
}

/// Point d'entrée de la tâche backend (spawnée par `main`).
pub async fn run() {
    let http = match reqwest::Client::builder().user_agent("zerokiwix/0.1").build() {
        Ok(c) => c,
        Err(err) => {
            state::push_msg(UiMsg::Log(format!("HTTP: {err}")));
            return;
        }
    };
    let opds = OpdsClient::new(OPDS_BASE).ok();
    let lib_dir: PathBuf =
        std::env::var("ZK_LIB").map_or_else(|_| default_lib_dir(), PathBuf::from);
    // Créé dès le démarrage (installation fraîche : il n'existe pas encore).
    if let Err(err) = std::fs::create_dir_all(&lib_dir) {
        let detail = format!("{err} ({})", lib_dir.display());
        state::push_msg(UiMsg::Log(i18n::err_library(&detail)));
    }

    let server_state = Arc::new(ServerState::default());
    let port = port();
    state::PORT.store(port, Ordering::Relaxed);
    let mut server = KiwixServer::new(
        KiwixServer::binary_path(),
        port,
        2,
        Arc::clone(&server_state),
    );
    let mut slots: Vec<Option<Slot>> = (0..DL_SLOTS).map(|_| None).collect();

    // État initial : bibliothèque locale + première page du catalogue.
    refresh_library(&lib_dir);
    if let Some(opds) = &opds {
        do_search(opds, 0).await;
    }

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
                }
                Cmd::StartServer => start_server(&mut server).await,
                Cmd::StopServer => stop_server(&mut server).await,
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
                    state::push_msg(UiMsg::Lang(lang));
                    if let Some(Err(err)) = settings::path().map(|p| settings::save_lang(&p, lang)) {
                        state::push_msg(UiMsg::Log(i18n::settings_failed(&err.to_string())));
                    }
                    // Autre langue, autre liste : on repart de la première page.
                    if let Some(opds) = &opds {
                        do_search(opds, 0).await;
                    }
                }
                Cmd::DownloadRow(i) => start_download(&mut slots, &http, &lib_dir, i as usize),
                Cmd::TogglePause(i) => {
                    if let Some(s) = slots.get(i as usize).and_then(|s| s.as_ref()) {
                        let p = !s.prog.paused.load(Ordering::Relaxed);
                        s.prog.paused.store(p, Ordering::Relaxed);
                    }
                }
                Cmd::WifiScan => wifi_scan().await,
                Cmd::WifiConnect(i) => wifi_connect(i as usize).await,
                Cmd::PowerOff => power_off().await,
                Cmd::RootRun => root_run().await,
                Cmd::Hotspot => hotspot().await,
            }
        }

        // Tique lent (1 s) : mémoire, supervision du serveur, adresse IP.
        if last_slow.elapsed() >= Duration::from_secs(1) {
            last_slow = Instant::now();
            if let Ok(kb) = system::mem_free_kb() {
                MEM_KB.store(kb, Ordering::Relaxed);
                state::push_msg(UiMsg::Mem(kb));
            }
            if let Err(err) = server.supervise().await {
                state::push_msg(UiMsg::Log(i18n::err_server(&format!("{err:#}"))));
            }
            let running = server.is_running();
            SERVER_RUNNING.store(running, Ordering::Relaxed);
            let ip = system::local_ip(None).unwrap_or_default();
            if let Ok(mut g) = IP.lock() {
                *g = ip.clone();
            }
            state::push_msg(UiMsg::Server { running, ip });
        }

        // Tique rapide (500 ms) : avancement des téléchargements.
        if last_fast.elapsed() >= Duration::from_millis(500) {
            last_fast = Instant::now();
            for (i, slot) in slots.iter().enumerate() {
                let Some(s) = slot else { continue };
                let p = &s.prog;
                state::push_msg(UiMsg::Download {
                    id: i as u32,
                    name: s.name.clone(),
                    percent: p.percent(),
                    speed: p.speed.load(Ordering::Relaxed),
                    done: p.done.load(Ordering::Relaxed),
                    total: p.total.load(Ordering::Relaxed),
                    paused: p.paused.load(Ordering::Relaxed),
                    finished: p.finished.load(Ordering::Relaxed),
                    error: p.error.load(Ordering::Relaxed),
                });
            }
        }

        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Port HTTP de `kiwix-serve` (`ZK_PORT`, défaut 8080).
fn port() -> u16 {
    std::env::var("ZK_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8080)
}

/// Rescane le répertoire des ZIM en conservant les cases déjà cochées.
fn refresh_library(dir: &Path) {
    let prev: Vec<(PathBuf, bool)> = LIBRARY
        .lock()
        .map(|l| l.iter().map(|e| (e.path.clone(), e.selected)).collect())
        .unwrap_or_default();

    match library::scan(dir) {
        Ok(mut entries) => {
            for e in &mut entries {
                e.selected = prev.iter().any(|(p, s)| *s && *p == e.path);
            }
            if let Ok(mut lib) = LIBRARY.lock() {
                *lib = entries.clone();
            }
            state::push_msg(UiMsg::Library(entries));
        }
        Err(err) => state::push_msg(UiMsg::Log(i18n::err_library(&format!("{err:#}")))),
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
                *cat = items.clone();
            }
            state::push_msg(UiMsg::Catalog { items, page });
        }
        Err(err) => state::push_msg(UiMsg::Log(i18n::err_catalog(&format!("{err:#}")))),
    }
}

/// Lance le téléchargement de la ligne `row` des résultats affichés.
fn start_download(
    slots: &mut [Option<Slot>],
    http: &reqwest::Client,
    lib_dir: &Path,
    row: usize,
) {
    let item: Option<CatalogItem> = CATALOG.lock().ok().and_then(|c| c.get(row).cloned());
    let Some(item) = item else {
        state::push_msg(UiMsg::Log(i18n::result_missing().into()));
        return;
    };
    let name = zim_name(&item);
    let idx = match pick_slot(slots, &name) {
        Ok(idx) => idx,
        Err(SlotRefusal::Busy) => {
            state::push_msg(UiMsg::Log(i18n::already_running(&name)));
            return;
        }
        Err(SlotRefusal::Full) => {
            state::push_msg(UiMsg::Log(i18n::max_downloads().into()));
            return;
        }
    };
    let mut dl = Download::new(item.download_url.clone(), dest_for(lib_dir, &name));
    dl.expected = item.size;
    let prog = Arc::clone(&dl.progress);
    let http = http.clone();
    let dir = lib_dir.to_path_buf();

    slots[idx] = Some(Slot { name: name.clone(), prog: Arc::clone(&prog) });
    state::push_msg(UiMsg::Download {
        id: idx as u32,
        name,
        percent: 0,
        speed: 0,
        done: 0,
        total: item.size.unwrap_or(0),
        paused: false,
        finished: false,
        error: false,
    });

    tokio::spawn(async move {
        if let Err(err) = dl.run(http).await {
            prog.error.store(true, Ordering::Relaxed);
            let msg = match err.downcast_ref::<NoSpace>() {
                Some(n) => i18n::no_space(&human_size(n.need), &human_size(n.free)),
                None => i18n::err_download(&format!("{err:#}")),
            };
            state::push_msg(UiMsg::Log(msg));
        } else {
            // Le fichier est complet : la bibliothèque s'actualise seule.
            refresh_library(&dir);
        }
    });
}

/// Pourquoi aucun emplacement n'est attribué.
#[derive(Debug, PartialEq, Eq)]
enum SlotRefusal {
    /// Ce fichier est en cours : deux tâches en append le corrompraient.
    Busy,
    /// Les emplacements sont tous actifs.
    Full,
}

/// Choisit l'emplacement d'un nouveau téléchargement. Un emplacement dont la
/// tâche est terminée ou en erreur se réutilise : sans cela, on ne pourrait
/// jamais réessayer après avoir libéré de la place.
fn pick_slot(slots: &[Option<Slot>], name: &str) -> Result<usize, SlotRefusal> {
    let over = |s: &Slot| {
        s.prog.error.load(Ordering::Relaxed) || s.prog.finished.load(Ordering::Relaxed)
    };
    // Le même fichier garde son emplacement.
    if let Some(i) = slots
        .iter()
        .position(|s| s.as_ref().is_some_and(|s| s.name == name))
    {
        return match &slots[i] {
            Some(s) if !over(s) => Err(SlotRefusal::Busy),
            _ => Ok(i),
        };
    }
    slots
        .iter()
        .position(|s| s.is_none())
        .or_else(|| slots.iter().position(|s| s.as_ref().is_some_and(over)))
        .ok_or(SlotRefusal::Full)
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
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(60)
        .collect()
}

/// Démarre `kiwix-serve` sur les ZIM cochés.
async fn start_server(server: &mut KiwixServer) {
    let zims: Vec<PathBuf> = LIBRARY
        .lock()
        .map(|l| l.iter().filter(|e| e.selected).map(|e| e.path.clone()).collect())
        .unwrap_or_default();
    if zims.is_empty() {
        state::push_msg(UiMsg::Log(i18n::no_zim_selected().into()));
        return;
    }
    server.set_zims(zims);
    match server.start().await {
        Ok(()) => {
            SERVER_RUNNING.store(true, Ordering::Relaxed);
            let ip = system::local_ip(None).unwrap_or_default();
            if let Ok(mut g) = IP.lock() {
                *g = ip.clone();
            }
            state::push_msg(UiMsg::Server { running: true, ip });
        }
        Err(err) => state::push_msg(UiMsg::Log(i18n::err_start(&format!("{err:#}")))),
    }
}

async fn stop_server(server: &mut KiwixServer) {
    if let Err(err) = server.stop().await {
        state::push_msg(UiMsg::Log(i18n::err_stop(&format!("{err:#}"))));
    }
    SERVER_RUNNING.store(false, Ordering::Relaxed);
    let ip = system::local_ip(None).unwrap_or_default();
    state::push_msg(UiMsg::Server { running: false, ip });
}

/// Scan Wi-Fi (`nmcli` bloque : exécuté sur un thread dédié).
async fn wifi_scan() {
    match tokio::task::spawn_blocking(system::wifi_scan).await {
        Ok(Ok(nets)) => {
            if let Ok(mut g) = WIFI_NETS.lock() {
                *g = nets.clone();
            }
            state::push_msg(UiMsg::Wifi(nets));
        }
        Ok(Err(err)) => state::push_msg(UiMsg::Log(i18n::err_wifi_scan(&format!("{err:#}")))),
        Err(err) => state::push_msg(UiMsg::Log(i18n::err_wifi_scan(&err.to_string()))),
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
    state::push_msg(UiMsg::Log(msg));
}

/// Demande d'arrêt (§10.5) : `poweroff` exige root. Déjà root → on
/// exécute directement ; sinon on demande le mot de passe à l'UI — sauf
/// si la sandbox bwrap interdit déjà l'élévation (inutile de demander un
/// mot de passe qui ne servira à rien).
async fn power_off() {
    if system::is_root() {
        match tokio::task::spawn_blocking(system::poweroff).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => state::push_msg(UiMsg::Log(i18n::err_stop(&format!("{err:#}")))),
            Err(err) => state::push_msg(UiMsg::Log(i18n::err_stop(&err.to_string()))),
        }
        return;
    }
    if sudo::no_new_privs() {
        state::push_msg(UiMsg::Log(i18n::pw_sandbox().to_string()));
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
    let seq = if active {
        vec![system::hotspot_down_args()]
    } else {
        system::hotspot_up_seq()
    };

    if system::is_root() {
        let res = tokio::task::spawn_blocking(move || system::run_seq(&seq)).await;
        report_hotspot(res, !active);
        return;
    }
    if sudo::no_new_privs() {
        state::push_msg(UiMsg::Log(i18n::pw_sandbox().to_string()));
        return;
    }
    if let Ok(mut p) = ROOT_PENDING.lock() {
        *p = Some(RootPending::Seq(seq));
    }
    state::push_msg(UiMsg::NeedPassword(String::new()));
}

/// Journal d'une activation/désactivation faite sans sudo. `up` dit si
/// la séquence venait d'activer le point d'accès (sinon : désactivation).
fn report_hotspot(
    res: Result<Result<(), anyhow::Error>, tokio::task::JoinError>,
    up: bool,
) {
    let msg = match res {
        Ok(Ok(())) if up => i18n::hotspot_on(system::HOTSPOT_SSID).into(),
        Ok(Ok(())) => i18n::hotspot_off().to_string(),
        Ok(Err(err)) => i18n::pw_failed(&format!("{err:#}")),
        Err(err) => i18n::pw_failed(&err.to_string()),
    };
    state::push_msg(UiMsg::Log(msg));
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
            outcome = job
                .result
                .unwrap_or_else(|| sudo::Outcome::Failed(i18n::no_answer().into()));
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
                state::push_msg(UiMsg::Log(msg));
            }
            // PowerOff : la machine s'éteint, rien à signaler.
        }
        // Le pending reste en place : on rouvre la saisie avec le motif.
        sudo::Outcome::PasswordRefused => {
            state::push_msg(UiMsg::NeedPassword(i18n::pw_refused().to_string()));
        }
        sudo::Outcome::Sandboxed => {
            clear_pending();
            state::push_msg(UiMsg::Log(i18n::pw_sandbox().to_string()));
        }
        sudo::Outcome::Failed(msg) => {
            clear_pending();
            state::push_msg(UiMsg::Log(i18n::pw_failed(&msg)));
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

    fn slot(name: &str) -> Option<Slot> {
        Some(Slot { name: name.into(), prog: Arc::new(Progress::default()) })
    }

    #[test]
    fn a_failed_or_finished_slot_can_be_used_again() {
        let slots = vec![slot("a"), slot("b")];
        assert_eq!(pick_slot(&slots, "a"), Err(SlotRefusal::Busy));
        assert_eq!(pick_slot(&slots, "c"), Err(SlotRefusal::Full));
        slots[1].as_ref().unwrap().prog.error.store(true, Ordering::Relaxed);
        assert_eq!(pick_slot(&slots, "b"), Ok(1), "réessai du même fichier");
        assert_eq!(pick_slot(&slots, "c"), Ok(1));
        slots[0].as_ref().unwrap().prog.finished.store(true, Ordering::Relaxed);
        assert_eq!(pick_slot(&slots, "a"), Ok(0));
        // Un emplacement vide passe avant l'historique.
        let slots = vec![slots.into_iter().nth(1).unwrap(), None];
        assert_eq!(pick_slot(&slots, "c"), Ok(1));
    }
}
