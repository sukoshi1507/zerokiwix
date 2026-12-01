//! Style visuel « Famicom » : **seul endroit** où les couleurs sont
//! définies (§10.2). Tout le reste du code inclut ce module.
//!
//! Structure d'écran imposée par la famille, reproduite ici :
//!
//! ```text
//! ┌─────────────────────────────┐
//! │ titre                       │  haut
//! ├─────────────────────────────┤
//! │ liste / contenu             │  milieu (défile)
//! ├─────────────────────────────┤
//! │ [Enter] valider  [Esc] …    │  bandeau d'aide, bas
//! └─────────────────────────────┘
//! ```
//!
//! Les créations se font sous l'emprunt `ObjMut` de l'écran ; les styles,
//! eux, ne sont accessibles que par `ObjMut`, donc via le handle **une fois
//! l'emprunt relâché** — d'où les paires `create_*` / `style_*`.

use anyhow::{Result, anyhow};
use lvgl_rust::enums::{Align, FlexAlign, FlexFlow, Part, TextAlign};
use lvgl_rust::functions::pct;
use lvgl_rust::color;
use lvgl_rust::widgets::{Label, TextArea};
use lvgl_rust::{Handle, Obj, Widget, WidgetExt, sys};

// ---------------------------------------------------------------------------
// Palette (valeurs lues dans `../zeromount/…/style.rs`, primaire = logo §10.1)
// ---------------------------------------------------------------------------

/// Texte courant.
pub const TEXT: u32 = 0xe9eef7;
/// Liens, sélection, éléments actifs.
pub const ACCENT: u32 = 0x3d9bff;
/// Primaire : couleur du logo ZeroStack (couche rose `#ff5fa2`, §10.1).
pub const PRIMARY: u32 = 0xff5fa2;
/// Avertissement.
pub const WARN: u32 = 0xff8a4d;
/// Succès.
pub const OK: u32 = 0x7fd48a;
/// Erreur.
pub const ERROR: u32 = 0xe88080;
/// Fond d'écran.
pub const BG: u32 = 0x0d1017;
/// Panneaux, bandeau d'aide, fond des boutons.
pub const SURFACE: u32 = 0x1b2130;
/// Texte secondaire (bandeau d'aide, aides).
pub const MUTED: u32 = 0x8d95a7;

/// Hauteur réservée au bandeau d'aide en bas d'écran.
/// Hauteur du bandeau d'aide, en marge basse des pages : c'est la
/// **vraie** hauteur du bandeau (texte 20 + `pad_ver` 2×2 + bordure 1×2).
/// Trop petit, le contenu des pages passe **sous** le bandeau et devient
/// inaccessible au clavier (le scroll s'arrête 10 px trop tôt).
pub const HELP_H: i32 = 26;

// ---------------------------------------------------------------------------
// Petits utilitaires
// ---------------------------------------------------------------------------

/// Convertit une erreur LVGL en `anyhow` (LVGL n'implémente pas `Error`).
fn gl<T>(r: std::result::Result<T, lvgl_rust::Error>) -> Result<T> {
    r.map_err(|e| anyhow!("lvgl: {e:?}"))
}

/// Rend un objet flottant : ni dans la mise en page, ni dans le défilement
/// du parent — il reste collé à l'écran, au-dessus du contenu.
fn floating(o: &Obj) {
    unsafe {
        sys::lv_obj_set_floating(o.as_ptr(), true);
    }
}

// ---------------------------------------------------------------------------
// Écran
// ---------------------------------------------------------------------------

/// Pose le fond, la couleur de texte et la police sur l'écran actif.
///
/// `font` est hérité par tous les widgets enfants : une seule application
/// suffit (le thème LVGL ne définit jamais `text_font`).
pub fn apply(screen: &mut lvgl_rust::ObjMut<'_, Obj>, font: Option<&'static lvgl_rust::Font>) {
    screen.set_style_bg_color(color::hex(BG), Part::MAIN);
    screen.set_style_bg_opa(255, Part::MAIN);
    screen.set_style_text_color(color::hex(TEXT), Part::MAIN);
    if let Some(f) = font {
        screen.set_style_text_font(f, Part::MAIN);
    }
}

