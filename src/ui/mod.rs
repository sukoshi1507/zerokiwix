//! Interface LVGL : quatre onglets, navigation 100 % clavier.
//!
//! Deux points d'entrée, appelés par `main` sous le token LVGL :
//!
//! * [`init_group`] — crée le groupe de focus et le déclare *défaut*
//!   **avant** toute création de widget (sinon aucun n'y est ajouté) ;
//! * [`build`] — construit l'arbre une seule fois : les widgets sont fixes,
//!   seuls les textes, les cases et les barres sont mis à jour en place ;
//! * [`refresh`] — le **seul** endroit qui mute les widgets, appelé à chaque
//!   tour de boucle dès qu'un message du backend est arrivé.
//!
//! Handlers : closures de taille nulle (`fn`) poussant un [`Cmd`] dans la
//! file de [`state`] — aucun appel LVGL exclusif depuis un callback ; les
//! rares opérations exclusives passent par [`Lvgl::post`].

use std::ffi::CString;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

use anyhow::{Result, anyhow};
use lvgl_rust::enums::{EventCode, FlexAlign, FlexFlow, LabelLongMode, Part, TextAlign};
use lvgl_rust::widgets::{Bar, Button, Checkbox, Label, TabView, TextArea};
use lvgl_rust::{Event, Group, Handle, Lvgl, Obj, Widget, WidgetExt, sys};

use crate::hal::keyboard;
use crate::i18n;
use crate::library::human_size;
use crate::state::{
    self, Cmd, CATALOG, IP, LANG, LIBRARY, MEM_KB, PAGE, SERVER_RUNNING, WIFI_NETS,
};
use crate::sudo;

mod font;
mod theme;

/// Lignes fixes de chaque liste (les non utilisées sont masquées : le focus
/// ignore les objets cachés).
const LIB_ROWS: usize = 8;
const CAT_ROWS: usize = 10;
const DL_SLOTS: usize = 4;
const WIFI_ROWS: usize = 4;

// ---------------------------------------------------------------------------
// Petit ergonomie d'accès à LVGL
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
        o.set_hidden(hidden);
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
        l.set_style_text_color(lvgl_rust::color::hex(c), Part::MAIN);
    }
    if let Ok(mut v) = LAST_COLORS.lock() {
        v.retain(|(x, _)| *x != h);
        v.push((h, c));
    }
}

fn set_checked(lv: &mut Lvgl, h: Handle<Checkbox>, en: bool) {
    let Ok(cur) = h.get(lv).map(|c| c.is_checked()) else { return };
    if cur == en {
        return;
    }
    if let Ok(mut o) = h.get_mut(lv) {
        o.set_checked(en);
    }
}

fn check_text(lv: &mut Lvgl, h: Handle<Checkbox>, s: &str) {
    let Ok(c) = h.get(lv) else { return };
    let mut buf = [0u8; 512];
    if let Ok(Some(cur)) = c.get_text_into(&mut buf) {
        if cur.to_bytes() == s.as_bytes() {
            return;
        }
    }
    let cs = cstr(s);
    // `lv_checkbox_set_text` (copiant) n'est pas exposé en méthode sûre.
    unsafe { sys::lv_checkbox_set_text(c.as_ptr(), cs.as_ptr()) };
}

fn bar_value(lv: &mut Lvgl, h: Handle<Bar>, v: i32) {
    if let Ok(b) = h.get(lv) {
        if b.get_value() != v {
            b.set_value(v, false);
        }
    }
}

/// Ajoute l'étiquette d'un bouton (flex colonne + troncature) et renvoie sa
/// [`Handle`] si le texte doit être mis à jour plus tard.
fn button_label(lv: &mut Lvgl, btn: Handle<Button>, text: &str) -> Result<Handle<Label>> {
    let mut bm = gl(btn.get_mut(lv))?;
    theme::button(&mut bm);
    bm.set_flex_flow(FlexFlow::COLUMN);
    bm.set_flex_align(FlexAlign::START, FlexAlign::CENTER, FlexAlign::CENTER);
    bm.set_style_pad_hor(4, Part::MAIN);
    bm.set_width(lvgl_rust::functions::pct(100));
    let lh = {
        let l = gl(Label::create(&mut bm))?;
        l.set_long_mode(LabelLongMode::DOTS);
        gl(l.handle())?
    };
    drop(bm);
    // Largeur = largeur du bouton : un libellé plus long garderait sa
    // largeur « contenu », déborderait des deux côtés et resterait coupé
    // en son milieu (les points de conduite ne se déclenchent jamais).
    // La largeur fixe déclenche la tronquature en **fin** de texte.
    if let Ok(mut l) = lh.get_mut(lv) {
        l.set_width(lvgl_rust::functions::pct(100));
        // Le centrage venait du flex (label de largeur contenu, centré par
        // le conteneur) ; avec la largeur fixe, on centre le texte lui-même.
        l.set_style_text_align(TextAlign::CENTER, Part::MAIN);
    }
    label_text(lv, lh, text);
    Ok(lh)
}

