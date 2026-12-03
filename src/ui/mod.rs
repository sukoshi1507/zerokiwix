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
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Result, anyhow};
use lvgl_rust::color;
use lvgl_rust::enums::{EventCode, FlexAlign, LabelLongMode, Part, TextAlign};
use lvgl_rust::functions::pct;
use lvgl_rust::widgets::{Button, Label, TextArea};
use lvgl_rust::{Event, Group, Handle, Lvgl, Obj, ObjMut, Widget, WidgetExt, sys};

use crate::hal::keyboard;
use crate::i18n;
use crate::library::human_size;
use crate::state::{
    self, Cmd, CATALOG, IP, LAST_QUERY, LANG, LIBRARY, MEM_KB, PAGE, PORT, SERVER_RUNNING,
    WIFI_NETS,
};
use crate::sudo;
use icons::{Icon, Sprite};

mod font;
mod dlshow;
mod home;
mod icons;
mod intro;
mod stage;
mod theme;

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

// ---------------------------------------------------------------------------
// Petits utilitaires LVGL
// ---------------------------------------------------------------------------

/// Convertit une erreur LVGL (qui n'implémente pas `Error`) en `anyhow`.
fn gl<T>(r: std::result::Result<T, lvgl_rust::Error>) -> Result<T> {
    r.map_err(|e| anyhow!("lvgl: {e:?}"))
}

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

/// `CString` sans NUL interne (le texte vient de l'utilisateur ou d'un XML).
fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "?")).unwrap_or_default()
}

fn label_text(lv: &mut Lvgl, h: Handle<Label>, s: &str) {
    let Ok(l) = h.get(lv) else { return };
    // `lv_label_set_text` réalloue à chaque appel : on ne le fait que si le
    // texte change vraiment.
    let mut buf = [0u8; 512];
    if let Ok(Some(cur)) = l.get_text_into(&mut buf) {
        if cur.to_bytes() == s.as_bytes() {
            return;
        }
    }
    l.set_text(Some(&cstr(s)));
}

fn set_hidden<W: Widget>(lv: &mut Lvgl, h: Handle<W>, hidden: bool) {
    if let Ok(mut o) = h.get_mut(lv) {
        // `lv_obj_set_hidden` est déjà un no-op si le flag est en place :
        // pas d'invalidation de layout inutile (§13.1 : appels à chaque frame).
        o.set_hidden(hidden);
    }
}

/// Étiquette de largeur pleine, tronquée par points de conduite.
fn make_label(parent: &mut ObjMut<'_, Obj>, dots: bool) -> Result<Handle<Label>> {
    let l = gl(Label::create(parent))?;
    if dots {
        l.set_long_mode(LabelLongMode::DOTS);
    }
    Ok(gl(l.handle())?)
}

/// Pose la police d'une étiquette.
fn set_font(lv: &mut Lvgl, h: Handle<Label>, f: Option<&'static lvgl_rust::Font>) {
    if let Some(font) = f {
        if let Ok(mut l) = h.get_mut(lv) {
            l.set_style_text_font(font, Part::MAIN);
        }
    }
}

/// Dernière couleur appliquée par [`text_color`] (évite de re-styler à
/// chaque frame : un style identique invalide quand même le widget).
static LAST_COLORS: Mutex<Vec<(Handle<Label>, u32)>> = Mutex::new(Vec::new());

/// Couleur du texte d'une étiquette, écrite seulement si elle change.
fn text_color(lv: &mut Lvgl, h: Handle<Label>, c: u32) {
    let changed = match LAST_COLORS.lock() {
        Ok(v) => v.iter().find(|(x, _)| *x == h).map(|(_, k)| *k != c).unwrap_or(true),
        Err(_) => true,
    };
    if !changed {
        return;
    }
    if let Ok(mut l) = h.get_mut(lv) {
        l.set_style_text_color(color::hex(c), Part::MAIN);
    }
    if let Ok(mut v) = LAST_COLORS.lock() {
        v.retain(|(x, _)| *x != h);
        v.push((h, c));
    }
}

/// Étiquettes dont le texte ne dépend que de la langue (voir
/// [`sync_language`] qui les réécrit toutes d'un coup).
static STATIC_LABELS: Mutex<Vec<(Handle<Label>, fn() -> String)>> = Mutex::new(Vec::new());

/// Pose le texte d'une étiquette et l'inscrit au registre de langue.
fn set_static(lv: &mut Lvgl, h: Handle<Label>, f: fn() -> String) {
    label_text(lv, h, &f());
    if let Ok(mut v) = STATIC_LABELS.lock() {
        v.retain(|(x, _)| *x != h);
        v.push((h, f));
    }
}

/// Applique la langue courante à tout ce qui porte un texte fixe :
/// pastilles, placeholder et registre [`STATIC_LABELS`]. Sans effet si la
/// langue n'a pas bougé.
fn sync_language(lv: &mut Lvgl, ui: &Ui) {
    let cur = LANG.load(Ordering::Relaxed);
    if LAST_LANG.swap(cur, Ordering::Relaxed) == cur {
        return;
    }
    if font::select_language() {
        // SAFETY : appel LVGL sous le token ; nul = tous les styles.
        unsafe { sys::lv_obj_report_style_change(std::ptr::null_mut()) };
    }
    for (i, (k, w)) in ui.pills.iter().enumerate() {
        label_text(lv, *k, i18n::pill_key(i));
        label_text(lv, *w, i18n::pill_label(i));
    }
    if let Ok(ta) = ui.search.field.get(lv) {
        ta.set_placeholder_text(Some(&cstr(i18n::search_hint())));
    }
    if let Ok(ta) = ui.pw.field.get(lv) {
        ta.set_placeholder_text(Some(&cstr(i18n::pw_hint())));
    }
    let list = STATIC_LABELS.lock().map(|v| v.clone()).unwrap_or_default();
    for (h, f) in list {
        label_text(lv, h, &f());
    }
}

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

// ---------------------------------------------------------------------------
// Lignes de liste : bouton + marqueur ▶ + libellé (+ colonne ✓ / valeur)
// ---------------------------------------------------------------------------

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