/// Style commun à tous les boutons (appelé par `button_label`).
pub fn button<W: Widget>(b: &mut lvgl_rust::ObjMut<'_, W>) {
    b.set_style_bg_color(color::hex(SURFACE), Part::MAIN);
    b.set_style_bg_opa(255, Part::MAIN);
    b.set_style_border_color(color::hex(ACCENT), Part::MAIN);
    b.set_style_border_width(1, Part::MAIN);
    b.set_style_radius(4, Part::MAIN);
    b.set_style_pad_hor(6, Part::MAIN);
    b.set_style_pad_ver(3, Part::MAIN);
    b.set_style_text_color(color::hex(TEXT), Part::MAIN);
    b.set_style_text_align(TextAlign::CENTER, Part::MAIN);
    // LVGL est compilé en thème **clair** (`LV_THEME_DEFAULT_DARK 0`) :
    // `styles.btn` y pose une ombre grise (#9E9E9E, opa 50 %, décalée de
    // 3 px vers le bas). Sur notre fond sombre elle se lit comme une
    // barre grise parasite sous chaque bouton — 2 px au ras du bouton,
    // là où doit se trouver la barre de progression des téléchargements.
    b.set_style_shadow_opa(0, Part::MAIN);
}

/// Barre de progression (page Téléchargements) : piste sombre, indicateur
/// en accent (§10.2). Sans cela, le thème clair par défaut pose sa piste
/// bleu primaire en opacité faible et son rayon « circle ».
pub fn bar<W: Widget>(b: &mut lvgl_rust::ObjMut<'_, W>) {
    b.set_style_bg_color(color::hex(BG), Part::MAIN);
    b.set_style_bg_opa(255, Part::MAIN);
    b.set_style_bg_color(color::hex(ACCENT), Part::INDICATOR);
    b.set_style_bg_opa(255, Part::INDICATOR);
    b.set_style_radius(2, Part::MAIN);
    b.set_style_radius(2, Part::INDICATOR);
    b.set_style_border_width(0, Part::MAIN);
    b.set_style_shadow_opa(0, Part::MAIN);
}

/// Mise en page commune d'une page d'onglet : colonne, avec une marge basse
/// qui laisse voir le bandeau d'aide.
pub fn page(p: &mut lvgl_rust::ObjMut<'_, Obj>) {
    // Fond sombre **en style local** : le thème par défaut finit par poser
    // son style `card` (blanc) sur un `lv_obj` nu, il faut l'écraser ici.
    p.set_style_bg_color(color::hex(BG), Part::MAIN);
    p.set_style_bg_opa(255, Part::MAIN);
    // Texte clair **en style local** aussi : le thème par défaut pose
    // `styles->scr` (texte gris `#424942`) sur le TabView **lui-même**, et
    // les pages n'ajoutent aucun style de texte — sans cet écrasement, tous
    // les titres et libellés de la page hériteraient de ce gris.
    p.set_style_text_color(color::hex(TEXT), Part::MAIN);
    p.set_flex_flow(FlexFlow::COLUMN);
    p.set_flex_align(FlexAlign::START, FlexAlign::START, FlexAlign::START);
    p.set_style_pad_all(4, Part::MAIN);
    p.set_style_pad_row(3, Part::MAIN);
    p.set_style_pad_bottom(HELP_H, Part::MAIN);
}

