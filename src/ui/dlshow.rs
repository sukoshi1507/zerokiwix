//! La page des téléchargements en **démo** : un cube 3D qui rebondit en rythme
//! sur un champ d'étoiles, la liste des téléchargements dessous, et le morceau
//! chiptune de Zerokiwix ([`crate::music`]).
//!
//! Le canevas recouvre l'écran LVGL, dont les lignes restent le groupe de
//! focus : déplacement, Entrée (pause) et Échap ne changent pas. Ici on ne fait
//! que montrer leur état.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use lvgl_rust::sys;
use zerostack_cardputer3d::demo::bounce::{Cube, Stage};
use zerostack_cardputer3d::demo::fx::{copper, panel};
use zerostack_cardputer3d::demo::starfield::Starfield;
use zerostack_cardputer3d::text::clip;
use zerostack_cardputer3d::{mix, v3, Camera, Rgb, Surface};

use super::stage::{self, Canvas, Face, Tune, Txt, H, W};
use super::theme;
use crate::i18n;
use crate::music;
use crate::state::{self, Cmd};

/// Environ 16 images par seconde : le processeur sert aussi au téléchargement.
const FRAME: Duration = Duration::from_millis(60);
const LIST_Y: i32 = 94;
const LINE_H: i32 = 15;
/// Lignes visibles à la fois ; la liste défile avec la sélection.
const VISIBLE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Running,
    Paused,
    Done,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub name: String,
    pub status: String,
    pub color: Rgb,
    pub percent: u8,
    pub state: State,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub items: Vec<Item>,
    /// Rang, dans `items`, de la ligne qui a le focus.
    pub selected: usize,
    /// Dernier message (refus, erreur…).
    pub log: String,
}

impl View {
    /// Les lignes à l'écran, avec leur rang.
    fn window(&self) -> impl Iterator<Item = (usize, &Item)> {
        let first = self.selected.saturating_sub(VISIBLE - 1);
        self.items.iter().enumerate().skip(first).take(VISIBLE)
    }
    fn count(&self, s: State) -> usize {
        self.items.iter().filter(|i| i.state == s).count()
    }
    /// Ce que fait le cube principal : il suit ce qu'il y a de plus actif.
    fn mood(&self) -> Option<State> {
        [State::Running, State::Paused, State::Failed, State::Done].into_iter().find(|s| self.count(*s) > 0)
    }
}

fn colour_of(s: Option<State>) -> Rgb {
    match s {
        Some(State::Running) | None => theme::PRIMARY,
        Some(State::Paused) => theme::WARN,
        Some(State::Done) => theme::OK,
        Some(State::Failed) => theme::ERROR,
    }
}

// --- Image -----------------------------------------------------------------

const SKY: Starfield =
    Starfield { count: 110, speed: 0.16, centre: (160, 56), sky: theme::SHOW_NIGHT, star: theme::TEXT };

fn stage_at(t: f32) -> Stage {
    let camera = Camera {
        yaw: (t * 0.35).sin() * 0.14,
        pitch: -0.24,
        pivot: v3(0.0, 0.0, 0.0),
        dist: 7.4,
        focal: 190.0,
        cx: 160.0,
        cy: 57.0,
    };
    Stage {
        camera,
        floor: -1.35,
        half_width: 3.5,
        height: 1.15,
        bpm: music::BPM,
        sky: theme::SHOW_NIGHT,
        shadow: theme::SHOW_SHADOW,
    }
}

/// Un grand cube pour ce qu'il y a de plus actif, un petit par autre
/// téléchargement. En pause ou en échec il se pose ; sans rien à faire (ou
/// terminé) il rebondit tranquillement.
fn cubes(v: &View) -> Vec<Cube> {
    let mood = v.mood();
    let cube = |size, state: Option<State>| Cube {
        size,
        color: colour_of(state),
        moving: matches!(state, Some(State::Running | State::Done) | None),
        pace: if state == Some(State::Running) { 1.0 } else { 0.5 },
    };
    let main = v.items.iter().position(|i| Some(i.state) == mood);
    let others = v.items.iter().enumerate().filter(|(i, _)| Some(*i) != main).take(3);
    std::iter::once(cube(1.05, mood)).chain(others.map(|(_, i)| cube(0.55, Some(i.state)))).collect()
}

