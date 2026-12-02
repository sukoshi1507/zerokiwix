// SPDX-License-Identifier: MIT
//! Des cubes 3D qui rebondissent sur un sol quadrillé, un rebond par temps de
//! la musique, avec écrasement au contact et ombre portée.

use zerostack_cardputer3d::{Camera, Rgb, Scene, Surface, V3, Xf, fill_tri, line, mix, v3};

#[derive(Clone, Copy, Debug)]
pub struct Stage {
    pub camera: Camera,
    /// Hauteur du sol.
    pub floor: f32,
    /// Les cubes vont et viennent entre `-half_width` et `half_width`.
    pub half_width: f32,
    /// Hauteur d'un rebond du premier cube.
    pub height: f32,
    /// Temps de la musique.
    pub bpm: f32,
    pub sky: Rgb,
    pub shadow: Rgb,
}

#[derive(Clone, Copy, Debug)]
pub struct Cube {
    pub size: f32,
    pub color: Rgb,
    /// Rebondit et tourne ; sinon il repose sur le sol.
    pub moving: bool,
    /// Allure : 1 suit la musique.
    pub pace: f32,
}

/// Aller-retour linéaire entre -1 et 1.
fn ping_pong(x: f32) -> f32 {
    1.0 - 4.0 * (x.rem_euclid(1.0) - 0.5).abs()
}

impl Stage {
    /// Place du cube de rang `rank` à l'instant `t`, et son écrasement
    /// (1 = intact).
    pub fn place(&self, t: f32, rank: usize, cube: &Cube) -> (V3, f32) {
        let r = rank as f32;
        let rest = self.floor + cube.size / 2.0;
        if !cube.moving {
            let side = if rank % 2 == 0 { 1.0 } else { -1.0 };
            return (v3(r * 1.9 * side, rest, 0.0), 1.0);
        }
        let t = t * cube.pace;
        let phase = (t * self.bpm / 60.0 + r * 0.31).rem_euclid(1.0);
        let up = 4.0 * phase * (1.0 - phase);
        let squash = 1.0 - 0.28 * (1.0 - (up * 4.0).min(1.0));
        let x = ping_pong(t * (0.11 + r * 0.023) + r * 0.37) * self.half_width;
        let z = (t * 0.7 + r * 2.0).sin() * 0.55;
        (v3(x, rest + up * (self.height - r * 0.12), z), squash)
    }

    /// Le sol quadrillé, dans la couleur `glow`.
    pub fn floor_grid<S: Surface>(&self, c: &mut S, glow: Rgb) {
        let p = |x: f32, z: f32| self.camera.project(self.camera.view(v3(x, self.floor, z)));
        let wide = self.half_width + 1.0;
        for k in -5..=5 {
            let x = k as f32 * wide / 5.0;
            line(c, p(x, -1.2), p(x, 1.6), mix(self.sky, glow, 0.35));
        }
        for k in 0..5 {
            let z = -1.2 + k as f32 * 0.7;
            line(c, p(-wide, z), p(wide, z), mix(self.sky, glow, 0.5));
        }
    }

    fn drop_shadow<S: Surface>(&self, c: &mut S, at: V3, size: f32) {
        let height = at.y - self.floor - size / 2.0;
        let r = size * 0.62 / (1.0 + height * 0.7);
        let p = |dx: f32, dz: f32| self.camera.project(self.camera.view(v3(at.x + dx, self.floor, at.z + dz)));
        let q = [p(-r, 0.0), p(0.0, -r * 0.8), p(r, 0.0), p(0.0, r * 0.8)];
        fill_tri(c, [q[0], q[1], q[2]], self.shadow);
        fill_tri(c, [q[0], q[2], q[3]], self.shadow);
    }

    /// Les ombres puis les cubes ; le rang d'un cube est sa place dans la liste.
    pub fn draw<S: Surface>(&self, c: &mut S, t: f32, cubes: &[Cube]) {
        let mut scene = Scene::new(self.camera);
        for (rank, cube) in cubes.iter().enumerate() {
            let (at, squash) = self.place(t, rank, cube);
            self.drop_shadow(c, at, cube.size);
            let spin = if cube.moving { t * cube.pace } else { 0.6 };
            // Écrasé, il tourne moins : l'aplatissement reste lisible.
            let level = squash.powi(6);
            let xf = Xf { yaw: spin * 1.7 + rank as f32, pitch: spin * 1.1 * level, roll: spin * 0.6 * level, pos: at };
            let wide = cube.size * (2.0 - squash);
            scene.cuboid(v3(0.0, 0.0, 0.0), v3(wide, cube.size * squash, wide), cube.color, &xf);
        }
        scene.paint(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zerostack_cardputer3d::Pixels;

    fn stage() -> Stage {
        let camera = Camera { yaw: 0.0, pitch: -0.24, pivot: V3::default(), dist: 7.4, focal: 190.0, cx: 160.0, cy: 57.0 };
        Stage { camera, floor: -1.35, half_width: 3.5, height: 1.15, bpm: 126.0, sky: 0, shadow: 0 }
    }

    fn cube(moving: bool) -> Cube {
        Cube { size: 1.0, color: 0xff5fa2, moving, pace: 1.0 }
    }

    #[test]
    fn a_moving_cube_bounces_and_a_resting_one_stays() {
        let s = stage();
        let travel = |c: &Cube| {
            let (a, b) = (s.place(0.1, 0, c).0, s.place(0.35, 0, c).0);
            (a.x - b.x).abs() + (a.y - b.y).abs()
        };
        assert!(travel(&cube(true)) > 0.2);
        assert!(travel(&cube(false)) < 0.001);
    }

    #[test]
    fn a_cube_never_sinks_into_the_floor_nor_leaves_the_stage() {
        let s = stage();
        for i in 0..600 {
            let (at, squash) = s.place(i as f32 * 0.05, 0, &cube(true));
            assert!(at.y >= s.floor + 0.5 && at.y <= s.floor + 0.5 + s.height && at.x.abs() <= s.half_width + 0.01);
            assert!((0.7..=1.0).contains(&squash));
        }
    }

    #[test]
    fn it_draws_something() {
        let mut p = Pixels::new(320, 170, 0);
        stage().draw(&mut p, 0.3, &[cube(true)]);
        assert!(p.px.iter().filter(|c| **c != 0).count() > 100);
    }
}