/// Une ligne d'écran : focalisable, Échap = retour (§13.1 règle 6).
///
/// `page` est repassé à chaque appel (et non l'emprunt de la page) : les
/// emprunts LVGL sur le token ne doivent jamais se chevaucher.
fn make_row<F>(
    lv: &mut Lvgl,
    page: &Handle<Obj>,
    name: &str,
    value: Option<&str>,
    data: u32,
    click: F,
    check: bool,
) -> Result<Row>
where
    F: Fn(&Event<'_>, u32) + Send + 'static,
{
    let btn = {
        let mut p = gl(page.get_mut(lv))?;
        mk_on!(&mut p, Button, EventCode::CLICKED, data, click)
    };
    if let Ok(b) = btn.get(lv) {
        gl(b.on_with(EventCode::CANCEL, (), on_back))?;
    }

    let (marker, chk, name_h, value_h) = {
        let mut bm = gl(btn.get_mut(lv))?;
        theme::row(&mut bm);
        let marker = mk!(&mut bm, Label);
        let chk = if check { Some(mk!(&mut bm, Label)) } else { None };
        let name_h = {
            let l = gl(Label::create(&mut bm))?;
            l.set_long_mode(LabelLongMode::DOTS);
            gl(l.handle())?
        };
        let value_h = mk!(&mut bm, Label);
        drop(bm);
        (marker, chk, name_h, value_h)
    };

    // Styles et textes : une fois l'emprunt de l'objet relâché.
    if let Ok(mut l) = marker.get_mut(lv) {
        theme::marker(&mut l);
    }
    set_font(lv, marker, font::row());
    label_text(lv, marker, "");
    if let Some(c) = chk {
        if let Ok(mut l) = c.get_mut(lv) {
            l.set_width(10);
            l.set_style_text_align(TextAlign::CENTER, Part::MAIN);
        }
        set_font(lv, c, font::row());
        text_color(lv, c, theme::OK);
        label_text(lv, c, "");
    }
    if let Ok(mut l) = name_h.get_mut(lv) {
        l.set_flex_grow(1);
        l.set_style_text_align(TextAlign::LEFT, Part::MAIN);
    }
    set_font(lv, name_h, font::row());
    if let Ok(mut l) = value_h.get_mut(lv) {
        theme::value_label(&mut l);
    }
    set_font(lv, value_h, font::small());
    label_text(lv, name_h, name);
    label_text(lv, value_h, value.unwrap_or(""));
    scroll_on_focus(lv, btn.upcast());

    Ok(Row {
        btn: btn.upcast(),
        marker: Some(marker),
        check: chk,
        name: name_h,
        value: Some(value_h),
    })
}

/// Une ligne de surcouche : pleine largeur, texte centré, sans marqueur ;
/// Échap referme la surcouche (`cancel`).
fn make_prow<F, G>(
    lv: &mut Lvgl,
    panel: &Handle<Obj>,
    click: F,
    cancel: G,
) -> Result<Row>
where
    F: Fn(&Event<'_>, ()) + Send + 'static,
    G: Fn(&Event<'_>, ()) + Send + 'static,
{
    let btn = {
        let mut p = gl(panel.get_mut(lv))?;
        mk_on!(&mut p, Button, EventCode::CLICKED, (), click)
    };
    if let Ok(b) = btn.get(lv) {
        gl(b.on_with(EventCode::CANCEL, (), cancel))?;
    }
    let name_h = {
        let mut bm = gl(btn.get_mut(lv))?;
        theme::row(&mut bm);
        bm.set_height(20);
        let l = gl(Label::create(&mut bm))?;
        l.set_long_mode(LabelLongMode::DOTS);
        gl(l.handle())?
    };
    if let Ok(mut l) = name_h.get_mut(lv) {
        l.set_width(pct(100));
        l.set_style_text_align(TextAlign::CENTER, Part::MAIN);
    }
    set_font(lv, name_h, font::row());
    scroll_on_focus(lv, btn.upcast());

    Ok(Row { btn: btn.upcast(), marker: None, check: None, name: name_h, value: None })
}

/// La ligne est-elle affichée (et donc éligible au groupe, règle 7) ?
fn row_visible(lv: &Lvgl, r: &Row) -> bool {
    r.btn.get(lv).map(|o| !o.is_hidden()).unwrap_or(false)
}

/// Fait défiler la page jusqu'à l'objet focalisé (les listes sont plus
/// hautes que la zone de contenu, §13.1 règle 8).
fn scroll_on_focus(lv: &Lvgl, h: Handle<Obj>) {
    if let Ok(o) = h.get(lv) {
        // SAFETY : objet vivant (vérifié ci-dessus).
        unsafe { sys::lv_obj_set_scroll_on_focus(o.as_ptr(), true) };
    }
}

/// Icône d'un écran, reprise dans la barre de titre.
fn screen_icon(s: Screen) -> Icon {
    match s {
        Screen::Home => Icon::Book,
        Screen::Library => Icon::Library,
        Screen::Search | Screen::Catalog => Icon::Globe,
        Screen::Downloads => Icon::Download,
        Screen::Server => Icon::Server,
        Screen::System => Icon::Gear,
    }
}

/// Glisse une icône entre le marqueur et le libellé d'une ligne.
fn row_icon(lv: &mut Lvgl, r: &Row, icon: Icon) {
    let Ok(b) = r.btn.get(lv) else { return };
    // SAFETY : bouton vivant, sous le token.
    unsafe {
        let sprite = Sprite::new(b.as_ptr(), icon, 1);
        sys::lv_obj_move_to_index(sprite.ptr(), 1);
        sys::lv_obj_set_style_margin_right(sprite.ptr(), 4, 0);
    }
}

/// Une tuile de l'accueil : icône, nom, et une information en dessous.
fn make_tile(lv: &mut Lvgl, page: &Handle<Obj>, i: usize, icon: Icon) -> Result<Row> {
    let btn = {
        let mut p = gl(page.get_mut(lv))?;
        mk_on!(&mut p, Button, EventCode::CLICKED, i as u32, on_home)
    };
    if let Ok(b) = btn.get(lv) {
        gl(b.on_with(EventCode::CANCEL, (), on_back))?;
    }
    let (name, value) = {
        let mut b = gl(btn.get_mut(lv))?;
        theme::tile(&mut b);
        let (x, y) = home::position(i);
        b.set_pos(x, y);
        b.set_size(home::TILE_W, home::TILE_H);
        let name = mk!(&mut b, Label);
        let value = mk!(&mut b, Label);
        drop(b);
        (name, value)
    };
    for (h, y) in [(name, 32), (value, 44)] {
        if let Ok(mut l) = h.get_mut(lv) {
            l.set_width(pct(100));
            l.set_style_text_align(TextAlign::CENTER, Part::MAIN);
            l.set_pos(0, y);
        }
        set_font(lv, h, font::small());
        label_text(lv, h, "");
    }
    if let Ok(b) = btn.get(lv) {
        // SAFETY : bouton vivant, sous le token.
        unsafe {
            let sprite = Sprite::new(b.as_ptr(), icon, 2);
            sys::lv_obj_set_pos(sprite.ptr(), (home::TILE_W - 4 - 32) / 2, 1);
            home::watch_keys(b.as_ptr(), i);
        }
    }
    Ok(Row { btn: btn.upcast(), marker: None, check: None, name, value: Some(value) })
}

// ---------------------------------------------------------------------------
// Handlers (closures de taille nulle)
// ---------------------------------------------------------------------------

/// Retour : écran précédent ; sur l'Accueil, quitte (§13.1 règle 6).
fn on_back(e: &Event<'_>, _: ()) {
    let _ = e.lv().post(nav_back, ());
}

/// Entrée sur une ligne du menu d'accueil : ouvre l'écran correspondant
/// (l'aide est une surcouche). Posté, car le changement est exclusif.
fn on_home(e: &Event<'_>, i: u32) {
    let _ = e.lv().post(home_go, i);
}

fn home_go(lv: &mut Lvgl, i: u32) {
    match i {
        0 => goto(lv, Screen::Library),
        1 => goto(lv, Screen::Search),
        2 => goto(lv, Screen::Downloads),
        3 => goto(lv, Screen::Server),
        4 => goto(lv, Screen::System),
        _ => toggle_help(lv, ()),
    }
}

fn on_zim(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::ToggleZim(i));
}
fn on_refresh(_: &Event<'_>, _: u32) {
    state::push_cmd(Cmd::RefreshLibrary);
}
fn on_pause(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::TogglePause(i));
}
fn on_wifi(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::WifiConnect(i));
}
fn on_lang(_: &Event<'_>, _: u32) {
    state::push_cmd(Cmd::ToggleLang);
}
fn on_wifi_scan(_: &Event<'_>, _: u32) {
    state::push_cmd(Cmd::WifiScan);
}
fn on_hotspot(_: &Event<'_>, _: u32) {
    state::push_cmd(Cmd::Hotspot);
}
fn on_server_toggle(_: &Event<'_>, _: u32) {
    if SERVER_RUNNING.load(Ordering::Relaxed) {
        state::push_cmd(Cmd::StopServer);
    } else {
        state::push_cmd(Cmd::StartServer);
    }
}
/// Jamais de coupure directe : on ouvre d'abord la confirmation (§13.1).
fn on_poweroff(e: &Event<'_>, _: u32) {
    let _ = e.lv().post(show_confirm, ());
}

/// Catalogue : lignes 0..9 = téléchargement, 10/11 = pagination,
/// 12 = langue (§13.1 : écran Télécharger).
fn on_cat(e: &Event<'_>, i: u32) {
    match i {
        0..=9 => {
            state::push_cmd(Cmd::DownloadRow(i));
            // Sans changer d'écran, rien ne montrait que l'appui avait agi
            // (progression comme refus s'affichent là-bas).
            let _ = e.lv().post(goto_downloads, ());
        }
        10 => state::push_cmd(Cmd::PagePrev),
        11 => state::push_cmd(Cmd::PageNext),
        _ => {
            // On reste sur la ligne de langue pour pouvoir la faire défiler.
            CAT_WANT_FIRST.store(false, Ordering::Relaxed);
            state::push_cmd(Cmd::ToggleLang);
        }
    }
}

/// Entrée dans le champ de recherche : la requête part, le catalogue s'ouvre
/// (pile `[Accueil, Recherche, Catalogue]`).
fn on_search_submit(e: &Event<'_>, _: ()) {
    let Some(ui) = UI.get() else { return };
    let mut buf = [0u8; 256];
    let text = match ui.search.field.get(e.lv()) {
        Ok(ta) => match ta.get_text_into(&mut buf) {
            Ok(Some(s)) => s.to_string_lossy().into_owned(),
            _ => String::new(),
        },
        Err(_) => return,
    };
    state::push_cmd(Cmd::Search(text));
    let _ = e.lv().post(goto_catalog, ());
}

fn goto_downloads(lv: &mut Lvgl, _: ()) {
    goto(lv, Screen::Downloads);
}

fn goto_catalog(lv: &mut Lvgl, _: ()) {
    // Après une recherche, le focus part du premier résultat, pas de la
    // ligne de langue située au-dessus.
    if let Some(Ok(mut sel)) = UI.get().map(|u| u.selections.lock()) {
        sel[Screen::Catalog.idx()] = CAT_FIRST;
    }
    CAT_WANT_FIRST.store(true, Ordering::Relaxed);
    goto(lv, Screen::Catalog);
}

/// Échap dans le champ de recherche : l'écran précédent (§13.1 règle 6).
fn on_search_cancel(e: &Event<'_>, _: ()) {
    keyboard::set_text_mode(false);
    let _ = e.lv().post(nav_back, ());
}

