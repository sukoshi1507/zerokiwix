//! Icônes en pixel art de Zerokiwix : dessins 16×16 originaux, recopiés dans
//! de petits canevas LVGL (ARGB, fond transparent), agrandis sans lissage.

use lvgl_rust::sys;

use super::theme;

/// Côté d'un dessin, en pixels.
const SIDE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Book,
    Library,
    Globe,
    Download,
    Server,
    Gear,
    Help,
    Wifi,
    Hotspot,
    Power,
    Refresh,
}

impl Icon {
    #[cfg(test)]
    const ALL: [Icon; 11] = [
        Icon::Book,
        Icon::Library,
        Icon::Globe,
        Icon::Download,
        Icon::Server,
        Icon::Gear,
        Icon::Help,
        Icon::Wifi,
        Icon::Hotspot,
        Icon::Power,
        Icon::Refresh,
    ];

    fn art(self) -> &'static [&'static str; SIDE] {
        match self {
            Icon::Book => &[
                "................",
                "................",
                ".rrrrr....rrrrr.",
                "rwwwwwr..rwwwwwr",
                "rwmmmwwrrwwmmmwr",
                "rwwwwwwrrwwwwwwr",
                "rwmmmmwrrwmmmmwr",
                "rwwwwwwrrwwwwwwr",
                "rwmmmwwrrwwmmmwr",
                "rwwwwwwrrwwwwwwr",
                "rwwwwwwrrwwwwwwr",
                "rrrrwwwrrwwwrrrr",
                "dddrrrrrrrrrrddd",
                "......dddd......",
                "................",
                "................",
            ],
            Icon::Library => &[
                "................",
                "..........yyy...",
                ".rrr.bbbb.ywy...",
                ".rwr.bwwb.yyy...",
                ".rrr.bbbb.ywy...",
                ".rrr.bbbb.yyy.gg",
                ".rrr.bwwb.yyy.gg",
                ".rrr.bbbb.yyy.gw",
                ".rrr.bbbb.yyy.gg",
                ".rwr.bbbb.ywy.gg",
                ".rrr.bwwb.yyy.gw",
                ".rrr.bbbb.yyy.gg",
                "wwwwwwwwwwwwwwww",
                "mmmmmmmmmmmmmmmm",
                ".mm..........mm.",
                "................",
            ],
            Icon::Globe => &[
                ".....bbbbbb.....",
                "...bbgggbbbbb...",
                "..bggggbbbgbbb..",
                ".bbgggggbbggbbb.",
                ".bbbgggbbbbbbbb.",
                "bbbbbggbbbbbbbbb",
                "bgbbbbbbbb......",
                "bggbbbbbb.wwww..",
                "bgggbbbb.wbbbbw.",
                "bbggbbbb.wbwbbw.",
                ".bggbbbb.wbbbbw.",
                ".bbgbbbb.wbbbbw.",
                "..bbbbbbb.wwww..",
                "...bbbbbbb...yy.",
                ".....bbbbbb...yy",
                "...............y",
            ],
            Icon::Download => &[
                "................",
                "......yyyy......",
                "......yyyy......",
                "......yyyy......",
                "......yyyy......",
                "..yyyyyyyyyyyy..",
                "...yyyyyyyyyy...",
                "....yyyyyyyy....",
                ".....yyyyyy.....",
                "......yyyy......",
                ".......yy.......",
                "rr............rr",
                "rr............rr",
                "rrrrrrrrrrrrrrrr",
                "dddddddddddddddd",
                "................",
            ],
            Icon::Server => &[
                "................",
                ".wwwwwwwwwwwwww.",
                ".wmmmmmmmmmmmmw.",
                ".wmggmmmwwwwmmw.",
                ".wmmmmmmmmmmmmw.",
                ".wwwwwwwwwwwwww.",
                ".wmmmmmmmmmmmmw.",
                ".wmggmmmwwwwmmw.",
                ".wmmmmmmmmmmmmw.",
                ".wwwwwwwwwwwwww.",
                ".wmmmmmmmmmmmmw.",
                ".wmrrmmmwwwwmmw.",
                ".wmmmmmmmmmmmmw.",
                ".wwwwwwwwwwwwww.",
                "..dd........dd..",
                "................",
            ],
            Icon::Gear => &[
                "......wwww......",
                "......wmmw......",
                "..ww..wmmw..ww..",
                "..wmwwwmmwwwmw..",
                "...wmmmmmmmmw...",
                "...wmmwwwwmmw...",
                "wwwwmwrrrrwmwwww",
                "wmmmmwryyrwmmmmw",
                "wmmmmwryyrwmmmmw",
                "wwwwmwrrrrwmwwww",
                "...wmmwwwwmmw...",
                "...wmmmmmmmmw...",
                "..wmwwwmmwwwmw..",
                "..ww..wmmw..ww..",
                "......wmmw......",
                "......wwww......",
            ],
            Icon::Help => &[
                "..yyyyyyyyyyyy..",
                ".yyyyyyyyyyyyyy.",
                "yyyyydddddyyyyyy",
                "yyyyddyyyddyyyyy",
                "yyyyddyyyddyyyyy",
                "yyyyyyyyyddyyyyy",
                "yyyyyyyyddyyyyyy",
                "yyyyyyyddyyyyyyy",
                "yyyyyyyddyyyyyyy",
                "yyyyyyyyyyyyyyyy",
                "yyyyyyyddyyyyyyy",
                ".yyyyyyddyyyyyy.",
                "..yyyyyyyyyyyy..",
                "....yyy.........",
                "...yy...........",
                "..y.............",
            ],
            Icon::Wifi => &[
                "................",
                "................",
                ".....gggggg.....",
                "...gggggggggg...",
                "..ggg......ggg..",
                ".gg..........gg.",
                ".....gggggg.....",
                "....gggggggg....",
                "...gg......gg...",
                "................",
                "......gggg......",
                ".....gg..gg.....",
                "................",
                ".......gg.......",
                ".......gg.......",
                "................",
            ],
            Icon::Hotspot => &[
                "................",
                "..o..........o..",
                ".o...o....o...o.",
                "o...o......o...o",
                "o..o...oo...o..o",
                "o..o..oooo..o..o",
                "o...o..oo..o...o",
                ".o...o.ww.o...o.",
                "..o....ww....o..",
                ".......ww.......",
                ".......ww.......",
                "......wwww......",
                "......w..w......",
                ".....wwwwww.....",
                ".....w....w.....",
                "....ww....ww....",
            ],
            Icon::Power => &[
                "................",
                ".......rr.......",
                ".......rr.......",
                "....rr.rr.rr....",
                "...rr..rr..rr...",
                "..rr...rr...rr..",
                ".rr....rr....rr.",
                ".rr....rr....rr.",
                ".rr..........rr.",
                ".rr..........rr.",
                ".rr..........rr.",
                "..rr........rr..",
                "...rr......rr...",
                "....rrrrrrrr....",
                "......rrrr......",
                "................",
            ],
            Icon::Refresh => &[
                "................",
                "......yyyy......",
                "....yyyyyyyy.y..",
                "...yy......yyy..",
                "..yy......yyyy..",
                "..yy............",
                "..yy............",
                "..yy........yy..",
                "............yy..",
                "............yy..",
                "..yyyy......yy..",
                "..yyy......yy...",
                "..y.yyyyyyyy....",
                "......yyyy......",
                "................",
                "................",
            ],
        }
    }
}

