//! Style visuel : **seul endroit** où les couleurs sont définies (§10.2).
//! Palette « Famicom » partagée avec les applications sœurs : cadre rouge,
//! coins jaunes, texte crème.
//!
//! Structure d'écran imposée par la famille (§13.1) :
//!
//! ```text
//! ┌─────────────────────────────┐
//! │ • ZeroKiwix         info   │  barre de titre (BAR_H)
//! ├─────────────────────────────┤
//! │ ▶ ligne sélectionnée       │  contenu (défile)
//! │   ligne                    │
//! ├─────────────────────────────┤
//! │ [F/X] déplacer [Entrée] …  │  pastilles de touches (FOOT_H)
//! └─────────────────────────────┘
//! ```
//!
//! Les créations se font sous l'emprunt `ObjMut` de l'écran ; les styles,
//! eux, ne sont accessibles que par `ObjMut`, donc via le handle **une fois
//! l'emprunt relâché** — d'où les paires `create_*` / `style_*`.

use anyhow::{Result, anyhow};
use lvgl_rust::enums::{Align, BorderSide, FlexAlign, FlexFlow, Part, State, TextAlign};
use lvgl_rust::functions::pct;
use lvgl_rust::color;
use lvgl_rust::widgets::{Button, Label, TextArea};
use lvgl_rust::{Handle, Obj, Widget, WidgetExt, sys};

// ---------------------------------------------------------------------------
// Palette « Famicom » de la famille (valeurs de `zerotier`, MIT) ; le rose du
// logo reste réservé à l'icône du lanceur.
// ---------------------------------------------------------------------------

/// Fond d'écran.
pub const BACKGROUND: u32 = 0x101014;
/// Lignes, panneaux, fond des pastilles.
pub const SURFACE: u32 = 0x1a1518;
/// Fond de la barre de titre et des pastilles.
pub const BAR: u32 = 0x0b0b10;
/// Filets fins et cadre des tuiles au repos.
pub const BORDER: u32 = 0x4a3a3c;
/// Texte courant.
pub const TEXT: u32 = 0xf1ebd8;
/// Cadre crème des pastilles de touches.
pub const CREAM: u32 = 0xece6d3;
/// Rouge : cadre d'écran, filets et sélection.
pub const ACCENT: u32 = 0xc8202f;
/// Rouge sombre (ombres des icônes).
pub const DARK_RED: u32 = 0x6b2a30;
/// Jaune : titres de démo, informations et coins du cadre.
pub const PRIMARY: u32 = 0xf3c93a;
/// Avertissement.
pub const WARN: u32 = 0xff8a4d;
/// Succès.
pub const OK: u32 = 0x7fd48a;
/// Erreur.
pub const ERROR: u32 = 0xe88080;
/// Texte secondaire (valeurs à droite, pastilles).
pub const DIM: u32 = 0xa79f8e;
/// Bleu des icônes.
pub const ICON_BLUE: u32 = 0x3d63d8;
/// Écrans « démo » (aide, téléchargements) : nuit et ombres.
pub const SHOW_NIGHT: u32 = 0x05060c;
pub const SHOW_SHADOW: u32 = 0x000000;
/// Fond de la ligne sélectionnée (§13.1 règle 3).
pub const SELECTED_ROW: u32 = 0x2a1417;

// ---------------------------------------------------------------------------
// Géométrie (constantes zeromount : INSET 4, BAR_H 18, FOOT_H 18, ROW_H 18)
// ---------------------------------------------------------------------------

