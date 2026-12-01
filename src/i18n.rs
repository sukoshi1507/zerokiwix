//! Chaînes de l'interface : **FR et EN**, un seul module (§10.3).
//!
//! Règle de la famille : jamais de texte en dur dans un écran — tout passe
//! par ici. La langue est [`crate::state::LANG`] (`0` = fra, `1` = eng),
//! basculée par `Cmd::ToggleLang` depuis l'écran Catalogue.
//!
//! Les fonctions sans argument renvoient `&'static str` ; celles qui
//! interporent un nombre ou un nom renvoient `String` (l'ordre des mots
//! diffère entre les deux langues, on ne peut pas se contenter d'un
//! gabarit commun).

use std::sync::atomic::Ordering;

use crate::state::LANG;

/// Langue courante, déduite de l'état partagé.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Fr,
    En,
}

/// Langue active (lecture de [`crate::state::LANG`]).
pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 0 {
        Lang::Fr
    } else {
        Lang::En
    }
}

/// Nom de l'onglet `i` (0..4).
pub fn tab(i: usize) -> &'static str {
    match (lang(), i) {
        (Lang::Fr, 0) => "Bibliothèque",
        (Lang::Fr, 1) => "Catalogue",
        (Lang::Fr, 2) => "Téléch.",
        (Lang::Fr, _) => "Système",
        (Lang::En, 0) => "Library",
        (Lang::En, 1) => "Catalogue",
        (Lang::En, 2) => "Downl.",
        (Lang::En, _) => "System",
    }
}

/// Nombre d'onglets (à garder en cohérence avec [`tab`]).
pub const TAB_COUNT: usize = 4;

// --- Bibliothèque ---------------------------------------------------------

pub fn lib_title(count: usize) -> String {
    match lang() {
        Lang::Fr => format!("Bibliothèque — {count} fichier(s)"),
        Lang::En => format!("Library — {count} file(s)"),
    }
}

pub fn lib_empty() -> &'static str {
    match lang() {
        Lang::Fr => "Aucun fichier .zim",
        Lang::En => "No .zim file",
    }
}

pub fn refresh_btn() -> &'static str {
    match lang() {
        Lang::Fr => "Rafraîchir",
        Lang::En => "Refresh",
    }
}

pub fn server(on: bool) -> &'static str {
    match (lang(), on) {
        (Lang::Fr, true) => "Serveur : ON",
        (Lang::Fr, false) => "Serveur : OFF",
        (Lang::En, true) => "Server: ON",
        (Lang::En, false) => "Server: OFF",
    }
}

pub fn status(ip: &str, mem_mb: u64) -> String {
    match lang() {
        Lang::Fr => format!("IP: {ip} — RAM: {mem_mb} Mo"),
        Lang::En => format!("IP: {ip} — RAM: {mem_mb} MB"),
    }
}

// --- Catalogue ------------------------------------------------------------

pub fn search_hint() -> &'static str {
    match lang() {
        Lang::Fr => "Recherche…",
        Lang::En => "Search…",
    }
}

pub fn search_btn() -> &'static str {
    match lang() {
        Lang::Fr => "Rechercher",
        Lang::En => "Search",
    }
}

pub fn lang_btn() -> String {
    match lang() {
        Lang::Fr => "Langue : FR".to_string(),
        Lang::En => "Langue : EN".to_string(),
    }
}

pub fn prev_btn() -> &'static str {
    match lang() {
        Lang::Fr => "◀ Précédent",
        Lang::En => "◀ Previous",
    }
}

pub fn next_btn() -> &'static str {
    match lang() {
        Lang::Fr => "Suivant ▶",
        Lang::En => "Next ▶",
    }
}

pub fn page_info(page: usize, count: usize) -> String {
    // Une seule ligne de 100 px dans la colonne de droite du catalogue :
    // la version longue (`… résultat(s)`) y était tronquée par les points
    // de conduite. `count` = résultats de la page courante.
    format!("Page {page} — {count}")
}

// --- Téléchargements ------------------------------------------------------

pub fn dl_error() -> &'static str {
    match lang() {
        Lang::Fr => "ERREUR",
        Lang::En => "ERROR",
    }
}

