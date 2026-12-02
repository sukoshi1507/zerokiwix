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

/// Nombre d'écrans de l'application (§13.1 : un écran = un seul but).
pub const SCREEN_COUNT: usize = 7;

/// Identifiants d'écran (doivent suivre l'ordre de [`crate::ui::Screen`]).
pub const S_HOME: usize = 0;
pub const S_LIBRARY: usize = 1;
pub const S_SEARCH: usize = 2;
pub const S_CATALOG: usize = 3;
pub const S_DOWNLOADS: usize = 4;
pub const S_SERVER: usize = 5;
pub const S_SYSTEM: usize = 6;

/// Titre d'un écran (affiché à gauche dans la barre de titre, §13.1 règle 1).
pub fn screen_title(s: usize) -> &'static str {
    match (lang(), s) {
        (Lang::Fr, S_HOME) => "Zerokiwix",
        (Lang::Fr, S_LIBRARY) => "Bibliothèque",
        (Lang::Fr, S_SEARCH) => "Recherche",
        (Lang::Fr, S_CATALOG) => "Catalogue",
        (Lang::Fr, S_DOWNLOADS) => "Téléchargements",
        (Lang::Fr, S_SERVER) => "Serveur",
        (Lang::Fr, _) => "Système",
        (Lang::En, S_HOME) => "Zerokiwix",
        (Lang::En, S_LIBRARY) => "Library",
        (Lang::En, S_SEARCH) => "Search",
        (Lang::En, S_CATALOG) => "Catalog",
        (Lang::En, S_DOWNLOADS) => "Downloads",
        (Lang::En, S_SERVER) => "Server",
        (Lang::En, _) => "System",
    }
}

// --- Menu d'accueil --------------------------------------------------------

/// Entrée « Ma bibliothèque (n) » du menu d'accueil.
pub fn home_library(count: usize) -> String {
    match lang() {
        Lang::Fr => format!("Ma bibliothèque ({count})"),
        Lang::En => format!("My library ({count})"),
    }
}

pub fn home_download() -> &'static str {
    match lang() {
        Lang::Fr => "Télécharger",
        Lang::En => "Download",
    }
}

pub fn home_downloads() -> &'static str {
    match lang() {
        Lang::Fr => "Téléchargements",
        Lang::En => "Downloads",
    }
}

pub fn home_server() -> &'static str {
    match lang() {
        Lang::Fr => "Serveur",
        Lang::En => "Server",
    }
}

pub fn home_system() -> &'static str {
    match lang() {
        Lang::Fr => "Système",
        Lang::En => "System",
    }
}

// --- Bandeau de pastilles (§13.1 règle 2) ----------------------------------

/// Nombre de pastilles de touches en bas d'écran.
pub const PILL_COUNT: usize = 4;

/// Raccourci encadré de la pastille `i` (`F/X`, `Entrée`…).
pub fn pill_key(i: usize) -> &'static str {
    match (lang(), i) {
        (Lang::Fr, 0) => "F/X",
        (Lang::Fr, 1) => "Entrée",
        (Lang::Fr, 2) => "H",
        (Lang::Fr, _) => "Échap",
        (Lang::En, 0) => "F/X",
        (Lang::En, 1) => "Enter",
        (Lang::En, 2) => "H",
        (Lang::En, _) => "Esc",
    }
}

/// Mot en texte secondaire à droite du raccourci (`déplacer`, `choisir`…).
pub fn pill_label(i: usize) -> &'static str {
    match (lang(), i) {
        (Lang::Fr, 0) => "déplacer",
        (Lang::Fr, 1) => "choisir",
        (Lang::Fr, 2) => "aide",
        (Lang::Fr, _) => "retour",
        (Lang::En, 0) => "move",
        (Lang::En, 1) => "select",
        (Lang::En, 2) => "help",
        (Lang::En, _) => "back",
    }
}

// --- Bibliothèque ---------------------------------------------------------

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

/// Libellé de la ligne qui bascule le serveur (§13.1 : écran Serveur).
pub fn server_toggle(on: bool) -> &'static str {
    match (lang(), on) {
        (Lang::Fr, true) => "Arrêter le serveur",
        (Lang::Fr, false) => "Démarrer le serveur",
        (Lang::En, true) => "Stop server",
        (Lang::En, false) => "Start server",
    }
}

/// URL du serveur affichée sur l'écran Serveur (vide = hors ligne).
pub fn server_url(ip: &str, port: u16) -> String {
    if ip.is_empty() || ip == "—" {
        return "—".to_string();
    }
    format!("http://{ip}:{port}")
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

/// Aucun téléchargement en cours (ligne 0 de l'écran Téléchargements,
/// visible pour que le groupe de focus reste navigable, §13.1).
pub fn dl_empty() -> &'static str {
    match lang() {
        Lang::Fr => "Aucun téléchargement",
        Lang::En => "No download",
    }
}

// --- Système --------------------------------------------------------------

pub fn sys_info(mem_mb: u64, ip: &str) -> String {
    match lang() {
        Lang::Fr => format!("RAM: {mem_mb} Mo — IP: {ip}"),
        Lang::En => format!("RAM: {mem_mb} MB — IP: {ip}"),
    }
}

/// Nombre de fichiers (information de la barre de titre).
pub fn count_files(n: usize) -> String {
    match lang() {
        Lang::Fr => format!("{n} fichier(s)"),
        Lang::En => format!("{n} file(s)"),
    }
}

/// État bref ON/OFF (valeur à droite d'une ligne).
pub fn onoff(on: bool) -> &'static str {
    if on { "ON" } else { "OFF" }
}

