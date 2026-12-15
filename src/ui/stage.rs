//! Ce que les deux écrans « démo » (aide et téléchargements) partagent : le
//! canevas plein écran et ses pixels, les textes dessinés par LVGL, et la
//! bande-son (un seul morceau à la fois).

use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once};

use lvgl_rust::sys;
use zerostack_cardputer3d::chiptune::{self, Track};
use zerostack_cardputer3d::player::Player;
use zerostack_cardputer3d::rgb565::Rgb565;
use zerostack_cardputer3d::synth::RATE;
use zerostack_cardputer3d::Rgb;
use zerostack_cardputer3d::Surface;

use super::{font, theme};
use crate::music;

pub const W: i32 = 320;
pub const H: i32 = 170;

// --- Textes ----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Face {
    Big,
    Body,
    Row,
    Small,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    /// `x` est alors le bord droit.
    Right,
}

#[derive(Debug)]
pub struct Txt {
    pub s: String,
    /// Bord gauche, décalage du centre ou bord droit selon `align`.
    pub x: i32,
    pub y: i32,
    pub face: Face,
    pub color: Rgb,
    pub align: Align,
}

impl Txt {
    pub fn left(s: impl Into<String>, x: i32, y: i32, face: Face, color: Rgb) -> Txt {
        Txt { s: s.into(), x, y, face, color, align: Align::Left }
    }
    pub fn right(s: impl Into<String>, x: i32, y: i32, face: Face, color: Rgb) -> Txt {
        Txt { s: s.into(), x, y, face, color, align: Align::Right }
    }
    pub fn centred(s: impl Into<String>, y: i32, face: Face, color: Rgb) -> Txt {
        Txt { s: s.into(), x: 0, y, face, color, align: Align::Center }
    }
}

/// Texte centré avec une ombre d'un pixel, comme dans les intros.
pub fn shadowed(out: &mut Vec<Txt>, s: &str, y: i32, face: Face, color: Rgb) {
    out.push(Txt { x: 1, ..Txt::centred(s, y + 1, face, theme::SHOW_SHADOW) });
    out.push(Txt::centred(s, y, face, color));
}

fn font_ptr(face: Face) -> *const sys::lv_font_t {
    let f = match face {
        Face::Big => font::big(),
        Face::Body => font::ui(),
        Face::Row => font::row(),
        Face::Small => font::small(),
    };
    // SAFETY : `LV_FONT_DEFAULT` existe toujours.
    f.map_or_else(|| unsafe { sys::lv_font_get_default() }, |f| f.as_ptr())
}

/// Largeur d'une lettre dans la police `face`.
pub fn advance(face: Face) -> impl Fn(&str) -> i32 {
    let font = font_ptr(face);
    move |s: &str| {
        let code = s.chars().next().map_or(0, u32::from);
        // SAFETY : police vivante (elles durent autant que l'application).
        i32::from(unsafe { sys::lv_font_get_glyph_width(font, code, 0) })
    }
}

// --- Canevas ---------------------------------------------------------------

/// Un canevas plein écran sur la couche du dessus. Créé une fois, jamais
/// détruit.
#[derive(Clone, Copy)]
pub struct Canvas {
    obj: usize,
    pixels: usize,
}

impl Canvas {
    /// À appeler sous le token LVGL.
    pub fn new() -> Canvas {
        let pixels = Box::leak(vec![0u32; (W * H) as usize / 2].into_boxed_slice()).as_mut_ptr();
        // SAFETY : appels LVGL sous le token ; le tampon vit autant que
        // l'application et a la taille d'une image RGB565 de W×H.
        let obj = unsafe {
            let c = sys::lv_canvas_create(sys::lv_layer_top());
            sys::lv_canvas_set_buffer(c, pixels.cast(), W, H, sys::lv_color_format_t_LV_COLOR_FORMAT_RGB565);
            sys::lv_obj_set_pos(c, 0, 0);
            sys::lv_obj_set_hidden(c, true);
            c
        };
        Canvas { obj: obj as usize, pixels: pixels as usize }
    }

    pub fn ptr(self) -> *mut sys::lv_obj_t {
        self.obj as *mut _
    }

    pub fn set_visible(self, on: bool) {
        // SAFETY : canevas vivant, sous le token.
        unsafe { sys::lv_obj_set_hidden(self.ptr(), !on) };
    }

