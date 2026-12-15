//! Construction de l'arbre de widgets (une seule fois, au démarrage).

use super::*;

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
    let mut screen = lv.screen_active_mut().ok_or_else(|| anyhow!("aucun écran actif"))?;

    // Fond, texte et police (§10.2 / §10.3 — police système via TinyTTF).
    let police = font::ui();
    crate::zlog!("[zk] build: police système = {}", police.is_some());
    theme::apply(&mut screen, police);

    // Chrome : barre de titre, zone de contenu, pastilles (§13.1).
    let bar = theme::title_bar(&mut screen)?;
    let content = theme::content(&mut screen)?;
    let footer = theme::footer(&mut screen)?;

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
        logs: Mutex::new([None, None, None]),
    });
    let ui = UI.get().ok_or_else(|| anyhow!("UI non initialisé"))?;
    render(lv, ui);
    rebuild_group(lv, ui);
    crate::zlog!("[zk] build: render + groupe OK");
    Ok(())
}

pub(super) fn build_home(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<HomeUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    // Les tuiles sont placées à la main, pas en colonne.
    if let Ok(o) = page.get(lv) {
        // SAFETY : page vivante, sous le token.
        unsafe { sys::lv_obj_set_layout(o.as_ptr(), sys::lv_layout_t_LV_LAYOUT_NONE) };
    }

    // Menu d'accueil (§13.1) : jamais « Éteindre » (testé dans `i18n`).
    const ICONS: [Icon; HOME_ROWS] = [Icon::Library, Icon::Globe, Icon::Download, Icon::Server, Icon::Gear, Icon::Help];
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

pub(super) fn build_library(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<LibUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    let empty = make_label(&mut p, true)?;
    let log = make_label(&mut p, true)?;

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
    if let Ok(mut l) = log.get_mut(lv) {
        l.set_width(pct(100));
    }
    set_font(lv, log, font::row());
    set_hidden(lv, log, true);
    set_static(lv, rows[LIB_ROWS].name, || i18n::refresh_btn().to_string());
    for (i, r) in rows.iter().enumerate() {
        row_icon(lv, r, if i < LIB_ROWS { Icon::Book } else { Icon::Refresh });
    }
    Ok(LibUi { rows, empty, log })
}

pub(super) fn build_search(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<SearchUi> {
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

pub(super) fn build_catalog(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<CatUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);

    let mut rows = Vec::with_capacity(CAT_ROWS + CAT_NAV);
    // La langue d'abord : en haut de l'écran, sans descendre toute la liste.
    // Le dernier argument de `on_cat` désigne l'action, pas la position.
    let lang = make_row(lv, page, "", None, (CAT_ROWS + 2) as u32, on_cat, false)?;
    set_static(lv, lang.name, i18n::lang_btn);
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

pub(super) fn build_downloads(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<DlUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    let log = make_label(&mut p, true)?;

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

pub(super) fn build_server(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<ServerUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    let state = make_label(&mut p, true)?;
    let url = make_label(&mut p, true)?;
    let log = make_label(&mut p, true)?;

    // État, IP:port, puis la ligne qui bascule le serveur (§13.1) ; le
    // journal du serveur est dessous.
    let toggle = make_row(lv, page, "", Some(""), 0, on_server_toggle, false)?;
    for h in [state, url, log] {
        if let Ok(mut l) = h.get_mut(lv) {
            l.set_width(pct(100));
        }
        set_font(lv, h, font::row());
    }
    text_color(lv, url, theme::DIM);
    set_hidden(lv, log, true);
    row_icon(lv, &toggle, Icon::Server);
    Ok(ServerUi { state, url, log, rows: vec![toggle] })
}

pub(super) fn build_system(lv: &mut Lvgl, page: &Handle<Obj>) -> Result<SysUi> {
    let mut p = gl(page.get_mut(lv))?;
    theme::page(&mut p);
    let info = make_label(&mut p, true)?;
    // Le journal est juste sous le statut : un message doit se voir sans
    // défiler ; « Éteindre » reste la dernière ligne de l'écran.
    let log = make_label(&mut p, true)?;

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
    set_static(lv, rows[SYS_LANG].name, i18n::lang_btn);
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
pub(super) fn panel_label(lv: &mut Lvgl, h: Handle<Label>, c: u32, f: Option<&'static lvgl_rust::Font>) {
    if let Ok(mut l) = h.get_mut(lv) {
        l.set_width(pct(100));
        l.set_style_text_align(TextAlign::CENTER, Part::MAIN);
    }
    text_color(lv, h, c);
    set_font(lv, h, f);
}

/// Panneau « Éteindre la carte ? » : deux boutons, aucun accès direct à
/// `Cmd::PowerOff` depuis l'écran (§13.1).
pub(super) fn build_confirm(lv: &mut Lvgl, root: Handle<Obj>) -> Result<ConfirmUi> {
    let mut p = gl(root.get_mut(lv))?;
    let title = make_label(&mut p, false)?;
    let body = make_label(&mut p, true)?;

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
pub(super) fn build_password(lv: &mut Lvgl, root: Handle<Obj>) -> Result<PwUi> {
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