/// Largeur de l'écran de la carte.
pub const SCREEN_W: i32 = 320;
/// Hauteur de l'écran de la carte.
pub const SCREEN_H: i32 = 170;
/// Marge de la bordure d'écran.
pub const INSET: i32 = 4;
/// Hauteur de la barre de titre.
pub const BAR_H: i32 = 18;
/// Hauteur du bandeau de pastilles.
pub const FOOT_H: i32 = 18;
/// Hauteur d'une ligne de liste.
pub const ROW_H: i32 = 18;
/// Largeur utile (entre les marges).
pub const INNER_W: i32 = SCREEN_W - 2 * INSET;
/// Côté d'un coin du cadre.
pub const CORNER: i32 = 3;
/// Y du haut de la zone de contenu.
pub const CONTENT_TOP: i32 = INSET + BAR_H; // 22
/// Hauteur de la zone de contenu.
pub const CONTENT_H: i32 = SCREEN_H - INSET - FOOT_H - CONTENT_TOP; // 126
/// Y du haut du bandeau de pastilles.
pub const FOOT_TOP: i32 = SCREEN_H - INSET - FOOT_H; // 148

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
// Écran, barre de titre, contenu, pastilles
// ---------------------------------------------------------------------------

/// Pose le fond, la couleur de texte et la police sur l'écran actif.
///
/// `font` est hérité par tous les widgets enfants : une seule application
/// suffit (le thème LVGL ne définit jamais `text_font`).
pub fn apply(screen: &mut lvgl_rust::ObjMut<'_, Obj>, font: Option<&'static lvgl_rust::Font>) {
    screen.set_style_bg_color(color::hex(BACKGROUND), Part::MAIN);
    screen.set_style_bg_opa(255, Part::MAIN);
    screen.set_style_text_color(color::hex(TEXT), Part::MAIN);
    if let Some(f) = font {
        screen.set_style_text_font(f, Part::MAIN);
    }
    // L'écran ne défile pas : tout est positionné à la main (§13.1).
    screen.view().set_scrollbar_mode(lvgl_rust::enums::ScrollbarMode::OFF);
}

/// Crée la barre de titre (vide) en haut d'écran.
pub fn title_bar(screen: &mut lvgl_rust::ObjMut<'_, Obj>) -> Result<Handle<Obj>> {
    let o = gl(Obj::create(screen))?;
    Ok(gl(o.handle())?)
}

/// Style de la barre de titre : surface, filet accent en bas, ligne horizontale.
pub fn style_title_bar(o: &mut lvgl_rust::ObjMut<'_, Obj>) {
    o.set_pos(INSET, INSET);
    o.set_size(INNER_W, BAR_H);
    o.set_style_bg_color(color::hex(BAR), Part::MAIN);
    o.set_style_bg_opa(255, Part::MAIN);
    o.set_style_border_width(1, Part::MAIN);
    o.set_style_border_side(BorderSide::BOTTOM, Part::MAIN);
    o.set_style_border_color(color::hex(ACCENT), Part::MAIN);
    o.set_style_radius(0, Part::MAIN);
    o.set_style_shadow_opa(0, Part::MAIN);
    o.set_style_pad_hor(4, Part::MAIN);
    o.set_flex_flow(FlexFlow::ROW);
    o.set_flex_align(FlexAlign::START, FlexAlign::CENTER, FlexAlign::CENTER);
    o.view().set_scrollbar_mode(lvgl_rust::enums::ScrollbarMode::OFF);
}

/// Crée la zone de contenu (les pages en sont des enfants).
pub fn content(screen: &mut lvgl_rust::ObjMut<'_, Obj>) -> Result<Handle<Obj>> {
    let o = gl(Obj::create(screen))?;
    Ok(gl(o.handle())?)
}

/// Style de la zone de contenu : rectangle utile entre barre et pastilles.
pub fn style_content(o: &mut lvgl_rust::ObjMut<'_, Obj>) {
    o.set_pos(INSET, CONTENT_TOP);
    o.set_size(INNER_W, CONTENT_H);
    o.set_style_bg_color(color::hex(BACKGROUND), Part::MAIN);
    o.set_style_bg_opa(255, Part::MAIN);
    o.set_style_border_width(0, Part::MAIN);
    o.set_style_radius(0, Part::MAIN);
    o.set_style_pad_all(0, Part::MAIN);
    o.view().set_scrollbar_mode(lvgl_rust::enums::ScrollbarMode::OFF);
}

