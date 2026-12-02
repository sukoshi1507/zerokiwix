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
use std::fs::File;
use std::os::fd::AsRawFd;
use std::sync::OnceLock;

use lvgl_rust::{Font, sys};

use crate::i18n::{Lang, lang};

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

/// Titres de la démo d'aide.
const SIZE_BIG: i32 = 30;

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

/// Police du corps. Les `usize` rangés dans un [`Slot`] sont des
/// `*mut lv_font_t` (`0` = aucun chemin) : le pointeur brut n'est pas `Sync`.
static FONT: Slot = Slot::new();
/// Idem pour [`small`] (bandeau, information de barre de titre).
static SMALL: Slot = Slot::new();
/// Idem pour [`row`] (libellés de lignes de liste).
static ROW: Slot = Slot::new();
/// Idem pour [`big`] (titres de la démo d'aide).
static BIG: Slot = Slot::new();

/// Grande police des titres de la démo d'aide.
pub fn big() -> Option<&'static Font> {
    font_of(&BIG, SIZE_BIG, "titre")
}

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

/// Les polices d'une taille.
struct Slot {
    /// Variante par défaut de la collection (formes japonaises).
    base: OnceLock<usize>,
    /// Variante chinoise simplifiée, créée à la première demande.
    sc: OnceLock<usize>,
    /// Police remise aux widgets : copie de l'une des deux, réécrite par
    /// [`select_language`] sans que les styles aient à changer de pointeur.
    live: OnceLock<usize>,
}

impl Slot {
    const fn new() -> Self {
        Slot { base: OnceLock::new(), sc: OnceLock::new(), live: OnceLock::new() }
    }

    /// La police qui convient à la langue active ; `0` si aucune.
    fn wanted(&self, size: i32, tag: &str) -> usize {
        if lang() == Lang::Zh {
            let sc = *self.sc.get_or_init(|| load_sc(size, tag));
            if sc != 0 {
                return sc;
            }
        }
        *self.base.get_or_init(|| load(size, tag))
    }
}

/// Réécrit les polices déjà remises aux widgets avec la variante de la
/// langue active. Renvoie `true` si l'une d'elles a changé : l'appelant
/// doit alors faire recalculer les styles.
pub fn select_language() -> bool {
    let mut changed = false;
    for (slot, size, tag) in [(&FONT, SIZE, "corps"), (&ROW, SIZE_ROW, "ligne"), (&SMALL, SIZE_SMALL, "petite"), (&BIG, SIZE_BIG, "titre")] {
        let Some(&live) = slot.live.get() else { continue };
        let source = slot.wanted(size, tag);
        if live == 0 || source == 0 {
            continue;
        }
        let (live, source) = (live as *mut sys::lv_font_t, source as *const sys::lv_font_t);
        // SAFETY : deux polices vivantes et distinctes (`live` est notre
        // copie) ; LVGL ne dessine pas pendant ce temps (token détenu).
        unsafe {
            if (*live).dsc != (*source).dsc {
                std::ptr::copy_nonoverlapping(source, live, 1);
                changed = true;
            }
        }
    }
    changed
}

fn font_of(slot: &Slot, size: i32, tag: &str) -> Option<&'static Font> {
    let ptr = *slot.live.get_or_init(|| {
        let source = slot.wanted(size, tag) as *const sys::lv_font_t;
        if source.is_null() {
            return 0;
        }
        // SAFETY : police vivante ; la copie, jamais libérée, partage son
        // descripteur.
        let copy = Box::new(unsafe { std::ptr::read(source) });
        Box::into_raw(copy) as usize
    });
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

/// Index de « Noto Sans CJK SC » dans les collections Noto (JP, KR, SC, TC, HK).
const FACE_SC: usize = 2;

/// TinyTTF ouvre toujours la première variante d'une collection. On fait
/// pointer cette première entrée vers la variante `face` ; `false` si
/// `data` n'est pas une collection qui la contient.
fn patch_face(data: &mut [u8], face: usize) -> bool {
    if data.len() < 12 || &data[..4] != b"ttcf" {
        return false;
    }
    let count = u32::from_be_bytes([data[8], data[9], data[10], data[11]]) as usize;
    let at = 12 + face * 4;
    if face >= count || data.len() < at + 4 {
        return false;
    }
    data.copy_within(at..at + 4, 12);
    true
}

/// Projette la collection en mémoire en copie privée (seules les pages lues
/// sont chargées, le fichier n'est pas modifié) et choisit la variante SC.
/// La projection vit autant que l'application.
fn map_sc() -> Option<(usize, usize)> {
    for path in CANDIDATES {
        let path = path.strip_prefix("A:").unwrap_or(path);
        let Ok(file) = File::open(path) else { continue };
        let Ok(len) = file.metadata().map(|m| m.len() as usize) else { continue };
        if len == 0 {
            continue;
        }
        // SAFETY : descripteur ouvert, longueur du fichier ; MAP_PRIVATE :
        // nos écritures restent dans ce processus.
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if p == libc::MAP_FAILED {
            continue;
        }
        // SAFETY : `p` désigne `len` octets projetés, sans autre référence.
        let data = unsafe { std::slice::from_raw_parts_mut(p.cast::<u8>(), len) };
        if patch_face(data, FACE_SC) {
            return Some((p as usize, len));
        }
        // SAFETY : projection créée ci-dessus, plus utilisée.
        unsafe { libc::munmap(p, len) };
    }
    None
}

/// Police chinoise simplifiée ; `0` si aucune collection ne convient.
fn load_sc(size: i32, tag: &str) -> usize {
    static MAP: OnceLock<Option<(usize, usize)>> = OnceLock::new();
    let Some((data, len)) = *MAP.get_or_init(map_sc) else { return 0 };
    // SAFETY : projection permanente de `len` octets, LVGL initialisé.
    let font = unsafe { sys::lv_tiny_ttf_create_data(data as *const _, len, size) };
    crate::zlog!("[zk] police {tag}({size}) variante SC → {font:p}");
    font as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wanted_face_becomes_the_first_one() {
        let mut ttc = b"ttcf\0\x01\0\0\0\0\0\x03".to_vec();
        for offset in [100u32, 200, 300] {
            ttc.extend(offset.to_be_bytes());
        }
        assert!(!patch_face(&mut ttc.clone(), 3), "variante absente");
        assert!(!patch_face(&mut b"OTTO00000000".to_vec(), 0), "pas une collection");
        assert!(patch_face(&mut ttc, 2));
        assert_eq!(ttc[12..16], 300u32.to_be_bytes());
    }
}
