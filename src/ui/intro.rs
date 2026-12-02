//! L'aide en **démo façon demoscene**, plein écran, avec sa musique.
//!
//! Les effets, la timeline et le synthétiseur chiptune viennent de la crate de
//! la famille `zerostack-cardputer3d` (tout est calculé : aucun échantillon,
//! aucune image). Ici : le montage des scènes, les textes (dessinés par LVGL
//! sur un canevas, donc dans les quatre langues) et les touches.
//!
//! 32 mesures à 150 bpm, la durée exacte du morceau, puis ça boucle :
//! les touches, le titre, le mode d'emploi, les touches encore, le salut.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use lvgl_rust::{Lvgl, sys};
use zerostack_cardputer3d::chiptune;
use zerostack_cardputer3d::demo::Timeline;
use zerostack_cardputer3d::demo::fx::{background, copper, fade, panel, wave_glyphs};
use zerostack_cardputer3d::demo::scope::scope;
use zerostack_cardputer3d::demo::tesseract::tesseract;
use zerostack_cardputer3d::demo::tunnel::Tunnel;
use zerostack_cardputer3d::Surface;

use super::stage::{self, Canvas, Face, H, Tune, Txt, W, shadowed};
use super::theme;
use crate::i18n;

/// Mesures de chaque scène (total : celui du morceau).
const SCENE_BARS: [u32; 5] = [8, 4, 8, 8, 4];
const TIMELINE: Timeline = Timeline::new(chiptune::BPM, &SCENE_BARS);
const S_KEYS: usize = 0;
const S_TITLE: usize = 1;
const S_STEPS: usize = 2;
const S_TUNNEL: usize = 3;
/// Environ 25 images par seconde : assez fluide, sans saturer le CM0.
const FRAME: Duration = Duration::from_millis(40);
const SCROLL_PX_PER_S: f32 = 55.0;

/// Les effets (tout sauf le texte) à l'instant `t`.
fn paint<S: Surface>(c: &mut S, tunnel: &Tunnel, t: f32) {
    let (scene, local) = TIMELINE.scene_at(t);
    let kick = TIMELINE.kick(t);
    match scene {
        S_KEYS | S_STEPS => {
            background(c, t, if scene == S_KEYS { 0.88 } else { 0.55 }, kick);
            panel(c, 12, 14, W - 24, 112, theme::PRIMARY);
        }
        S_TITLE => {
            background(c, t, 0.75, kick);
            tesseract(c, t, W / 2, 70, 46.0 + kick * 8.0, 0.9);
        }
        S_TUNNEL => {
            tunnel.draw(c, t, 0.9);
            panel(c, 12, 14, W - 24, 112, theme::SHOW_CYAN);
        }
        _ => {
            background(c, t, 0.12, kick);
            // Le morceau n'est calculé qu'à la demande : l'oscilloscope
            // attend qu'il soit prêt plutôt que de figer l'image.
            let pcm: &[i16] = if stage::ready(Tune::Help) { Tune::Help.pcm() } else { &[] };
            scope(c, pcm, chiptune::RATE, t, 20, 62, W - 40, 58, 0.5);
        }
    }
    copper(c, 0, 9, t);
    c.fill_rect(0, 153, W, H - 153, theme::SHOW_NIGHT);
    // Chaque scène sort du noir.
    fade(c, 1.0 - local / 0.35, theme::SHOW_SHADOW);
}

// --- Textes ----------------------------------------------------------------

