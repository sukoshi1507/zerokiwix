// SPDX-License-Identifier: MIT
//! Les voix d'un petit synthétiseur chiptune. Chacune **ajoute** son signal à
//! un tampon `f32` mono à [`RATE`] échantillons par seconde ; [`finish`]
//! normalise le mixage en PCM 16 bits.

use std::f32::consts::TAU;

pub const RATE: u32 = 22050;

/// Fréquence d'une note MIDI (69 = la 440).
pub fn freq(note: i8) -> f32 {
    440.0 * 2.0_f32.powf((f32::from(note) - 69.0) / 12.0)
}

/// Une note à onde impulsionnelle, ajoutée à `out` à partir de `at`.
pub fn pulse(out: &mut [f32], at: usize, len: usize, f: f32, duty: f32, gain: f32, vibrato: f32) {
    let mut phase = 0.0_f32;
    for i in 0..len {
        let Some(s) = out.get_mut(at + i) else { break };
        let t = i as f32 / RATE as f32;
        // Le vibrato n'arrive que sur les notes tenues.
        let wobble = if t > 0.18 { (t * 6.0 * TAU).sin() * vibrato } else { 0.0 };
        phase = (phase + f * (1.0 + wobble) / RATE as f32).fract();
        let attack = (t / 0.004).min(1.0);
        let decay = 0.55 + 0.45 * (-t * 9.0).exp();
        let release = ((len - i) as f32 / (RATE as f32 * 0.02)).min(1.0);
        // Retrait de la composante continue de l'onde asymétrique.
        let wave = if phase < duty { 1.0 - duty } else { -duty };
        *s += wave * gain * attack * decay * release;
    }
}

pub fn triangle_bass(out: &mut [f32], at: usize, len: usize, f: f32, gain: f32) {
    let mut phase = 0.0_f32;
    for i in 0..len {
        let Some(s) = out.get_mut(at + i) else { break };
        phase = (phase + f / RATE as f32).fract();
        let tri = 1.0 - 4.0 * (phase - 0.5).abs();
        let stepped = (tri * 7.5).round() / 7.5;
        let attack = (i as f32 / 40.0).min(1.0);
        let release = ((len - i) as f32 / 200.0).min(1.0);
        *s += stepped * gain * attack * release;
    }
}

pub fn kick(out: &mut [f32], at: usize) {
    let mut phase = 0.0_f32;
    for i in 0..RATE as usize * 14 / 100 {
        let Some(s) = out.get_mut(at + i) else { break };
        let t = i as f32 / RATE as f32;
        phase += (45.0 + 130.0 * (-t * 32.0).exp()) / RATE as f32;
        *s += (phase * TAU).sin() * 0.75 * (-t * 22.0).exp() * (i as f32 / 20.0).min(1.0);
    }
}

/// Bruit déterministe (xorshift) : le morceau est toujours identique.
pub fn noise(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed >> 16) as f32 / 32768.0 - 1.0
}

/// Coup de bruit : `bright` ne garde que les aigus, `body` ajoute un ton.
pub fn hit(out: &mut [f32], at: usize, secs: f32, gain: f32, bright: bool, body: f32, seed: &mut u32) {
    let mut last = 0.0;
    for i in 0..(secs * RATE as f32) as usize {
        let Some(s) = out.get_mut(at + i) else { break };
        let t = i as f32 / RATE as f32;
        let n = noise(seed);
        let v = if bright { (n - last) * 0.5 } else { n };
        last = n;
        let tone = (t * 190.0 * TAU).sin() * body;
        *s += (v + tone) * gain * (-t * 5.0 / secs).exp();
    }
}

/// Ajoute `voice` à `mix` avec des répétitions `(retard, gain)`. L'écho d'une
/// boucle se replie sur son début.
pub fn add_with_echo(mix: &mut [f32], voice: &[f32], taps: &[(usize, f32)]) {
    let len = mix.len().min(voice.len());
    for i in 0..len {
        let echo: f32 = taps.iter().map(|&(d, g)| voice[(i + len - d % len) % len] * g).sum();
        mix[i] += voice[i] + echo;
    }
}

/// Normalise à la crête `peak`, avec dix millisecondes de fondu de part et
/// d'autre du point de boucle, contre le clic.
pub fn finish(mix: &[f32], peak: f32) -> Vec<i16> {
    let max = mix.iter().fold(0.001_f32, |m, s| m.max(s.abs()));
    let fade = RATE as usize / 100;
    mix.iter()
        .enumerate()
        .map(|(i, s)| {
            let edge = (i.min(mix.len() - 1 - i) as f32 / fade as f32).min(1.0);
            (s / max * peak * edge) as i16
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voice_sounds_and_the_mix_is_normalised() {
        let mut mix = vec![0.0; RATE as usize];
        let mut seed = 1;
        pulse(&mut mix, 0, 2000, freq(69), 0.25, 0.3, 0.0);
        triangle_bass(&mut mix, 4000, 2000, freq(45), 0.3);
        kick(&mut mix, 8000);
        hit(&mut mix, 14000, 0.1, 0.2, true, 0.0, &mut seed);
        for at in [100, 4100, 8100, 14100] {
            assert!(mix[at..at + 500].iter().any(|s| s.abs() > 0.01), "{at}");
        }
        let pcm = finish(&mix, 24_000.0);
        let peak = pcm.iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0);
        assert!((20_000..=24_000).contains(&peak));
        assert_eq!((pcm[0], pcm[pcm.len() - 1]), (0, 0));
    }

    #[test]
    fn an_echo_repeats_and_wraps_around() {
        let mut voice = vec![0.0; 10];
        voice[8] = 1.0;
        let mut mix = vec![0.0; 10];
        add_with_echo(&mut mix, &voice, &[(3, 0.5)]);
        assert_eq!((mix[8], mix[1]), (1.0, 0.5));
    }
}