// --- Surcouches : confirmation, aide (H), mot de passe root (§10.5) --------

fn show_confirm(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    CONFIRM_OPEN.store(true, Ordering::Relaxed);
    set_hidden(lv, ui.confirm.root, false);
    rebuild_group(lv, ui);
}

fn hide_confirm(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    CONFIRM_OPEN.store(false, Ordering::Relaxed);
    set_hidden(lv, ui.confirm.root, true);
    rebuild_group(lv, ui);
}

/// « Oui » : le backend répond par la demande de mot de passe root
/// ([`state::UiMsg::NeedPassword`], §10.5) sauf s'il a déjà les droits.
fn on_confirm_yes(_: &Event<'_>, _: ()) {
    state::push_cmd(Cmd::PowerOff);
}

/// Annulation, aussi bien par clic que par Échap.
fn on_confirm_cancel(e: &Event<'_>, _: ()) {
    let _ = e.lv().post(hide_confirm, ());
}

fn toggle_help(lv: &mut Lvgl, _: ()) {
    if UI.get().is_none() {
        return;
    }
    if HELP_OPEN.load(Ordering::Relaxed) {
        HELP_OPEN.store(false, Ordering::Relaxed);
        intro::close(lv);
    } else {
        HELP_OPEN.store(true, Ordering::Relaxed);
        intro::open(lv);
    }
    let Some(ui) = UI.get() else { return };
    rebuild_group(lv, ui);
}


/// Mode démo (§10.9) : fige la démo d'aide à `t` secondes, sans son.
pub fn demo_intro_at(t: f32) {
    stage::freeze(t);
}

/// Mode démo (§10.9) : ouvre l'aide pour une capture `--png`.
pub fn demo_help(lv: &mut Lvgl, _: ()) {
    toggle_help(lv, ());
}

/// Mode démo (§10.9) : ouvre la confirmation d'arrêt pour une capture.
pub fn demo_confirm(lv: &mut Lvgl, _: ()) {
    show_confirm(lv, ());
}

/// Ouvre la demande de mot de passe (appelé par [`refresh`] sous le token,
/// ou en mode démo). `err` est le message à afficher (vide = aucune erreur).
fn open_password(lv: &mut Lvgl, err: &str) {
    let Some(ui) = UI.get() else { return };
    if PW_OPEN.load(Ordering::Relaxed) {
        // Déjà ouverte (double réponse du backend) : motif seul mis à jour.
        set_pw_title(lv, ui, err);
        return;
    }
    // La démo couvre tout l'écran : elle cède la place à la saisie.
    if HELP_OPEN.swap(false, Ordering::Relaxed) {
        intro::close(lv);
    }
    // La confirmation reste en dessous : on la referme pour ne pas
    // superposer deux panneaux.
    if CONFIRM_OPEN.load(Ordering::Relaxed) {
        CONFIRM_OPEN.store(false, Ordering::Relaxed);
        set_hidden(lv, ui.confirm.root, true);
    }
    PW_OPEN.store(true, Ordering::Relaxed);
    set_pw_title(lv, ui, err);
    set_hidden(lv, ui.pw.root, false);
    rebuild_group(lv, ui);
}

/// Le titre porte le message d'erreur quand il y en a un (§10.2 : le
/// panneau n'a pas la hauteur pour une ligne de plus).
fn set_pw_title(lv: &mut Lvgl, ui: &Ui, err: &str) {
    if err.is_empty() {
        label_text(lv, ui.pw.title, i18n::pw_title());
        text_color(lv, ui.pw.title, theme::PRIMARY);
    } else {
        label_text(lv, ui.pw.title, err);
        text_color(lv, ui.pw.title, theme::ERROR);
    }
}

/// Referme la demande de mot de passe. Le champ est vidé : le mot de
/// passe ne doit subsister nulle part (§10.5).
fn hide_password(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    PW_OPEN.store(false, Ordering::Relaxed);
    if let Ok(mut ta) = ui.pw.field.get_mut(lv) {
        ta.set_text(&cstr(""));
    }
    set_pw_title(lv, ui, "");
    keyboard::set_text_mode(false);
    set_hidden(lv, ui.pw.root, true);
    rebuild_group(lv, ui);
}

/// Valider : le handler ne touche jamais LVGL, il repousse la lecture du
/// champ dans la boucle ([`pw_submit`]).
fn on_pw_submit(e: &Event<'_>, _: ()) {
    let _ = e.lv().post(pw_submit, ());
}

/// Lit le champ, le vide, puis confie le mot de passe au backend via
/// [`Cmd::RootRun`] — jamais dans un argument ni un journal (§10.5).
fn pw_submit(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    let pw = {
        let Ok(mut ta) = ui.pw.field.get_mut(lv) else { return };
        // `get_text` renvoie le texte réel, même en mode mot de passe.
        let s = ta
            .get_text()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_default();
        ta.set_text(&cstr(""));
        s
    };
    if pw.is_empty() {
        // On reste dans la surcouche : faire échouer `sudo` dépenserait
        // inutilement une tentative PAM.
        set_pw_title(lv, ui, i18n::pw_empty());
        return;
    }
    sudo::store_password(&pw);
    hide_password(lv, ());
    state::push_cmd(Cmd::RootRun);
}

/// Annulation (bouton ou Échap) : l'opération en attente est abandonnée,
/// la saisie fermée et le champ vidé.
fn on_pw_cancel(e: &Event<'_>, _: ()) {
    if let Ok(mut p) = state::ROOT_PENDING.lock() {
        *p = None;
    }
    let _ = e.lv().post(hide_password, ());
}

/// Mode démo (§10.9) : ouvre la demande de mot de passe pour une capture
/// (avec le motif « refusé » pour montrer l'état d'erreur).
pub fn demo_password(lv: &mut Lvgl, _: ()) {
    open_password(lv, i18n::pw_refused());
}

// --- Saisie de texte : état du champ pour le clavier (§10.4) ---------------

/// Le champ a le focus : les alias Z/C/F/X sont neutralisés.
fn on_text_focus(_: &Event<'_>, _: ()) {
    keyboard::set_text_mode(true);
}

fn on_text_blur(_: &Event<'_>, _: ()) {
    keyboard::set_text_mode(false);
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

/// Texte et couleur de l'état d'un téléchargement.
fn dl_status(d: &DlState) -> (String, u32) {
    if d.error {
        (i18n::dl_error().to_string(), theme::ERROR)
    } else if d.finished {
        (i18n::dl_done(&human_size(d.total)), theme::OK)
    } else if d.paused && d.total == 0 {
        (i18n::dl_paused_size(&human_size(d.done)), theme::WARN)
    } else if d.paused {
        (i18n::dl_paused(d.percent), theme::WARN)
    } else if d.retrying {
        (i18n::dl_retry(d.percent), theme::WARN)
    } else {
        (i18n::dl_running(d.percent, d.speed / 1024), theme::TEXT)
    }
}

/// Ce que la page des téléchargements montre en démo.
fn dl_view(ui: &Ui) -> dlshow::View {
    let selected = ui.selection(Screen::Downloads);
    let mut view = dlshow::View {
        log: ui.log.lock().map(|l| l.clone()).unwrap_or_default(),
        ..dlshow::View::default()
    };
    let Ok(slots) = ui.slots.lock() else { return view };
    for (i, d) in slots.iter().enumerate().take(DL_SLOTS) {
        if i == selected {
            view.selected = view.items.len();
        }
        let (status, color) = dl_status(d);
        view.items.push(dlshow::Item {
            name: d.name.clone(),
            status,
            color,
            percent: d.percent,
            state: if d.error {
                dlshow::State::Failed
            } else if d.finished {
                dlshow::State::Done
            } else if d.paused || d.retrying {
                dlshow::State::Paused
            } else {
                dlshow::State::Running
            },
        });
    }
    view
}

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
    log: Mutex<String>,
}