/// Les textes de l'instant `t` ; `advance` mesure une lettre du défilant.
fn texts(t: f32, url: &str, advance: &dyn Fn(&str) -> i32) -> Vec<Txt> {
    let (scene, _) = TIMELINE.scene_at(t);
    let mut out = Vec::new();
    match scene {
        S_KEYS | S_TUNNEL => {
            shadowed(&mut out, i18n::help_title(), 20, Face::Body, theme::PRIMARY);
            for (i, line) in i18n::help_body().lines().enumerate() {
                shadowed(&mut out, line, 46 + i as i32 * 18, Face::Row, theme::TEXT);
            }
        }
        S_TITLE => {
            shadowed(&mut out, "ZEROKIWIX", 50, Face::Big, theme::PRIMARY);
            shadowed(&mut out, i18n::intro_tagline(), 108, Face::Body, theme::TEXT);
        }
        S_STEPS => {
            shadowed(&mut out, i18n::intro_how(), 20, Face::Body, theme::SHOW_CYAN);
            for (i, line) in i18n::intro_steps().lines().enumerate() {
                shadowed(&mut out, line, 44 + i as i32 * 17, Face::Row, theme::TEXT);
            }
            shadowed(&mut out, url, 104, Face::Row, theme::PRIMARY);
        }
        _ => {
            shadowed(&mut out, i18n::intro_thanks(), 18, Face::Body, theme::TEXT);
            shadowed(&mut out, "ZeroStack", 36, Face::Big, theme::SHOW_CYAN);
        }
    }
    // Le texte défilant ondulant, présent dans toutes les scènes.
    let line = i18n::intro_scroller();
    let width: i32 = line.chars().map(|c| advance(&c.to_string()) + 1).sum();
    let x = W - ((t * SCROLL_PX_PER_S) as i32).rem_euclid(width + W);
    let (glyphs, _) = wave_glyphs(line, x, 135, t, 4.0, 0.0, advance);
    for g in glyphs.into_iter().filter(|g| g.x > -24 && g.x < W) {
        out.push(Txt::left(g.ch, g.x, g.y, Face::Body, g.color));
    }
    out.push(Txt::centred(i18n::intro_hint(), 155, Face::Small, theme::DIM));
    out
}

// --- Lecture ---------------------------------------------------------------

/// Touches reçues par le canevas, traitées par [`tick`] hors du rappel C.
static KEYS: AtomicU8 = AtomicU8::new(0);
const K_CLOSE: u8 = 1;
const K_PREV: u8 = 2;
const K_NEXT: u8 = 4;
const K_MUTE: u8 = 8;

struct Show {
    canvas: Canvas,
    tunnel: Tunnel,
    open: bool,
    offset: f32,
    since: Instant,
    last: Option<Instant>,
}

static SHOW: Mutex<Option<Show>> = Mutex::new(None);

unsafe extern "C" fn on_event(e: *mut sys::lv_event_t) {
    // SAFETY : rappel LVGL, `e` est l'événement en cours.
    let (code, key) = unsafe {
        let code = sys::lv_event_get_code(e);
        let key = if code == sys::lv_event_code_t_LV_EVENT_KEY { sys::lv_event_get_key(e) } else { 0 };
        (code, key)
    };
    let bit = if code == sys::lv_event_code_t_LV_EVENT_CANCEL || code == sys::lv_event_code_t_LV_EVENT_CLICKED {
        K_CLOSE
    } else if key == sys::lv_key_t_LV_KEY_LEFT {
        K_PREV
    } else if key == sys::lv_key_t_LV_KEY_RIGHT {
        K_NEXT
    } else if key == u32::from(b'm') {
        K_MUTE
    } else {
        0
    };
    KEYS.fetch_or(bit, Ordering::Relaxed);
}

fn create() -> Show {
    let canvas = Canvas::new();
    // SAFETY : canevas vivant, sous le token.
    unsafe {
        sys::lv_obj_add_event_cb(canvas.ptr(), Some(on_event), sys::lv_event_code_t_LV_EVENT_ALL, std::ptr::null_mut());
    }
    Show { canvas, tunnel: Tunnel::new(W, H, 4), open: false, offset: 0.0, since: Instant::now(), last: None }
}

/// Affiche la démo depuis le début.
pub fn open(_lv: &mut Lvgl) {
    let Ok(mut guard) = SHOW.lock() else { return };
    let show = guard.get_or_insert_with(create);
    show.open = true;
    show.offset = 0.0;
    show.since = Instant::now();
    show.last = None;
    KEYS.store(0, Ordering::Relaxed);
    show.canvas.set_visible(true);
}

