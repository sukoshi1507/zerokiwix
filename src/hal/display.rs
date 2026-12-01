//! Driver LVGL → framebuffer Linux (`/dev/fb0`).

use framebuffer::{Framebuffer, VarScreeninfo};
use lvgl_rust::{Display, DisplayCell, DrawBuf, DrawBuffers, Flush, FlushRequest, Lvgl, RenderMode};

/// Taille maximale du framebuffer gérée (les petits écrans du CM0 rentrent).
/// Deux tampons écran RGB565 = 2 × 480 × 320 × 2 ≈ 614 Ko en mémoire statique.
pub const MAX_W: usize = 480;
pub const MAX_H: usize = 320;

/// Nombre de bytes de tampon LVGL (RGB565 = 2 octets/pixel).
const DRAW_BYTES: usize = MAX_W * MAX_H * 2;

/// Tampons de dessin LVGL (statiques, pas d'allocation sur le heap).
static BUF_A: DrawBuf<DRAW_BYTES> = DrawBuf::new();
static BUF_B: DrawBuf<DRAW_BYTES> = DrawBuf::new();

/// Cellule du driver LVGL (statique, réclamée par `Display::create`).
pub static DISPLAY_CELL: DisplayCell<FbFlush> = DisplayCell::new();

/// Écrit les zones rendues par LVGL directement dans le mmap du framebuffer.
///
/// LVGL travaille en RGB565 (feature `color_depth_16`). Si le framebuffer
/// est en 32 bits (XRGB8888), chaque pixel est étendu à la volée.
pub struct FbFlush {
    ptr: *mut u8,
    width: usize,
    height: usize,
    line_length: usize,
    bpp: usize,
}

// SAFETY: le pointeur reste valide tant que le `Framebuffer` est vivant
// (géré par `App::new`, qui vit aussi longtemps que la boucle LVGL).
unsafe impl Send for FbFlush {}

impl FbFlush {
    /// Ouvre le framebuffer et prépare le driver.
    pub fn open(path: &str) -> anyhow::Result<(Framebuffer, Self)> {
        let mut fb = Framebuffer::new(path)?;
        let VarScreeninfo { xres, yres, bits_per_pixel, .. } = fb.var_screen_info;
        let line_length = fb.fix_screen_info.line_length as usize;
        let bpp = (bits_per_pixel as usize).div_ceil(8);
        let drv = Self {
            ptr: fb.frame.as_mut_ptr(),
            width: xres as usize,
            height: yres as usize,
            line_length,
            bpp,
        };
        Ok((fb, drv))
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }
}

impl Flush for FbFlush {
    fn flush(&mut self, mut req: FlushRequest<'_>) {
        let area = req.area();
        let stride = req.stride();
        let pixels = req.pixels();

        // Journalisation : les 3 premiers flushs puis 1 sur 2000 (savoir
        // si LVGL appelle jamais le driver, sans polluer le log).
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n < 3 || n % 2000 == 0 {
            crate::zlog!(
                "[zk] flush #{n} area=({},{})-({},{}) stride={stride} len={}",
                area.x1,
                area.y1,
                area.x2,
                area.y2,
                pixels.len()
            );
        }

        let x1 = area.x1.max(0) as usize;
        let y1 = area.y1.max(0) as usize;
        let x2 = (area.x2 as usize).min(self.width.saturating_sub(1));
        let y2 = (area.y2 as usize).min(self.height.saturating_sub(1));
        if x2 < x1 || y2 < y1 {
            return;
        }

        let rows = y2 - y1 + 1;
        let cols = x2 - x1 + 1;
        let src_row_bytes = cols * 2; // LVGL : RGB565
        let dst_row_bytes = cols * self.bpp;

        // Mode Direct/Full : `pixels` couvre **tout** l'écran (une ligne de
        // tampon = une ligne d'écran) → la zone commence à (x1, y1) dans le
        // tampon. Mode Partial : `pixels` ne contient que la zone → à 0.
        //
        // L'offset **horizontal** est essentiel : sans `x1 * 2`, une flush de
        // zone (`x1 > 0`) recopie la colonne gauche du tampon à droite —
        // l'onglet 1 recevait alors le contenu rendu de l'onglet 0.
        let plein = pixels.len() >= stride.saturating_mul(self.height);
        let src_base = if plein { y1 * stride + x1 * 2 } else { 0 };

        for row in 0..rows {
            let src_off = src_base + row * stride;
            let dst_off = (y1 + row) * self.line_length + x1 * self.bpp;
            if src_off + src_row_bytes > pixels.len() || dst_off + dst_row_bytes > self.line_length * self.height {
                break;
            }
            // SAFETY: bornes vérifiées ci-dessus.
            unsafe {
                let dst = self.ptr.add(dst_off);
                if self.bpp == 2 {
                    std::ptr::copy_nonoverlapping(pixels.as_ptr().add(src_off), dst, src_row_bytes);
                } else if self.bpp == 4 {
                    // RGB565 -> XRGB8888 (little endian : B, G, R, 0)
                    for px in 0..cols {
                        let s = pixels.as_ptr().add(src_off + px * 2);
                        let v = u16::from_le_bytes([*s, *s.add(1)]);
                        let r = ((v >> 11) & 0x1F) as u32;
                        let g = ((v >> 5) & 0x3F) as u32;
                        let b = (v & 0x1F) as u32;
                        let out = (r << 19) | (g << 10) | (b << 3);
                        let d = dst.add(px * 4);
                        std::ptr::copy_nonoverlapping(out.to_le_bytes().as_ptr(), d, 4);
                    }
                }
            }
        }
    }
}

/// Crée et installe la display LVGL sur le framebuffer.
///
/// Retourne la `Display` (à conserver vivante) et ses dimensions réelles.
pub fn create_display(
    lv: &mut Lvgl,
    driver: FbFlush,
    width: u32,
    height: u32,
) -> anyhow::Result<(Display, u32, u32)> {
    let buffers = DrawBuffers::double(&BUF_A, &BUF_B);
    let disp = Display::create(lv, &DISPLAY_CELL, driver, width, height, buffers, RenderMode::Direct)
        .map_err(|e| anyhow::anyhow!("Display::create: {e:?}"))?;
    Ok((disp, width, height))
}