/// Fonce le TabView, sa barre d'onglets et ses boutons (§10.2), et y pose
/// **notre police** (§10.3) : le thème LVGL par défaut y pose ses styles
/// clairs — `scr` (blanc **et** `text_font = Montserrat`, ASCII seul, d'où
/// le tofu sur les accents) sur le TabView, `bg_color_white` sur la barre.
///
/// À appeler **après** la création des onglets : les boutons doivent exister.
pub fn style_tabview(
    tv: &mut lvgl_rust::ObjMut<'_, lvgl_rust::widgets::TabView>,
    police: Option<&'static lvgl_rust::Font>,
) {
    tv.set_style_bg_color(color::hex(BG), Part::MAIN);
    tv.set_style_bg_opa(255, Part::MAIN);

    // SAFETY : le TabView a toujours deux enfants (barre = 0, contenu = 1)
    // tant que l'emprunt `tv` est vivant ; les styles locaux l'emportent sur
    // ceux du thème.
    unsafe {
        let ptr = tv.view().as_ptr();
        let bar = sys::lv_tabview_get_tab_bar(ptr);
        let cont = sys::lv_tabview_get_content(ptr);
        // Police locale sur tout le sous-arbre : sans ça, l'héritage remonte
        // au `text_font` du thème (Montserrat) et les accents restent en tofu.
        if let Some(f) = police {
            let fp = f.as_ptr();
            sys::lv_obj_set_style_text_font(ptr, fp, 0);
            if !bar.is_null() {
                sys::lv_obj_set_style_text_font(bar, fp, 0);
            }
            if !cont.is_null() {
                sys::lv_obj_set_style_text_font(cont, fp, 0);
            }
        }
        if !cont.is_null() {
            // Zone de contenu : les pages sont transparentes, elles doivent
            // reposer sur le fond sombre, pas sur le blanc du thème.
            sys::lv_obj_set_style_bg_color(cont, color::hex(BG), 0);
            sys::lv_obj_set_style_bg_opa(cont, 255, 0);
        }
        if !bar.is_null() {
            sys::lv_obj_set_style_bg_color(bar, color::hex(SURFACE), 0);
            sys::lv_obj_set_style_bg_opa(bar, 255, 0);
            // Boutons de la barre : surface par défaut, accent sur l'actif.
            let checked = sys::lv_state_t_LV_STATE_CHECKED as u32;
            let mut i = 0_i32;
            loop {
                let btn = sys::lv_obj_get_child(bar, i);
                if btn.is_null() {
                    break;
                }
                sys::lv_obj_set_style_bg_color(btn, color::hex(SURFACE), 0);
                sys::lv_obj_set_style_bg_opa(btn, 255, 0);
                sys::lv_obj_set_style_text_color(btn, color::hex(TEXT), 0);
                sys::lv_obj_set_style_bg_color(btn, color::hex(ACCENT), checked);
                sys::lv_obj_set_style_bg_opa(btn, 255, checked);
                // Texte aussi en état CHECKED : le thème pose sa couleur
                // `color_primary` (bleu palette) **spécifique à l'état**, qui
                // l'emporte sur notre couleur générique — le libellé de
                // l'onglet actif disparaissait sur le fond accent.
                sys::lv_obj_set_style_text_color(btn, color::hex(TEXT), checked);
                i += 1;
            }
        }
    }
}

/// Champ de texte (recherche) : le thème par défaut y pose son style clair
/// (fond blanc, texte noir) — on le remet dans la palette (§10.2).
pub fn style_input(t: &mut lvgl_rust::ObjMut<'_, TextArea>) {
    t.set_style_bg_color(color::hex(SURFACE), Part::MAIN);
    t.set_style_bg_opa(255, Part::MAIN);
    t.set_style_text_color(color::hex(TEXT), Part::MAIN);
    t.set_style_border_color(color::hex(ACCENT), Part::MAIN);
    t.set_style_border_width(1, Part::MAIN);
    t.set_style_radius(4, Part::MAIN);
    t.set_style_pad_hor(6, Part::MAIN);
    t.set_style_pad_ver(3, Part::MAIN);
}

