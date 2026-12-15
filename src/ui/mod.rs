//! Interface LVGL : menu d'accueil + écrans à un seul but (§13/§13.1).
//!
//! La refonte remplace le TabView à 4 onglets par la structure de la famille
//! (`zeromount`) :
//!
//! ```text
//! ┌─────────────────────────────┐
//! │ • Zerokiwix        info    │  barre de titre (BAR_H)
//! ├─────────────────────────────┤
//! │ ▶ ligne sélectionnée       │  zone de contenu : 7 pages superposées,
//! │   ligne                    │  seule la courante est démasquée
//! ├─────────────────────────────┤
//! │ [F/X] déplacer [Entrée] …  │  pastilles de touches (FOOT_H)
//! └─────────────────────────────┘
//! ```
//!
//! Trois points d'entrée, appelés **sous le token LVGL** :
//!
//! * [`init_group`] — crée le groupe de focus et le déclare *défaut* ;
//! * [`build`] — construit l'arbre une seule fois ;
//! * [`refresh`] — le **seul** endroit qui mute les widgets en cours de
//!   route : messages du backend, puis [`rebuild_group`] (la visibilité des
//!   lignes a pu changer) ; le marqueur ▶ suit le focus à chaque frame.
//!
//! **Groupe de focus (règle 7)** : [`rebuild_group`] vide le groupe puis n'y
//! remet que les objets interactifs **visibles de l'écran courant** (ou de
//! la surcouche ouverte) — jamais ceux d'un autre écran. Le compteur loggué
//! sous `ZK_DEBUG` prouve que le groupe ne contient que ce qu'on vient d'y
//! mettre. C'est ce qui règle le POINT OUVERT du §5 (la navigation ne peut
//! plus atterrir sur « Éteindre » depuis un autre écran).
//!
//! Handlers : closures de taille nulle poussant un [`Cmd`] dans la file de
//! [`state`] ; les opérations exclusives passent par [`Lvgl::post`].

use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use lvgl_rust::color;
use lvgl_rust::enums::{EventCode, FlexAlign, LabelLongMode, Part, TextAlign};
use lvgl_rust::functions::pct;
use lvgl_rust::widgets::{Button, Label, TextArea};
use lvgl_rust::{sys, Event, Group, Handle, Lvgl, Obj, ObjMut, Widget, WidgetExt};

use crate::hal::keyboard;
use crate::i18n;
use crate::library::human_size;
use crate::state::{
    self, Channel, Cmd, CATALOG, IP, LANG, LAST_QUERY, LIBRARY, MEM_KB, PAGE, PORT, SERVER_RUNNING, WIFI_NETS,
};
use crate::sudo;
use icons::{Icon, Sprite};

// ---------------------------------------------------------------------------
// Géométrie des listes (lignes fixes : les non utilisées sont masquées, le
// focus ignore les objets cachés et [`rebuild_group`] ne les ajoute pas)
// ---------------------------------------------------------------------------

/// Entrées du menu d'accueil (§13.1).
const HOME_ROWS: usize = 6;
/// Fichiers `.zim` affichés + la ligne « Rafraîchir ».
const LIB_ROWS: usize = 8;
/// Résultats du catalogue + pagination + langue.
const CAT_ROWS: usize = 10;
/// Lignes du catalogue, dans l'ordre : la langue, les résultats, la pagination.
const CAT_LANG: usize = 0;
const CAT_FIRST: usize = CAT_LANG + 1;
const CAT_PREV: usize = CAT_FIRST + CAT_ROWS;
const CAT_NEXT: usize = CAT_PREV + 1;
const CAT_NAV: usize = 3;
/// Slots de téléchargement.
const DL_SLOTS: usize = crate::download::jobs::MAX_LISTED;
/// Réseaux Wi-Fi affichés.
const WIFI_ROWS: usize = 4;
/// Lignes de l'écran Système : langue, scan, Wi-Fi, point d'accès, Éteindre.
const SYS_LANG: usize = 0;
const SYS_SCAN: usize = SYS_LANG + 1;
const SYS_WIFI_FROM: usize = SYS_SCAN + 1;
const SYS_HOTSPOT: usize = SYS_WIFI_FROM + WIFI_ROWS;
const SYS_OFF: usize = SYS_HOTSPOT + 1;