pub fn dl_done(size: &str) -> String {
    format!("✓ {size}")
}

pub fn dl_paused(percent: u8) -> String {
    format!("‖ {percent}%")
}

pub fn dl_running(percent: u8, kbps: u64) -> String {
    match lang() {
        Lang::Fr => format!("{percent}% — {kbps} Ko/s"),
        Lang::En => format!("{percent}% — {kbps} kB/s"),
    }
}

pub fn dl_row(name: &str, status: &str) -> String {
    format!("{name} — {status}")
}

// --- Système --------------------------------------------------------------

pub fn sys_info(mem_mb: u64, ip: &str) -> String {
    match lang() {
        Lang::Fr => format!("RAM: {mem_mb} Mo — IP: {ip}"),
        Lang::En => format!("RAM: {mem_mb} MB — IP: {ip}"),
    }
}

pub fn scan_btn() -> &'static str {
    match lang() {
        Lang::Fr => "Scanner les réseaux",
        Lang::En => "Scan networks",
    }
}

pub fn poweroff_btn() -> &'static str {
    match lang() {
        Lang::Fr => "Éteindre",
        Lang::En => "Shut down",
    }
}

// --- Point d'accès Wi-Fi (étape 4) -----------------------------------------

pub fn hotspot_btn() -> &'static str {
    match lang() {
        Lang::Fr => "Point d'accès",
        Lang::En => "Wi-Fi hotspot",
    }
}

/// Journal après activation du point d'accès.
pub fn hotspot_on(ssid: &str) -> String {
    match lang() {
        Lang::Fr => format!("Point d'accès actif : {ssid}"),
        Lang::En => format!("Hotspot on: {ssid}"),
    }
}

/// Journal après désactivation du point d'accès.
pub fn hotspot_off() -> &'static str {
    match lang() {
        Lang::Fr => "Point d'accès désactivé.",
        Lang::En => "Hotspot off.",
    }
}

pub fn wifi_row(ssid: &str, signal: u8) -> String {
    format!("{ssid} ({signal}%)")
}

// --- Bandeau d'aide et surcouches (§10.2) ---------------------------------

/// Bandeau permanent en bas d'écran : les pastilles de touches.
pub fn help_bar() -> &'static str {
    match lang() {
        Lang::Fr => "[Enter] valider   [Esc] retour   [H] aide",
        Lang::En => "[Enter] select   [Esc] back   [H] help",
    }
}

pub fn help_title() -> &'static str {
    match lang() {
        Lang::Fr => "Aide",
        Lang::En => "Help",
    }
}

/// Corps de l'aide : une ligne par touche, même chose dans les deux langues
/// (les touches ne se traduisent pas).
pub fn help_body() -> &'static str {
    match lang() {
        Lang::Fr => {
            "↑↓ ou F/X : bouger   ←→ ou Z/C : gauche/droite\n\
             Tab : onglet suivant   Entrée : valider\n\
             Échap : retour / quitter la saisie\n\
             H : afficher / masquer cette aide"
        }
        Lang::En => {
            "↑↓ or F/X : move   ←→ or Z/C : left/right\n\
             Tab : next tab   Enter : select\n\
             Esc : back / leave the text field\n\
             H : show / hide this help"
        }
    }
}

pub fn close_btn() -> &'static str {
    match lang() {
        Lang::Fr => "Fermer",
        Lang::En => "Close",
    }
}

pub fn confirm_title() -> &'static str {
    match lang() {
        Lang::Fr => "Éteindre la carte ?",
        Lang::En => "Shut down the card?",
    }
}

pub fn confirm_body() -> &'static str {
    match lang() {
        Lang::Fr => "Les téléchargements en cours seront interrompus.",
        Lang::En => "Running downloads will be interrupted.",
    }
}

pub fn confirm_yes() -> &'static str {
    match lang() {
        Lang::Fr => "Oui, éteindre",
        Lang::En => "Yes, shut down",
    }
}

pub fn confirm_no() -> &'static str {
    match lang() {
        Lang::Fr => "Annuler",
        Lang::En => "Cancel",
    }
}