/// Ligne de téléchargement (conteneur) : même traitement que le champ.
pub fn style_row(r: &mut lvgl_rust::ObjMut<'_, Obj>) {
    r.set_style_bg_color(color::hex(SURFACE), Part::MAIN);
    r.set_style_bg_opa(255, Part::MAIN);
    r.set_style_border_color(color::hex(ACCENT), Part::MAIN);
    r.set_style_border_width(1, Part::MAIN);
    r.set_style_radius(4, Part::MAIN);
}

/// Conteneur nu (rangée d'actions, colonnes du catalogue) : efface la
/// « carte » **blanche** et ses marges que le thème par défaut pose sur un
/// `lv_obj` — sans ce nettoyage, elle recouvre la page et masque le reste.
pub fn style_container(r: &mut lvgl_rust::ObjMut<'_, Obj>) {
    r.set_style_bg_color(color::hex(BG), Part::MAIN);
    r.set_style_bg_opa(255, Part::MAIN);
    r.set_style_border_width(0, Part::MAIN);
    r.set_style_radius(0, Part::MAIN);
    r.set_style_pad_all(0, Part::MAIN);
}

// ---------------------------------------------------------------------------
// Bandeau d'aide (bas d'écran) et panneaux flottants
// ---------------------------------------------------------------------------

/// Crée le bandeau d'aide en bas d'écran (vide) ; à styler avec
/// [`style_help_bar`] puis remplir avec `label_text`.
pub fn help_bar(screen: &mut lvgl_rust::ObjMut<'_, Obj>) -> Result<Handle<Label>> {
    let label = gl(Label::create(screen))?;
    floating(label);
    Ok(gl(label.handle())?)
}

/// Style du bandeau d'aide : pleine largeur, collé en bas, texte secondaire.
pub fn style_help_bar(l: &mut lvgl_rust::ObjMut<'_, Label>) {
    l.set_width(pct(100));
    l.align(Align::BOTTOM_MID, 0, 0);
    l.set_style_bg_color(color::hex(SURFACE), Part::MAIN);
    l.set_style_bg_opa(255, Part::MAIN);
    l.set_style_border_color(color::hex(PRIMARY), Part::MAIN);
    l.set_style_border_width(1, Part::MAIN);
    l.set_style_text_color(color::hex(MUTED), Part::MAIN);
    l.set_style_text_align(TextAlign::CENTER, Part::MAIN);
    l.set_style_pad_hor(4, Part::MAIN);
    l.set_style_pad_ver(2, Part::MAIN);
}

/// Crée un panneau flottant centré (aide, confirmation), **masqué** au
/// départ : un objet caché est ignoré par la navigation au clavier.
/// À styler avec [`style_panel`] une fois l'emprunt de l'écran relâché.
pub fn panel(screen: &mut lvgl_rust::ObjMut<'_, Obj>) -> Result<Handle<Obj>> {
    let p = gl(Obj::create(screen))?;
    floating(p);
    Ok(gl(p.handle())?)
}

/// Style d'un panneau flottant.
pub fn style_panel(p: &mut lvgl_rust::ObjMut<'_, Obj>) {
    p.set_size(300, pct(72));
    p.align(Align::CENTER, 0, 0);
    p.set_style_bg_color(color::hex(SURFACE), Part::MAIN);
    p.set_style_bg_opa(255, Part::MAIN);
    p.set_style_border_color(color::hex(PRIMARY), Part::MAIN);
    p.set_style_border_width(1, Part::MAIN);
    p.set_style_radius(4, Part::MAIN);
    p.set_style_pad_all(6, Part::MAIN);
    p.set_flex_flow(FlexFlow::COLUMN);
    p.set_flex_align(FlexAlign::START, FlexAlign::CENTER, FlexAlign::CENTER);
    p.set_style_pad_row(4, Part::MAIN);
    p.set_hidden(true);
}