/// Crée le bandeau de pastilles en bas d'écran (vide).
pub fn footer(screen: &mut lvgl_rust::ObjMut<'_, Obj>) -> Result<Handle<Obj>> {
    let o = gl(Obj::create(screen))?;
    Ok(gl(o.handle())?)
}

/// Style du bandeau : fond BAR, filet BORDER en haut.
pub fn style_footer(o: &mut lvgl_rust::ObjMut<'_, Obj>) {
    o.set_pos(INSET, FOOT_TOP);
    o.set_size(INNER_W, FOOT_H);
    o.set_style_bg_color(color::hex(BAR), Part::MAIN);
    o.set_style_bg_opa(255, Part::MAIN);
    o.set_style_border_width(1, Part::MAIN);
    o.set_style_border_side(BorderSide::TOP, Part::MAIN);
    o.set_style_border_color(color::hex(BORDER), Part::MAIN);
    o.set_style_radius(0, Part::MAIN);
    o.set_style_shadow_opa(0, Part::MAIN);
    o.set_flex_flow(FlexFlow::ROW);
    o.set_flex_align(FlexAlign::START, FlexAlign::CENTER, FlexAlign::CENTER);
    o.set_style_pad_hor(5, Part::MAIN);
    o.set_style_pad_column(4, Part::MAIN);
    o.view().set_scrollbar_mode(lvgl_rust::enums::ScrollbarMode::OFF);
}

/// Style d'une pastille de touche (encadrée crème, comme `widgets.rs`) :
/// s'applique à l'étiquette du **raccourci** seul (`F/X`, `Entrée`…), le
/// mot qui suit reste en texte secondaire, comme dans la famille.
pub fn pill<W: Widget>(o: &mut lvgl_rust::ObjMut<'_, W>) {
    o.set_style_bg_color(color::hex(SURFACE), Part::MAIN);
    o.set_style_bg_opa(255, Part::MAIN);
    o.set_style_border_width(1, Part::MAIN);
    o.set_style_border_color(color::hex(CREAM), Part::MAIN);
    o.set_style_radius(2, Part::MAIN);
    o.set_style_shadow_opa(0, Part::MAIN);
    o.set_style_pad_hor(3, Part::MAIN);
    o.set_style_pad_ver(0, Part::MAIN);
}

// ---------------------------------------------------------------------------
// Cadre d'écran et tuiles de l'accueil
// ---------------------------------------------------------------------------

/// Cadre rouge autour de l'écran, posé par-dessus le fond.
pub fn style_frame(o: &mut lvgl_rust::ObjMut<'_, Obj>) {
    o.set_pos(0, 0);
    o.set_size(SCREEN_W, SCREEN_H);
    o.set_style_bg_opa(0, Part::MAIN);
    o.set_style_border_width(2, Part::MAIN);
    o.set_style_border_color(color::hex(ACCENT), Part::MAIN);
    o.set_style_radius(0, Part::MAIN);
    o.set_style_shadow_opa(0, Part::MAIN);
    o.set_style_pad_all(0, Part::MAIN);
    o.view().set_scrollbar_mode(lvgl_rust::enums::ScrollbarMode::OFF);
}

/// Pixel jaune d'un coin du cadre.
pub fn style_corner(o: &mut lvgl_rust::ObjMut<'_, Obj>, x: i32, y: i32) {
    o.set_pos(x, y);
    o.set_size(CORNER, CORNER);
    o.set_style_bg_color(color::hex(PRIMARY), Part::MAIN);
    o.set_style_bg_opa(255, Part::MAIN);
    o.set_style_border_width(0, Part::MAIN);
    o.set_style_radius(0, Part::MAIN);
    o.set_style_shadow_opa(0, Part::MAIN);
}