    /// Une image : `paint` remplit les pixels, puis les textes sont posés.
    pub fn frame(self, paint: impl FnOnce(&mut Rgb565<'_>), texts: &[Txt]) {
        // SAFETY : tampon de W×H `u16` ; LVGL ne le lit que pendant le rendu,
        // qui se fait sur ce même fil, après notre retour.
        let pixels = unsafe { std::slice::from_raw_parts_mut(self.pixels as *mut u16, (W * H) as usize) };
        let mut surface = Rgb565::new(pixels, W);
        paint(&mut surface);
        screen_frame(&mut surface);
        let strings: Vec<CString> =
            texts.iter().map(|t| CString::new(t.s.replace('\0', "")).unwrap_or_default()).collect();
        // SAFETY : canevas vivant ; les descripteurs et les chaînes vivent
        // jusqu'à `lv_canvas_finish_layer`, qui exécute le dessin.
        unsafe {
            let mut layer: sys::lv_layer_t = std::mem::zeroed();
            sys::lv_canvas_init_layer(self.ptr(), &mut layer);
            for (t, s) in texts.iter().zip(&strings) {
                let mut dsc: sys::lv_draw_label_dsc_t = std::mem::zeroed();
                sys::lv_draw_label_dsc_init(&mut dsc);
                dsc.font = font_ptr(t.face);
                dsc.color = sys::lv_color_hex(t.color);
                dsc.text = s.as_ptr();
                let (x1, x2, align) = match t.align {
                    Align::Left => (t.x, t.x + W, sys::lv_text_align_t_LV_TEXT_ALIGN_LEFT),
                    Align::Center => (t.x, t.x + W - 1, sys::lv_text_align_t_LV_TEXT_ALIGN_CENTER),
                    Align::Right => (t.x - W, t.x, sys::lv_text_align_t_LV_TEXT_ALIGN_RIGHT),
                };
                dsc.align = align as _;
                let area = sys::lv_area_t { x1, y1: t.y, x2, y2: t.y + 40 };
                sys::lv_draw_label(&mut layer, &dsc, &area);
            }
            sys::lv_canvas_finish_layer(self.ptr(), &mut layer);
            sys::lv_obj_invalidate(self.ptr());
        }
    }
}

/// Le cadre des écrans ordinaires, redessiné par-dessus les démos.
fn screen_frame<S: Surface>(c: &mut S) {
    const EDGE: i32 = 2;
    for (x, y, w, h) in [(0, 0, W, EDGE), (0, H - EDGE, W, EDGE), (0, 0, EDGE, H), (W - EDGE, 0, EDGE, H)] {
        c.fill_rect(x, y, w, h, theme::ACCENT);
    }
    let n = theme::CORNER;
    for (x, y) in [(0, 0), (W - n, 0), (0, H - n), (W - n, H - n)] {
        c.fill_rect(x, y, n, n, theme::PRIMARY);
    }
}

// --- Bande-son -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tune {
    /// Le morceau de démo de la famille, pour l'aide.
    Help,
    /// Le morceau de Zerokiwix, pour les téléchargements.
    Downloads,
}

impl Tune {
    pub fn pcm(self) -> &'static [i16] {
        match self {
            Tune::Help => chiptune::pcm(Track::Demo),
            Tune::Downloads => music::pcm(),
        }
    }
}

static READY: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
static RENDER: [Once; 2] = [Once::new(), Once::new()];
static MUTED: AtomicBool = AtomicBool::new(false);
/// Captures du mode démo (§10.9) : instant figé, aucun son.
static FROZEN: Mutex<Option<f32>> = Mutex::new(None);
static PLAYER: Mutex<Option<(Tune, Player)>> = Mutex::new(None);

/// Le morceau est calculé (sinon son calcul est lancé à côté : il prend un
/// moment sur le CM0).
pub fn ready(tune: Tune) -> bool {
    let i = tune as usize;
    if frozen().is_none() {
        RENDER[i].call_once(|| {
            std::thread::spawn(move || {
                tune.pcm();
                READY[i].store(true, Ordering::Release);
            });
        });
    }
    READY[i].load(Ordering::Acquire)
}

#[cfg(feature = "demo")]
pub fn freeze(t: f32) {
    if let Ok(mut f) = FROZEN.lock() {
        *f = Some(t);
    }
}

pub fn frozen() -> Option<f32> {
    FROZEN.lock().ok().and_then(|f| *f)
}

/// Touche M : coupe ou remet le son, pour les deux écrans.
pub fn toggle_mute() {
    MUTED.fetch_xor(true, Ordering::Relaxed);
}

/// Met la bande-son dans l'état voulu : `None` = silence. `offset` situe le
/// départ dans la boucle ; `restart` relance le même morceau (saut de scène).
pub fn sound(want: Option<Tune>, offset: f32, restart: bool) {
    let want = want.filter(|t| !MUTED.load(Ordering::Relaxed) && frozen().is_none() && ready(*t));
    let Ok(mut player) = PLAYER.lock() else { return };
    match want {
        None => *player = None,
        Some(t) if restart || player.as_ref().is_none_or(|(playing, _)| *playing != t) => {
            *player = None;
            *player = Some((t, Player::start(t.pcm(), RATE, offset)));
        }
        Some(_) => {}
    }
}

/// Un son est-il en cours ? (traces `ZK_DEBUG`)
pub fn playing() -> bool {
    PLAYER.lock().is_ok_and(|p| p.as_ref().is_some_and(|(_, p)| p.audible()))
}
