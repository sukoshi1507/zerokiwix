//! Lecture du clavier physique via `evdev` et injection dans LVGL.
//!
//! Une thread dédiée ouvre `/dev/input/event*`, filtre les appareils qui
//! déclarent des touches, mappe les codes Linux (`KEY_*`) vers les codes
//! LVGL (`lv_key_t`) et met à jour l'état partagé [`KeyState`]. LVGL
//! consomme cet état dans son *input device* keypad.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use evdev::{Device, EventSummary, KeyCode};
use lvgl_rust::{Indev, IndevCell, IndevData, IndevKind, Lvgl};

/// État partagé du clavier (écrit par la thread evdev, lu par LVGL).
#[derive(Default)]
pub struct KeyState {
    key: AtomicU32,
    pressed: AtomicBool,
    /// Réveille la boucle de l'interface quand elle dort longtemps.
    changed: tokio::sync::Notify,
}

impl KeyState {
    pub fn set(&self, key: u32, pressed: bool) {
        self.key.store(key, Ordering::Relaxed);
        self.pressed.store(pressed, Ordering::Relaxed);
        self.changed.notify_one();
    }

    pub fn is_down(&self) -> bool {
        self.pressed.load(Ordering::Relaxed)
    }

    /// Se termine au prochain changement du clavier.
    pub async fn woken(&self) {
        self.changed.notified().await
    }
}

/// Reader LVGL : relit l'état partagé à chaque tick d'input.
pub struct KeypadReader {
    state: Arc<KeyState>,
}

impl lvgl_rust::Read for KeypadReader {
    fn read(&mut self, data: &mut IndevData<'_>) {
        let k = self.state.key.load(Ordering::Relaxed);
        let p = self.state.pressed.load(Ordering::Relaxed);
        if p {
            crate::zlog!("[zk] keypad lit key={k} pressed={p}");
        }
        data.set_key(k);
        data.set_pressed(p);
    }
}

/// Cellule statique du device keypad LVGL.
pub static KEYPAD_CELL: IndevCell<KeypadReader> = IndevCell::new();

/// Vrai pendant qu'un champ de texte a le focus (écrit par l'UI, lu par la
/// thread clavier). Tant qu'il est vrai, **aucun alias** n'est appliqué :
/// Z C F X `;` `.` sont de simples caractères à saisir (§10.4).
pub static TEXT_MODE: AtomicBool = AtomicBool::new(false);

/// Vrai quand l'écran est une grille (accueil) : haut et bas sont alors des
/// directions envoyées à la tuile, et non plus « précédent » et « suivant ».
pub static GRID_MODE: AtomicBool = AtomicBool::new(false);

/// Demande d'aide (touche `H`) : posée ici, consommée par `ui::refresh`
/// **sous le token LVGL** — cette thread ne touche jamais à LVGL.
pub static HELP: AtomicBool = AtomicBool::new(false);

/// Passe ou quitte le mode saisie (appelé sur FOCUSED / DEFOCUSED du champ).
pub fn set_text_mode(on: bool) {
    TEXT_MODE.store(on, Ordering::Relaxed);
}

/// Traduit un code de touche Linux vers un code LVGL.
///
/// Navigation (type KEYPAD) : `LV_KEY_NEXT`/`LV_KEY_PREV` font circuler le
/// focus, `LV_KEY_LEFT`/`LV_KEY_RIGHT` sont envoyés à l'objet (curseur du
/// champ de texte, coche des cases) — d'où le choix des flèches.
///
/// **Alias famille (§10.4)** : les flèches sont sur la couche Fn du
/// clavier du Cardputer, on ne doit pas avoir à les utiliser :
///
/// | Touche | Action |
/// |---|---|
/// | `Z` / `C` | gauche / droite |
/// | `F` / `;` | haut (précédent) |
/// | `X` / `.` | bas (suivant) |
/// | `H` | aide de l'écran |
///
/// Les vraies flèches restent valables en plus, et **tout** ceci est
/// neutralisé dès qu'un champ de texte a le focus.
fn map_key(code: KeyCode) -> Option<u32> {
    let text = TEXT_MODE.load(Ordering::Relaxed);
    if !text && GRID_MODE.load(Ordering::Relaxed) {
        if let Some(k) = map_vertical(code) {
            return Some(k);
        }
    }
    map_key_in(code, text)
}