/// Ferme la démo et coupe le son.
pub fn close(_lv: &mut Lvgl) {
    let Ok(mut guard) = SHOW.lock() else { return };
    let Some(show) = guard.as_mut() else { return };
    show.open = false;
    show.canvas.set_visible(false);
    stage::sound(None, 0.0, false);
}

/// Donne au canevas le focus du groupe (vidé par l'appelant) : il reçoit
/// toutes les touches.
pub fn focus(_lv: &mut Lvgl) {
    let Ok(guard) = SHOW.lock() else { return };
    let Some(show) = guard.as_ref() else { return };
    // SAFETY : groupe par défaut et canevas vivants, sous le token.
    unsafe {
        sys::lv_group_add_obj(sys::lv_group_get_default(), show.canvas.ptr());
        sys::lv_group_focus_obj(show.canvas.ptr());
    }
}

/// Fait avancer la démo ; `true` si l'utilisateur demande à la fermer.
pub fn tick(_lv: &mut Lvgl) -> bool {
    let Ok(mut guard) = SHOW.lock() else { return false };
    let Some(show) = guard.as_mut().filter(|s| s.open) else { return false };
    let keys = KEYS.swap(0, Ordering::Relaxed);
    if keys & K_CLOSE != 0 {
        return true;
    }
    let mut t = stage::frozen().unwrap_or_else(|| show.offset + show.since.elapsed().as_secs_f32());
    let jumped = keys & (K_PREV | K_NEXT) != 0;
    if jumped {
        t = TIMELINE.jump(t, if keys & K_NEXT != 0 { 1 } else { -1 });
        show.offset = t;
        show.since = Instant::now();
        show.last = None;
    }
    if keys & K_MUTE != 0 {
        stage::toggle_mute();
    }
    // La musique (re)part de l'instant affiché.
    stage::sound(Some(Tune::Help), t.rem_euclid(TIMELINE.length()), jumped);

    if show.last.is_some_and(|l| l.elapsed() < FRAME) {
        return false;
    }
    let start = Instant::now();
    show.last = Some(start);
    let ip = crate::state::IP.lock().map(|g| g.clone()).unwrap_or_default();
    let url = i18n::server_url(&ip, crate::state::PORT.load(Ordering::Relaxed));
    let list = texts(t, &url, &stage::advance(Face::Body));
    show.canvas.frame(|c| paint(c, &show.tunnel, t), &list);
    // Coût d'une image (`ZK_DEBUG`).
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    let n = FRAMES.fetch_add(1, Ordering::Relaxed);
    if n % 50 == 0 {
        crate::zlog!(
            "[zk] démo : image {n} à t={t:.1} s, dessin {} ms, son {}",
            start.elapsed().as_millis(),
            stage::playing()
        );
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::stage::Align;
    use zerostack_cardputer3d::Pixels;

    #[test]
    fn the_show_lasts_as_long_as_the_track() {
        assert_eq!(TIMELINE.total_bars() as usize, chiptune::DEMO_BARS);
    }

    #[test]
    fn every_scene_paints_the_whole_screen_and_has_its_texts() {
        let tunnel = Tunnel::new(W, H, 4);
        for (scene, start) in TIMELINE.starts().into_iter().enumerate() {
            let mut c = Pixels::new(W, H, 0x123456);
            paint(&mut c, &tunnel, start + 1.0);
            assert!(c.px.iter().all(|p| *p != 0x123456), "scène {scene}");
            let list = texts(start + 1.0, "http://10.0.0.1:8080", &|_| 7);
            assert!(list.iter().any(|x| x.align == Align::Center && x.y < 130), "scène {scene} sans texte");
        }
    }

    #[test]
    fn the_keys_are_readable_as_soon_as_the_help_opens() {
        let _lock = crate::i18n::tests::lang_lock();
        let list = texts(0.5, "", &|_| 7);
        for line in i18n::help_body().lines() {
            assert!(list.iter().any(|x| x.s == line), "{line}");
        }
    }
}
