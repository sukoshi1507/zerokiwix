//! État partagé et files de messages UI ↔ backend.
//!
//! Deux files **Mutex<Vec<_>>** font circuler les ordres et les retours :
//!
//! ```text
//! handler LVGL ──push_cmd──▶ CMDQ ──drain──▶ app::run() (task tokio)
//!                                                    │
//! UI refresh ◀──drain──── MSGQ ◀──push_msg──────────┘
//! ```
//!
//! Règle absolue : aucun appel LVGL ici ni dans `app.rs` — seul `ui::refresh`
//! (sous le token de la session LVGL) touche aux widgets.

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, AtomicU8};
use std::sync::Mutex;

use crate::catalog::opds::CatalogItem;
use crate::library::ZimEntry;

/// Ordre émis par l'UI (callbacks LVGL) vers le backend.
#[derive(Debug)]
pub enum Cmd {
    /// Rescane le répertoire des `.zim`.
    RefreshLibrary,
    /// Coche/décoche la case de la ligne `i` de la bibliothèque.
    ToggleZim(u32),
    StartServer,
    StopServer,
    /// Recherche catalogue (query libre, peut être vide = page d'accueil).
    Search(String),
    PagePrev,
    PageNext,
    /// Passe à la langue suivante (interface et filtre du catalogue).
    ToggleLang,
    /// Lance le téléchargement de la ligne `i` des résultats affichés.
    DownloadRow(u32),
    /// Met en pause/reprend la ligne `i` des téléchargements.
    TogglePause(u32),
    /// Supprime la ligne `i` (à confirmer par un second appui).
    DeleteDownload(u32),
    WifiScan,
    WifiConnect(u32),
    /// Demande d'arrêt : le backend répond [`UiMsg::NeedPassword`] (§10.5),
    /// sauf si le processus a déjà les droits root.
    PowerOff,
    /// Exécute l'opération en attente ([`ROOT_PENDING`]) avec le mot de
    /// passe saisi dans la surcouche (§10.5).
    RootRun,
    /// Point d'accès Wi-Fi (étape 4) : le backend calcule la séquence
    /// `nmcli` puis répond par [`UiMsg::NeedPassword`] si root manque.
    Hotspot,
}

/// Où un message du backend s'affiche : chaque écran a son propre journal, pour
/// qu'une erreur Wi-Fi n'apparaisse pas sur les téléchargements, ni l'inverse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Downloads,
    Server,
    System,
}

/// Message émis par le backend vers l'UI.
///
/// `ui::refresh` ne repeint que si au moins un message était en file. Les
/// données elles-mêmes (bibliothèque, catalogue, Wi-Fi, adresse, mémoire,
/// serveur) sont lues dans les statiques de [`state`] : [`UiMsg::Changed`]
/// dit seulement « relisez-les », sans rien recopier.
#[derive(Debug)]
pub enum UiMsg {
    /// Un statique a changé : repeindre.
    Changed,
    /// La liste des téléchargements a été relue.
    Downloads(Vec<DlInfo>),
    /// Un message pour le journal d'un écran.
    Log(Channel, String),
    /// Le backend attend un mot de passe root (§10.5) : la surcouche de
    /// saisie s'ouvre. La chaîne est le message d'erreur à afficher
    /// (vide = aucune erreur).
    NeedPassword(String),
}

/// Une ligne de la liste des téléchargements.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DlInfo {
    pub name: String,
    pub percent: u8,
    pub speed: u64,
    pub done: u64,
    /// 0 : taille inconnue.
    pub total: u64,
    pub paused: bool,
    pub finished: bool,
    pub error: bool,
    /// Coupure réseau : le travailleur attend avant de réessayer.
    pub retrying: bool,
}

static CMDQ: Mutex<Vec<Cmd>> = Mutex::new(Vec::new());
static MSGQ: Mutex<Vec<UiMsg>> = Mutex::new(Vec::new());

