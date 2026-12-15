//! Handlers des événements LVGL : closures de taille nulle qui poussent un `Cmd`, et surcouches (confirmation, aide, mot de passe).

use super::*;

// ---------------------------------------------------------------------------
// Handlers (closures de taille nulle)
// ---------------------------------------------------------------------------

/// Retour : écran précédent ; sur l'Accueil, quitte (§13.1 règle 6).
pub(super) fn on_back(e: &Event<'_>, _: ()) {
    let _ = e.lv().post(nav_back, ());
}

/// Entrée sur une ligne du menu d'accueil : ouvre l'écran correspondant
/// (l'aide est une surcouche). Posté, car le changement est exclusif.
pub(super) fn on_home(e: &Event<'_>, i: u32) {
    let _ = e.lv().post(home_go, i);
}

pub(super) fn home_go(lv: &mut Lvgl, i: u32) {
    match i {
        0 => goto(lv, Screen::Library),
        1 => goto(lv, Screen::Search),
        2 => goto(lv, Screen::Downloads),
        3 => goto(lv, Screen::Server),
        4 => goto(lv, Screen::System),
        _ => toggle_help(lv, ()),
    }
}

pub(super) fn on_zim(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::ToggleZim(i));
}
pub(super) fn on_refresh(_: &Event<'_>, _: u32) {
    state::push_cmd(Cmd::RefreshLibrary);
}
pub(super) fn on_pause(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::TogglePause(i));
}
pub(super) fn on_wifi(_: &Event<'_>, i: u32) {
    state::push_cmd(Cmd::WifiConnect(i));
}
pub(super) fn on_lang(_: &Event<'_>, _: u32) {
    state::push_cmd(Cmd::ToggleLang);
}
pub(super) fn on_wifi_scan(_: &Event<'_>, _: u32) {
    state::push_cmd(Cmd::WifiScan);
}
pub(super) fn on_hotspot(_: &Event<'_>, _: u32) {
    state::push_cmd(Cmd::Hotspot);
}
pub(super) fn on_server_toggle(_: &Event<'_>, _: u32) {
    if SERVER_RUNNING.load(Ordering::Relaxed) {
        state::push_cmd(Cmd::StopServer);
    } else {
        state::push_cmd(Cmd::StartServer);
    }
}
/// Jamais de coupure directe : on ouvre d'abord la confirmation (§13.1).
pub(super) fn on_poweroff(e: &Event<'_>, _: u32) {
    let _ = e.lv().post(show_confirm, ());
}

/// Catalogue : lignes 0..9 = téléchargement, 10/11 = pagination,
/// 12 = langue (§13.1 : écran Télécharger).
pub(super) fn on_cat(e: &Event<'_>, i: u32) {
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
pub(super) fn on_search_submit(e: &Event<'_>, _: ()) {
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

pub(super) fn goto_downloads(lv: &mut Lvgl, _: ()) {
    goto(lv, Screen::Downloads);
}

pub(super) fn goto_catalog(lv: &mut Lvgl, _: ()) {
    // Après une recherche, le focus part du premier résultat, pas de la
    // ligne de langue située au-dessus.
    if let Some(Ok(mut sel)) = UI.get().map(|u| u.selections.lock()) {
        sel[Screen::Catalog.idx()] = CAT_FIRST;
    }
    CAT_WANT_FIRST.store(true, Ordering::Relaxed);
    goto(lv, Screen::Catalog);
}

/// Échap dans le champ de recherche : l'écran précédent (§13.1 règle 6).
pub(super) fn on_search_cancel(e: &Event<'_>, _: ()) {
    keyboard::set_text_mode(false);
    let _ = e.lv().post(nav_back, ());
}

// --- Surcouches : confirmation, aide (H), mot de passe root (§10.5) --------

pub(super) fn show_confirm(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    CONFIRM_OPEN.store(true, Ordering::Relaxed);
    set_hidden(lv, ui.confirm.root, false);
    rebuild_group(lv, ui);
}

pub(super) fn hide_confirm(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    CONFIRM_OPEN.store(false, Ordering::Relaxed);
    set_hidden(lv, ui.confirm.root, true);
    rebuild_group(lv, ui);
}

/// « Oui » : le backend répond par la demande de mot de passe root
/// ([`state::UiMsg::NeedPassword`], §10.5) sauf s'il a déjà les droits.
pub(super) fn on_confirm_yes(_: &Event<'_>, _: ()) {
    state::push_cmd(Cmd::PowerOff);
}

/// Annulation, aussi bien par clic que par Échap.
pub(super) fn on_confirm_cancel(e: &Event<'_>, _: ()) {
    let _ = e.lv().post(hide_confirm, ());
}

pub(super) fn toggle_help(lv: &mut Lvgl, _: ()) {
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
#[cfg(feature = "demo")]
pub fn demo_intro_at(t: f32) {
    stage::freeze(t);
}

/// Mode démo (§10.9) : ouvre l'aide pour une capture `--png`.
#[cfg(feature = "demo")]
pub fn demo_help(lv: &mut Lvgl, _: ()) {
    toggle_help(lv, ());
}

/// Mode démo (§10.9) : ouvre la confirmation d'arrêt pour une capture.
#[cfg(feature = "demo")]
pub fn demo_confirm(lv: &mut Lvgl, _: ()) {
    show_confirm(lv, ());
}

/// Ouvre la demande de mot de passe (appelé par [`refresh`] sous le token,
/// ou en mode démo). `err` est le message à afficher (vide = aucune erreur).
pub(super) fn open_password(lv: &mut Lvgl, err: &str) {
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
pub(super) fn set_pw_title(lv: &mut Lvgl, ui: &Ui, err: &str) {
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
pub(super) fn hide_password(lv: &mut Lvgl, _: ()) {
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
pub(super) fn on_pw_submit(e: &Event<'_>, _: ()) {
    let _ = e.lv().post(pw_submit, ());
}

/// Lit le champ, le vide, puis confie le mot de passe au backend via
/// [`Cmd::RootRun`] — jamais dans un argument ni un journal (§10.5).
pub(super) fn pw_submit(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    let pw = {
        let Ok(mut ta) = ui.pw.field.get_mut(lv) else { return };
        // `get_text` renvoie le texte réel, même en mode mot de passe.
        let s = ta.get_text().map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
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
pub(super) fn on_pw_cancel(e: &Event<'_>, _: ()) {
    if let Ok(mut p) = state::ROOT_PENDING.lock() {
        *p = None;
    }
    let _ = e.lv().post(hide_password, ());
}

/// Mode démo (§10.9) : ouvre la demande de mot de passe pour une capture
/// (avec le motif « refusé » pour montrer l'état d'erreur).
#[cfg(feature = "demo")]
pub fn demo_password(lv: &mut Lvgl, _: ()) {
    open_password(lv, i18n::pw_refused());
}

// --- Saisie de texte : état du champ pour le clavier (§10.4) ---------------

/// Le champ a le focus : les alias Z/C/F/X sont neutralisés.
pub(super) fn on_text_focus(_: &Event<'_>, _: ()) {
    keyboard::set_text_mode(true);
}

pub(super) fn on_text_blur(_: &Event<'_>, _: ()) {
    keyboard::set_text_mode(false);
}