/// Tuile de l'accueil : cadre discret au repos, rouge quand elle a le focus.
pub fn tile(b: &mut lvgl_rust::ObjMut<'_, Button>) {
    b.set_style_bg_color(color::hex(SURFACE), Part::MAIN);
    b.set_style_bg_opa(255, Part::MAIN);
    b.set_style_border_width(2, Part::MAIN);
    b.set_style_border_color(color::hex(BORDER), Part::MAIN);
    b.set_style_radius(2, Part::MAIN);
    b.set_style_shadow_opa(0, Part::MAIN);
    b.set_style_text_color(color::hex(DIM), Part::MAIN);
    b.set_style_pad_all(0, Part::MAIN);
    for sel in [Part::MAIN | State::FOCUSED, Part::MAIN | State::FOCUS_KEY] {
        b.set_style_bg_color(color::hex(SELECTED_ROW), sel);
        b.set_style_bg_opa(255, sel);
        b.set_style_border_width(2, sel);
        b.set_style_border_color(color::hex(ACCENT), sel);
        b.set_style_text_color(color::hex(TEXT), sel);
        b.set_style_outline_width(0, sel);
        b.set_style_outline_opa(0, sel);
        b.set_style_shadow_opa(0, sel);
    }
}

// ---------------------------------------------------------------------------
// Pages et lignes de liste
// ---------------------------------------------------------------------------

/// Mise en page d'une page : colonne de lignes, sans marge (le défilement
/// se fait à l'intérieur de la zone de contenu).
pub fn page(p: &mut lvgl_rust::ObjMut<'_, Obj>) {
    // Toutes les pages se superposent à l'intérieur de la zone de contenu :
    // seule la courante est démasquée (§13.1 règle 7).
    p.set_pos(0, 0);
    p.set_size(pct(100), pct(100));
    p.set_style_bg_color(color::hex(BACKGROUND), Part::MAIN);
    p.set_style_bg_opa(255, Part::MAIN);
    p.set_style_text_color(color::hex(TEXT), Part::MAIN);
    p.set_style_border_width(0, Part::MAIN);
    p.set_style_radius(0, Part::MAIN);
    p.set_style_pad_all(0, Part::MAIN);
    p.set_flex_flow(FlexFlow::COLUMN);
    p.set_flex_align(FlexAlign::START, FlexAlign::START, FlexAlign::START);
    p.set_style_pad_row(0, Part::MAIN);
    p.view().set_scrollbar_mode(lvgl_rust::enums::ScrollbarMode::OFF);
}

/// Style d'une ligne de liste (§13.1 règles 3 et 5) : fond transparent au
/// repos, `SELECTED_ROW` dès que la ligne a le focus, **ni arrondi, ni
/// bordure, ni ombre** (le thème LVGL clair en pose : tout est écrasé).
pub fn row(b: &mut lvgl_rust::ObjMut<'_, Button>) {
    b.set_style_bg_color(color::hex(SELECTED_ROW), Part::MAIN | State::FOCUSED);
    b.set_style_bg_opa(255, Part::MAIN | State::FOCUSED);
    b.set_style_bg_color(color::hex(SELECTED_ROW), Part::MAIN | State::FOCUS_KEY);
    b.set_style_bg_opa(255, Part::MAIN | State::FOCUS_KEY);
    b.set_style_bg_opa(0, Part::MAIN);
    b.set_style_border_width(0, Part::MAIN);
    b.set_style_radius(0, Part::MAIN);
    b.set_style_shadow_opa(0, Part::MAIN);
    // Le thème par défaut pose sa « ligne de focus » bleue sur FOCUS_KEY
    // (outline 3 px) : elle est écrasée ici, à état exact, sinon elle bat
    // les styles d'état 0 (§13.1 règle 5 : aucun contour standard).
    for sel in [Part::MAIN | State::FOCUSED, Part::MAIN | State::FOCUS_KEY] {
        b.set_style_outline_width(0, sel);
        b.set_style_outline_opa(0, sel);
        b.set_style_border_width(0, sel);
        b.set_style_radius(0, sel);
        b.set_style_shadow_opa(0, sel);
    }
    b.set_style_text_color(color::hex(TEXT), Part::MAIN);
    b.set_style_text_align(TextAlign::LEFT, Part::MAIN);
    b.set_flex_flow(FlexFlow::ROW);
    b.set_flex_align(FlexAlign::START, FlexAlign::CENTER, FlexAlign::CENTER);
    b.set_style_pad_hor(4, Part::MAIN);
    b.set_style_pad_ver(0, Part::MAIN);
    b.set_height(ROW_H);
    b.set_width(pct(100));
}

