//! Petits utilitaires LVGL et lignes de liste (boutons focalisables).

use super::*;

// ---------------------------------------------------------------------------
// Petits utilitaires LVGL
// ---------------------------------------------------------------------------

/// Convertit une erreur LVGL (qui n'implémente pas `Error`) en `anyhow`.
pub(super) fn gl<T>(r: std::result::Result<T, lvgl_rust::Error>) -> Result<T> {
    r.map_err(|e| anyhow!("lvgl: {e:?}"))
}

/// `CString` sans NUL interne (le texte vient de l'utilisateur ou d'un XML).
pub(super) fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "?")).unwrap_or_default()
}

pub(super) fn label_text(lv: &mut Lvgl, h: Handle<Label>, s: &str) {
    let Ok(l) = h.get(lv) else { return };
    // `lv_label_set_text` réalloue à chaque appel : on ne le fait que si le
    // texte change vraiment. Comparaison au texte complet de LVGL, quelle que
    // soit sa longueur (un tampon fixe ne verrait jamais « égal » au-delà).
    // SAFETY : étiquette vivante, sous le token ; le pointeur rendu reste
    // valide jusqu'au prochain appel LVGL, et il est lu avant.
    let same = unsafe {
        let cur = sys::lv_label_get_text(l.as_ptr());
        !cur.is_null() && std::ffi::CStr::from_ptr(cur).to_bytes() == s.as_bytes()
    };
    if !same {
        l.set_text(Some(&cstr(s)));
    }
}

pub(super) fn set_hidden<W: Widget>(lv: &mut Lvgl, h: Handle<W>, hidden: bool) {
    if let Ok(mut o) = h.get_mut(lv) {
        // `lv_obj_set_hidden` est déjà un no-op si le flag est en place :
        // pas d'invalidation de layout inutile (§13.1 : appels à chaque frame).
        o.set_hidden(hidden);
    }
}

/// Étiquette de largeur pleine, tronquée par points de conduite.
pub(super) fn make_label(parent: &mut ObjMut<'_, Obj>, dots: bool) -> Result<Handle<Label>> {
    let l = gl(Label::create(parent))?;
    if dots {
        l.set_long_mode(LabelLongMode::DOTS);
    }
    gl(l.handle())
}

/// Pose la police d'une étiquette.
pub(super) fn set_font(lv: &mut Lvgl, h: Handle<Label>, f: Option<&'static lvgl_rust::Font>) {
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
pub(super) fn text_color(lv: &mut Lvgl, h: Handle<Label>, c: u32) {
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
/// Un texte fixe : l'étiquette et la fonction qui le donne dans la langue courante.
type StaticText = (Handle<Label>, fn() -> String);
static STATIC_LABELS: Mutex<Vec<StaticText>> = Mutex::new(Vec::new());

/// Pose le texte d'une étiquette et l'inscrit au registre de langue.
pub(super) fn set_static(lv: &mut Lvgl, h: Handle<Label>, f: fn() -> String) {
    label_text(lv, h, &f());
    if let Ok(mut v) = STATIC_LABELS.lock() {
        v.retain(|(x, _)| *x != h);
        v.push((h, f));
    }
}

/// Applique la langue courante à tout ce qui porte un texte fixe :
/// pastilles, placeholder et registre [`STATIC_LABELS`]. Sans effet si la
/// langue n'a pas bougé.
pub(super) fn sync_language(lv: &mut Lvgl, ui: &Ui) {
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
// Lignes de liste : bouton + marqueur ▶ + libellé (+ colonne ✓ / valeur)
// ---------------------------------------------------------------------------

/// Une ligne d'écran : focalisable, Échap = retour (§13.1 règle 6).
///
/// `page` est repassé à chaque appel (et non l'emprunt de la page) : les
/// emprunts LVGL sur le token ne doivent jamais se chevaucher.
pub(super) fn make_row<F>(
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

    Ok(Row { btn: btn.upcast(), marker: Some(marker), check: chk, name: name_h, value: Some(value_h) })
}

/// Une ligne de surcouche : pleine largeur, texte centré, sans marqueur ;
/// Échap referme la surcouche (`cancel`).
pub(super) fn make_prow<F, G>(lv: &mut Lvgl, panel: &Handle<Obj>, click: F, cancel: G) -> Result<Row>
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
pub(super) fn row_visible(lv: &Lvgl, r: &Row) -> bool {
    r.btn.get(lv).map(|o| !o.is_hidden()).unwrap_or(false)
}

/// Fait défiler la page jusqu'à l'objet focalisé (les listes sont plus
/// hautes que la zone de contenu, §13.1 règle 8).
pub(super) fn scroll_on_focus(lv: &Lvgl, h: Handle<Obj>) {
    if let Ok(o) = h.get(lv) {
        // SAFETY : objet vivant (vérifié ci-dessus).
        unsafe { sys::lv_obj_set_scroll_on_focus(o.as_ptr(), true) };
    }
}

/// Icône d'un écran, reprise dans la barre de titre.
pub(super) fn screen_icon(s: Screen) -> Icon {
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
pub(super) fn row_icon(lv: &mut Lvgl, r: &Row, icon: Icon) {
    let Ok(b) = r.btn.get(lv) else { return };
    // SAFETY : bouton vivant, sous le token.
    unsafe {
        let sprite = Sprite::new(b.as_ptr(), icon, 1);
        sys::lv_obj_move_to_index(sprite.ptr(), 1);
        sys::lv_obj_set_style_margin_right(sprite.ptr(), 4, 0);
    }
}

/// Une tuile de l'accueil : icône, nom, et une information en dessous.
pub(super) fn make_tile(lv: &mut Lvgl, page: &Handle<Obj>, i: usize, icon: Icon) -> Result<Row> {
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