impl Ui {
    fn current_screen(&self) -> Screen {
        self.stack
            .lock()
            .ok()
            .and_then(|s| s.last().copied())
            .unwrap_or(Screen::Home)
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

    fn selection(&self, s: Screen) -> usize {
        self.selections
            .lock()
            .ok()
            .map(|sel| sel[s.idx()])
            .unwrap_or(0)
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
    HELP_OPEN.load(Ordering::Relaxed) || UI.get().is_some_and(|ui| ui.current_screen() == Screen::Downloads && overlay_code() == 0)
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

// ---------------------------------------------------------------------------
// Construction
// ---------------------------------------------------------------------------

/// Crée le groupe de focus et le déclare défaut. À appeler **avant**
/// [`build`] : les widgets focusables rejoignent le groupe défaut à la
/// création, mais [`rebuild_group`] le vide aussitôt pour ne garder que
/// l'écran courant (règle 7).
pub fn init_group(lv: &mut Lvgl) -> Result<Handle<Group>> {
    let g = gl(lv.create_group())?;
    let h = g.handle();
    gl(h.set_default(lv))?;
    // Le groupe doit vivre aussi longtemps que l'application.
    std::mem::forget(g);
    let _ = GROUP.set(h);
    Ok(h)
}

/// Construit toute l'interface.
pub fn build(lv: &mut Lvgl) -> Result<()> {
    crate::zlog!("[zk] build: écran");
    let mut screen = lv
        .screen_active_mut()
        .ok_or_else(|| anyhow!("aucun écran actif"))?;

    // Fond, texte et police (§10.2 / §10.3 — police système via TinyTTF).
    let police = font::ui();
    crate::zlog!("[zk] build: police système = {}", police.is_some());
    theme::apply(&mut screen, police);

    // Chrome : barre de titre, zone de contenu, pastilles (§13.1).
    let bar = theme::title_bar(&mut screen)?;
    let content = theme::content(&mut screen)?;
    let footer = theme::footer(&mut screen)?;
    drop(screen);

    if let Ok(mut o) = bar.get_mut(lv) {
        theme::style_title_bar(&mut o);
    }
    if let Ok(mut o) = content.get_mut(lv) {
        theme::style_content(&mut o);
    }
    if let Ok(mut o) = footer.get_mut(lv) {
        theme::style_footer(&mut o);
    }
    crate::zlog!("[zk] build: barre+contenu+pastilles posés");

    // Barre de titre : point primaire, nom à gauche, info à droite.
    let (name, info) = {
        let mut b = gl(bar.get_mut(lv))?;
        let name = mk!(&mut b, Label);
        let info = mk!(&mut b, Label);
        drop(b);
        (name, info)
    };
    let title_icon = {
        let b = gl(bar.get(lv))?;
        // SAFETY : barre vivante, sous le token.
        unsafe {
            let sprite = Sprite::new(b.as_ptr(), Icon::Book, 1);
            sys::lv_obj_move_to_index(sprite.ptr(), 0);
            sys::lv_obj_set_style_margin_right(sprite.ptr(), 4, 0);
            sprite
        }
    };
    if let Ok(mut l) = name.get_mut(lv) {
        l.set_flex_grow(1);
    }
    text_color(lv, name, theme::TEXT);
    text_color(lv, info, theme::PRIMARY);
    set_font(lv, info, font::small());
    crate::zlog!("[zk] build: titres posés");

    // Pastilles de touches (§13.1 règle 2) : raccourci encadré + mot en
    // texte secondaire, en police 10 px.
    let mut pills = Vec::with_capacity(i18n::PILL_COUNT);
    {
        let mut f = gl(footer.get_mut(lv))?;
        for _ in 0..i18n::PILL_COUNT {
            let k = mk!(&mut f, Label);
            let w = mk!(&mut f, Label);
            pills.push((k, w));
        }
        drop(f);
    }
    for (i, (k, w)) in pills.iter().enumerate() {
        label_text(lv, *k, i18n::pill_key(i));
        label_text(lv, *w, i18n::pill_label(i));
        if let Ok(mut l) = k.get_mut(lv) {
            theme::pill(&mut l);
        }
        // Le texte de la touche en TEXT sur fond SURFACE (charte
        // `widgets.rs` de la famille) : l'héritage du thème LVGL est trop
        // sombre sur cette pastille.
        text_color(lv, *k, theme::TEXT);
        set_font(lv, *k, font::small());
        text_color(lv, *w, theme::DIM);
        set_font(lv, *w, font::small());
    }
    crate::zlog!("[zk] build: pastilles posées");

    // Les 7 pages, superposées dans la zone de contenu : seule l'Accueil
    // est visible au départ (§13.1 règle 7). Le style de page est posé par
    // chaque builder (`theme::page`).
    let mut pages = Vec::with_capacity(i18n::SCREEN_COUNT);
    {
        let mut c = gl(content.get_mut(lv))?;
        for _ in 0..i18n::SCREEN_COUNT {
            let p = gl(Obj::create(&mut c))?;
            pages.push(gl(p.handle())?);
        }
    }
    for (i, p) in pages.iter().enumerate() {
        if i != i18n::S_HOME {
            set_hidden(lv, *p, true);
        }
    }
    crate::zlog!("[zk] build: {} pages", pages.len());

    // Les écrans, un par un (§13.1 : méthode — squelette puis écrans).
    let home = build_home(lv, &pages[i18n::S_HOME])?;
    crate::zlog!("[zk] build: accueil OK");
    let lib = build_library(lv, &pages[i18n::S_LIBRARY])?;
    crate::zlog!("[zk] build: bibliothèque OK");
    let search = build_search(lv, &pages[i18n::S_SEARCH])?;
    crate::zlog!("[zk] build: recherche OK");
    let cat = build_catalog(lv, &pages[i18n::S_CATALOG])?;
    crate::zlog!("[zk] build: catalogue OK");
    let dl = build_downloads(lv, &pages[i18n::S_DOWNLOADS])?;
    crate::zlog!("[zk] build: téléchargements OK");
    let server = build_server(lv, &pages[i18n::S_SERVER])?;
    crate::zlog!("[zk] build: serveur OK");
    let sys = build_system(lv, &pages[i18n::S_SYSTEM])?;
    crate::zlog!("[zk] build: système OK");

    // Surcouches : créées en dernier pour être dessinées au-dessus du
    // contenu (ordre des enfants = ordre de rendu). Le mot de passe vient
    // en dernier : il passe au-dessus de la confirmation (§10.5).
    let mut scr = lv.screen_active_mut().ok_or_else(|| anyhow!("aucun écran actif"))?;
    // Le cadre rouge et ses coins, sous les surcouches.
    let frame = gl(gl(Obj::create(&mut scr))?.handle())?;
    let mut corners = Vec::with_capacity(4);
    for _ in 0..4 {
        corners.push(gl(gl(Obj::create(&mut scr))?.handle())?);
    }
    let confirm_root = theme::panel(&mut scr)?;
    let pw_root = theme::panel(&mut scr)?;
    drop(scr);
    if let Ok(mut o) = frame.get_mut(lv) {
        theme::style_frame(&mut o);
    }
    let (right, bottom) = (theme::SCREEN_W - theme::CORNER, theme::SCREEN_H - theme::CORNER);
    for (h, (x, y)) in corners.iter().zip([(0, 0), (right, 0), (0, bottom), (right, bottom)]) {
        if let Ok(mut o) = h.get_mut(lv) {
            theme::style_corner(&mut o, x, y);
        }
    }
    if let Ok(mut p) = confirm_root.get_mut(lv) {
        theme::style_panel(&mut p);
    }
    if let Ok(mut p) = pw_root.get_mut(lv) {
        theme::style_panel(&mut p);
        // Titre + champ + deux boutons dépassent de 72 %.
        p.set_size(300, pct(80));
    }
    let confirm = build_confirm(lv, confirm_root)?;
    let pw = build_password(lv, pw_root)?;
    crate::zlog!("[zk] build: surcouches OK");

    let _ = UI.set(Ui {
        title_icon,
        title_name: name,
        title_info: info,
        pills,
        pages,
        home,
        lib,
        search,
        cat,
        dl,
        server,
        sys,
        confirm,
        pw,
        stack: Mutex::new(vec![Screen::Home]),
        selections: Mutex::new({
            let mut s = [0; i18n::SCREEN_COUNT];
            s[i18n::S_CATALOG] = CAT_FIRST;
            s
        }),
        slots: Mutex::new(Vec::new()),
        log: Mutex::new(String::new()),
    });
    let ui = UI.get().ok_or_else(|| anyhow!("UI non initialisé"))?;
    render(lv, ui);
    rebuild_group(lv, ui);
    crate::zlog!("[zk] build: render + groupe OK");
    Ok(())
}

fn build_home(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<HomeUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    // Les tuiles sont placées à la main, pas en colonne.
    if let Ok(o) = page.get(lv) {
        // SAFETY : page vivante, sous le token.
        unsafe { sys::lv_obj_set_layout(o.as_ptr(), sys::lv_layout_t_LV_LAYOUT_NONE) };
    }

    // Menu d'accueil (§13.1) : jamais « Éteindre » (testé dans `i18n`).
    const ICONS: [Icon; HOME_ROWS] = [
        Icon::Library, Icon::Globe, Icon::Download, Icon::Server, Icon::Gear, Icon::Help,
    ];
    let mut rows = Vec::with_capacity(HOME_ROWS);
    for (i, icon) in ICONS.into_iter().enumerate() {
        rows.push(make_tile(lv, page, i, icon)?);
    }
    set_static(lv, rows[0].name, || i18n::screen_title(i18n::S_LIBRARY).to_string());
    set_static(lv, rows[1].name, || i18n::home_download().to_string());
    set_static(lv, rows[2].name, || i18n::home_downloads().to_string());
    set_static(lv, rows[3].name, || i18n::home_server().to_string());
    set_static(lv, rows[4].name, || i18n::home_system().to_string());
    set_static(lv, rows[5].name, || i18n::help_title().to_string());
    if let Some(v) = rows[5].value {
        label_text(lv, v, "H");
    }
    Ok(HomeUi { rows })
}

fn build_library(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<LibUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    let empty = make_label(&mut p, true)?;
    drop(p);

    let mut rows = Vec::with_capacity(LIB_ROWS + 1);
    for i in 0..LIB_ROWS {
        // Colonne ✓ (activation pour le serveur, §13.1).
        rows.push(make_row(lv, page, "", Some(""), i as u32, on_zim, true)?);
    }
    // « Rafraîchir » : toujours visible, le groupe reste navigable.
    rows.push(make_row(lv, page, "", None, LIB_ROWS as u32, on_refresh, false)?);

    if let Ok(mut l) = empty.get_mut(lv) {
        l.set_width(pct(100));
    }
    set_font(lv, empty, font::row());
    text_color(lv, empty, theme::DIM);
    set_static(lv, empty, || i18n::lib_empty().to_string());
    set_static(lv, rows[LIB_ROWS].name, || i18n::refresh_btn().to_string());
    for (i, r) in rows.iter().enumerate() {
        row_icon(lv, r, if i < LIB_ROWS { Icon::Book } else { Icon::Refresh });
    }
    Ok(LibUi { rows, empty })
}

fn build_search(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<SearchUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    p.set_style_pad_ver(6, Part::MAIN);
    p.set_style_pad_hor(2, Part::MAIN);

    // L'écran de saisie dédié : un seul champ (§13.1, écran Télécharger).
    let field = {
        let v = gl(TextArea::create(&mut p))?;
        gl(v.on_with(EventCode::READY, (), on_search_submit))?;
        gl(v.on_with(EventCode::FOCUSED, (), on_text_focus))?;
        gl(v.on_with(EventCode::DEFOCUSED, (), on_text_blur))?;
        gl(v.on_with(EventCode::CANCEL, (), on_search_cancel))?;
        gl(v.handle())?
    };
    drop(p);

    {
        let mut ta = gl(field.get_mut(lv))?;
        ta.set_one_line(true);
        ta.view().set_max_length(96);
        ta.view().set_placeholder_text(Some(&cstr(i18n::search_hint())));
        theme::style_input(&mut ta);
        ta.set_height(28);
        ta.set_width(pct(100));
    }
    scroll_on_focus(lv, field.upcast());
    if let Ok(o) = page.get(lv) {
        // SAFETY : page vivante, sous le token.
        unsafe {
            let globe = Sprite::new(o.as_ptr(), Icon::Globe, 4);
            sys::lv_obj_set_style_margin_top(globe.ptr(), 16, 0);
        }
    }
    if let Ok(mut p) = page.get_mut(lv) {
        p.set_flex_align(FlexAlign::START, FlexAlign::CENTER, FlexAlign::CENTER);
    }
    Ok(SearchUi { field })
}

fn build_catalog(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<CatUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    drop(p);

    let mut rows = Vec::with_capacity(CAT_ROWS + CAT_NAV);
    // La langue d'abord : en haut de l'écran, sans descendre toute la liste.
    // Le dernier argument de `on_cat` désigne l'action, pas la position.
    let lang = make_row(lv, page, "", None, (CAT_ROWS + 2) as u32, on_cat, false)?;
    set_static(lv, lang.name, || i18n::lang_btn());
    rows.push(lang);
    for i in 0..CAT_ROWS {
        rows.push(make_row(lv, page, "", Some(""), i as u32, on_cat, false)?);
    }
    let prev = make_row(lv, page, "", None, CAT_ROWS as u32, on_cat, false)?;
    let next = make_row(lv, page, "", None, (CAT_ROWS + 1) as u32, on_cat, false)?;
    set_static(lv, prev.name, || i18n::prev_btn().to_string());
    set_static(lv, next.name, || i18n::next_btn().to_string());
    rows.push(prev);
    rows.push(next);
    row_icon(lv, &rows[CAT_LANG], Icon::Globe);
    for r in &rows[CAT_FIRST..CAT_PREV] {
        row_icon(lv, r, Icon::Book);
    }
    Ok(CatUi { rows })
}

fn build_downloads(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<DlUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    let log = make_label(&mut p, true)?;
    drop(p);

    let mut rows = Vec::with_capacity(DL_SLOTS);
    for i in 0..DL_SLOTS {
        // Une ligne par slot : nom à gauche, état à droite ; Entrée met en
        // pause/reprend (§13.1). Pas de barre : aucun composant standard.
        rows.push(make_row(lv, page, "", Some(""), i as u32, on_pause, false)?);
    }
    for (i, r) in rows.iter().enumerate() {
        if let Ok(o) = r.btn.get(lv) {
            dlshow::watch_keys(o.as_ptr(), i as u32);
        }
    }
    if let Ok(mut l) = log.get_mut(lv) {
        l.set_width(pct(100));
    }
    set_font(lv, log, font::row());
    set_hidden(lv, log, true);
    Ok(DlUi { rows, log })
}

fn build_server(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<ServerUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    let state = make_label(&mut p, true)?;
    let url = make_label(&mut p, true)?;
    drop(p);

    // État, IP:port, puis la ligne qui bascule le serveur (§13.1).
    let toggle = make_row(lv, page, "", Some(""), 0, on_server_toggle, false)?;
    for h in [state, url] {
        if let Ok(mut l) = h.get_mut(lv) {
            l.set_width(pct(100));
        }
        set_font(lv, h, font::row());
    }
    text_color(lv, url, theme::DIM);
    row_icon(lv, &toggle, Icon::Server);
    Ok(ServerUi { state, url, rows: vec![toggle] })
}

fn build_system(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<SysUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    let info = make_label(&mut p, true)?;
    // Le journal est juste sous le statut : un message doit se voir sans
    // défiler ; « Éteindre » reste la dernière ligne de l'écran.
    let log = make_label(&mut p, true)?;
    drop(p);

    let mut rows = Vec::with_capacity(SYS_OFF + 1);
    rows.push(make_row(lv, page, "", None, 0, on_lang, false)?);
    rows.push(make_row(lv, page, "", None, 0, on_wifi_scan, false)?);
    for i in 0..WIFI_ROWS {
        rows.push(make_row(lv, page, "", None, i as u32, on_wifi, false)?);
    }
    rows.push(make_row(lv, page, "", None, 0, on_hotspot, false)?);
    rows.push(make_row(lv, page, "", None, 0, on_poweroff, false)?);

    for h in [info, log] {
        if let Ok(mut l) = h.get_mut(lv) {
            l.set_width(pct(100));
        }
        set_font(lv, h, font::row());
    }
    text_color(lv, info, theme::TEXT);
    set_hidden(lv, log, true);
    set_static(lv, rows[SYS_LANG].name, || i18n::lang_btn());
    set_static(lv, rows[SYS_SCAN].name, || i18n::scan_btn().to_string());
    set_static(lv, rows[SYS_HOTSPOT].name, || i18n::hotspot_btn().to_string());
    // « Éteindre » : dernière ligne, jamais sur l'Accueil (§13.1).
    set_static(lv, rows[SYS_OFF].name, || i18n::poweroff_btn().to_string());
    for (i, r) in rows.iter().enumerate() {
        let icon = match i {
            SYS_LANG => Icon::Globe,
            SYS_SCAN => Icon::Refresh,
            SYS_HOTSPOT => Icon::Hotspot,
            SYS_OFF => Icon::Power,
            _ => Icon::Wifi,
        };
        row_icon(lv, r, icon);
    }
    Ok(SysUi { info, log, rows })
}

// --- Surcouches ------------------------------------------------------------

/// Étiquette de surcouche : pleine largeur, centrée, couleur `c`.
fn panel_label(lv: &mut Lvgl, h: Handle<Label>, c: u32, f: Option<&'static lvgl_rust::Font>) {
    if let Ok(mut l) = h.get_mut(lv) {
        l.set_width(pct(100));
        l.set_style_text_align(TextAlign::CENTER, Part::MAIN);
    }
    text_color(lv, h, c);
    set_font(lv, h, f);
}

/// Panneau « Éteindre la carte ? » : deux boutons, aucun accès direct à
/// `Cmd::PowerOff` depuis l'écran (§13.1).
fn build_confirm(lv: &mut Lvgl, root: Handle<Obj>) -> Result<ConfirmUi> {
    let mut p = gl(root.get_mut(lv))?;
    let title = make_label(&mut p, false)?;
    let body = make_label(&mut p, true)?;
    drop(p);

    let yes = make_prow(lv, &root, on_confirm_yes, on_confirm_cancel)?;
    let no = make_prow(lv, &root, on_confirm_cancel, on_confirm_cancel)?;

    set_static(lv, title, || i18n::confirm_title().to_string());
    set_static(lv, body, || i18n::confirm_body().to_string());
    set_static(lv, yes.name, || i18n::confirm_yes().to_string());
    set_static(lv, no.name, || i18n::confirm_no().to_string());
    panel_label(lv, title, theme::PRIMARY, font::ui());
    panel_label(lv, body, theme::DIM, font::row());
    Ok(ConfirmUi { root, rows: vec![yes, no] })
}


/// Panneau de saisie du mot de passe root (§10.5) : champ en mode mot de
/// passe + les deux boutons. Échap annule depuis les trois objets. Le
/// titre porte le message d'erreur le cas échéant (voir [`set_pw_title`]).
fn build_password(lv: &mut Lvgl, root: Handle<Obj>) -> Result<PwUi> {
    let mut p = gl(root.get_mut(lv))?;
    let title = make_label(&mut p, false)?;
    // Quatre handlers sur le champ : ENTER valide, focus/blur basculent
    // les alias du clavier (§10.4), Échap annule.
    let field = {
        let v = gl(TextArea::create(&mut p))?;
        gl(v.on_with(EventCode::READY, (), on_pw_submit))?;
        gl(v.on_with(EventCode::FOCUSED, (), on_text_focus))?;
        gl(v.on_with(EventCode::DEFOCUSED, (), on_text_blur))?;
        gl(v.on_with(EventCode::CANCEL, (), on_pw_cancel))?;
        gl(v.handle())?
    };
    drop(p);

    let ok = make_prow(lv, &root, on_pw_submit, on_pw_cancel)?;
    let cancel = make_prow(lv, &root, on_pw_cancel, on_pw_cancel)?;

    {
        let mut ta = gl(field.get_mut(lv))?;
        ta.set_one_line(true);
        ta.view().set_max_length(64);
        ta.view().set_password_mode(true);
        ta.view().set_placeholder_text(Some(&cstr(i18n::pw_hint())));
        theme::style_input(&mut ta);
        ta.set_height(28);
        ta.set_width(pct(100));
    }
    // Le titre n'est pas statique : [`set_pw_title`] l'écrit à chaque
    // ouverture (et porte l'erreur le cas échéant).
    text_color(lv, title, theme::PRIMARY);
    set_static(lv, ok.name, || i18n::pw_ok().to_string());
    set_static(lv, cancel.name, || i18n::confirm_no().to_string());
    scroll_on_focus(lv, field.upcast());
    Ok(PwUi { root, field, title, rows: vec![ok, cancel] })
}

// ---------------------------------------------------------------------------
// Navigation (§13.1 règle 6 : Échap = écran précédent, Accueil = quitte)
// ---------------------------------------------------------------------------

/// Une surcouche est-elle visible ?
fn overlay_open() -> bool {
    CONFIRM_OPEN.load(Ordering::Relaxed)
        || HELP_OPEN.load(Ordering::Relaxed)
        || PW_OPEN.load(Ordering::Relaxed)
}

/// Ouvre l'écran `s` : l'empile sur la pile de navigation (l'Accueil reste
/// toujours en dessous), masque les autres pages, met le titre à jour et
/// refait le groupe de focus.
fn goto(lv: &mut Lvgl, s: Screen) {
    let Some(ui) = UI.get() else { return };
    if ui.current_screen() == s {
        return;
    }
    if let Ok(mut st) = ui.stack.lock() {
        st.push(s);
    }
    show_screen(lv, ui, s);
}

/// Échange les pages visibles puis reconstruit tout ce qui dépend de
/// l'écran courant (titre, groupe de focus).
fn show_screen(lv: &mut Lvgl, ui: &Ui, s: Screen) {
    for (i, p) in ui.pages.iter().enumerate() {
        set_hidden(lv, *p, i != s.idx());
    }
    // On quitte un champ de saisie : les alias du clavier reprennent (§10.4).
    keyboard::set_text_mode(false);
    update_title(lv, ui);
    rebuild_group(lv, ui);
}

/// Échap (posté depuis les lignes, §13.1 règle 6) : écran précédent ;
/// sur l'Accueil, quitte l'application.
fn nav_back(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    // Une surcouche ouverte : son propre Échap la referme déjà (chaque
    // ligne de surcouche a son handler CANCEL) — la pile ne bouge pas.
    if overlay_open() {
        return;
    }
    let prev = {
        let Ok(mut st) = ui.stack.lock() else { return };
        if st.len() <= 1 {
            None
        } else {
            st.pop();
            st.last().copied()
        }
    };
    match prev {
        Some(s) => show_screen(lv, ui, s),
        None => quit(),
    }
}

/// Quitte l'application (Accueil + Échap, ou SIGTERM) : le serveur est arrêté
/// proprement, puis le processus se termine — un délai laisse le temps au
/// backend de traiter [`Cmd::StopServer`].
pub fn quit() {
    if QUITING.swap(true, Ordering::Relaxed) {
        return;
    }
    crate::zlog!("[zk] quit");
    stage::sound(None, 0.0, false);
    state::push_cmd(Cmd::StopServer);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(600));
        if LINKED.load(Ordering::Relaxed) {
            // Gh0st OS: a closed app leaves nothing running; Fn+K is what lets the downloads go on.
            crate::download::jobs::stop_own_workers();
        }
        std::process::exit(0);
    });
}