// --- Mot de passe root (§10.5) ---------------------------------------------

pub fn pw_title() -> &'static str {
    match lang() {
        Lang::Fr => "Mot de passe root",
        Lang::En => "Root password",
    }
}

pub fn pw_hint() -> &'static str {
    match lang() {
        Lang::Fr => "Mot de passe…",
        Lang::En => "Password…",
    }
}

pub fn pw_ok() -> &'static str {
    match lang() {
        Lang::Fr => "Valider",
        Lang::En => "OK",
    }
}

pub fn pw_empty() -> &'static str {
    match lang() {
        Lang::Fr => "Saisissez le mot de passe.",
        Lang::En => "Enter the password.",
    }
}

pub fn pw_refused() -> &'static str {
    match lang() {
        Lang::Fr => "Mot de passe refusé.",
        Lang::En => "Password refused.",
    }
}

pub fn pw_sandbox() -> &'static str {
    match lang() {
        Lang::Fr => "Élévation refusée : sandbox bwrap (NoNewPrivs).",
        Lang::En => "Elevation denied: bwrap sandbox (NoNewPrivs).",
    }
}

/// Échec `sudo` : le détail de la commande vient du backend.
pub fn pw_failed(msg: &str) -> String {
    match lang() {
        Lang::Fr => format!("sudo : {msg}"),
        Lang::En => format!("sudo: {msg}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Toutes les chaînes sans argument existent dans les deux langues et
    /// ne sont pas vides (§10.9 : test hors-ligne, sans appareil).
    #[test]
    fn both_languages_have_strings() {
        for l in [Lang::Fr, Lang::En] {
            LANG.store(if l == Lang::Fr { 0 } else { 1 }, Ordering::Relaxed);
            for i in 0..TAB_COUNT {
                assert!(!tab(i).is_empty(), "tab {i} vide en {l:?}");
            }
            for s in [
                lib_empty(),
                refresh_btn(),
                server(true),
                server(false),
                search_hint(),
                search_btn(),
                prev_btn(),
                next_btn(),
                dl_error(),
                scan_btn(),
                poweroff_btn(),
                help_bar(),
                help_title(),
                help_body(),
                close_btn(),
                confirm_title(),
                confirm_body(),
                confirm_yes(),
                confirm_no(),
                pw_title(),
                pw_hint(),
                pw_ok(),
                pw_empty(),
                pw_refused(),
                pw_sandbox(),
                hotspot_btn(),
                hotspot_off(),
            ] {
                assert!(!s.is_empty(), "chaîne vide en {l:?}");
            }
            assert!(!lib_title(3).is_empty());
            assert!(!status("10.0.0.1", 250).is_empty());
            assert!(!page_info(2, 7).is_empty());
            assert!(!sys_info(250, "10.0.0.1").is_empty());
            assert!(!wifi_row("Maison", 80).is_empty());
            assert!(!pw_failed("détail").is_empty());
            assert!(!hotspot_on("ZeroKiwix").is_empty());
        }
        LANG.store(0, Ordering::Relaxed);
    }

    /// FR et EN doivent réellement différer (sinon la table est copiée).
    #[test]
    fn languages_differ() {
        LANG.store(0, Ordering::Relaxed);
        let fr = (tab(0), lib_empty(), confirm_yes(), help_bar());
        LANG.store(1, Ordering::Relaxed);
        let en = (tab(0), lib_empty(), confirm_yes(), help_bar());
        LANG.store(0, Ordering::Relaxed);
        assert_ne!(fr.0, en.0);
        assert_ne!(fr.1, en.1);
        assert_ne!(fr.2, en.2);
        assert_ne!(fr.3, en.3);
    }

    /// Le nom de l'onglet Téléchargements tient dans la barre d'onglets.
    #[test]
    fn tab_labels_are_short() {
        for i in 0..TAB_COUNT {
            for l in [Lang::Fr, Lang::En] {
                LANG.store(if l == Lang::Fr { 0 } else { 1 }, Ordering::Relaxed);
                assert!(tab(i).chars().count() <= 12, "onglet {i} trop long");
            }
        }
        LANG.store(0, Ordering::Relaxed);
    }
}