/// Idem [`button_label`], mais en enregistrant l'étiquette au registre des
/// textes **statiques** : elle sera réécrite au changement de langue.
fn button_label_static(
    lv: &mut Lvgl,
    btn: Handle<Button>,
    f: fn() -> String,
) -> Result<Handle<Label>> {
    let h = button_label(lv, btn, &f())?;
    set_static(lv, h, f);
    Ok(h)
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

/// Applique la langue courante à tout ce qui porte un texte fixe : titres
/// d'onglets, bandeau d'aide, placeholder et registre [`STATIC_LABELS`].
/// Sans effet si la langue n'a pas bougé.
fn sync_language(lv: &mut Lvgl, ui: &Ui) {
    let cur = LANG.load(Ordering::Relaxed);
    if LAST_LANG.swap(cur, Ordering::Relaxed) == cur {
        return;
    }
    for i in 0..i18n::TAB_COUNT {
        set_tab_title(lv, ui, i, i18n::tab(i));
    }
    label_text(lv, ui.help.bar, i18n::help_bar());
    if let Ok(ta) = ui.cat.search.get(lv) {
        ta.set_placeholder_text(Some(&cstr(i18n::search_hint())));
    }
    let list = STATIC_LABELS.lock().map(|v| v.clone()).unwrap_or_default();
    for (h, f) in list {
        label_text(lv, h, &f());
    }
}

/// Titre d'un onglet : LVGL crée l'étiquette lui-même, on passe par l'FFI
/// faute de handle sur elle.
fn set_tab_title(lv: &Lvgl, ui: &Ui, idx: usize, text: &str) {
    let Ok(tv) = ui.tabview.get(lv) else { return };
    let Some(btn) = tv.get_tab_button(idx as i32) else { return };
    // SAFETY : l'onglet existe (vu ci-dessus), son étiquette est son enfant 0.
    let lbl = unsafe { sys::lv_obj_get_child(btn.as_ptr(), 0) };
    if lbl.is_null() {
        return;
    }
    let c = cstr(text);
    // SAFETY : pointeur LVGL valide ; `lv_label_set_text` copie le texte.
    unsafe { sys::lv_label_set_text(lbl, c.as_ptr()) };
}

/// Un objet focalisable (bouton, case, champ) de la page `tab` :
///
/// * il déclenche le **défilement** de sa page jusqu'à lui au focus — les
///   listes sont plus hautes que l'écran, sans ça le focus sort de vue ;
/// * il annonce son onglet : l'onglet affiché suit toujours le focus, sinon
///   on pourrait atterrir dans une page que le TabView ne montre pas.
fn focusable(lv: &Lvgl, h: Handle<Obj>, tab: u32) {
    let Ok(o) = h.get(lv) else { return };
    unsafe {
        sys::lv_obj_set_scroll_on_focus(o.as_ptr(), true);
    }
    let _ = o.on_with(EventCode::FOCUSED, tab, on_tab_focus);
}

// ---------------------------------------------------------------------------
// Handlers (closures de taille nulle)
// ---------------------------------------------------------------------------

fn on_zim(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::ToggleZim(i));
}
fn on_cat_row(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::DownloadRow(i));
}
fn on_pause(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::TogglePause(i));
}
fn on_wifi(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::WifiConnect(i));
}
fn on_refresh(_: &Event<'_>, _: ()) {
    state::push_cmd(Cmd::RefreshLibrary);
}
fn on_server(_: &Event<'_>, _: ()) {
    if SERVER_RUNNING.load(Ordering::Relaxed) {
        state::push_cmd(Cmd::StopServer);
    } else {
        state::push_cmd(Cmd::StartServer);
    }
}
fn on_page_prev(_: &Event<'_>, _: ()) {
    state::push_cmd(Cmd::PagePrev);
}
fn on_page_next(_: &Event<'_>, _: ()) {
    state::push_cmd(Cmd::PageNext);
}
fn on_lang(_: &Event<'_>, _: ()) {
    state::push_cmd(Cmd::ToggleLang);
}
fn on_wifi_scan(_: &Event<'_>, _: ()) {
    state::push_cmd(Cmd::WifiScan);
}
fn on_poweroff(e: &Event<'_>, _: ()) {
    // Jamais de coupure directe : on ouvre d'abord la confirmation (étape 3).
    let _ = e.lv().post(show_confirm, ());
}
/// Point d'accès Wi-Fi (étape 4) : le backend calcule la bascule
/// (activation/désactivation du profil NM) et demande root si besoin.
fn on_hotspot(_: &Event<'_>, _: ()) {
    state::push_cmd(Cmd::Hotspot);
}

/// Entrée dans le champ de recherche (une ligne) ou clic sur « Rechercher ».
fn on_search(e: &Event<'_>, _: ()) {
    let Some(ui) = UI.get() else { return };
    let mut buf = [0u8; 256];
    let text = match ui.cat.search.get(e.lv()) {
        Ok(ta) => match ta.get_text_into(&mut buf) {
            Ok(Some(s)) => s.to_string_lossy().into_owned(),
            _ => String::new(),
        },
        Err(_) => return,
    };
    state::push_cmd(Cmd::Search(text));
}

/// Gauche/Droite sur un bouton d'onglet : change d'onglet (posté, car le
/// changement est exclusif).
fn on_tab_key(e: &Event<'_>, idx: u32) {
    let Some(k) = e.key() else { return };
    let n = i18n::TAB_COUNT as u32;
    let next = if k == sys::lv_key_t_LV_KEY_LEFT {
        (idx + n - 1) % n
    } else if k == sys::lv_key_t_LV_KEY_RIGHT {
        (idx + 1) % n
    } else {
        return;
    };
    let _ = e.lv().post(set_tab, next);
}

/// Force l'affichage d'un onglet (test `ZK_TAB`, §10.9).
pub fn goto_tab(lv: &mut Lvgl, idx: u32) {
    set_tab(lv, idx);
}

fn set_tab(lv: &mut Lvgl, idx: u32) {
    let Some(ui) = UI.get() else { return };
    // Inutile de re-scroller à chaque changement de focus dans le même onglet.
    let current = ui
        .tabview
        .get(lv)
        .map(|t| t.get_tab_active())
        .unwrap_or(0);
    if current == idx {
        return;
    }
    if let Ok(mut tv) = ui.tabview.get_mut(lv) {
        tv.set_active(idx, false);
    }
}

/// Le focus arrive sur un objet : on affiche l'onglet auquel il appartient.
///
/// Tant qu'une surcouche (confirmation, aide) est ouverte, le focus est
/// **capturé** : tout objet extérieur qui prend le focus renvoie aussitôt
/// le curseur dans la surcouche — sinon Tab la quitterait sans la fermer.
fn on_tab_focus(e: &Event<'_>, tab: u32) {
    if overlay_open() {
        let Some(ui) = UI.get() else { return };
        let inside = e.target_is(ui.confirm.yes.upcast())
            || e.target_is(ui.confirm.no.upcast())
            || e.target_is(ui.help.close.upcast());
        if inside {
            // La surcouche est ouverte : on laisse l'onglet tel quel.
            return;
        }
        let _ = e.lv().post(refocus_overlay, ());
        return;
    }
    let _ = e.lv().post(set_tab, tab);
}

// ---------------------------------------------------------------------------
// Surcouches : confirmation d'arrêt et aide (§10.2, étape 3)
// ---------------------------------------------------------------------------

/// Une surcouche est-elle visible ?
fn overlay_open() -> bool {
    CONFIRM_OPEN.load(Ordering::Relaxed)
        || HELP_OPEN.load(Ordering::Relaxed)
        || PW_OPEN.load(Ordering::Relaxed)
}

/// Renvoie le focus à l'objet mémorisé avant l'ouverture de la surcouche.
fn refocus_overlay(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    let prev = ui.pre_focus.lock().ok().and_then(|mut p| p.take());
    match prev {
        Some(h) if focus_obj(lv, h) => {}
        // Repli : on repart du premier objet de l'onglet Système.
        _ => {
            if let Ok(o) = ui.sys.off_btn.get(lv) {
                unsafe { sys::lv_group_focus_obj(o.as_ptr()) };
            }
        }
    }
}

/// Ouvre `root` et y déplace le focus sur `first`.
fn show_overlay(lv: &mut Lvgl, root: Handle<Obj>, first: Handle<Obj>) {
    let Some(ui) = UI.get() else { return };
    if let Ok(mut o) = root.get_mut(lv) {
        o.set_hidden(false);
    }
    // On mémorise où était le curseur pour pouvoir le remettre là.
    if let Ok(mut pf) = ui.pre_focus.lock() {
        *pf = focused_handle(lv);
    }
    focus_obj(lv, first);
}

/// Referme `root` après y avoir rendu le focus à son propriétaire.
fn hide_overlay(lv: &mut Lvgl, root: Handle<Obj>) {
    let Some(ui) = UI.get() else { return };
    let prev = ui.pre_focus.lock().ok().and_then(|mut p| p.take());
    let restored = prev.map(|h| focus_obj(lv, h)).unwrap_or(false);
    if !restored {
        if let Ok(o) = ui.sys.off_btn.get(lv) {
            unsafe { sys::lv_group_focus_obj(o.as_ptr()) };
        }
    }
    if let Ok(mut o) = root.get_mut(lv) {
        o.set_hidden(true);
    }
}

