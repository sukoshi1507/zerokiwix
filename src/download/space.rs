//! La place libre est un bien **partagé** : jusqu'à quatre travailleurs (des
//! processus distincts) écrivent sur la même carte SD, et chacun voyait toute
//! la place libre comme la sienne.
//!
//! Chaque travailleur inscrit donc, à côté de sa destination, la taille finale
//! qu'il attend (`X.zim.reserve`), sous un verrou de dossier : le suivant
//! retranche de la place libre ce qui reste à écrire pour les travailleurs
//! **vivants** (verrou `.lock` tenu), avant de juger si la sienne suffit. Un
//! fichier `.reserve` laissé par un travailleur mort est ignoré.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::jobs::{beside, running};
use super::manager::{check_room, NoSpace};

pub(super) const RESERVE: &str = ".reserve";
const DIR_LOCK: &str = ".zerokiwix-space.lock";

/// La réservation d'un travailleur ; le fichier disparaît avec elle.
#[derive(Debug)]
pub struct Reservation {
    path: Option<PathBuf>,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if let Some(p) = &self.path {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Verrou exclusif sur le dossier, le temps de lire les réservations des
/// autres puis d'écrire la sienne.
fn lock_dir(dir: &Path) -> io::Result<File> {
    let f = OpenOptions::new().create(true).read(true).write(true).truncate(false).open(dir.join(DIR_LOCK))?;
    f.lock()?;
    Ok(f)
}

/// Ce que les autres travailleurs vivants ont encore à écrire.
fn owed_to_others(dir: &Path, own: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    let mut owed = 0u64;
    for entry in rd.flatten() {
        let Some(file) = entry.file_name().into_string().ok() else { continue };
        let Some(name) = file.strip_suffix(RESERVE) else { continue };
        let other = dir.join(name);
        if other == own || !running(&other) {
            continue;
        }
        let total: u64 = std::fs::read_to_string(entry.path()).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
        let have = std::fs::metadata(beside(&other, ".part")).map(|m| m.len()).unwrap_or(0);
        owed = owed.saturating_add(total.saturating_sub(have));
    }
    owed
}

/// Vérifie qu'il reste de la place pour `remaining` octets, **après** ce que
/// les autres travailleurs ont déjà réclamé, puis réserve la sienne.
/// `remaining` inconnu : seule la marge est exigée, et rien n'est réservé.
pub fn reserve(dest: &Path, remaining: Option<u64>, reclaimed: u64, free: u64) -> Result<Reservation, NoSpace> {
    let dir = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // Le verrou n'est qu'une précaution : sans lui, on revient au contrôle seul.
    let _guard = lock_dir(dir).ok();
    let free = free.saturating_sub(owed_to_others(dir, dest));
    check_room(remaining.unwrap_or(0), reclaimed, free)?;
    let Some(remaining) = remaining else { return Ok(Reservation { path: None }) };
    let have = std::fs::metadata(beside(dest, ".part")).map(|m| m.len()).unwrap_or(0);
    // Un `.part` écrasé repart de zéro : la taille finale est `remaining`.
    let start = if reclaimed > 0 { 0 } else { have };
    let path = beside(dest, RESERVE);
    let written = File::create(&path).and_then(|mut f| write!(f, "{}", start.saturating_add(remaining)));
    Ok(Reservation { path: written.is_ok().then_some(path) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::jobs::acquire;
    use crate::download::manager::MARGIN;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zk-space-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Un autre travailleur vivant (verrou tenu) attend `total` octets, dont `have` déjà écrits.
    fn other_worker(dir: &Path, total: u64, have: usize) -> File {
        let other = dir.join("b.zim");
        let held = acquire(&other).unwrap().unwrap();
        std::fs::write(beside(&other, RESERVE), total.to_string()).unwrap();
        std::fs::write(beside(&other, ".part"), vec![0; have]).unwrap();
        held
    }

    #[test]
    fn what_another_live_worker_still_owes_is_not_free() {
        let dir = temp("owed");
        let _b = other_worker(&dir, 1000, 0);
        let dest = dir.join("a.zim");
        // 1 500 libres, 1 000 déjà promis à l'autre : 600 ne tiennent pas.
        let err = reserve(&dest, Some(600), 0, 1500 + MARGIN).unwrap_err();
        assert_eq!(err.free, 500 + MARGIN);
        assert!(reserve(&dest, Some(500), 0, 1500 + MARGIN).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_part_already_written_by_the_other_is_not_owed_twice() {
        let dir = temp("written");
        let _b = other_worker(&dir, 1000, 900);
        let dest = dir.join("a.zim");
        assert!(reserve(&dest, Some(600), 0, 700 + MARGIN).is_ok(), "il ne reste que 100 à l'autre");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_dead_worker_reserves_nothing_and_a_reservation_goes_with_its_owner() {
        let dir = temp("dead");
        std::fs::write(dir.join("b.zim.reserve"), "999999").unwrap();
        let dest = dir.join("a.zim");
        let room = reserve(&dest, Some(600), 0, 700 + MARGIN).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.zim.reserve")).unwrap(), "600");
        drop(room);
        assert!(!dir.join("a.zim.reserve").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unknown_size_asks_for_the_margin_only() {
        let dir = temp("unknown");
        let dest = dir.join("a.zim");
        assert!(reserve(&dest, None, 0, MARGIN).is_ok());
        assert!(!dir.join("a.zim.reserve").exists());
        assert!(reserve(&dest, None, 0, MARGIN - 1).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