/// Couleur ARGB d'un caractère du dessin ; transparent pour `.`.
fn argb(c: u8) -> u32 {
    let rgb = match c {
        b'w' => theme::CREAM,
        b'm' => theme::DIM,
        b'r' => theme::ACCENT,
        b'd' => theme::DARK_RED,
        b'y' => theme::PRIMARY,
        b'o' => theme::WARN,
        b'g' => theme::OK,
        b'b' => theme::ICON_BLUE,
        _ => return 0,
    };
    0xff00_0000 | rgb
}

/// Un canevas portant une icône ; le tampon vit aussi longtemps que l'appli.
#[derive(Clone, Copy)]
pub struct Sprite {
    obj: usize,
    pixels: usize,
    scale: usize,
}

fn render(buf: &mut [u32], icon: Icon, scale: usize) {
    let side = SIDE * scale;
    let art = icon.art();
    for (i, p) in buf.iter_mut().enumerate() {
        let (x, y) = (i % side / scale, i / side / scale);
        *p = argb(art[y].as_bytes()[x]);
    }
}

impl Sprite {
    /// Crée l'icône sous `parent`.
    ///
    /// # Safety
    /// `parent` est un objet LVGL vivant et l'appel se fait sous le token.
    pub unsafe fn new(parent: *mut sys::lv_obj_t, icon: Icon, scale: usize) -> Sprite {
        let side = SIDE * scale;
        let buf: &'static mut [u32] = Box::leak(vec![0u32; side * side].into_boxed_slice());
        render(buf, icon, scale);
        let pixels = buf.as_mut_ptr();
        // SAFETY : parent vivant (contrat) ; le tampon, aux dimensions du
        // canevas, n'est jamais libéré.
        let obj = unsafe {
            let c = sys::lv_canvas_create(parent);
            sys::lv_canvas_set_buffer(
                c,
                pixels.cast(),
                side as i32,
                side as i32,
                sys::lv_color_format_t_LV_COLOR_FORMAT_ARGB8888,
            );
            c
        };
        Sprite { obj: obj as usize, pixels: pixels as usize, scale }
    }

    pub fn ptr(self) -> *mut sys::lv_obj_t {
        self.obj as *mut sys::lv_obj_t
    }

    /// Change le dessin.
    ///
    /// # Safety
    /// Appel sous le token LVGL, objet toujours vivant.
    pub unsafe fn set(self, icon: Icon) {
        let side = SIDE * self.scale;
        // SAFETY : tampon fuité de `side²` mots ; LVGL ne le lit qu'au rendu,
        // qui a lieu sur ce même fil.
        unsafe {
            let buf = std::slice::from_raw_parts_mut(self.pixels as *mut u32, side * side);
            render(buf, icon, self.scale);
            sys::lv_obj_invalidate(self.ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_is_square_and_uses_known_colours() {
        for icon in Icon::ALL {
            for row in icon.art() {
                assert_eq!(row.len(), SIDE, "{icon:?}: {row}");
                assert!(row.bytes().all(|c| c == b'.' || argb(c) != 0), "{icon:?}: {row}");
            }
        }
    }
}
