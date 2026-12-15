//! La musique de la page des téléchargements : un morceau chiptune original,
//! entièrement calculé (aucun échantillon). 16 mesures à 126 bpm en la mineur,
//! en deux parties de 8, qui bouclent.
//!
//! Les voix viennent de [`zerostack_cardputer3d::synth`] : mélodie en onde impulsionnelle (25 %) avec écho, arpèges en doubles
//! croches (12,5 %), basse triangle à 16 paliers, grosse caisse, caisse claire
//! et charleston au bruit.

use std::sync::OnceLock;

use zerostack_cardputer3d::synth::{add_with_echo, finish, freq, hit, kick, pulse, triangle_bass, RATE};

pub const BPM: f32 = 126.0;
pub const BARS: usize = 16;
/// Une double croche tombe sur un nombre entier d'échantillons.
const STEP: usize = RATE as usize * 60 / 126 / 4;
const BAR: usize = STEP * 16;

/// Silence et tenue dans la partition.
const R: i8 = 0;
const H: i8 = -1;

/// Fondamentale (note MIDI) et tierce de chaque mesure.
const CHORDS: [(i8, i8); BARS] = [
    (45, 3),
    (41, 4),
    (48, 4),
    (43, 4),
    (45, 3),
    (41, 4),
    (43, 4),
    (40, 4),
    (41, 4),
    (43, 4),
    (40, 3),
    (45, 3),
    (41, 4),
    (43, 4),
    (48, 4),
    (40, 4),
];

/// La mélodie, en croches (8 par mesure).
#[rustfmt::skip]
const LEAD: [[i8; 8]; BARS] = [
    [76, H, 81, 76, R, 72, 74, 76],
    [77, H, 76, 72, H, H, R, 69],
    [76, H, 79, 76, R, 72, 74, 76],
    [74, H, 71, 67, H, H, R, R],
    [76, H, 81, 76, R, 83, 84, 83],
    [81, H, 77, 72, H, 77, 81, H],
    [79, H, 74, 71, 74, 79, 83, H],
    [80, H, H, 76, H, H, R, R],
    [81, 81, R, 84, H, 81, 77, H],
    [83, 83, R, 86, H, 83, 79, H],
    [79, H, 76, 79, 83, H, 79, 76],
    [81, H, H, H, 72, 76, 81, H],
    [84, H, 81, 77, 84, H, 81, 77],
    [86, H, 83, 79, 86, H, 83, 79],
    [88, H, 84, 79, 76, 79, 84, 88],
    [88, 86, 83, 80, 76, H, H, R],
];

fn render() -> Vec<i16> {
    let mut mix = vec![0.0_f32; BAR * BARS];
    let mut lead = vec![0.0_f32; BAR * BARS];
    let mut seed = 0x2545_f491_u32;

    for (b, &(root, third)) in CHORDS.iter().enumerate() {
        let at = b * BAR;
        // Basse : octaves alternées en croches, le rebond du morceau.
        for e in 0..8 {
            let note = root - 12 + if e % 2 == 1 { 12 } else { 0 };
            triangle_bass(&mut mix, at + e * 2 * STEP, STEP * 2 - 180, freq(note), 0.34);
        }
        // Arpège en doubles croches.
        let tones = [0, third, 7, 12, 7, third];
        for s in 0..16 {
            let note = root + 12 + tones[(s + b) % tones.len()];
            let gain = if b < 8 { 0.085 } else { 0.11 };
            pulse(&mut mix, at + s * STEP, STEP - 60, freq(note), 0.125, gain, 0.0);
        }
        // Batterie.
        for beat in 0..4 {
            let on = at + beat * 4 * STEP;
            if beat % 2 == 0 {
                kick(&mut mix, on);
            } else {
                hit(&mut mix, on, 0.12, 0.24, false, 0.5, &mut seed);
            }
            hit(&mut mix, on + 2 * STEP, 0.035, 0.22, true, 0.0, &mut seed);
            if b >= 8 {
                hit(&mut mix, on + 3 * STEP, 0.02, 0.12, true, 0.0, &mut seed);
            }
        }
        kick(&mut mix, at + 10 * STEP);
        // Roulement à la fin de chaque partie.
        if b % 8 == 7 {
            for s in 12..16 {
                hit(&mut mix, at + s * STEP, 0.07, 0.14 + 0.03 * (s - 12) as f32, false, 0.3, &mut seed);
            }
        }
        // Mélodie.
        let mut e = 0;
        while e < 8 {
            let note = LEAD[b][e];
            let mut n = 1;
            while e + n < 8 && LEAD[b][e + n] == H {
                n += 1;
            }
            if note > R {
                pulse(&mut lead, at + e * 2 * STEP, n * 2 * STEP - 90, freq(note), 0.25, 0.30, 0.007);
            }
            e += n;
        }
    }

    // Écho de la mélodie à la croche pointée.
    add_with_echo(&mut mix, &lead, &[(3 * STEP, 0.34), (6 * STEP, 0.13)]);
    finish(&mix, 24_000.0)
}

/// Le morceau, calculé au premier appel (à faire hors du fil de l'interface).
pub fn pcm() -> &'static [i16] {
    static PCM: OnceLock<Vec<i16>> = OnceLock::new();
    PCM.get_or_init(render)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_is_sixteen_whole_bars_and_deterministic() {
        assert_eq!(STEP as f32, RATE as f32 * 60.0 / BPM / 4.0);
        assert_eq!(pcm().len(), BAR * BARS);
        assert_eq!(render(), pcm());
    }

    #[test]
    fn every_bar_sounds_and_nothing_clips() {
        for (b, bar) in pcm().chunks(BAR).enumerate() {
            let rms = (bar.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / bar.len() as f64).sqrt();
            assert!(rms > 1500.0, "mesure {b} : {rms}");
        }
        let peak = pcm().iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0);
        assert!((20_000..=24_000).contains(&peak), "crête {peak}");
        assert!(pcm().first().copied().unwrap_or(1) == 0 && pcm().last().copied().unwrap_or(1) == 0);
    }

    #[test]
    fn the_score_is_well_formed() {
        for bar in LEAD {
            assert_ne!(bar[0], H, "une mesure ne commence pas par une tenue");
        }
    }
}