/// Bibliothèque courante (source de vérité pour les cases à cocher).
pub static LIBRARY: Mutex<Vec<ZimEntry>> = Mutex::new(Vec::new());
/// Derniers résultats du catalogue (résolution des lignes « DL »).
pub static CATALOG: Mutex<Vec<CatalogItem>> = Mutex::new(Vec::new());
/// Réseaux Wi-Fi du dernier scan.
pub static WIFI_NETS: Mutex<Vec<(String, u8)>> = Mutex::new(Vec::new());
/// Dernière recherche : (query, langue).
pub static LAST_QUERY: Mutex<(String, u8)> = Mutex::new((String::new(), 0));
/// Page courante du catalogue (0-based).
pub static PAGE: AtomicU32 = AtomicU32::new(0);
/// Langue : index de [`crate::i18n::Lang`].
pub static LANG: AtomicU8 = AtomicU8::new(0);

/// Change la langue de l'interface **et** le filtre de langue du catalogue
/// ([`LAST_QUERY`]), qui doivent toujours concorder.
pub fn set_lang(lang: u8) {
    LANG.store(lang, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut lq) = LAST_QUERY.lock() {
        lq.1 = lang;
    }
}
/// État du serveur (lu par les handlers LVGL, écrit par le backend).
pub static SERVER_RUNNING: AtomicBool = AtomicBool::new(false);
/// Dernière mémoire disponible connue, en Ko.
pub static MEM_KB: AtomicU64 = AtomicU64::new(0);
/// Dernière adresse IP connue (chaîne vide tant qu'aucune interface n'est montée).
pub static IP: Mutex<String> = Mutex::new(String::new());
/// Port HTTP de `kiwix-serve` (écrit par le backend au démarrage, affiché
/// par l'écran Serveur).
pub static PORT: AtomicU16 = AtomicU16::new(8080);

/// Opération en attente d'un mot de passe root (§10.5) : posée par le
/// backend quand il répond [`UiMsg::NeedPassword`], exécutée par
/// [`Cmd::RootRun`] une fois le mot de passe saisi.
#[derive(Clone, Debug)]
pub enum RootPending {
    PowerOff,
    /// Connexion à un réseau Wi-Fi (`ssid`).
    Wifi(String),
    /// Séquence d'argv (profil + activation du point d'accès) : exécutée
    /// sous un même `sudo`, en s'arrêtant à la première erreur.
    Seq(Vec<Vec<String>>),
}

/// L'opération en attente, le cas échéant.
pub static ROOT_PENDING: Mutex<Option<RootPending>> = Mutex::new(None);

/// Pousse un ordre vers le backend (appelé depuis les handlers LVGL).
pub fn push_cmd(cmd: Cmd) {
    if let Ok(mut q) = CMDQ.lock() {
        q.push(cmd);
    }
}

/// Récupère les ordres en attente (appelé par `app::run`).
pub fn drain_cmds() -> Vec<Cmd> {
    CMDQ.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// Pousse un message vers l'UI (appelé par le backend).
pub fn push_msg(msg: UiMsg) {
    if let Ok(mut q) = MSGQ.lock() {
        q.push(msg);
    }
}

/// Un statique vient de changer. Un seul réveil suffit, quel que soit le
/// nombre de changements avant le prochain passage de l'UI.
pub fn changed() {
    if let Ok(mut q) = MSGQ.lock() {
        if !q.iter().any(|m| matches!(m, UiMsg::Changed)) {
            q.push(UiMsg::Changed);
        }
    }
}

/// Journal de l'écran Téléchargements.
pub fn log_dl(text: impl Into<String>) {
    push_msg(UiMsg::Log(Channel::Downloads, text.into()));
}

/// Journal de l'écran Serveur.
pub fn log_server(text: impl Into<String>) {
    push_msg(UiMsg::Log(Channel::Server, text.into()));
}

/// Journal de l'écran Système.
pub fn log_sys(text: impl Into<String>) {
    push_msg(UiMsg::Log(Channel::System, text.into()));
}

/// Récupère les messages en attente (appelé par `ui::refresh`).
pub fn drain_msgs() -> Vec<UiMsg> {
    MSGQ.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}