/// Test `ZK_TAB` / mode démo (§10.9) : affiche directement l'écran `idx`
/// avec la pile `[Accueil, écran]` (Échap fonctionne).
pub fn goto_screen_idx(lv: &mut Lvgl, idx: u32) {
    let Some(ui) = UI.get() else { return };
    let s = Screen::from_idx(idx as usize);
    if let Ok(mut st) = ui.stack.lock() {
        st.clear();
        st.push(Screen::Home);
        if s != Screen::Home {
            st.push(s);
        }
    }
    show_screen(lv, ui, s);
}

// ---------------------------------------------------------------------------
// Barre de titre (§13.1 règle 1 : info à droite, couleur selon l'état)
// ---------------------------------------------------------------------------

fn update_title(lv: &mut Lvgl, ui: &Ui) {
    let s = ui.current_screen();
    label_text(lv, ui.title_name, i18n::screen_title(s.idx()));
    // SAFETY : canevas de la barre de titre, vivant, sous le token.
    unsafe { ui.title_icon.set(screen_icon(s)) };
    // Sur la grille, les quatre directions servent.
    if let Some((k, _)) = ui.pills.first() {
        let key = if s == Screen::Home { "Z/C F/X" } else { i18n::pill_key(0) };
        label_text(lv, *k, key);
    }

    let ip = IP.lock().map(|g| g.clone()).unwrap_or_default();
    let ip_disp = if ip.is_empty() { "—" } else { ip.as_str() };
    let mem = MEM_KB.load(Ordering::Relaxed) / 1024;
    let (info, color) = match s {
        Screen::Home => (i18n::status(ip_disp, mem), theme::PRIMARY),
        Screen::Library => {
            let n = LIBRARY.lock().map(|g| g.len()).unwrap_or(0);
            (i18n::count_files(n), theme::PRIMARY)
        }
        Screen::Search => {
            let q = LAST_QUERY.lock().map(|g| g.0.clone()).unwrap_or_default();
            (if q.is_empty() { "—".to_string() } else { q }, theme::PRIMARY)
        }
        Screen::Catalog => {
            let n = CATALOG.lock().map(|c| c.len()).unwrap_or(0);
            let page = PAGE.load(Ordering::Relaxed) as usize + 1;
            (i18n::page_info(page, n), theme::PRIMARY)
        }
        Screen::Downloads => {
            let n = ui
                .slots
                .lock()
                .map(|s| s.iter().filter(|d| !(d.finished || d.error || d.paused)).count())
                .unwrap_or(0);
            (i18n::dl_active(n), theme::PRIMARY)
        }
        Screen::Server => {
            let on = SERVER_RUNNING.load(Ordering::Relaxed);
            (i18n::server(on).to_string(), if on { theme::OK } else { theme::DIM })
        }
        Screen::System => (ip_disp.to_string(), theme::PRIMARY),
    };
    label_text(lv, ui.title_info, &info);
    text_color(lv, ui.title_info, color);
}