/// Marqueur triangulaire de sélection (§13.1 règle 3) : colonne fixe de
/// 10 px, vide au repos — la largeur ne bouge donc jamais au changement de
/// focus.
pub fn marker(l: &mut lvgl_rust::ObjMut<'_, Label>) {
    l.set_width(10);
    l.set_style_text_color(color::hex(ACCENT), Part::MAIN);
    l.set_style_text_align(TextAlign::LEFT, Part::MAIN);
    l.set_style_pad_hor(0, Part::MAIN);
}

/// Valeur à droite d'une ligne (taille, état) : texte secondaire.
pub fn value_label(l: &mut lvgl_rust::ObjMut<'_, Label>) {
    l.set_style_text_color(color::hex(DIM), Part::MAIN);
    l.set_style_text_align(TextAlign::RIGHT, Part::MAIN);
}

/// Champ de texte : le thème par défaut y pose son style clair (fond
/// blanc, texte noir) — on le remet dans la palette (§10.2).
pub fn style_input(t: &mut lvgl_rust::ObjMut<'_, TextArea>) {
    t.set_style_bg_color(color::hex(SURFACE), Part::MAIN);
    t.set_style_bg_opa(255, Part::MAIN);
    t.set_style_text_color(color::hex(TEXT), Part::MAIN);
    t.set_style_border_color(color::hex(ACCENT), Part::MAIN);
    t.set_style_border_width(1, Part::MAIN);
    t.set_style_radius(2, Part::MAIN);
    t.set_style_pad_hor(6, Part::MAIN);
    t.set_style_pad_ver(3, Part::MAIN);
    t.set_style_shadow_opa(0, Part::MAIN);
}

// ---------------------------------------------------------------------------
// Surcouches flottantes (aide, confirmation, mot de passe)
// ---------------------------------------------------------------------------

/// Crée un panneau flottant centré (aide, confirmation), **masqué** au
/// départ : un objet caché est ignoré par la navigation au clavier.
/// À styler avec [`style_panel`] une fois l'emprunt de l'écran relâché.
pub fn panel(screen: &mut lvgl_rust::ObjMut<'_, Obj>) -> Result<Handle<Obj>> {
    let p = gl(Obj::create(screen))?;
    // Rend l'objet flottant : ni dans la mise en page, ni dans le
    // défilement du parent — il reste collé à l'écran, au-dessus du contenu.
    floating(&p);
    Ok(gl(p.handle())?)
}

/// Style d'un panneau flottant.
pub fn style_panel(p: &mut lvgl_rust::ObjMut<'_, Obj>) {
    p.set_size(300, pct(72));
    p.align(Align::CENTER, 0, 0);
    p.set_style_bg_color(color::hex(SURFACE), Part::MAIN);
    p.set_style_bg_opa(255, Part::MAIN);
    p.set_style_border_color(color::hex(ACCENT), Part::MAIN);
    p.set_style_border_width(1, Part::MAIN);
    p.set_style_radius(2, Part::MAIN);
    p.set_style_pad_all(6, Part::MAIN);
    p.set_flex_flow(FlexFlow::COLUMN);
    p.set_flex_align(FlexAlign::START, FlexAlign::CENTER, FlexAlign::CENTER);
    p.set_style_pad_row(4, Part::MAIN);
    p.set_hidden(true);
}