/// Focus LVGL sur `h` ; `false` si l'objet n'existe plus.
fn focus_obj(lv: &mut Lvgl, h: Handle<Obj>) -> bool {
    let Ok(o) = h.get(lv) else { return false };
    let p = o.as_ptr();
    // SAFETY : objet vivant (vérifié ci-dessus), groupe défaut conservateur.
    unsafe { sys::lv_group_focus_obj(p) };
    true
}

/// Objet actuellement focalisé, sous forme de handle.
fn focused_handle(lv: &Lvgl) -> Option<Handle<Obj>> {
    let g = GROUP.get()?;
    gl(g.focused(lv)).ok().flatten().and_then(|o| o.find_handle())
}

fn show_confirm(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    CONFIRM_OPEN.store(true, Ordering::Relaxed);
    show_overlay(lv, ui.confirm.root, ui.confirm.yes.upcast());
}

fn hide_confirm(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    CONFIRM_OPEN.store(false, Ordering::Relaxed);
    hide_overlay(lv, ui.confirm.root);
}

/// « Oui » : le backend répond par la demande de mot de passe root
/// ([`state::UiMsg::NeedPassword`], §10.5) sauf s'il a déjà les droits.
fn on_confirm_yes(_: &Event<'_>, _: ()) {
    state::push_cmd(Cmd::PowerOff);
}

/// Annulation, aussi bien par clic sur « Annuler » que par Échap.
fn on_confirm_cancel(e: &Event<'_>, _: ()) {
    let _ = e.lv().post(hide_confirm, ());
}

/// Mode démo (§10.9) : ouvre l'aide pour une capture `--png`.
pub fn demo_help(lv: &mut Lvgl, _: ()) {
    toggle_help(lv, ());
}

/// Mode démo (§10.9) : ouvre la confirmation d'arrêt pour une capture.
pub fn demo_confirm(lv: &mut Lvgl, _: ()) {
    show_confirm(lv, ());
}

fn toggle_help(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    if HELP_OPEN.load(Ordering::Relaxed) {
        hide_help(lv, ());
    } else {
        HELP_OPEN.store(true, Ordering::Relaxed);
        show_overlay(lv, ui.help.root, ui.help.close.upcast());
    }
}

fn hide_help(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    HELP_OPEN.store(false, Ordering::Relaxed);
    hide_overlay(lv, ui.help.root);
}

fn on_help_close(e: &Event<'_>, _: ()) {
    let _ = e.lv().post(hide_help, ());
}

// ---------------------------------------------------------------------------
// Surcouche mot de passe root (§10.5)
// ---------------------------------------------------------------------------