// ---------------------------------------------------------------------------
// Groupe de focus (§13.1 règle 7 : le groupe = l'écran courant seul)
// ---------------------------------------------------------------------------

/// Reconstruit le groupe : il ne contient que les objets interactifs
/// **visibles** de l'écran courant — ou de la surcouche ouverte. Les lignes
/// masquées ne sont pas ajoutées (et LVGL ignore de toute façon les objets
/// cachés lors des déplacements de focus) : c'est ce qui empêche la
/// navigation d'atteindre « Éteindre » depuis un autre écran (§5).
fn rebuild_group(lv: &mut Lvgl, ui: &Ui) {
    let Some(g) = GROUP.get() else { return };
    // L'objet focalisé avant la reconstruction : on reste dessus s'il fait
    // toujours partie du groupe.
    let before = g.focused(lv).ok().flatten().map(|o| o.as_ptr());

    // Les seuls candidats : ceux de l'écran courant ou de la surcouche.
    let overlay = ui.overlay_rows().is_some();
    let mut objs: Vec<Handle<Obj>> = Vec::new();
    if PW_OPEN.load(Ordering::Relaxed) {
        // Le champ de saisie est le premier objet : on tape d'abord.
        objs.push(ui.pw.field.upcast());
        for r in &ui.pw.rows {
            if row_visible(lv, r) {
                objs.push(r.btn);
            }
        }
    } else if HELP_OPEN.load(Ordering::Relaxed) {
        // La démo : son canevas est ajouté plus bas.
    } else if CONFIRM_OPEN.load(Ordering::Relaxed) {
        for r in &ui.confirm.rows {
            if row_visible(lv, r) {
                objs.push(r.btn);
            }
        }
    } else {
        let s = ui.current_screen();
        if s == Screen::Search {
            // Écran de saisie : le champ est le seul objet focalisable.
            objs.push(ui.search.field.upcast());
        }
        for r in ui.rows_of(s) {
            if row_visible(lv, r) {
                objs.push(r.btn);
            }
        }
    }

    keyboard::GRID_MODE.store(
        !overlay && ui.current_screen() == Screen::Home,
        Ordering::Relaxed,
    );
    ignore_held_key();
    let _ = g.remove_all(lv);
    let mut ptrs: Vec<*mut sys::lv_obj_t> = Vec::with_capacity(objs.len());
    for h in &objs {
        if g.add_obj(lv, *h).is_ok() {
            if let Ok(o) = h.get(lv) {
                ptrs.push(o.as_ptr());
            }
        }
    }

    if HELP_OPEN.load(Ordering::Relaxed) && !PW_OPEN.load(Ordering::Relaxed) {
        intro::focus(lv);
    }

    // Le focus revient sur l'objet précédent s'il est encore là, sinon sur
    // la ligne mémorisée de l'écran (début de surcouche sinon) — LVGL ne
    // focalise automatiquement que le premier objet ajouté.
    let want = if overlay { 0 } else { ui.selection(ui.current_screen()) };
    // Pendant le chargement, seule la ligne de langue existe et prend le
    // focus : dès que les résultats arrivent, il passe au premier, sans quoi
    // Entrée changerait la langue au lieu de télécharger.
    let first = (!overlay
        && ui.current_screen() == Screen::Catalog
        && CAT_WANT_FIRST.load(Ordering::Relaxed))
    .then(|| ui.cat.rows[CAT_FIRST].btn.get(lv).ok().map(|o| o.as_ptr()))
    .flatten()
    .filter(|p| ptrs.contains(p));
    if first.is_some() {
        CAT_WANT_FIRST.store(false, Ordering::Relaxed);
    }
    let target = first.or(before.filter(|p| ptrs.contains(p))).or_else(|| {
        objs.get(want)
            .and_then(|h| h.get(lv).ok())
            .map(|o| o.as_ptr())
            .filter(|p| ptrs.contains(p))
    });
    if let Some(p) = target {
        // SAFETY : objet vivant, ajouté au groupe juste au-dessus.
        unsafe { sys::lv_group_focus_obj(p) };
    }

    sync_markers(lv, ui);
    let n = g.obj_count(lv).unwrap_or(0);
    crate::zlog!(
        "[zk] groupe: écran={:?} surcouche={overlay} objets={n} sélection={}",
        ui.current_screen(),
        ui.selection(ui.current_screen())
    );
}

