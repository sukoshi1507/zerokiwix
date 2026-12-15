//! Rafraîchissement : messages du backend puis rendu des données de l'écran courant ; diagnostics.

use super::*;

/// Texte et couleur de l'état d'un téléchargement.
pub(super) fn dl_status(d: &DlState) -> (String, u32) {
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
pub(super) fn dl_view(ui: &Ui) -> dlshow::View {
    let selected = ui.selection(Screen::Downloads);
    let mut view = dlshow::View { log: ui.log_text(Channel::Downloads), ..dlshow::View::default() };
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
    // Un message périmé disparaît tout seul, sans qu'aucun autre n'arrive.
    let expired = ui.expire_logs(Instant::now());
    if msgs.is_empty() && !expired {
        return;
    }
    for msg in msgs {
        match msg {
            state::UiMsg::Downloads(list) => {
                if let Ok(mut slots) = ui.slots.lock() {
                    *slots = list;
                }
            }
            state::UiMsg::Log(ch, s) => ui.set_log(ch, s),
            state::UiMsg::NeedPassword(err) => open_password(lv, &err),
            state::UiMsg::Changed => {}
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

/// Repeint l'écran **courant** (les autres le seront à leur ouverture, par
/// [`show_screen`]) : rien n'est recopié ni formaté pour une page cachée.
pub(super) fn render(lv: &mut Lvgl, ui: &Ui) {
    // Changement de langue éventuel (titres, placeholder, textes fixes).
    sync_language(lv, ui);
    update_title(lv, ui);
    match ui.current_screen() {
        Screen::Home => render_home(lv, ui),
        Screen::Library => render_library(lv, ui),
        Screen::Search => {}
        Screen::Catalog => render_catalog(lv, ui),
        Screen::Downloads => render_downloads(lv, ui),
        Screen::Server => render_server(lv, ui),
        Screen::System => render_system(lv, ui),
    }
}

/// Un journal : le texte, ou rien de visible quand il est vide.
pub(super) fn render_log(lv: &mut Lvgl, ui: &Ui, ch: Channel, label: Handle<Label>) {
    let log = ui.log_text(ch);
    label_text(lv, label, &log);
    set_hidden(lv, label, log.is_empty());
}

/// Accueil : sous chaque tuile, l'essentiel de son écran.
pub(super) fn render_home(lv: &mut Lvgl, ui: &Ui) {
    let files = LIBRARY.lock().map(|l| l.len()).unwrap_or(0);
    let pending = ui.slots.lock().map(|s| s.iter().filter(|d| !d.finished).count()).unwrap_or(0);
    let running = SERVER_RUNNING.load(Ordering::Relaxed);
    let mem = MEM_KB.load(Ordering::Relaxed) / 1024;
    let tiles = [
        (0, i18n::count_files(files), theme::PRIMARY),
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
}

/// Bibliothèque : nom + taille, ✓ si servi par le serveur.
pub(super) fn render_library(lv: &mut Lvgl, ui: &Ui) {
    let Ok(lib) = LIBRARY.lock() else { return };
    set_hidden(lv, ui.lib.empty, !lib.is_empty());
    for (i, r) in ui.lib.rows.iter().take(LIB_ROWS).enumerate() {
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
    drop(lib);
    render_log(lv, ui, Channel::Server, ui.lib.log);
}

/// Catalogue : titre + taille, pagination, langue.
pub(super) fn render_catalog(lv: &mut Lvgl, ui: &Ui) {
    let Ok(cat) = CATALOG.lock() else { return };
    let page = PAGE.load(Ordering::Relaxed) as usize;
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
}

/// Téléchargements : ligne 0 toujours visible.
pub(super) fn render_downloads(lv: &mut Lvgl, ui: &Ui) {
    if let Ok(slots) = ui.slots.lock() {
        for (i, r) in ui.dl.rows.iter().enumerate() {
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
    }
    render_log(lv, ui, Channel::Downloads, ui.dl.log);
}

/// Serveur : état, URL, ligne de bascule.
pub(super) fn render_server(lv: &mut Lvgl, ui: &Ui) {
    let running = SERVER_RUNNING.load(Ordering::Relaxed);
    label_text(lv, ui.server.state, i18n::server(running));
    text_color(lv, ui.server.state, if running { theme::OK } else { theme::DIM });
    set_hidden(lv, ui.server.url, !running);
    if running {
        let ip = IP.lock().map(|g| g.clone()).unwrap_or_default();
        label_text(lv, ui.server.url, &i18n::server_url(&ip, PORT.load(Ordering::Relaxed)));
    }
    let r = &ui.server.rows[0];
    label_text(lv, r.name, i18n::server_toggle(running));
    if let Some(v) = r.value {
        label_text(lv, v, i18n::onoff(running));
        text_color(lv, v, if running { theme::OK } else { theme::DIM });
    }
    render_log(lv, ui, Channel::Server, ui.server.log);
}

/// Système : Wi-Fi, point d'accès, « Éteindre » en dernier.
pub(super) fn render_system(lv: &mut Lvgl, ui: &Ui) {
    let mem = MEM_KB.load(Ordering::Relaxed) / 1024;
    let ip = IP.lock().map(|g| g.clone()).unwrap_or_default();
    let ip_disp = if ip.is_empty() { "—" } else { ip.as_str() };
    label_text(lv, ui.sys.info, &i18n::sys_info(mem, ip_disp));
    if let Ok(wifi) = WIFI_NETS.lock() {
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
    }
    render_log(lv, ui, Channel::System, ui.sys.log);
}

// ---------------------------------------------------------------------------
// Diagnostics (§10.9, `ZK_DEBUG`)
// ---------------------------------------------------------------------------

/// Pile d'écrans, contenu du groupe de focus et chemin de l'objet
/// focalisé — prouve que le groupe ne contient que l'écran courant.
pub fn diag_nav(lv: &Lvgl) {
    let pile: Vec<usize> =
        UI.get().and_then(|u| u.stack.lock().ok()).map(|s| s.iter().map(|x| x.idx()).collect()).unwrap_or_default();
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
    crate::zlog!("[zk] nav pile={pile:?} groupe={n} focus={adr} chemin={chemin:?} screen=({sx},{sy})");
}

/// Position réelle des lignes de l'écran Système **après** le calcul de
/// layout, pour vérifier qu'aucune n'est rognée par le bandeau.
#[cfg(feature = "demo")]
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
