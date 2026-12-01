//! Couche d'abstraction matérielle : framebuffer (`/dev/fb0`) + clavier `evdev`.
//!
//! Ce module fournit :
//! - [`display`] : le *driver* LVGL qui écrit les pixels rendus dans le framebuffer.
//! - [`keyboard`] : la boucle `evdev` qui convertit les événements du clavier
//!   physique en codes de touches LVGL (`lv_key_t`) pour le groupe de focus.
//!
//! Toute l'interface est pilotée au clavier : aucune souris, aucun serveur
//! graphique (X11/Wayland).

pub mod display;
pub mod keyboard;

pub use display::create_display;
pub use keyboard::{KeyState, spawn_keyboard};
