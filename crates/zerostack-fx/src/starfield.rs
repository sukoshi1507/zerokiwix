// SPDX-License-Identifier: MIT
//! Champ d'étoiles : elles viennent vers l'observateur, les proches laissent
//! une traînée, quelques-unes sont teintées.

use zerostack_cardputer3d::{Rgb, Surface, hsv, line, mix};

#[derive(Clone, Copy, Debug)]
pub struct Starfield {
    pub count: u32,
    /// Fraction de la profondeur parcourue par seconde.
    pub speed: f32,
    /// Point de fuite.
    pub centre: (i32, i32),
    pub sky: Rgb,
    pub star: Rgb,
}

impl Starfield {
    /// Efface la surface puis dessine les étoiles à l'instant `t`.
    pub fn draw<S: Surface>(&self, c: &mut S, t: f32) {
        c.fill_rect(0, 0, c.width(), c.height(), self.sky);
        let (cx, cy) = (self.centre.0 as f32, self.centre.1 as f32);
        for i in 0..self.count {
            let h = i.wrapping_add(7).wrapping_mul(2_654_435_761);
            let sx = ((h >> 3) & 1023) as f32 / 511.5 - 1.0;
            let sy = ((h >> 13) & 1023) as f32 / 511.5 - 1.0;
            let z = 1.0 - (((h >> 22) as f32 / 1024.0) + t * self.speed).fract();
            let at = |z: f32| ((cx + sx * 46.0 / (z + 0.12)) as i32, (cy + sy * 34.0 / (z + 0.12)) as i32);
            let twinkle = 0.8 + 0.2 * (t * 7.0 + i as f32).sin();
            let light = ((1.0 - z) * twinkle).clamp(0.0, 1.0);
            let tint = if i % 5 == 0 { hsv(0.55 + (i % 3) as f32 * 0.18, 0.45, 1.0) } else { self.star };
            let col = mix(self.sky, tint, 0.15 + light * 0.85);
            let (x, y) = at(z);
            if z < 0.35 {
                line(c, at(z + 0.05), (x, y), col);
                c.set(x + 1, y, col);
            } else {
                c.set(x, y, col);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerostack_cardputer3d::Pixels;

    #[test]
    fn the_sky_is_covered_and_the_stars_move() {
        let field = Starfield { count: 110, speed: 0.16, centre: (160, 56), sky: 0x05060c, star: 0xffffff };
        let (mut a, mut b) = (Pixels::new(320, 170, 0x123456), Pixels::new(320, 170, 0x123456));
        field.draw(&mut a, 1.0);
        field.draw(&mut b, 1.5);
        assert!(a.px.iter().all(|p| *p != 0x123456));
        assert_ne!(a.px, b.px);
    }
}