/// Fait ignorer le relâchement d'une touche encore enfoncée quand le groupe
/// de focus change. Sans cela, Entrée dans un champ de texte (validé à
/// l'**appui**) change d'écran, puis son relâchement « clique » la ligne qui
/// vient de recevoir le focus — un téléchargement partait tout seul.
fn ignore_held_key() {
    // SAFETY : parcours des périphériques d'entrée vivants, sous le token.
    unsafe {
        let mut indev = sys::lv_indev_get_next(std::ptr::null_mut());
        while !indev.is_null() {
            // Seulement si une touche est enfoncée : sinon le drapeau
            // pourrait avaler l'appui suivant.
            if sys::lv_indev_get_state(indev) == sys::lv_indev_state_t_LV_INDEV_STATE_PRESSED {
                sys::lv_indev_wait_release(indev);
            }
            indev = sys::lv_indev_get_next(indev);
        }
    }
}

/// Le marqueur ▶ suit l'objet focalisé (règle 3) et la sélection est
/// mémorisée pour restaurer le focus au prochain passage sur l'écran.
fn sync_markers(lv: &mut Lvgl, ui: &Ui) {    let Some(g) = GROUP.get() else { return };
    let fp = g.focused(lv).ok().flatten().map(|o| o.as_ptr() as usize);
    let Some(fp) = fp else { return };
    if LAST_FOCUS.lock().map(|v| *v == fp).unwrap_or(false) {
        return;
    }
    let overlay = ui.overlay_rows().is_some();
    let rows: &[Row] = match ui.overlay_rows() {
        Some(r) => r,
        None => ui.rows_of(ui.current_screen()),
    };
    let mut hit: Option<usize> = None;
    for (i, r) in rows.iter().enumerate() {
        if r.btn.get(lv).map(|o| o.as_ptr() as usize == fp).unwrap_or(false) {
            hit = Some(i);
            break;
        }
    }
    // Focus sur un objet sans marqueur (champ de saisie) : rien à déplacer.
    let Some(i) = hit else { return };
    for (k, r) in rows.iter().enumerate() {
        if let Some(m) = r.marker {
            label_text(lv, m, if k == i { "▶" } else { "" });
        }
    }
    if !overlay {
        if let Ok(mut sel) = ui.selections.lock() {
            sel[ui.current_screen().idx()] = i;
        }
    }
    if let Ok(mut v) = LAST_FOCUS.lock() {
        *v = fp;
    }
}

/// Code numérique de la surcouche ouverte (0 = aucune).
fn overlay_code() -> u8 {
    if PW_OPEN.load(Ordering::Relaxed) {
        3
    } else if HELP_OPEN.load(Ordering::Relaxed) {
        2
    } else if CONFIRM_OPEN.load(Ordering::Relaxed) {
        1
    } else {
        0
    }
}

/// Empreinte de la structure du groupe : écran courant, surcouche et
/// visibilité de **toutes** les lignes. [`refresh`] ne refait le groupe
/// que si elle change — sinon le focus sauterait à chaque message.
fn group_signature(lv: &Lvgl, ui: &Ui) -> u64 {
    let mut h = ui.current_screen().idx() as u64 + 1;
    h = h.wrapping_mul(31).wrapping_add(overlay_code() as u64);
    for s in [
        Screen::Home,
        Screen::Library,
        Screen::Search,
        Screen::Catalog,
        Screen::Downloads,
        Screen::Server,
        Screen::System,
    ] {
        for r in ui.rows_of(s) {
            h = h.wrapping_mul(31).wrapping_add(row_visible(lv, r) as u64);
        }
    }
    h
}

// ---------------------------------------------------------------------------
// Rafraîchissement
// ---------------------------------------------------------------------------

/// Tire les messages du backend puis, s'il y en avait, repeint l'interface
/// et refait le groupe (la visibilité des lignes a pu changer) ; le
/// marqueur ▶ suit le focus à chaque frame.
pub fn refresh(lv: &mut Lvgl) {
    // Touche H (§10.4) : la thread evdev ne touche jamais LVGL, elle pose
    // seulement un drapeau — c'est ici, sous le token, qu'on agit.
    if keyboard::HELP.swap(false, Ordering::Relaxed) {
        toggle_help(lv, ());
    }
    let behind = BEHIND.load(Ordering::Relaxed);
    if !behind && intro::tick(lv) {
        toggle_help(lv, ());
    }
    let Some(ui) = UI.get() else { return };

    sync_markers(lv, ui);

    // La page des téléchargements est une démo, que toute surcouche masque ;
    // ailleurs (hors aide), silence.
    if behind {
        dlshow::hide();
        stage::sound(None, 0.0, false);
    } else if !HELP_OPEN.load(Ordering::Relaxed) {
        if ui.current_screen() == Screen::Downloads && overlay_code() == 0 {
            dlshow::tick(|| dl_view(ui));
        } else {
            dlshow::hide();
            stage::sound(None, 0.0, false);
        }
    } else {
        dlshow::hide();
    }

    let msgs = state::drain_msgs();
    if msgs.is_empty() {
        return;
    }
    for msg in msgs {
        match msg {
            state::UiMsg::Downloads(list) => {
                if let Ok(mut slots) = ui.slots.lock() {
                    *slots = list;
                }
            }
            state::UiMsg::Log(s) => {
                if let Ok(mut l) = ui.log.lock() {
                    *l = s;
                }
            }
            state::UiMsg::NeedPassword(err) => open_password(lv, &err),
            _ => {}
        }
    }
    render(lv, ui);
    // Les masques de lignes ont pu bouger : le groupe ne se refait que si
    // la structure a changé (sinon le focus sauterait à chaque message).
    let sig = group_signature(lv, ui);
    if LAST_STRUCT.swap(sig, Ordering::Relaxed) != sig {
        rebuild_group(lv, ui);
    }
}