/// Ouvre la demande de mot de passe (appelé par [`refresh`] sous le
/// token, ou en mode démo). `err` est le message à afficher (vide =
/// aucune erreur) : il prend la place du titre, en rouge.
fn open_password(lv: &mut Lvgl, err: &str) {
    let Some(ui) = UI.get() else { return };
    if PW_OPEN.load(Ordering::Relaxed) {
        // Déjà ouverte (double réponse du backend) : on se contente de
        // mettre à jour le motif.
        set_pw_title(lv, ui, err);
        return;
    }
    // La confirmation reste en dessous : on la referme pour ne pas
    // superposer deux panneaux (le focus restauré est celui de la page).
    if CONFIRM_OPEN.load(Ordering::Relaxed) {
        hide_confirm(lv, ());
    }
    PW_OPEN.store(true, Ordering::Relaxed);
    set_pw_title(lv, ui, err);
    show_overlay(lv, ui.pw.root, ui.pw.field.upcast());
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
    hide_overlay(lv, ui.pw.root);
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

/// Annulation (bouton « Annuler » ou Échap) : l'opération en attente est
/// abandonnée, la saisie fermée et le champ vidé.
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

// ---------------------------------------------------------------------------
// Saisie de texte : état du champ pour le clavier (§10.4)
// ---------------------------------------------------------------------------

/// Le champ de recherche a le focus : les alias Z/C/F/X sont neutralisés.
fn on_text_focus(_: &Event<'_>, _: ()) {
    keyboard::set_text_mode(true);
}

fn on_text_blur(_: &Event<'_>, _: ()) {
    keyboard::set_text_mode(false);
}

/// Échap dans le champ : on quitte la saisie (la saisie elle-même reste).
fn on_text_cancel(e: &Event<'_>, _: ()) {
    keyboard::set_text_mode(false);
    let _ = e.lv().post(focus_next, ());
}

fn focus_next(lv: &mut Lvgl, _: ()) {
    if let Some(g) = GROUP.get() {
        let _ = g.focus_next(lv);
    }
}

// ---------------------------------------------------------------------------
// État de l'interface
// ---------------------------------------------------------------------------

struct LibUi {
    title: Handle<Label>,
    rows: Vec<Handle<Checkbox>>,
    empty: Handle<Label>,
    server: Handle<Label>,
    status: Handle<Label>,
}

struct CatUi {
    search: Handle<TextArea>,
    lang: Handle<Label>,
    info: Handle<Label>,
    rows: Vec<Handle<Button>>,
    labels: Vec<Handle<Label>>,
}

struct DlUi {
    rows: Vec<Handle<Obj>>,
    names: Vec<Handle<Label>>,
    bars: Vec<Handle<Bar>>,
    log: Handle<Label>,
}

struct SysUi {
    info: Handle<Label>,
    wifi: Vec<Handle<Button>>,
    wifi_lbl: Vec<Handle<Label>>,
    log: Handle<Label>,
    /// Bouton « Éteindre » : cible de repli du focus après une surcouche.
    off_btn: Handle<Button>,
}

/// Surcouche de confirmation de l'arrêt (étape 3).
struct ConfirmUi {
    root: Handle<Obj>,
    yes: Handle<Button>,
    no: Handle<Button>,
}

/// Surcouche d'aide (touche H, §10.4).
struct HelpUi {
    root: Handle<Obj>,
    /// Bandeau permanent en bas d'écran.
    bar: Handle<Label>,
    close: Handle<Button>,
}

/// Surcouche mot de passe root (§10.5) : champ masqué + boutons.
///
/// Pas d'étiquette d'erreur à part : le panneau n'a pas la hauteur pour
/// une ligne de plus, c'est le **titre** qui porte le message d'erreur
/// (en rouge [`theme::ERROR`]) quand il y en a un.
struct PwUi {
    root: Handle<Obj>,
    field: Handle<TextArea>,
    title: Handle<Label>,
}

/// Avancement d'un téléchargement, copié depuis [`state::UiMsg::Download`].
#[derive(Clone)]
struct DlState {
    name: String,
    percent: u8,
    speed: u64,
    total: u64,
    paused: bool,
    finished: bool,
    error: bool,
}

struct Ui {
    tabview: Handle<TabView>,
    lib: LibUi,
    cat: CatUi,
    dl: DlUi,
    sys: SysUi,
    confirm: ConfirmUi,
    help: HelpUi,
    pw: PwUi,
    /// Focus mémorisé à l'ouverture d'une surcouche.
    pre_focus: Mutex<Option<Handle<Obj>>>,
    /// État des 4 slots de téléchargement (None = slot libre).
    slots: Mutex<Vec<Option<DlState>>>,
    log: Mutex<String>,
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

// ---------------------------------------------------------------------------
// Construction
// ---------------------------------------------------------------------------

/// Crée le groupe de focus et le déclare défaut. À appeler **avant**
/// [`build`] : les widgets focusables rejoignent le groupe défaut à la
/// création.
pub fn init_group(lv: &mut Lvgl) -> Result<Handle<Group>> {
    let g = gl(lv.create_group())?;
    let h = g.handle();
    gl(h.set_default(lv))?;
    // Le groupe doit vivre aussi longtemps que l'application.
    std::mem::forget(g);
    let _ = GROUP.set(h);
    Ok(h)
}

/// Diagnostic navigation (§10.9, `ZK_DEBUG`) : scroll de l'écran et du
/// TabView, onglet actif et chemin de l'objet focalisé — sert à repérer un
/// défilement parasite au clavier.
pub fn diag_nav(lv: &Lvgl) {
    // SAFETY : getters lecture-seule sur des objets vivants.
    unsafe {
        let scr = sys::lv_screen_active();
        let sx = sys::lv_obj_get_scroll_x(scr);
        let sy = sys::lv_obj_get_scroll_y(scr);
        let (tx, ty, act) = match UI.get().and_then(|u| u.tabview.get(lv).ok()) {
            Some(tv) => {
                let p = tv.as_ptr();
                (
                    sys::lv_obj_get_scroll_x(p),
                    sys::lv_obj_get_scroll_y(p),
                    sys::lv_tabview_get_tab_active(p),
                )
            }
            None => (-1, -1, u32::MAX),
        };
        let f = GROUP.get().and_then(|g| g.focused(lv).ok().flatten());
        let (adr, chemin) = match f {
            Some(o) => {
                let adr0 = format!("{:?}", o.as_ptr());
                let mut p = o.as_ptr();
                let mut v = Vec::new();
                for _ in 0..8 {
                    if p.is_null() {
                        break;
                    }
                    v.push(sys::lv_obj_get_index(p));
                    p = sys::lv_obj_get_parent(p);
                }
                (adr0, v)
            }
            None => ("aucun".into(), Vec::new()),
        };
        crate::zlog!(
            "[zk] nav screen=({sx},{sy}) tabview=({tx},{ty}) actif={act} focus={adr} chemin={chemin:?}"
        );
    }
}

/// Diagnostic de la page Système (§10.9, `ZK_DEBUG`) : position réelle des
/// lignes de réseau **après** le calcul de layout, pour vérifier qu'elles
/// sont bien placées sous les actions.
pub fn diag_system(lv: &Lvgl) {
    let Some(ui) = UI.get() else { return };
    for (i, h) in ui.sys.wifi.iter().enumerate() {
        let Ok(o) = h.get(lv) else { continue };
        // SAFETY : getters lecture-seule sur un objet vivant.
        unsafe {
            let p = o.as_ptr();
            crate::zlog!(
                "[zk] wifi[{i}] cachée={} y={} h={} y_parent={}",
                o.is_hidden(),
                sys::lv_obj_get_y(p),
                sys::lv_obj_get_height(p),
                sys::lv_obj_get_y(sys::lv_obj_get_parent(p))
            );
            if i == 0 {
                // Tous les enfants de la page : qui occupe la place ?
                let page = sys::lv_obj_get_parent(p);
                let n = sys::lv_obj_get_child_count(page);
                for c in 0..n {
                    let ch = sys::lv_obj_get_child(page, c as i32);
                    crate::zlog!(
                        "[zk] page enfant[{c}] y={} h={} caché={} enfants={}",
                        sys::lv_obj_get_y(ch),
                        sys::lv_obj_get_height(ch),
                        sys::lv_obj_has_flag(ch, sys::lv_obj_flag_t_LV_OBJ_FLAG_HIDDEN),
                        sys::lv_obj_get_child_count(ch)
                    );
                    // Une profondeur de plus sur le conteneur d'actions.
                    let nc = sys::lv_obj_get_child_count(ch);
                    if (2..=3).contains(&nc) {
                        for k in 0..nc {
                            let g = sys::lv_obj_get_child(ch, k as i32);
                            crate::zlog!(
                                "[zk]   enfant[{c}].{k} x={} y={} w={} h={} cro={}",
                                sys::lv_obj_get_x(g),
                                sys::lv_obj_get_y(g),
                                sys::lv_obj_get_width(g),
                                sys::lv_obj_get_height(g),
                                sys::lv_obj_get_style_flex_grow(g, 0)
                            );
                        }
                    }
                }
            }
        }
    }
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
    crate::zlog!("[zk] build: thème+police appliqués");

    let tabview = mk!(&mut screen, TabView);
    // Bandeau d'aide puis surcouches : créés **après** le TabView pour être
    // dessinés au-dessus de lui (ordre des enfants = ordre de rendu).
    // Le mot de passe vient en dernier : il doit passer **au-dessus** de
    // la confirmation qu'il remplace (§10.5).
    let bar = theme::help_bar(&mut screen)?;
    let confirm = theme::panel(&mut screen)?;
    let help = theme::panel(&mut screen)?;
    let password = theme::panel(&mut screen)?;
    drop(screen);
    crate::zlog!("[zk] build: barre+aides créées");

    // Styles : accessibles seulement par `ObjMut`, donc via les handles,
    // une fois l'emprunt de l'écran relâché.
    if let Ok(mut h) = bar.get_mut(lv) {
        theme::style_help_bar(&mut h);
    }
    if let Ok(mut c) = confirm.get_mut(lv) {
        theme::style_panel(&mut c);
    }
    if let Ok(mut h) = help.get_mut(lv) {
        theme::style_panel(&mut h);
    }
    if let Ok(mut p) = password.get_mut(lv) {
        theme::style_panel(&mut p);
        // Un cran plus haut que les autres panneaux : titre + champ +
        // deux boutons dépassent légèrement de 72 %.
        p.set_size(300, lvgl_rust::functions::pct(80));
    }
    crate::zlog!("[zk] build: styles surcouches posés");
    label_text(lv, bar, &i18n::help_bar());
    crate::zlog!("[zk] build: texte bandeau posé");

    // Barre d'onglets compacte : la hauteur par défaut vaut DPI/2 = 65 px,
    // inutilisable sur un écran de 170 px.
    {
        let mut tv = gl(tabview.get_mut(lv))?;
        tv.set_tab_bar_size(28);
    }
    crate::zlog!("[zk] build: tab_bar_size=28");

    // Onglet **puis** contenu de sa page : l'ordre de création est l'ordre
    // de navigation du groupe (les boutons d'onglet sont ajoutés au groupe
    // défaut par LVGL lui-même).
    let mut lib = None;
    let mut cat = None;
    let mut dl = None;
    let mut sys = None;
    for i in 0..i18n::TAB_COUNT {
        crate::zlog!("[zk] build: onglet {i}");
        let name = i18n::tab(i);
        let page = {
            let mut tv = gl(tabview.get_mut(lv))?;
            let c = cstr(name);
            let page = tv
                .add_tab(Some(&c))
                .ok_or_else(|| anyhow!("add_tab {name}"))?;
            let page = gl(page.handle())?;
            let btn = tv
                .view()
                .get_tab_button(i as i32)
                .ok_or_else(|| anyhow!("bouton d'onglet {i}"))?;
            gl(btn.on_with(EventCode::KEY, i as u32, on_tab_key))?;
            gl(btn.on_with(EventCode::FOCUSED, i as u32, on_tab_focus))?;
            page
        };
        match i {
            0 => lib = Some(build_library(lv, &page, i as u32)?),
            1 => cat = Some(build_catalog(lv, &page, i as u32)?),
            2 => dl = Some(build_downloads(lv, &page, i as u32)?),
            _ => sys = Some(build_system(lv, &page, i as u32)?),
        }
        crate::zlog!("[zk] build: onglet {i} OK");
    }

    // Fond sombre + police du TabView, de sa barre d'onglets et de ses
    // boutons — **après** la création des onglets : les boutons doivent
    // exister. Le thème y met Montserrat (ASCII), d'où le tofu sinon.
    {
        let mut tv = gl(tabview.get_mut(lv))?;
        theme::style_tabview(&mut tv, font::ui());
    }
    crate::zlog!("[zk] build: fond TabView/onglets posé");

    // Surcouches : en dernier dans le groupe (elles ne sont atteignables
    // qu'à travers [`show_overlay`], qui déplace le focus dedans).
    crate::zlog!("[zk] build: pages créées");
    let confirm_ui = build_confirm(lv, confirm)?;
    let help_ui = build_help(lv, help, bar)?;
    let pw_ui = build_password(lv, password)?;
    crate::zlog!("[zk] build: surcouches créées");

    // Le premier objet ajouté au groupe est déjà focalisé ; on le garantit.
    let focused = match GROUP.get() {
        Some(g) => gl(g.focused(lv))?.is_some(),
        None => true,
    };
    if !focused {
        if let Some(g) = GROUP.get() {
            gl(g.focus_next(lv))?;
        }
    }

    let _ = UI.set(Ui {
        tabview,
        lib: lib.ok_or_else(|| anyhow!("page bibliothèque"))?,
        cat: cat.ok_or_else(|| anyhow!("page catalogue"))?,
        dl: dl.ok_or_else(|| anyhow!("page téléchargements"))?,
        sys: sys.ok_or_else(|| anyhow!("page système"))?,
        confirm: confirm_ui,
        help: help_ui,
        pw: pw_ui,
        pre_focus: Mutex::new(None),
        slots: Mutex::new(Vec::new()),
        log: Mutex::new(String::new()),
    });
    if let Some(ui) = UI.get() {
        render(lv, ui);
    }
    crate::zlog!("[zk] build: render initial OK");
    Ok(())
}

fn build_library(lv: &mut Lvgl, page: &Handle<Obj>, tab: u32) -> Result<LibUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);

    let title = mk!(&mut p, Label);
    let mut rows = Vec::with_capacity(LIB_ROWS);
    for i in 0..LIB_ROWS {
        rows.push(mk_on!(
            &mut p,
            Checkbox,
            EventCode::VALUE_CHANGED,
            i as u32,
            on_zim
        ));
    }
    let empty = mk!(&mut p, Label);
    let refresh_btn = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_refresh);
    let server_btn = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_server);
    let status = mk!(&mut p, Label);
    drop(p);

    let server = button_label(lv, server_btn, i18n::server(false))?;
    button_label_static(lv, refresh_btn, || i18n::refresh_btn().to_string())?;
    label_text(lv, title, &i18n::lib_title(0));
    label_text(lv, empty, i18n::lib_empty());

    for r in &rows {
        focusable(lv, r.upcast(), tab);
    }
    focusable(lv, refresh_btn.upcast(), tab);
    focusable(lv, server_btn.upcast(), tab);

    Ok(LibUi { title, rows, empty, server, status })
}

