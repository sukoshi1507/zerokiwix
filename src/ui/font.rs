//! Polices système chargées par TinyTTF (§10.3).
//!
//! Les polices vient de `fonts-noto-cjk` :
//!
//! ```text
//! /usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc   (Gh0st OS)
//! /usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc        (repli famille)
//! /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf          (dernier repli)
//! ```
//!
//! Deux points qui ont coûté du temps :
//!
//! * `NotoSansCJK-*.ttc` est une collection **OTTO/CFF** (charstrings), pas
//!   un TrueType à `glyf`. La branche amont de `stb_truetype` refuse ces
//!   fichiers — LVGL embarque le fork `stb_truetype_htcw`, qui sait les
//!   lire (et indexer une collection `ttcf`), d'où le choix de TinyTTF ;
//! * le fichier n'est **jamais** lu en entier : `LV_TINY_TTF_FILE_SUPPORT 1`
//!   + driver POSIX (`A:/…`) font des lectures ponctuelles, avec un cache
//!   de 4 Ko (`LV_FS_POSIX_CACHE_SIZE`). Le RSS reste donc dans le budget
//!   de 30 Mo — voir le journal de `coordination.md`.
//!
//! Toutes les fonctions du module doivent être appelées **sous le token
//! LVGL** (création d'une police = appel LVGL).

use std::ffi::CString;
use std::sync::OnceLock;

use lvgl_rust::{Font, sys};

/// Hauteur de police du **corps** (titres, texte courant) — la famille
/// compose ses titres en 12 px (`widgets.rs::bar`).
const SIZE: i32 = 12;

/// Police des lignes de liste : `ROW_H` vaut 18 px (constante zeromount)
/// et la hauteur de ligne de Noto Sans CJK vaut ≈ 1,45 × le corps — un
/// 14 px (20 px de ligne) serait rogné, d'où 11 px comme `screens.rs`
/// de la famille (libellés de rangée).
const SIZE_ROW: i32 = 11;

/// Petite police (pastilles du bandeau, information de barre de titre,
/// valeurs à droite) — la famille compose ces zones en 9-10 px
/// (`widgets.rs::footer`, `screens.rs::draw_rows`).
const SIZE_SMALL: i32 = 10;

/// Chemins candidats, dans l'ordre (§10.3).
///
/// **Préfixe `A:` obligatoire** : `LV_FS_DEFAULT_DRIVER_LETTER 0` impose les
/// règles « lean » de `lv_fs_resolve_path` — le driver letter est le
/// **premier caractère du chemin**. Sans préfixe, letter = `/` → aucun
/// driver → `lv_fs_open` échoue silencieusement → police non chargée
/// (tofu sur les accents). `A` = 65 = `LV_FS_POSIX_LETTER`.
const CANDIDATES: [&str; 3] = [
    "A:/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "A:/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "A:/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
];

/// Pointeur de la police créée une fois pour toutes (`0` = aucun chemin).
/// Un entier : `*mut lv_font_t` n'est pas `Sync`, le stockage brut l'est.
static FONT: OnceLock<usize> = OnceLock::new();
/// Idem pour [`small`] (bandeau, information de barre de titre).
static SMALL: OnceLock<usize> = OnceLock::new();
/// Idem pour [`row`] (libellés de lignes de liste).
static ROW: OnceLock<usize> = OnceLock::new();

/// Police du corps (12 px) : titres et texte courant.
pub fn ui() -> Option<&'static Font> {
    font_of(&FONT, SIZE, "corps")
}

/// Police des lignes de liste (11 px) : libellés, marqueur, journal.
pub fn row() -> Option<&'static Font> {
    font_of(&ROW, SIZE_ROW, "ligne")
}

/// Petite police (10 px) : pastilles de touches et information de barre de
/// titre — la famille compose ces zones en 9-10 px (`widgets.rs::footer`).
pub fn small() -> Option<&'static Font> {
    font_of(&SMALL, SIZE_SMALL, "petite")
}

fn font_of(cell: &OnceLock<usize>, size: i32, tag: &str) -> Option<&'static Font> {
    let ptr = *cell.get_or_init(|| load(size, tag));
    if ptr == 0 {
        return None;
    }
    // SAFETY : la police TinyTTF reste allouée tant que l'application vit
    // (LVGL ne la libère jamais) et n'est écrite que sous le token.
    Some(unsafe { Font::from_raw(&*(ptr as *const sys::lv_font_t)) })
}

/// Crée la première police ouvrable ; `0` si aucune.
fn load(size: i32, tag: &str) -> usize {
    for path in CANDIDATES {
        let Ok(c) = CString::new(path) else { continue };
        // Diagnostic : le fichier est-il accessible depuis Rust ? (avant
        // tout appel LVGL, on sait ainsi si un échec vient du disque.)
        let brut = path.strip_prefix("A:").unwrap_or(path);
        let fichier = std::fs::metadata(brut)
            .map(|m| m.len())
            .map_err(|e| e.to_string());
        // SAFETY : chemin C valide, LVGL initialisé.
        let font = unsafe { sys::lv_tiny_ttf_create_file(c.as_ptr(), size) };
        crate::zlog!("[zk] police {tag}({size}) {path} : fichier={fichier:?} → {font:p}");
        if !font.is_null() {
            return font as usize;
        }
    }
    crate::zlog!("[zk] aucune police ouvrable ({tag}) → LV_FONT_DEFAULT (tofu accents)");
    0
}
