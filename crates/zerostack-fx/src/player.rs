// SPDX-License-Identifier: MIT
//! Lecture en boucle d'un morceau PCM (16 bits, mono) par un lecteur externe :
//! `pw-cat` (PipeWire, le son de l'OS) sinon `aplay`. Repris du lecteur de
//! `zerostack-cardputer3d` (MIT), qui ne joue que ses propres morceaux.

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Player {
    child: Option<Child>,
    stop: Arc<AtomicBool>,
}

/// Octet de départ pour un décalage en secondes dans une boucle de `samples`
/// échantillons (toujours au début d'un échantillon).
fn first_byte(samples: usize, rate: u32, offset_secs: f32) -> usize {
    (offset_secs.max(0.0) * rate as f32) as usize % samples.max(1) * 2
}

impl Player {
    /// Joue `pcm` en boucle à partir de `offset_secs` ; s'arrête quand le
    /// lecteur est détruit. Sans programme de lecture disponible, il reste
    /// muet (voir [`Player::audible`]).
    pub fn start(pcm: &'static [i16], rate: u32, offset_secs: f32) -> Player {
        let rate_arg = rate.to_string();
        let players: [(&str, &[&str]); 2] = [
            ("pw-cat", &["--playback", "--raw", "--rate", &rate_arg, "--channels", "1", "--format", "s16", "-"]),
            ("aplay", &["-q", "-t", "raw", "-f", "S16_LE", "-r", &rate_arg, "-c", "1", "-D", "default"]),
        ];
        let mut child = players.iter().find_map(|(cmd, args)| {
            Command::new(cmd).args(*args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
        });
        let stop = Arc::new(AtomicBool::new(false));
        if let Some(mut stdin) = child.as_mut().and_then(|c| c.stdin.take()) {
            let flag = stop.clone();
            std::thread::spawn(move || {
                let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
                if bytes.is_empty() {
                    return;
                }
                let mut chunk = &bytes[first_byte(pcm.len(), rate, offset_secs)..];
                // Le lecteur consomme en temps réel : le tube cadence la
                // boucle, et tuer le lecteur la termine (erreur d'écriture).
                while !flag.load(Ordering::Relaxed) && stdin.write_all(chunk).is_ok() {
                    chunk = &bytes;
                }
            });
        }
        Player { child, stop }
    }

    /// Un programme de lecture a été lancé.
    pub fn audible(&self) -> bool {
        self.child.is_some()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(c) = self.child.as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_starting_point_wraps_and_falls_on_a_sample() {
        assert_eq!(first_byte(1000, 100, 0.0), 0);
        assert_eq!(first_byte(1000, 100, 2.5), 500);
        assert_eq!(first_byte(1000, 100, 12.5), 500);
        assert_eq!(first_byte(1000, 100, -3.0), 0);
    }
}