/// Haut et bas sur une grille.
fn map_vertical(code: KeyCode) -> Option<u32> {
    use lvgl_rust::sys::*;
    match code {
        KeyCode::KEY_F | KeyCode::KEY_SEMICOLON | KeyCode::KEY_UP => Some(lv_key_t_LV_KEY_UP),
        KeyCode::KEY_X | KeyCode::KEY_DOT | KeyCode::KEY_DOWN => Some(lv_key_t_LV_KEY_DOWN),
        _ => None,
    }
}

/// [`map_key`] avec l'état « champ de texte » passé en argument — testeable
/// sans toucher à l'état partagé (§10.9 : tests hors-ligne).
fn map_key_in(code: KeyCode, text_mode: bool) -> Option<u32> {
    use lvgl_rust::sys::*;
    if text_mode {
        // Saisie : les flèches déplacent le curseur dans le texte au lieu
        // de changer d'objet, et les alias sont neutralisés (§10.4).
        return match code {
            KeyCode::KEY_UP => Some(lv_key_t_LV_KEY_UP),
            KeyCode::KEY_DOWN => Some(lv_key_t_LV_KEY_DOWN),
            _ => map_plain(code),
        };
    }
    match code {
        KeyCode::KEY_Z => Some(lv_key_t_LV_KEY_LEFT),
        KeyCode::KEY_C => Some(lv_key_t_LV_KEY_RIGHT),
        KeyCode::KEY_F | KeyCode::KEY_SEMICOLON => Some(lv_key_t_LV_KEY_PREV),
        KeyCode::KEY_X | KeyCode::KEY_DOT => Some(lv_key_t_LV_KEY_NEXT),
        KeyCode::KEY_H => {
            // L'aide est affichée par `ui::refresh`, sous le token LVGL.
            HELP.store(true, Ordering::Relaxed);
            None
        }
        _ => map_plain(code),
    }
}

/// Mapping « brut », sans alias : flèches de la couche Fn + touches ASCII.
fn map_plain(code: KeyCode) -> Option<u32> {
    use lvgl_rust::sys::*;
    Some(match code {
        KeyCode::KEY_UP => lv_key_t_LV_KEY_PREV,
        KeyCode::KEY_DOWN => lv_key_t_LV_KEY_NEXT,
        KeyCode::KEY_LEFT => lv_key_t_LV_KEY_LEFT,
        KeyCode::KEY_RIGHT => lv_key_t_LV_KEY_RIGHT,
        KeyCode::KEY_ENTER | KeyCode::KEY_KPENTER => lv_key_t_LV_KEY_ENTER,
        KeyCode::KEY_ESC => lv_key_t_LV_KEY_ESC,
        KeyCode::KEY_TAB => lv_key_t_LV_KEY_NEXT,
        KeyCode::KEY_BACKSPACE => lv_key_t_LV_KEY_BACKSPACE,
        KeyCode::KEY_DELETE => lv_key_t_LV_KEY_DEL,
        KeyCode::KEY_HOME => lv_key_t_LV_KEY_HOME,
        KeyCode::KEY_END => lv_key_t_LV_KEY_END,
        // Touches ASCII : on renvoie le code tel quel (minuscules).
        KeyCode::KEY_SPACE => b' ' as u32,
        KeyCode::KEY_1 | KeyCode::KEY_KP1 => b'1' as u32,
        KeyCode::KEY_2 | KeyCode::KEY_KP2 => b'2' as u32,
        KeyCode::KEY_3 | KeyCode::KEY_KP3 => b'3' as u32,
        KeyCode::KEY_4 | KeyCode::KEY_KP4 => b'4' as u32,
        KeyCode::KEY_5 | KeyCode::KEY_KP5 => b'5' as u32,
        KeyCode::KEY_6 | KeyCode::KEY_KP6 => b'6' as u32,
        KeyCode::KEY_7 | KeyCode::KEY_KP7 => b'7' as u32,
        KeyCode::KEY_8 | KeyCode::KEY_KP8 => b'8' as u32,
        KeyCode::KEY_9 | KeyCode::KEY_KP9 => b'9' as u32,
        KeyCode::KEY_0 | KeyCode::KEY_KP0 => b'0' as u32,
        KeyCode::KEY_A => b'a' as u32,
        KeyCode::KEY_B => b'b' as u32,
        KeyCode::KEY_C => b'c' as u32,
        KeyCode::KEY_D => b'd' as u32,
        KeyCode::KEY_E => b'e' as u32,
        KeyCode::KEY_F => b'f' as u32,
        KeyCode::KEY_G => b'g' as u32,
        KeyCode::KEY_H => b'h' as u32,
        KeyCode::KEY_I => b'i' as u32,
        KeyCode::KEY_J => b'j' as u32,
        KeyCode::KEY_K => b'k' as u32,
        KeyCode::KEY_L => b'l' as u32,
        KeyCode::KEY_M => b'm' as u32,
        KeyCode::KEY_N => b'n' as u32,
        KeyCode::KEY_O => b'o' as u32,
        KeyCode::KEY_P => b'p' as u32,
        KeyCode::KEY_Q => b'q' as u32,
        KeyCode::KEY_R => b'r' as u32,
        KeyCode::KEY_S => b's' as u32,
        KeyCode::KEY_T => b't' as u32,
        KeyCode::KEY_U => b'u' as u32,
        KeyCode::KEY_V => b'v' as u32,
        KeyCode::KEY_W => b'w' as u32,
        KeyCode::KEY_X => b'x' as u32,
        KeyCode::KEY_Y => b'y' as u32,
        KeyCode::KEY_Z => b'z' as u32,
        KeyCode::KEY_MINUS => b'-' as u32,
        KeyCode::KEY_EQUAL => b'=' as u32,
        KeyCode::KEY_SEMICOLON => b';' as u32,
        KeyCode::KEY_SLASH => b'/' as u32,
        KeyCode::KEY_DOT => b'.' as u32,
        KeyCode::KEY_COMMA => b',' as u32,
        _ => return None,
    })
}