fn build_catalog(lv: &mut Lvgl, page: &Handle<Obj>, tab: u32) -> Result<CatUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);

    // Deux colonnes : les résultats à gauche sur **toute** la hauteur de la
    // page, les commandes à droite. L'ancienne colonne unique (champ +
    // Rechercher + Langue + info = 113 px) repoussait les résultats sous le
    // bandeau d'aide : aucune ligne n'était visible sans défiler.
    p.set_flex_flow(FlexFlow::ROW);
    p.set_style_pad_column(3, Part::MAIN);
    let left = mk!(&mut p, Obj);
    let right = mk!(&mut p, Obj);
    drop(p);

    // Conteneurs : le thème par défaut y pose sa « carte » blanche.
    let mut c = gl(left.get_mut(lv))?;
    theme::style_container(&mut c);
    c.set_flex_flow(FlexFlow::COLUMN);
    c.set_flex_align(FlexAlign::START, FlexAlign::START, FlexAlign::START);
    c.set_style_pad_row(3, Part::MAIN);
    c.set_flex_grow(1);
    c.set_height(lvgl_rust::functions::pct(100));
    drop(c);
    let mut c = gl(right.get_mut(lv))?;
    theme::style_container(&mut c);
    c.set_flex_flow(FlexFlow::COLUMN);
    c.set_flex_align(FlexAlign::START, FlexAlign::START, FlexAlign::START);
    c.set_style_pad_row(3, Part::MAIN);
    c.set_width(100);
    c.set_height(lvgl_rust::functions::pct(100));
    drop(c);

    // Ligne haute de la colonne gauche : champ de recherche + Rechercher.
    // Quatre handlers sur le champ — ENTER lance la recherche, focus/blur
    // basculent les alias du clavier (§10.4), Échap quitte la saisie
    // (voir `on_text_cancel`).
    let (search, ok_btn) = {
        let mut l = gl(left.get_mut(lv))?;
        let row = mk!(&mut l, Obj);
        drop(l);
        let mut r = gl(row.get_mut(lv))?;
        theme::style_container(&mut r);
        r.set_flex_flow(FlexFlow::ROW);
        r.set_flex_align(FlexAlign::START, FlexAlign::CENTER, FlexAlign::CENTER);
        r.set_style_pad_column(3, Part::MAIN);
        r.set_width(lvgl_rust::functions::pct(100));
        r.set_height(22);
        let v = gl(TextArea::create(&mut r))?;
        gl(v.on_with(EventCode::READY, (), on_search))?;
        gl(v.on_with(EventCode::FOCUSED, (), on_text_focus))?;
        gl(v.on_with(EventCode::DEFOCUSED, (), on_text_blur))?;
        gl(v.on_with(EventCode::CANCEL, (), on_text_cancel))?;
        let s = gl(v.handle())?;
        let ok = mk_on!(&mut r, Button, EventCode::CLICKED, (), on_search);
        drop(r);
        (s, ok)
    };

    // Colonne de droite : info de page puis Langue ; Précédent/Suivant sont
    // créés **après** les lignes de résultats — l'ordre du groupe de focus
    // suit la création : champ → Rechercher → Langue → lignes → pagination.
    let (info, lang_btn) = {
        let mut r = gl(right.get_mut(lv))?;
        let i = gl(Label::create(&mut r))?;
        i.set_long_mode(LabelLongMode::DOTS);
        let i = gl(i.handle())?;
        let lg = mk_on!(&mut r, Button, EventCode::CLICKED, (), on_lang);
        drop(r);
        (i, lg)
    };

    let mut p = gl(left.get_mut(lv))?;
    let mut rows = Vec::with_capacity(CAT_ROWS);
    let mut labels = Vec::with_capacity(CAT_ROWS);
    for i in 0..CAT_ROWS {
        rows.push(mk_on!(
            &mut p,
            Button,
            EventCode::CLICKED,
            i as u32,
            on_cat_row
        ));
    }
    drop(p);

    let mut p = gl(right.get_mut(lv))?;
    let prev_btn = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_page_prev);
    let next_btn = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_page_next);
    drop(p);

    {
        let mut ta = gl(search.get_mut(lv))?;
        ta.set_one_line(true);
        ta.view().set_max_length(96);
        ta.view().set_placeholder_text(Some(&cstr(i18n::search_hint())));
        theme::style_input(&mut ta);
        // 20 (texte) + 2 (bordure) : le `height_def` du champ fait 130 px.
        ta.set_height(22);
        ta.set_style_pad_ver(0, Part::MAIN);
        // Base minuscule + grow : le champ prend le reste de la ligne après
        // Rechercher, quelle que soit la largeur réelle de celle-ci.
        ta.set_width(40);
        ta.set_flex_grow(1);
    }

    button_label_static(lv, ok_btn, || i18n::search_btn().to_string())?;
    let lang = button_label(lv, lang_btn, &i18n::lang_btn())?;
    button_label_static(lv, prev_btn, || i18n::prev_btn().to_string())?;
    button_label_static(lv, next_btn, || i18n::next_btn().to_string())?;
    for r in &rows {
        labels.push(button_label(lv, *r, "")?);
    }

    // Rechercher tient sur 95 px ; le champ occupe le reste (grow).
    if let Ok(mut b) = ok_btn.get_mut(lv) {
        b.set_width(95);
    }
    // Info de page : une ligne, en texte secondaire (les points de
    // conduite sont posés à la création — `set_long_mode` n'existe que
    // sur le widget, pas sur l'emprunt `ObjMut`).
    text_color(lv, info, theme::MUTED);
    if let Ok(mut i) = info.get_mut(lv) {
        i.set_width(lvgl_rust::functions::pct(100));
        i.set_style_text_align(TextAlign::CENTER, Part::MAIN);
    }

    // Hauteurs resserrées : 22 px (texte 20 + bordure 2) — sinon le
    // `height_def` de 130 px repousse tout sous le bandeau d'aide.
    for h in [&ok_btn, &lang_btn, &prev_btn, &next_btn] {
        if let Ok(mut b) = h.get_mut(lv) {
            b.set_height(22);
            b.set_style_pad_ver(0, Part::MAIN);
        }
    }
    for r in &rows {
        if let Ok(mut b) = r.get_mut(lv) {
            b.set_height(22);
            b.set_style_pad_ver(0, Part::MAIN);
        }
    }

    focusable(lv, search.upcast(), tab);
    focusable(lv, ok_btn.upcast(), tab);
    focusable(lv, lang_btn.upcast(), tab);
    focusable(lv, prev_btn.upcast(), tab);
    focusable(lv, next_btn.upcast(), tab);
    for r in &rows {
        focusable(lv, r.upcast(), tab);
    }

    Ok(CatUi { search, lang, info, rows, labels })
}