/// Crée un widget sous `parent` et rend sa [`Handle`].
macro_rules! mk {
    ($p:expr, $w:ty) => {
        gl(gl(<$w>::create($p))?.handle())?
    };
}

/// Idem, en installant un handler sur le widget créé.
macro_rules! mk_on {
    ($p:expr, $w:ty, $code:expr, $data:expr, $f:expr) => {{
        let v = gl(<$w>::create($p))?;
        gl(v.on_with($code, $data, $f))?;
        gl(v.handle())?
    }};
}

// Sous-modules : les macros ci-dessus leur sont visibles (portée textuelle).
mod build;
mod dlshow;
mod font;
mod handlers;
mod home;
mod icons;
mod intro;
mod nav;
mod render;
mod stage;
mod theme;
mod widgets;

// Privés au module `ui` : les sous-modules s'appellent entre eux par ces noms.
use self::{handlers::*, nav::*, render::*, widgets::*};

// L'API publique de `ui`.
pub use self::build::{build, init_group};
#[cfg(feature = "demo")]
pub use self::handlers::{demo_confirm, demo_help, demo_intro_at, demo_password};
pub use self::nav::{goto_screen_idx, quit};
#[cfg(feature = "demo")]
pub use self::render::diag_system;
pub use self::render::{diag_nav, refresh};

// ---------------------------------------------------------------------------
// Écrans (§13.1 : un écran = un seul but ; ordre aligné sur `i18n::S_*`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Library,
    Search,
    Catalog,
    Downloads,
    Server,
    System,
}

impl Screen {
    /// Tous les écrans, dans l'ordre de [`Screen::idx`].
    pub const ALL: [Screen; 7] = [
        Screen::Home,
        Screen::Library,
        Screen::Search,
        Screen::Catalog,
        Screen::Downloads,
        Screen::Server,
        Screen::System,
    ];

    /// Index dans les tableaux d'`i18n` et les sélections mémorisées.
    pub fn idx(self) -> usize {
        match self {
            Screen::Home => i18n::S_HOME,
            Screen::Library => i18n::S_LIBRARY,
            Screen::Search => i18n::S_SEARCH,
            Screen::Catalog => i18n::S_CATALOG,
            Screen::Downloads => i18n::S_DOWNLOADS,
            Screen::Server => i18n::S_SERVER,
            Screen::System => i18n::S_SYSTEM,
        }
    }

    /// Écran d'un index (`ZK_TAB`, §10.9) ; hors bornes = Accueil.
    pub fn from_idx(i: usize) -> Screen {
        match i {
            i18n::S_LIBRARY => Screen::Library,
            i18n::S_SEARCH => Screen::Search,
            i18n::S_CATALOG => Screen::Catalog,
            i18n::S_DOWNLOADS => Screen::Downloads,
            i18n::S_SERVER => Screen::Server,
            i18n::S_SYSTEM => Screen::System,
            _ => Screen::Home,
        }
    }
}

struct Row {
    /// Le bouton : c'est lui qui rejoint le groupe de focus.
    btn: Handle<Obj>,
    /// Marqueur ▶ de la sélection (`None` = surcouche : pas de marqueur).
    marker: Option<Handle<Label>>,
    /// Colonne ✓ de la bibliothèque (activation pour le serveur).
    check: Option<Handle<Label>>,
    name: Handle<Label>,
    /// Valeur à droite en `DIM` (taille, état…), `None` = pas de colonne.
    value: Option<Handle<Label>>,
}

// ---------------------------------------------------------------------------
// État de l'interface
// ---------------------------------------------------------------------------