// ---------------------------------------------------------------------------
// Rendu : seules les données bougent, les widgets sont créés une fois
// ---------------------------------------------------------------------------

fn render(lv: &mut Lvgl, ui: &Ui) {
    // Changement de langue éventuel (titres, placeholder, textes fixes).
    sync_language(lv, ui);
    update_title(lv, ui);

    let lib = LIBRARY.lock().map(|g| g.clone()).unwrap_or_default();
    let ip = IP.lock().map(|g| g.clone()).unwrap_or_default();
    let mem = MEM_KB.load(Ordering::Relaxed) / 1024;
    let running = SERVER_RUNNING.load(Ordering::Relaxed);
    let cat = CATALOG.lock().map(|g| g.clone()).unwrap_or_default();
    let wifi = WIFI_NETS.lock().map(|g| g.clone()).unwrap_or_default();
    let slots = ui.slots.lock().map(|g| g.clone()).unwrap_or_default();
    let log = ui.log.lock().map(|g| g.clone()).unwrap_or_default();
    let ip_disp = if ip.is_empty() { "—" } else { ip.as_str() };
    let page = PAGE.load(Ordering::Relaxed) as usize;

    // --- Accueil : sous chaque tuile, l'essentiel de son écran -------------
    let pending = slots.iter().filter(|d| !d.finished).count();
    let tiles = [
        (0, i18n::count_files(lib.len()), theme::PRIMARY),
        (2, i18n::home_pending(pending), theme::WARN),
        (3, i18n::onoff(running).to_string(), if running { theme::OK } else { theme::DIM }),
        (4, i18n::memory(mem), theme::DIM),
    ];
    for (i, text, c) in tiles {
        if let Some(v) = ui.home.rows[i].value {
            label_text(lv, v, &text);
            text_color(lv, v, c);
        }
    }

    // --- Bibliothèque : nom + taille, ✓ si servi par le serveur -----------
    set_hidden(lv, ui.lib.empty, !lib.is_empty());
    for i in 0..LIB_ROWS {
        let r = &ui.lib.rows[i];
        match lib.get(i) {
            Some(e) => {
                set_hidden(lv, r.btn, false);
                label_text(lv, r.name, &e.name);
                if let Some(v) = r.value {
                    label_text(lv, v, &human_size(e.size));
                }
                if let Some(c) = r.check {
                    label_text(lv, c, if e.selected { "✓" } else { "" });
                }
            }
            None => set_hidden(lv, r.btn, true),
        }
    }
    // La ligne « Rafraîchir » (index LIB_ROWS) reste toujours visible.

    // --- Catalogue : titre + taille, pagination, langue -------------------
    for i in 0..CAT_ROWS {
        let r = &ui.cat.rows[CAT_FIRST + i];
        match cat.get(i) {
            Some(item) => {
                set_hidden(lv, r.btn, false);
                label_text(lv, r.name, &item.title);
                if let Some(v) = r.value {
                    label_text(lv, v, &item.size.map(human_size).unwrap_or_default());
                }
            }
            None => set_hidden(lv, r.btn, true),
        }
    }
    // « Précédent » masqué sur la première page, « Suivant » sur la
    // dernière (page complète) : une ligne masquée est ignorée (règle 7).
    set_hidden(lv, ui.cat.rows[CAT_PREV].btn, page == 0);
    set_hidden(lv, ui.cat.rows[CAT_NEXT].btn, cat.len() < CAT_ROWS);

    // --- Téléchargements : ligne 0 toujours visible -------------------------
    for i in 0..DL_SLOTS {
        let r = &ui.dl.rows[i];
        match slots.get(i) {
            None if i == 0 => {
                // Garde le groupe navigable sur un écran vide (§13.1).
                set_hidden(lv, r.btn, false);
                label_text(lv, r.name, i18n::dl_empty());
                if let Some(v) = r.value {
                    label_text(lv, v, "");
                }
            }
            None => set_hidden(lv, r.btn, true),
            Some(d) => {
                set_hidden(lv, r.btn, false);
                label_text(lv, r.name, &d.name);
                let (status, color) = dl_status(d);
                if let Some(v) = r.value {
                    label_text(lv, v, &status);
                    text_color(lv, v, color);
                }
            }
        }
    }
    label_text(lv, ui.dl.log, &log);
    set_hidden(lv, ui.dl.log, log.is_empty());

    // --- Serveur : état, URL, ligne de bascule ---------------------------
    label_text(lv, ui.server.state, i18n::server(running));
    text_color(lv, ui.server.state, if running { theme::OK } else { theme::DIM });
    set_hidden(lv, ui.server.url, !running);
    if running {
        label_text(
            lv,
            ui.server.url,
            &i18n::server_url(&ip, PORT.load(Ordering::Relaxed)),
        );
    }
    let r = &ui.server.rows[0];
    label_text(lv, r.name, i18n::server_toggle(running));
    if let Some(v) = r.value {
        label_text(lv, v, i18n::onoff(running));
        text_color(lv, v, if running { theme::OK } else { theme::DIM });
    }

    // --- Système : Wi-Fi, point d'accès, « Éteindre » en dernier ---------
    label_text(lv, ui.sys.info, &i18n::sys_info(mem, ip_disp));
    for i in 0..WIFI_ROWS {
        let r = &ui.sys.rows[SYS_WIFI_FROM + i];
        match wifi.get(i) {
            Some((ssid, signal)) => {
                set_hidden(lv, r.btn, false);
                label_text(lv, r.name, &i18n::wifi_row(ssid, *signal));
            }
            None => set_hidden(lv, r.btn, true),
        }
    }
    label_text(lv, ui.sys.log, &log);
    set_hidden(lv, ui.sys.log, log.is_empty());
}

// ---------------------------------------------------------------------------
// Diagnostics (§10.9, `ZK_DEBUG`)
// ---------------------------------------------------------------------------

/// Pile d'écrans, contenu du groupe de focus et chemin de l'objet
/// focalisé — prouve que le groupe ne contient que l'écran courant.
pub fn diag_nav(lv: &Lvgl) {
    let pile: Vec<usize> = UI.get()
        .and_then(|u| u.stack.lock().ok())
        .map(|s| s.iter().map(|x| x.idx()).collect())
        .unwrap_or_default();
    let n = GROUP.get().and_then(|g| g.obj_count(lv).ok()).unwrap_or(0);
    let f = GROUP.get().and_then(|g| g.focused(lv).ok().flatten());
    let (adr, chemin) = match f {
        Some(o) => {
            let adr0 = format!("{:?}", o.as_ptr());
            let mut p = o.as_ptr();
            let mut v = Vec::new();
            // SAFETY : getters lecture-seule sur des objets vivants.
            unsafe {
                for _ in 0..8 {
                    if p.is_null() {
                        break;
                    }
                    v.push(sys::lv_obj_get_index(p));
                    p = sys::lv_obj_get_parent(p);
                }
            }
            (adr0, v)
        }
        None => ("aucun".into(), Vec::new()),
    };
    // SAFETY : getters lecture-seule sur des objets vivants.
    let (sx, sy) = unsafe {
        let scr = sys::lv_screen_active();
        (sys::lv_obj_get_scroll_x(scr), sys::lv_obj_get_scroll_y(scr))
    };
    crate::zlog!(
        "[zk] nav pile={pile:?} groupe={n} focus={adr} chemin={chemin:?} screen=({sx},{sy})"
    );
}

/// Position réelle des lignes de l'écran Système **après** le calcul de
/// layout, pour vérifier qu'aucune n'est rognée par le bandeau.
pub fn diag_system(lv: &Lvgl) {
    let Some(ui) = UI.get() else { return };
    for (i, r) in ui.sys.rows.iter().enumerate() {
        let Ok(o) = r.btn.get(lv) else { continue };
        // SAFETY : getters lecture-seule sur un objet vivant.
        unsafe {
            let p = o.as_ptr();
            crate::zlog!(
                "[zk] sys[{i}] cachée={} y={} h={} enfants={}",
                o.is_hidden(),
                sys::lv_obj_get_y(p),
                sys::lv_obj_get_height(p),
                sys::lv_obj_get_child_count(p)
            );
        }
    }
}