/// Ouvre tous les périphériques `/dev/input/event*` qui déclarent des
/// touches, et lance une thread qui met à jour `state`.
pub fn spawn_keyboard(state: Arc<KeyState>) -> Vec<JoinHandle<()>> {
    let mut handles = Vec::new();
    // The keyboard the launcher names comes first and alone: Gh0st OS gives each app one of its own.
    let named = std::env::var("LV_LINUX_KEYBOARD_DEVICE")
        .ok()
        .filter(|p| Device::open(p).is_ok())
        .or_else(|| Some("/dev/input/cardputer-zero-internal".to_owned()).filter(|p| Device::open(p).is_ok()));
    let paths = match named {
        Some(p) => vec![p],
        None => (0..16).map(|i| format!("/dev/input/event{i}")).collect(),
    };
    for path in paths {
        let Ok(dev) = Device::open(&path) else { continue };
        if dev
            .supported_keys()
            .map_or(false, |keys| keys.contains(KeyCode::KEY_ENTER))
        {
            crate::zlog!("[zk] clavier ouvert : {path} ({})", dev.name().unwrap_or("?"));
            let st = Arc::clone(&state);
            handles.push(std::thread::spawn(move || {
                let mut dev = dev;
                loop {
                    let Ok(events) = dev.fetch_events() else { break };
                    for ev in events {
                        if let EventSummary::Key(_, code, value) = ev.destructure() {
                            if value == 0 {
                                st.set(0, false);
                            } else if let Some(k) = map_key(code) {
                                crate::zlog!("[zk] evdev {code:?} -> LVGL {k}");
                                st.set(k, true);
                            } else {
                                crate::zlog!("[zk] evdev {code:?} non mappé");
                            }
                        }
                    }
                }
            }));
        }
    }
    handles
}