fn build_downloads(lv: &mut Lvgl, page: &Handle<Obj>, tab: u32) -> Result<DlUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    // Zone utile = 112 px (y32→144) : 3 rangées + le journal doivent
    // tenir au-dessus du bandeau d'aide, interlignes resserrés à 1 px
    // comme la page Système.
    p.set_style_pad_row(1, Part::MAIN);

    let mut rows = Vec::with_capacity(DL_SLOTS);
    for _ in 0..DL_SLOTS {
        rows.push(mk!(&mut p, Obj));
    }
    let log = mk!(&mut p, Label);
    drop(p);

    let mut names = Vec::with_capacity(DL_SLOTS);
    let mut bars = Vec::with_capacity(DL_SLOTS);
    for (i, row) in rows.iter().enumerate() {
        let mut rm = gl(row.get_mut(lv))?;
        rm.set_flex_flow(FlexFlow::COLUMN);
        rm.set_flex_align(FlexAlign::START, FlexAlign::CENTER, FlexAlign::CENTER);
        // Horizontal seuls : le vertical doit rester à 1 px, sinon le
        // bouton (22) + la barre (5) ne tiennent pas dans les 31 px de la
        // rangée et la barre est poussée hors champ.
        rm.set_style_pad_hor(2, Part::MAIN);
        rm.set_style_pad_ver(1, Part::MAIN);
        // `pad_row` = intervalle du flex colonne : le thème clair y laisse
        // 8 px, ce qui poussait la barre (22+8+5=35 > 27) hors de la
        // rangée, invisible. Ici 0 : 22 + 5 = 27, exactement le contenu.
        rm.set_style_pad_row(0, Part::MAIN);
        theme::style_row(&mut rm);
        // `lv_obj_class.height_def/width_def = LV_DPI_DEF` (130 px) :
        // hauteur = libellé 22 + barre 5 + bordure 2 + marge 1×2 (sinon
        // la rangée mange la page), largeur pleine (sinon un carré de
        // 130 px où le libellé, coupé des deux côtés, perd sa queue).
        rm.set_height(31);
        rm.set_width(lvgl_rust::functions::pct(100));
        let btn = mk_on!(&mut rm, Button, EventCode::CLICKED, i as u32, on_pause);
        let bar = mk!(&mut rm, Bar);
        drop(rm);

        names.push(button_label(lv, btn, "")?);
        // Hauteur du bouton APRÈS `button_label` (qui applique le style à
        // pad_ver 3) : 22 px = libellé 20 + bordure 2 — c'est ce qui
        // libère les 5 px de la barre de progression en dessous.
        if let Ok(mut b) = btn.get_mut(lv) {
            b.set_height(22);
            b.set_style_pad_ver(0, Part::MAIN);
        }
        bars.push(bar);
        set_hidden(lv, rows[i], true);
        // Piste sombre + indicateur en accent (§10.2) : le thème par
        // défaut (clair) pose son bleu primaire et un rayon « circle ».
        if let Ok(mut b) = bar.get_mut(lv) {
            theme::bar(&mut b);
            b.set_size(lvgl_rust::functions::pct(100), 5);
        }
        focusable(lv, btn.upcast(), tab);
    }

    Ok(DlUi { rows, names, bars, log })
}

