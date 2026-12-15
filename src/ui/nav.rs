//! Navigation (pile d'écrans, Échap), barre de titre et groupe de focus.

use super::*;

// ---------------------------------------------------------------------------
// Navigation (§13.1 règle 6 : Échap = écran précédent, Accueil = quitte)
// ---------------------------------------------------------------------------

/// Une surcouche est-elle visible ?
pub(super) fn overlay_open() -> bool {
    CONFIRM_OPEN.load(Ordering::Relaxed) || HELP_OPEN.load(Ordering::Relaxed) || PW_OPEN.load(Ordering::Relaxed)
}

/// La pile qui montre `s` : l'Accueil est toujours en dessous (§13.1).
pub(super) fn open_stack(s: Screen) -> Vec<Screen> {
    if s == Screen::Home {
        vec![Screen::Home]
    } else {
        vec![Screen::Home, s]
    }
}

/// Empile `s` ; faux (rien ne bouge) s'il est déjà l'écran courant.
pub(super) fn push_screen(stack: &mut Vec<Screen>, s: Screen) -> bool {
    if stack.last() == Some(&s) {
        return false;
    }
    stack.push(s);
    true
}

/// Ce que fait Échap.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Back {
    /// Une surcouche est ouverte : son propre Échap la referme, la pile ne bouge pas.
    Stay,
    /// Sur l'Accueil : l'application se ferme.
    Quit,
    /// L'écran précédent.
    Show(Screen),
}

/// Échap : dépile, sauf sous une surcouche ; l'Accueil ne se dépile jamais.
pub(super) fn pop_screen(stack: &mut Vec<Screen>, overlay: bool) -> Back {
    if overlay {
        return Back::Stay;
    }
    if stack.len() <= 1 {
        return Back::Quit;
    }
    stack.pop();
    Back::Show(stack.last().copied().unwrap_or(Screen::Home))
}

/// Empreinte de la structure du groupe : écran courant, surcouche, et
/// visibilité de **toutes** les lignes (dans un ordre fixe).
pub(super) fn signature(screen: usize, overlay: u8, visible: impl IntoIterator<Item = bool>) -> u64 {
    let mut h = screen as u64 + 1;
    h = h.wrapping_mul(31).wrapping_add(overlay as u64);
    for v in visible {
        h = h.wrapping_mul(31).wrapping_add(v as u64);
    }
    h
}

/// Ouvre l'écran `s` : l'empile sur la pile de navigation (l'Accueil reste
/// toujours en dessous), masque les autres pages, met le titre à jour et
/// refait le groupe de focus.
pub(super) fn goto(lv: &mut Lvgl, s: Screen) {
    let Some(ui) = UI.get() else { return };
    let pushed = ui.stack.lock().map(|mut st| push_screen(&mut st, s)).unwrap_or(false);
    if pushed {
        show_screen(lv, ui, s);
    }
}

/// Échange les pages visibles puis reconstruit tout ce qui dépend de
/// l'écran courant (titre, groupe de focus).
pub(super) fn show_screen(lv: &mut Lvgl, ui: &Ui, s: Screen) {
    for (i, p) in ui.pages.iter().enumerate() {
        set_hidden(lv, *p, i != s.idx());
    }
    // On quitte un champ de saisie : les alias du clavier reprennent (§10.4).
    keyboard::set_text_mode(false);
    // Seul l'écran courant est peint : celui qu'on ouvre l'est maintenant.
    render(lv, ui);
    rebuild_group(lv, ui);
}

/// Échap (posté depuis les lignes, §13.1 règle 6) : écran précédent ;
/// sur l'Accueil, quitte l'application.
pub(super) fn nav_back(lv: &mut Lvgl, _: ()) {
    let Some(ui) = UI.get() else { return };
    let Ok(back) = ui.stack.lock().map(|mut st| pop_screen(&mut st, overlay_open())) else { return };
    match back {
        Back::Stay => {}
        Back::Show(s) => show_screen(lv, ui, s),
        Back::Quit => quit(),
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
        *st = open_stack(s);
    }
    show_screen(lv, ui, s);
}

// ---------------------------------------------------------------------------
// Barre de titre (§13.1 règle 1 : info à droite, couleur selon l'état)
// ---------------------------------------------------------------------------