/// Installe le device keypad LVGL (à faire une fois, après `Display::create`).
pub fn create_keypad(lv: &mut Lvgl, state: Arc<KeyState>) -> anyhow::Result<Indev> {
    let reader = KeypadReader { state };
    Indev::create(lv, &KEYPAD_CELL, reader, IndevKind::Keypad)
        .map_err(|e| anyhow::anyhow!("Indev::create: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lvgl_rust::sys::*;

    /// Hors champ de texte : les alias §10.4 répondent.
    #[test]
    fn aliases_outside_text_field() {
        assert_eq!(map_key_in(KeyCode::KEY_Z, false), Some(lv_key_t_LV_KEY_LEFT));
        assert_eq!(map_key_in(KeyCode::KEY_C, false), Some(lv_key_t_LV_KEY_RIGHT));
        assert_eq!(map_key_in(KeyCode::KEY_F, false), Some(lv_key_t_LV_KEY_PREV));
        assert_eq!(map_key_in(KeyCode::KEY_SEMICOLON, false), Some(lv_key_t_LV_KEY_PREV));
        assert_eq!(map_key_in(KeyCode::KEY_X, false), Some(lv_key_t_LV_KEY_NEXT));
        assert_eq!(map_key_in(KeyCode::KEY_DOT, false), Some(lv_key_t_LV_KEY_NEXT));
        // Les vraies flèches (couche Fn) restent valables.
        assert_eq!(map_key_in(KeyCode::KEY_UP, false), Some(lv_key_t_LV_KEY_PREV));
        assert_eq!(map_key_in(KeyCode::KEY_DOWN, false), Some(lv_key_t_LV_KEY_NEXT));
    }

    /// Dans un champ de texte : plus d'alias, ce sont des caractères.
    #[test]
    fn aliases_disabled_in_text_field() {
        assert_eq!(map_key_in(KeyCode::KEY_Z, true), Some(b'z' as u32));
        assert_eq!(map_key_in(KeyCode::KEY_C, true), Some(b'c' as u32));
        assert_eq!(map_key_in(KeyCode::KEY_F, true), Some(b'f' as u32));
        assert_eq!(map_key_in(KeyCode::KEY_X, true), Some(b'x' as u32));
        assert_eq!(map_key_in(KeyCode::KEY_SEMICOLON, true), Some(b';' as u32));
        assert_eq!(map_key_in(KeyCode::KEY_DOT, true), Some(b'.' as u32));
        // Les flèches pilotent le curseur, pas le focus.
        assert_eq!(map_key_in(KeyCode::KEY_UP, true), Some(lv_key_t_LV_KEY_UP));
        assert_eq!(map_key_in(KeyCode::KEY_DOWN, true), Some(lv_key_t_LV_KEY_DOWN));
    }

    /// `H` déclenche l'aide et n'est pas transmise à LVGL.
    #[test]
    fn help_key_sets_flag() {
        HELP.store(false, Ordering::Relaxed);
        assert_eq!(map_key_in(KeyCode::KEY_H, false), None);
        assert!(HELP.swap(false, Ordering::Relaxed));
        // Dans un champ de texte, `H` est une simple lettre.
        assert_eq!(map_key_in(KeyCode::KEY_H, true), Some(b'h' as u32));
    }

    /// Touches de navigation toujours traduites.
    #[test]
    fn nav_keys_still_work() {
        assert_eq!(map_key_in(KeyCode::KEY_ENTER, false), Some(lv_key_t_LV_KEY_ENTER));
        assert_eq!(map_key_in(KeyCode::KEY_ESC, false), Some(lv_key_t_LV_KEY_ESC));
        assert_eq!(map_key_in(KeyCode::KEY_TAB, false), Some(lv_key_t_LV_KEY_NEXT));
        assert_eq!(map_key_in(KeyCode::KEY_BACKSPACE, false), Some(lv_key_t_LV_KEY_BACKSPACE));
        assert_eq!(map_key_in(KeyCode::KEY_A, false), Some(b'a' as u32));
        assert_eq!(map_key_in(KeyCode::KEY_CAPSLOCK, false), None);
    }

    #[test]
    fn grid_turns_previous_and_next_into_up_and_down() {
        use lvgl_rust::sys::*;
        assert_eq!(map_vertical(KeyCode::KEY_F), Some(lv_key_t_LV_KEY_UP));
        assert_eq!(map_vertical(KeyCode::KEY_DOT), Some(lv_key_t_LV_KEY_DOWN));
        assert_eq!(map_vertical(KeyCode::KEY_Z), None);
        assert_eq!(map_vertical(KeyCode::KEY_TAB), None);
    }
}
