// SPDX-License-Identifier: MIT
//! Un tampon RGB565 vu comme une surface du moteur 3D.

use zerostack_cardputer3d::{Rgb, Surface};

pub struct Rgb565<'a> {
    pixels: &'a mut [u16],
    width: i32,
    height: i32,
}

impl<'a> Rgb565<'a> {
    /// `pixels` contient les lignes bout à bout ; la hauteur s'en déduit.
    pub fn new(pixels: &'a mut [u16], width: i32) -> Self {
        let width = width.max(1);
        let height = (pixels.len() / width as usize) as i32;
        Rgb565 { pixels, width, height }
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        ((0..self.width).contains(&x) && (0..self.height).contains(&y)).then(|| (y * self.width + x) as usize)
    }
}

fn pack(c: Rgb) -> u16 {
    (((c >> 8) & 0xf800) | ((c >> 5) & 0x07e0) | ((c >> 3) & 0x001f)) as u16
}

impl Surface for Rgb565<'_> {
    fn width(&self) -> i32 {
        self.width
    }
    fn height(&self) -> i32 {
        self.height
    }
    fn set(&mut self, x: i32, y: i32, c: Rgb) {
        if let Some(i) = self.index(x, y) {
            self.pixels[i] = pack(c);
        }
    }
    fn get(&self, x: i32, y: i32) -> Option<Rgb> {
        let p = u32::from(self.pixels[self.index(x, y)?]);
        let (r, g, b) = (p >> 11, (p >> 5) & 63, p & 31);
        Some(((r << 3 | r >> 2) << 16) | ((g << 2 | g >> 4) << 8) | (b << 3 | b >> 2))
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
        let (x0, x1) = (x.max(0), (x + w).min(self.width));
        if x1 <= x0 {
            return;
        }
        let p = pack(c);
        for yy in y.max(0)..(y + h).min(self.height) {
            let row = (yy * self.width) as usize;
            self.pixels[row + x0 as usize..row + x1 as usize].fill(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_round_trip_and_drawing_outside_is_ignored() {
        let mut buf = vec![0u16; 32 * 16];
        let mut s = Rgb565::new(&mut buf, 32);
        assert_eq!(s.height(), 16);
        for c in [0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff] {
            s.set(3, 4, c);
            assert_eq!(s.get(3, 4), Some(c));
        }
        s.set(-1, 0, 0xffffff);
        s.fill_rect(28, 12, 50, 50, 0xffffff);
        assert_eq!(s.get(31, 15), Some(0xffffff));
        assert_eq!(s.get(32, 0), None);
    }
}