struct HomeUi {
    rows: Vec<Row>,
}

struct LibUi {
    /// 8 fichiers + la ligne « Rafraîchir » (toujours visible).
    rows: Vec<Row>,
    empty: Handle<Label>,
    /// Le journal du serveur : c'est ici qu'on coche, et que le serveur suit.
    log: Handle<Label>,
}

struct SearchUi {
    field: Handle<TextArea>,
}

struct CatUi {
    /// `Langue` + 10 résultats + `◀ Précédent` + `Suivant ▶`.
    rows: Vec<Row>,
}

struct DlUi {
    rows: Vec<Row>,
    log: Handle<Label>,
}

struct ServerUi {
    state: Handle<Label>,
    url: Handle<Label>,
    log: Handle<Label>,
    rows: Vec<Row>,
}

struct SysUi {
    info: Handle<Label>,
    log: Handle<Label>,
    /// Scan + 4 réseaux + point d'accès + « Éteindre » (dernière ligne).
    rows: Vec<Row>,
}

struct ConfirmUi {
    root: Handle<Obj>,
    rows: Vec<Row>,
}

struct PwUi {
    root: Handle<Obj>,
    field: Handle<TextArea>,
    title: Handle<Label>,
    rows: Vec<Row>,
}

/// Une ligne de la liste, telle que publiée par le backend.
type DlState = state::DlInfo;

struct Ui {
    title_icon: Sprite,
    title_name: Handle<Label>,
    title_info: Handle<Label>,
    pills: Vec<(Handle<Label>, Handle<Label>)>,
    pages: Vec<Handle<Obj>>,
    home: HomeUi,
    lib: LibUi,
    search: SearchUi,
    cat: CatUi,
    dl: DlUi,
    server: ServerUi,
    sys: SysUi,
    confirm: ConfirmUi,
    pw: PwUi,
    /// Pile d'écrans : l'Accueil est toujours en dessous (§13.1).
    stack: Mutex<Vec<Screen>>,
    /// Dernière ligne focalisée de chaque écran (index dans [`Ui::rows_of`]).
    selections: Mutex<[usize; i18n::SCREEN_COUNT]>,
    /// La liste des téléchargements.
    slots: Mutex<Vec<DlState>>,
    /// Le dernier message de chaque écran (téléchargements, serveur, système),
    /// avec l'instant où il est arrivé : il s'efface après [`LOG_TTL`].
    logs: Mutex<[Option<(String, Instant)>; 3]>,
}

/// Durée d'affichage d'un message du journal.
const LOG_TTL: Duration = Duration::from_secs(20);

fn channel_index(ch: Channel) -> usize {
    match ch {
        Channel::Downloads => 0,
        Channel::Server => 1,
        Channel::System => 2,
    }
}

impl Ui {
    fn current_screen(&self) -> Screen {
        self.stack.lock().ok().and_then(|s| s.last().copied()).unwrap_or(Screen::Home)
    }

    /// Lignes interactives d'un écran (ordre du groupe de focus).
    fn rows_of(&self, s: Screen) -> &[Row] {
        match s {
            Screen::Home => &self.home.rows,
            Screen::Library => &self.lib.rows,
            Screen::Search => &[],
            Screen::Catalog => &self.cat.rows,
            Screen::Downloads => &self.dl.rows,
            Screen::Server => &self.server.rows,
            Screen::System => &self.sys.rows,
        }
    }

    /// Lignes de la surcouche ouverte, le cas échéant (la plus haute
    /// d'abord : mot de passe > aide > confirmation, ordre de création).
    fn overlay_rows(&self) -> Option<&[Row]> {
        if PW_OPEN.load(Ordering::Relaxed) {
            Some(&self.pw.rows)
        } else if HELP_OPEN.load(Ordering::Relaxed) {
            // La démo n'a pas de lignes : son canevas reçoit les touches.
            Some(&[])
        } else if CONFIRM_OPEN.load(Ordering::Relaxed) {
            Some(&self.confirm.rows)
        } else {
            None
        }
    }