pub(super) fn update_title(lv: &mut Lvgl, ui: &Ui) {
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
            let n =
                ui.slots.lock().map(|s| s.iter().filter(|d| !(d.finished || d.error || d.paused)).count()).unwrap_or(0);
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
pub(super) fn rebuild_group(lv: &mut Lvgl, ui: &Ui) {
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

    keyboard::GRID_MODE.store(!overlay && ui.current_screen() == Screen::Home, Ordering::Relaxed);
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
    let first = (!overlay && ui.current_screen() == Screen::Catalog && CAT_WANT_FIRST.load(Ordering::Relaxed))
        .then(|| ui.cat.rows[CAT_FIRST].btn.get(lv).ok().map(|o| o.as_ptr()))
        .flatten()
        .filter(|p| ptrs.contains(p));
    if first.is_some() {
        CAT_WANT_FIRST.store(false, Ordering::Relaxed);
    }
    let target = first
        .or(before.filter(|p| ptrs.contains(p)))
        .or_else(|| objs.get(want).and_then(|h| h.get(lv).ok()).map(|o| o.as_ptr()).filter(|p| ptrs.contains(p)));
    if let Some(p) = target {
        // SAFETY : objet vivant, ajouté au groupe juste au-dessus.
        unsafe { sys::lv_group_focus_obj(p) };
    }

    sync_markers(lv, ui);
    LAST_STRUCT.store(group_signature(lv, ui), Ordering::Relaxed);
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
pub(super) fn ignore_held_key() {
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
pub(super) fn sync_markers(lv: &mut Lvgl, ui: &Ui) {
    let Some(g) = GROUP.get() else { return };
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
pub(super) fn overlay_code() -> u8 {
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
pub(super) fn group_signature(lv: &Lvgl, ui: &Ui) -> u64 {
    let rows = Screen::ALL.into_iter().flat_map(|s| ui.rows_of(s));
    signature(ui.current_screen().idx(), overlay_code(), rows.map(|r| row_visible(lv, r)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Échap sur l'Accueil quitte ; ailleurs il revient d'un cran, jusqu'à l'Accueil.
    #[test]
    fn escape_goes_back_one_screen_at_a_time_and_quits_on_the_home() {
        let mut st = open_stack(Screen::Home);
        assert_eq!(pop_screen(&mut st, false), Back::Quit);
        assert_eq!(st, [Screen::Home], "l'Accueil ne se dépile jamais");

        // Accueil → Recherche → Catalogue → Téléchargements (le chemin d'un téléchargement).
        let mut st = open_stack(Screen::Search);
        assert!(push_screen(&mut st, Screen::Catalog));
        assert!(push_screen(&mut st, Screen::Downloads));
        assert_eq!(pop_screen(&mut st, false), Back::Show(Screen::Catalog));
        assert_eq!(pop_screen(&mut st, false), Back::Show(Screen::Search));
        assert_eq!(pop_screen(&mut st, false), Back::Show(Screen::Home));
        assert_eq!(pop_screen(&mut st, false), Back::Quit);
    }

    /// Une surcouche ouverte garde la pile intacte : son propre Échap la ferme.
    #[test]
    fn escape_under_an_overlay_leaves_the_stack_alone() {
        let mut st = open_stack(Screen::System);
        assert_eq!(pop_screen(&mut st, true), Back::Stay);
        assert_eq!(st, [Screen::Home, Screen::System]);
        assert_eq!(pop_screen(&mut st, false), Back::Show(Screen::Home), "puis Échap remonte");
        // Même sur l'Accueil : une surcouche (l'aide) ne fait pas quitter.
        assert_eq!(pop_screen(&mut st, true), Back::Stay);
    }

    #[test]
    fn every_screen_is_listed_once_in_index_order() {
        for (i, s) in Screen::ALL.into_iter().enumerate() {
            assert_eq!(s.idx(), i);
            assert_eq!(Screen::from_idx(i), s);
        }
        assert_eq!(Screen::ALL.len(), i18n::SCREEN_COUNT);
    }

    #[test]
    fn opening_the_current_screen_again_changes_nothing() {
        let mut st = open_stack(Screen::Library);
        assert!(!push_screen(&mut st, Screen::Library));
        assert_eq!(st, [Screen::Home, Screen::Library]);
        // L'Accueil est en dessous quel que soit l'écran demandé (ZK_TAB, démo).
        for s in Screen::ALL {
            let st = open_stack(s);
            assert_eq!(st[0], Screen::Home);
            assert_eq!(st.last(), Some(&s));
            assert!(st.len() <= 2);
        }
    }

    /// La structure du groupe : une ligne masquée, un autre écran ou une surcouche changent
    /// l'empreinte ; la même structure donne la même — le groupe ne se refait donc pas pour rien.
    #[test]
    fn the_group_signature_follows_the_structure_only() {
        let base = signature(1, 0, [true, true, false, true]);
        assert_eq!(base, signature(1, 0, [true, true, false, true]));
        assert_ne!(base, signature(1, 0, [true, false, false, true]), "une ligne masquée sort du groupe");
        assert_ne!(base, signature(2, 0, [true, true, false, true]), "autre écran");
        assert_ne!(base, signature(1, 3, [true, true, false, true]), "surcouche");
        assert_ne!(signature(1, 0, [true, false]), signature(1, 0, [false, true]), "l'ordre compte");
    }
}