fn build_system(lv: &mut Lvgl, page: &Handle<Obj>, tab: u32) -> Result<SysUi> {
    crate::zlog!("[zk] build_system: page");
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    // Page la plus chargée de l'app : interlignes resserrés (1 px) pour
    // que statut + actions + 2 réseaux tiennent au-dessus du bandeau
    // d'aide (170 px de haut, 26 pour le bandeau).
    p.set_style_pad_row(1, Part::MAIN);
    crate::zlog!("[zk] build_system: theme::page");

    crate::zlog!("[zk] build_system: avant create");
    let info_owned = gl(Label::create(&mut p))?;
    crate::zlog!("[zk] build_system: create OK");
    let info = gl(info_owned.handle())?;
    crate::zlog!("[zk] build_system: handle OK");
    crate::zlog!("[zk] build_system: info");
    // Journal juste sous le statut : un message doit se voir sans défiler.
    let log = mk!(&mut p, Label);
    crate::zlog!("[zk] build_system: log");
    let scan_btn = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_wifi_scan);
    crate::zlog!("[zk] build_system: scan_btn");
    // Les deux actions partagent une ligne et viennent **avant** la liste
    // des réseaux : elles doivent rester visibles sans défiler (170 px de
    // haut, la colonne déborderait sinon sous le bandeau d'aide).
    let actions = mk!(&mut p, Obj);
    drop(p);

    let (off_btn, hotspot_btn) = {
        let mut a = gl(actions.get_mut(lv))?;
        let off = mk_on!(&mut a, Button, EventCode::CLICKED, (), on_poweroff);
        crate::zlog!("[zk] build_system: off_btn");
        let hot = mk_on!(&mut a, Button, EventCode::CLICKED, (), on_hotspot);
        crate::zlog!("[zk] build_system: hotspot_btn");
        theme::style_container(&mut a);
        a.set_flex_flow(FlexFlow::ROW);
        a.set_width(lvgl_rust::functions::pct(100));
        // `lv_obj_class.height_def = LV_DPI_DEF` (130 px) : sans hauteur
        // explicite, le conteneur repousse les réseaux sous le bandeau.
        a.set_height(22);
        a.set_style_pad_column(4, Part::MAIN);
        (off, hot)
    };

    // La liste des réseaux vient en dernier : elle défile sous les
    // actions (les lignes masquées ne prennent pas de place en flex).
    let mut p = gl(page.get_mut(lv))?;
    let mut wifi = Vec::with_capacity(WIFI_ROWS);
    for i in 0..WIFI_ROWS {
        wifi.push(mk_on!(
            &mut p,
            Button,
            EventCode::CLICKED,
            i as u32,
            on_wifi
        ));
        crate::zlog!("[zk] build_system: wifi[{i}]");
    }
    drop(p);

    button_label_static(lv, scan_btn, || i18n::scan_btn().to_string())?;
    crate::zlog!("[zk] build_system: scan label");
    let mut wifi_lbl = Vec::with_capacity(WIFI_ROWS);
    for (i, w) in wifi.iter().enumerate() {
        wifi_lbl.push(button_label(lv, *w, "")?);
        set_hidden(lv, *w, true);
        crate::zlog!("[zk] build_system: wifi_lbl[{i}]");
    }
    button_label_static(lv, off_btn, || i18n::poweroff_btn().to_string())?;
    crate::zlog!("[zk] build_system: off label");
    button_label_static(lv, hotspot_btn, || i18n::hotspot_btn().to_string())?;
    crate::zlog!("[zk] build_system: hotspot label");

    // Les deux boutons se partagent la largeur de la ligne.
    if let Ok(mut b) = off_btn.get_mut(lv) {
        b.set_flex_grow(1);
    }
    if let Ok(mut b) = hotspot_btn.get_mut(lv) {
        b.set_flex_grow(1);
    }

    // Hauteurs resserrées : 22 px au lieu de 27 (le texte fait 20).
    for h in [&scan_btn, &off_btn, &hotspot_btn] {
        if let Ok(mut b) = h.get_mut(lv) {
            b.set_height(22);
            b.set_style_pad_ver(0, Part::MAIN);
        }
    }
    for w in &wifi {
        if let Ok(mut b) = w.get_mut(lv) {
            b.set_height(22);
            b.set_style_pad_ver(0, Part::MAIN);
        }
    }

    focusable(lv, scan_btn.upcast(), tab);
    focusable(lv, off_btn.upcast(), tab);
    focusable(lv, hotspot_btn.upcast(), tab);
    for w in &wifi {
        focusable(lv, w.upcast(), tab);
    }
    crate::zlog!("[zk] build_system: focusables");

    Ok(SysUi {
        info,
        wifi,
        wifi_lbl,
        log,
        off_btn,
    })
}

// ---------------------------------------------------------------------------
// Surcouches
// ---------------------------------------------------------------------------

/// Étiquette de surcouche : pleine largeur, centrée, couleur `c`.
fn panel_label(lv: &mut Lvgl, h: Handle<Label>, c: u32) {
    if let Ok(mut l) = h.get_mut(lv) {
        l.set_width(lvgl_rust::functions::pct(100));
        l.set_style_text_color(lvgl_rust::color::hex(c), Part::MAIN);
        l.set_style_text_align(TextAlign::CENTER, Part::MAIN);
    }
}

/// Panneau « Éteindre la carte ? » : deux boutons, aucun accès direct à
/// `Cmd::PowerOff` depuis l'écran (étape 3).
fn build_confirm(lv: &mut Lvgl, root: Handle<Obj>) -> Result<ConfirmUi> {
    let mut p = gl(root.get_mut(lv))?;
    let title = mk!(&mut p, Label);
    let body = mk!(&mut p, Label);
    let yes = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_confirm_yes);
    let no = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_confirm_cancel);
    drop(p);

    // Échap annule sur les deux boutons.
    if let Ok(y) = yes.get(lv) {
        gl(y.on_with(EventCode::CANCEL, (), on_confirm_cancel))?;
    }
    if let Ok(n) = no.get(lv) {
        gl(n.on_with(EventCode::CANCEL, (), on_confirm_cancel))?;
    }

    set_static(lv, title, || i18n::confirm_title().to_string());
    set_static(lv, body, || i18n::confirm_body().to_string());
    panel_label(lv, title, theme::PRIMARY);
    panel_label(lv, body, theme::MUTED);
    button_label_static(lv, yes, || i18n::confirm_yes().to_string())?;
    button_label_static(lv, no, || i18n::confirm_no().to_string())?;

    // Onglet Système : la surcouche n'est ouverte que depuis là-bas.
    const SYS_TAB: u32 = 3;
    focusable(lv, yes.upcast(), SYS_TAB);
    focusable(lv, no.upcast(), SYS_TAB);

    Ok(ConfirmUi { root, yes, no })
}

/// Panneau d'aide (touche H) : rappel des touches de l'écran. `bar` est le
/// bandeau permanent en bas d'écran, mis à jour à chaque changement de
/// langue.
fn build_help(lv: &mut Lvgl, root: Handle<Obj>, bar: Handle<Label>) -> Result<HelpUi> {
    let mut p = gl(root.get_mut(lv))?;
    let title = mk!(&mut p, Label);
    let body = mk!(&mut p, Label);
    let close = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_help_close);
    drop(p);

    if let Ok(c) = close.get(lv) {
        gl(c.on_with(EventCode::CANCEL, (), on_help_close))?;
    }

    set_static(lv, title, || i18n::help_title().to_string());
    set_static(lv, body, || i18n::help_body().to_string());
    panel_label(lv, title, theme::PRIMARY);
    panel_label(lv, body, theme::TEXT);
    button_label_static(lv, close, || i18n::close_btn().to_string())?;

    // L'onglet transmis ne sert que si la surcouche est fermée — cas
    // impossible : ces boutons ne sont atteignables que via
    // [`show_overlay`], qui ne change pas d'onglet.
    focusable(lv, close.upcast(), 0);

    Ok(HelpUi { root, bar, close })
}