/// Téléchargements en cours (information de la barre de titre).
pub fn dl_active(n: usize) -> String {
    match lang() {
        Lang::Fr => format!("{n} en cours"),
        Lang::En => format!("{n} running"),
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

// --- Aide et surcouches (§10.2, §13.1) ------------------------------------

pub fn help_title() -> &'static str {
    match lang() {
        Lang::Fr => "Aide",
        Lang::En => "Help",
    }
}

/// Corps de l'aide : une ligne par touche (§13.1 — plus d'onglets, la
/// navigation est écran par écran).
pub fn help_body() -> &'static str {
    match lang() {
        Lang::Fr => {
            "↑↓ ou F/X : déplacer\n\
             Entrée : choisir\n\
             Échap : retour (Accueil : quitter)\n\
             H : afficher / masquer cette aide"
        }
        Lang::En => {
            "↑↓ or F/X : move\n\
             Enter : select\n\
             Esc : back (Home : quit)\n\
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
            for i in 0..SCREEN_COUNT {
                assert!(!screen_title(i).is_empty(), "titre d'écran {i} vide en {l:?}");
            }
            for i in 0..PILL_COUNT {
                assert!(!pill_key(i).is_empty(), "pastille {i} sans touche en {l:?}");
                assert!(!pill_label(i).is_empty(), "pastille {i} sans mot en {l:?}");
            }
            for s in [
                lib_empty(),
                refresh_btn(),
                server(true),
                server(false),
                search_hint(),
                prev_btn(),
                next_btn(),
                dl_error(),
                dl_empty(),
                scan_btn(),
                poweroff_btn(),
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
                home_download(),
                home_downloads(),
                home_server(),
                home_system(),
                onoff(true),
                onoff(false),
                server_toggle(true),
                server_toggle(false),
            ] {
                assert!(!s.is_empty(), "chaîne vide en {l:?}");
            }
            assert!(!home_library(3).is_empty());
            assert!(!count_files(3).is_empty());
            assert!(!dl_active(2).is_empty());
            assert!(!status("10.0.0.1", 250).is_empty());
            assert!(!page_info(2, 7).is_empty());
            assert!(!sys_info(250, "10.0.0.1").is_empty());
            assert!(!wifi_row("Maison", 80).is_empty());
            assert!(!pw_failed("détail").is_empty());
            assert!(!hotspot_on("ZeroKiwix").is_empty());
            assert!(!server_url("10.42.0.1", 8080).is_empty());
            assert_eq!(server_url("", 8080), "—");
        }
        LANG.store(0, Ordering::Relaxed);
    }

    /// FR et EN doivent réellement différer (sinon la table est copiée).
    #[test]
    fn languages_differ() {
        LANG.store(0, Ordering::Relaxed);
        let fr = (screen_title(S_LIBRARY), lib_empty(), confirm_yes(), help_body(), home_download());
        LANG.store(1, Ordering::Relaxed);
        let en = (screen_title(S_LIBRARY), lib_empty(), confirm_yes(), help_body(), home_download());
        LANG.store(0, Ordering::Relaxed);
        assert_ne!(fr.0, en.0);
        assert_ne!(fr.1, en.1);
        assert_ne!(fr.2, en.2);
        assert_ne!(fr.3, en.3);
        assert_ne!(fr.4, en.4);
    }

    /// Les titres d'écran tiennent dans la barre de titre (§13.1 règle 1 :
    /// le nom à gauche cohabite avec l'information à droite). Le plus long
    /// est « Téléchargements » (15) : le nom reste en flex grow et l'info
    /// est en police 10 px, la barre fait 304 px utiles.
    #[test]
    fn screen_titles_are_short() {
        for i in 0..SCREEN_COUNT {
            for l in [Lang::Fr, Lang::En] {
                LANG.store(if l == Lang::Fr { 0 } else { 1 }, Ordering::Relaxed);
                assert!(
                    screen_title(i).chars().count() <= 15,
                    "titre {i} trop long en {l:?}"
                );
            }
        }
        LANG.store(0, Ordering::Relaxed);
    }

    /// Les quatre pastilles du bandeau (§13.1 règle 2, verbatim) :
    /// `F/X déplacer  Entrée choisir  H aide  Échap retour` / `F/X move
    /// Enter select  H help  Esc back`.
    #[test]
    fn pills_match_spec() {
        LANG.store(0, Ordering::Relaxed);
        let fr: Vec<String> = (0..PILL_COUNT)
            .map(|i| format!("{} {}", pill_key(i), pill_label(i)))
            .collect();
        LANG.store(1, Ordering::Relaxed);
        let en: Vec<String> = (0..PILL_COUNT)
            .map(|i| format!("{} {}", pill_key(i), pill_label(i)))
            .collect();
        LANG.store(0, Ordering::Relaxed);
        assert_eq!(fr, ["F/X déplacer", "Entrée choisir", "H aide", "Échap retour"]);
        assert_eq!(en, ["F/X move", "Enter select", "H help", "Esc back"]);
    }

    /// Le menu d'accueil n'affiche **jamais** « Éteindre » (§13.1) : la
    /// fermeture est en dernière ligne de l'écran Système, confirmée.
    #[test]
    fn home_menu_never_shuts_down() {
        for l in [Lang::Fr, Lang::En] {
            LANG.store(if l == Lang::Fr { 0 } else { 1 }, Ordering::Relaxed);
            for s in [
                home_library(4),
                home_download().to_string(),
                home_downloads().to_string(),
                home_server().to_string(),
                home_system().to_string(),
                help_title().to_string(),
            ] {
                assert_ne!(s, poweroff_btn(), "menu d'accueil = « Éteindre » en {l:?}");
            }
        }
        LANG.store(0, Ordering::Relaxed);
    }
}
