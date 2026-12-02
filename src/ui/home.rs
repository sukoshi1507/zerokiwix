//! Accueil en tuiles : une grille d'icônes parcourue dans les quatre sens.

use lvgl_rust::sys;

/// Colonnes de la grille.
pub const COLS: usize = 3;
/// Dimensions d'une tuile et pas de la grille.
pub const TILE_W: i32 = 100;
pub const TILE_H: i32 = 60;
const STEP_X: i32 = 103;
const STEP_Y: i32 = 63;

/// Coin haut gauche de la tuile `i` dans la zone de contenu.
pub fn position(i: usize) -> (i32, i32) {
    (3 + (i % COLS) as i32 * STEP_X, 1 + (i / COLS) as i32 * STEP_Y)
}

/// Tuile atteinte depuis `i` avec la touche `key`, parmi `count` ; au bord,
/// on passe de l'autre côté de la ligne ou de la colonne.
fn target(i: usize, key: u32, count: usize) -> Option<usize> {
    let rows = count.div_ceil(COLS);
    let (col, row) = (i % COLS, i / COLS);
    let (col, row) = match key {
        k if k == sys::lv_key_t_LV_KEY_LEFT => ((col + COLS - 1) % COLS, row),
        k if k == sys::lv_key_t_LV_KEY_RIGHT => ((col + 1) % COLS, row),
        k if k == sys::lv_key_t_LV_KEY_UP => (col, (row + rows - 1) % rows),
        k if k == sys::lv_key_t_LV_KEY_DOWN => (col, (row + 1) % rows),
        _ => return None,
    };
    Some((row * COLS + col).min(count - 1))
}

/// Branche la navigation en grille sur la tuile `i`. Les tuiles doivent être
/// les seuls enfants de leur parent, dans l'ordre de la grille.
///
/// # Safety
/// `tile` est un objet LVGL vivant et l'appel se fait sous le token.
pub unsafe fn watch_keys(tile: *mut sys::lv_obj_t, i: usize) {
    // SAFETY : objet vivant (contrat) ; la donnée est un simple entier.
    unsafe {
        sys::lv_obj_add_event_cb(
            tile,
            Some(on_key),
            sys::lv_event_code_t_LV_EVENT_KEY,
            i as *mut std::ffi::c_void,
        );
    }
}

unsafe extern "C" fn on_key(e: *mut sys::lv_event_t) {
    // SAFETY : événement fourni par LVGL, sur son propre fil.
    unsafe {
        let i = sys::lv_event_get_user_data(e) as usize;
        let tile = sys::lv_event_get_target(e).cast::<sys::lv_obj_t>();
        let page = sys::lv_obj_get_parent(tile);
        let count = sys::lv_obj_get_child_count(page) as usize;
        if let Some(next) = target(i, sys::lv_event_get_key(e), count) {
            let obj = sys::lv_obj_get_child(page, next as i32);
            if !obj.is_null() {
                sys::lv_group_focus_obj(obj);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_walk_the_grid_and_wrap() {
        assert_eq!(target(0, sys::lv_key_t_LV_KEY_RIGHT, 6), Some(1));
        assert_eq!(target(0, sys::lv_key_t_LV_KEY_LEFT, 6), Some(2));
        assert_eq!(target(1, sys::lv_key_t_LV_KEY_DOWN, 6), Some(4));
        assert_eq!(target(4, sys::lv_key_t_LV_KEY_DOWN, 6), Some(1));
        assert_eq!(target(5, sys::lv_key_t_LV_KEY_RIGHT, 6), Some(3));
        assert_eq!(target(3, sys::lv_key_t_LV_KEY_ENTER, 6), None);
    }

    #[test]
    fn tiles_fit_in_the_content_area() {
        let (x, y) = position(5);
        assert!(x + TILE_W <= super::super::theme::INNER_W);
        assert!(y + TILE_H <= super::super::theme::CONTENT_H);
    }
}