    /// Le message courant d'un écran (vide s'il n'y en a pas, ou s'il est périmé).
    fn log_text(&self, ch: Channel) -> String {
        let logs = self.logs.lock().ok();
        logs.and_then(|l| l[channel_index(ch)].as_ref().map(|(t, _)| t.clone())).unwrap_or_default()
    }

    fn set_log(&self, ch: Channel, text: String) {
        if let Ok(mut l) = self.logs.lock() {
            l[channel_index(ch)] = Some((text, Instant::now()));
        }
    }

    /// Efface les messages périmés ; vrai si l'un a disparu (il faut repeindre).
    fn expire_logs(&self, now: Instant) -> bool {
        let Ok(mut logs) = self.logs.lock() else { return false };
        let mut any = false;
        for slot in logs.iter_mut() {
            if slot.as_ref().is_some_and(|(_, at)| now.saturating_duration_since(*at) >= LOG_TTL) {
                *slot = None;
                any = true;
            }
        }
        any
    }

    fn selection(&self, s: Screen) -> usize {
        self.selections.lock().ok().map(|sel| sel[s.idx()]).unwrap_or(0)
    }
}

static UI: OnceLock<Ui> = OnceLock::new();
static GROUP: OnceLock<Handle<Group>> = OnceLock::new();
/// La confirmation d'arrêt est-elle affichée ?
static CONFIRM_OPEN: AtomicBool = AtomicBool::new(false);
/// L'aide est-elle affichée ?
static HELP_OPEN: AtomicBool = AtomicBool::new(false);
/// La demande de mot de passe est-elle affichée (§10.5) ?
static PW_OPEN: AtomicBool = AtomicBool::new(false);
/// Dernière langue appliquée à l'UI (255 = jamais : force un premier passage).
static LAST_LANG: AtomicU8 = AtomicU8::new(u8::MAX);
/// Le processus est-il en train de quitter (Accueil + Échap) ?
static QUITING: AtomicBool = AtomicBool::new(false);
/// Another app is in front (Gh0st OS): no demo, no sound.
static BEHIND: AtomicBool = AtomicBool::new(false);
/// Started by Gh0st OS.
static LINKED: AtomicBool = AtomicBool::new(false);

pub fn set_linked(on: bool) {
    LINKED.store(on, Ordering::Relaxed);
}

pub fn set_behind(on: bool) {
    BEHIND.store(on, Ordering::Relaxed);
}

/// The screen must stay on: the help demo is showing. The downloads page lets it go dark, since the downloads go on.
pub fn keeps_awake() -> bool {
    HELP_OPEN.load(Ordering::Relaxed)
}

/// A demo is moving (help, downloads page): it needs every frame.
pub fn animating() -> bool {
    HELP_OPEN.load(Ordering::Relaxed)
        || UI.get().is_some_and(|ui| ui.current_screen() == Screen::Downloads && overlay_code() == 0)
}

/// Draws the whole screen again, after another app has had the panel.
pub fn redraw_all() {
    // SAFETY: called from the thread that holds the LVGL token, after the UI is built.
    unsafe { lvgl_rust::sys::lv_obj_invalidate(lvgl_rust::sys::lv_screen_active()) };
}
/// Dernier objet focalisé connu de [`sync_markers`] (adresse en `usize`) :
/// les marqueurs ne sont réécrits que si le focus bouge.
static LAST_FOCUS: Mutex<usize> = Mutex::new(0);
/// Le catalogue attend ses résultats : le focus ira sur le premier.
static CAT_WANT_FIRST: AtomicBool = AtomicBool::new(false);
/// Dernière [`group_signature`] : le groupe n'est reconstruit que si la
/// structure a changé (sinon le focus sauterait à chaque frame).
static LAST_STRUCT: AtomicU64 = AtomicU64::new(0);