/// Tout sauf le texte.
fn paint<S: Surface>(c: &mut S, v: &View, t: f32) {
    SKY.draw(c, t);
    let col = colour_of(v.mood());
    let stage = stage_at(t);
    // Le sol s'allume sur le temps quand ça télécharge.
    let kick = (-(t * music::BPM / 60.0).rem_euclid(1.0) * 6.0).exp();
    let flash = if v.mood() == Some(State::Running) { kick * 0.6 } else { 0.0 };
    stage.floor_grid(c, mix(col, theme::TEXT, flash));
    stage.draw(c, t, &cubes(v));

    c.fill_rect(0, 0, W, 17, theme::SHOW_NIGHT);
    copper(c, 15, 3, t);
    panel(c, 4, LIST_Y - 2, W - 8, 4 * LINE_H + 2, col);
    for (line, (i, item)) in v.window().enumerate() {
        let y = LIST_Y + line as i32 * LINE_H;
        if i == v.selected {
            c.fill_rect(6, y - 1, W - 12, LINE_H, theme::SELECTED_ROW);
        }
        let full = W - 28;
        c.fill_rect(18, y + LINE_H - 3, full, 2, theme::BORDER);
        c.fill_rect(18, y + LINE_H - 3, full * i32::from(item.percent.min(100)) / 100, 2, item.color);
    }
    c.fill_rect(0, 156, W, H - 156, theme::SHOW_NIGHT);
}

// --- Textes ----------------------------------------------------------------

fn texts(v: &View, row: &dyn Fn(&str) -> i32) -> Vec<Txt> {
    let mut out = vec![
        Txt::left(i18n::screen_title(i18n::S_DOWNLOADS), 8, 0, Face::Body, theme::PRIMARY),
        Txt::right(i18n::dl_active(v.count(State::Running)), W - 8, 2, Face::Small, theme::DIM),
    ];
    if !v.log.is_empty() {
        out.push(Txt::left(clip(&v.log, W - 12, row), 6, 19, Face::Row, theme::WARN));
    }
    if v.items.is_empty() {
        out.push(Txt::centred(i18n::dl_empty(), LIST_Y + 20, Face::Body, theme::TEXT));
    }
    for (line, (i, item)) in v.window().enumerate() {
        let y = LIST_Y + line as i32 * LINE_H - 2;
        if i == v.selected {
            out.push(Txt::left("▶", 7, y, Face::Row, theme::PRIMARY));
        }
        let taken: i32 = item.status.chars().map(|c| row(c.encode_utf8(&mut [0; 4]))).sum();
        out.push(Txt::left(clip(&item.name, W - 38 - taken, row), 18, y, Face::Row, theme::TEXT));
        out.push(Txt::right(item.status.clone(), W - 10, y, Face::Row, item.color));
    }
    out.push(Txt::centred(i18n::dl_hint(), 156, Face::Small, theme::DIM));
    out
}

// --- Lecture ---------------------------------------------------------------

struct Show {
    canvas: Canvas,
    visible: bool,
    since: Instant,
    last: Option<Instant>,
    frames: u32,
}

static SHOW: Mutex<Option<Show>> = Mutex::new(None);

unsafe extern "C" fn on_key(e: *mut sys::lv_event_t) {
    // SAFETY : rappel LVGL, `e` est l'événement en cours ; la donnée est le
    // rang de la ligne, posé par `watch_keys`.
    let (key, row) = unsafe { (sys::lv_event_get_key(e), sys::lv_event_get_user_data(e) as usize as u32) };
    if key == u32::from(b'm') {
        stage::toggle_mute();
    } else if key == u32::from(b'd') || key == sys::lv_key_t_LV_KEY_DEL {
        state::push_cmd(Cmd::DeleteDownload(row));
    }
}

