//! Compatibilité avec la glibc de l'appareil.

/// La chaîne croisée a une glibc plus récente (2.43) que l'OS de la carte
/// (Debian 13, 2.41), et son `atan2f` porte la nouvelle version de symbole :
/// le binaire ne démarrait pas. Cette définition locale, calculée en double
/// précision (`atan2`, présent depuis toujours), supprime la dépendance.
/// `packaging/build-deb.sh` refuse tout autre symbole trop récent.
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
// SAFETY : même signature et même contrat que la fonction de la libm.
#[unsafe(no_mangle)]
pub extern "C" fn atan2f(y: f32, x: f32) -> f32 {
    f64::from(y).atan2(f64::from(x)) as f32
}