/// Panneau de saisie du mot de passe root (§10.5) : un champ masqué
/// (mode mot de passe) et les deux boutons. Échap referme la surcouche
/// depuis n'importe lequel des trois objets. Le titre porte le message
/// d'erreur le cas échéant (voir [`set_pw_title`]).
fn build_password(lv: &mut Lvgl, root: Handle<Obj>) -> Result<PwUi> {
    let mut p = gl(root.get_mut(lv))?;
    let title = mk!(&mut p, Label);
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
    let ok = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_pw_submit);
    let cancel = mk_on!(&mut p, Button, EventCode::CLICKED, (), on_pw_cancel);
    drop(p);

    // Échap annule sur les deux boutons.
    if let Ok(o) = ok.get(lv) {
        gl(o.on_with(EventCode::CANCEL, (), on_pw_cancel))?;
    }
    if let Ok(c) = cancel.get(lv) {
        gl(c.on_with(EventCode::CANCEL, (), on_pw_cancel))?;
    }

    {
        let mut ta = gl(field.get_mut(lv))?;
        ta.set_one_line(true);
        ta.view().set_max_length(64);
        ta.view().set_password_mode(true);
        ta.view().set_placeholder_text(Some(&cstr(i18n::pw_hint())));
        theme::style_input(&mut ta);
    }

    set_static(lv, title, || i18n::pw_title().to_string());
    panel_label(lv, title, theme::PRIMARY);
    button_label_static(lv, ok, || i18n::pw_ok().to_string())?;
    button_label_static(lv, cancel, || i18n::confirm_no().to_string())?;

    // Onglet Système : la surcouche n'est ouverte que depuis là-bas.
    const SYS_TAB: u32 = 3;
    focusable(lv, field.upcast(), SYS_TAB);
    focusable(lv, ok.upcast(), SYS_TAB);
    focusable(lv, cancel.upcast(), SYS_TAB);

    Ok(PwUi { root, field, title })
}

// ---------------------------------------------------------------------------
// Rafraîchissement
// ---------------------------------------------------------------------------

/// Tire les messages du backend puis, s'il y en avait, repeint l'interface.
pub fn refresh(lv: &mut Lvgl) {
    // Touche H (§10.4) : la thread evdev ne touche jamais LVGL, elle pose
    // seulement un drapeau — c'est ici, sous le token, qu'on agit.
    if keyboard::HELP.swap(false, Ordering::Relaxed) {
        toggle_help(lv, ());
    }

    let Some(ui) = UI.get() else { return };
    let msgs = state::drain_msgs();
    if msgs.is_empty() {
        return;
    }
    for msg in msgs {
        match msg {
            state::UiMsg::Download {
                id,
                name,
                percent,
                speed,
                total,
                paused,
                finished,
                error,
                ..
            } => {
                if let Ok(mut slots) = ui.slots.lock() {
                    while slots.len() <= id as usize {
                        slots.push(None);
                    }
                    slots[id as usize] = Some(DlState {
                        name,
                        percent,
                        speed,
                        total,
                        paused,
                        finished,
                        error,
                    });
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
}

fn render(lv: &mut Lvgl, ui: &Ui) {
    // Changement de langue éventuel (titres, placeholder, textes fixes).
    sync_language(lv, ui);

    let lib = LIBRARY.lock().map(|g| g.clone()).unwrap_or_default();
    let ip = IP.lock().map(|g| g.clone()).unwrap_or_default();
    let mem = MEM_KB.load(Ordering::Relaxed);
    let running = SERVER_RUNNING.load(Ordering::Relaxed);
    let cat = CATALOG.lock().map(|g| g.clone()).unwrap_or_default();
    let wifi = WIFI_NETS.lock().map(|g| g.clone()).unwrap_or_default();
    let slots = ui.slots.lock().map(|g| g.clone()).unwrap_or_default();
    let log = ui.log.lock().map(|g| g.clone()).unwrap_or_default();
    let ip_disp = if ip.is_empty() { "—" } else { ip.as_str() };

    // --- Bibliothèque -------------------------------------------------------
    label_text(lv, ui.lib.title, &i18n::lib_title(lib.len()));
    for i in 0..LIB_ROWS {
        match lib.get(i) {
            Some(e) => {
                set_hidden(lv, ui.lib.rows[i], false);
                set_checked(lv, ui.lib.rows[i], e.selected);
                check_text(
                    lv,
                    ui.lib.rows[i],
                    &format!("{} — {}", e.name, human_size(e.size)),
                );
            }
            None => set_hidden(lv, ui.lib.rows[i], true),
        }
    }
    set_hidden(lv, ui.lib.empty, !lib.is_empty());
    label_text(lv, ui.lib.server, i18n::server(running));
    // Couleurs de la palette (§10.2) : serveur actif en vert, inactif en
    // texte secondaire.
    text_color(lv, ui.lib.server, if running { theme::OK } else { theme::MUTED });
    label_text(lv, ui.lib.status, &i18n::status(ip_disp, mem / 1024));

    // --- Catalogue ----------------------------------------------------------
    let page = PAGE.load(Ordering::Relaxed) as usize + 1;
    label_text(lv, ui.cat.info, &i18n::page_info(page, cat.len()));
    label_text(lv, ui.cat.lang, &i18n::lang_btn());
    for i in 0..CAT_ROWS {
        match cat.get(i) {
            Some(item) => {
                set_hidden(lv, ui.cat.rows[i], false);
                label_text(lv, ui.cat.labels[i], &item.title);
            }
            None => set_hidden(lv, ui.cat.rows[i], true),
        }
    }

    // --- Téléchargements ----------------------------------------------------
    for i in 0..DL_SLOTS {
        match slots.get(i).and_then(|s| s.as_ref()) {
            None => set_hidden(lv, ui.dl.rows[i], true),
            Some(d) => {
                set_hidden(lv, ui.dl.rows[i], false);
                let (status, color) = if d.error {
                    (i18n::dl_error().to_string(), theme::ERROR)
                } else if d.finished {
                    (i18n::dl_done(&human_size(d.total)), theme::OK)
                } else if d.paused {
                    (i18n::dl_paused(d.percent), theme::WARN)
                } else {
                    (i18n::dl_running(d.percent, d.speed / 1024), theme::TEXT)
                };
                label_text(lv, ui.dl.names[i], &i18n::dl_row(&d.name, &status));
                text_color(lv, ui.dl.names[i], color);
                bar_value(lv, ui.dl.bars[i], d.percent as i32);
            }
        }
    }
    label_text(lv, ui.dl.log, &log);


    // --- Système ------------------------------------------------------------
    label_text(lv, ui.sys.info, &i18n::sys_info(mem / 1024, ip_disp));
    for i in 0..WIFI_ROWS {
        match wifi.get(i) {
            Some((ssid, signal)) => {
                set_hidden(lv, ui.sys.wifi[i], false);
                label_text(lv, ui.sys.wifi_lbl[i], &i18n::wifi_row(ssid, *signal));
            }
            None => set_hidden(lv, ui.sys.wifi[i], true),
        }
    }
    label_text(lv, ui.sys.log, &log);
    // Le journal vide ne doit pas consommer une ligne : la page fait
    // 142 px utiles, chaque ligne compte (§10 structure).
    set_hidden(lv, ui.sys.log, log.is_empty());
}