/// Fait réagir la ligne de rang `index` aux touches M (son) et D (supprimer).
pub fn watch_keys(row: *mut sys::lv_obj_t, index: u32) {
    // SAFETY : objet vivant, sous le token.
    unsafe {
        sys::lv_obj_add_event_cb(row, Some(on_key), sys::lv_event_code_t_LV_EVENT_KEY, index as usize as *mut _);
    }
}

pub fn hide() {
    let Ok(mut guard) = SHOW.lock() else { return };
    if let Some(s) = guard.as_mut().filter(|s| s.visible) {
        s.visible = false;
        s.canvas.set_visible(false);
    }
}

/// À chaque tour de boucle tant que la page est à l'écran ; `view` n'est
/// demandée que lorsqu'une image est due.
pub fn tick(view: impl FnOnce() -> View) {
    let Ok(mut guard) = SHOW.lock() else { return };
    let show = guard.get_or_insert_with(|| Show {
        canvas: Canvas::new(),
        visible: false,
        since: Instant::now(),
        last: None,
        frames: 0,
    });
    if !show.visible {
        show.visible = true;
        show.last = None;
    }
    stage::sound(Some(Tune::Downloads), 0.0, false);
    if show.last.is_some_and(|l| l.elapsed() < FRAME) {
        return;
    }
    let start = Instant::now();
    show.last = Some(start);
    let t = stage::frozen().unwrap_or_else(|| show.since.elapsed().as_secs_f32());
    let v = view();
    let row = stage::advance(Face::Row);
    show.canvas.frame(|c| paint(c, &v, t), &texts(&v, &row));
    show.canvas.set_visible(true);
    if show.frames % 50 == 0 {
        crate::zlog!(
            "[zk] téléchargements : image {}, dessin {} ms, son {}",
            show.frames,
            start.elapsed().as_millis(),
            stage::playing()
        );
    }
    show.frames += 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerostack_cardputer3d::Pixels;

    fn item(state: State) -> Item {
        Item { name: "wikipedia_fr".into(), status: "42%".into(), color: theme::TEXT, percent: 42, state }
    }

    fn picture(v: &View, t: f32) -> Pixels {
        let mut c = Pixels::new(W, H, 0x123456);
        paint(&mut c, v, t);
        c
    }

    #[test]
    fn the_cube_follows_the_downloads() {
        let of =
            |states: &[State]| cubes(&View { items: states.iter().map(|s| item(*s)).collect(), ..View::default() });
        assert!(of(&[State::Running])[0].moving);
        assert!(!of(&[State::Paused])[0].moving);
        assert_eq!(of(&[]).len(), 1);
        let three = of(&[State::Done, State::Running, State::Paused]);
        assert_eq!(three.len(), 3);
        assert_eq!(three[0].color, theme::PRIMARY);
        assert!(picture(&View::default(), 1.0).px.iter().all(|p| *p != 0x123456));
    }

    #[test]
    fn a_long_list_scrolls_with_the_selection() {
        let v = View { items: (0..7).map(|_| item(State::Paused)).collect(), selected: 6, ..View::default() };
        assert_eq!(v.window().map(|(i, _)| i).collect::<Vec<_>>(), [3, 4, 5, 6]);
    }

    #[test]
    fn every_download_is_listed_with_its_status_and_the_log_is_shown() {
        let v = View { items: vec![item(State::Running), item(State::Done)], selected: 1, log: "refus".into() };
        let list = texts(&v, &|_| 6);
        assert_eq!(list.iter().filter(|t| t.s == "42%").count(), 2);
        assert!(list.iter().any(|t| t.s == "refus"));
        assert!(list.iter().any(|t| t.s == "▶" && t.y > LIST_Y));
    }
}
