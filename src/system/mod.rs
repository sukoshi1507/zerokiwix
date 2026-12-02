//! Outils système : mémoire, réseau (Wi-Fi), arrêt.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};

/// Octets qu'un utilisateur normal peut encore écrire sur le système de
/// fichiers qui contient `path` ; `None` si la question échoue.
pub fn free_bytes(path: &Path) -> Option<u64> {
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY : `statvfs` est une structure C d'entiers, le tout-zéro est valide.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY : `c` est une chaîne terminée par NUL qui survit à l'appel, `st`
    // est un paramètre de sortie valide.
    let ok = unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0;
    #[allow(clippy::unnecessary_cast)] // largeurs différentes sur armv7
    ok.then(|| (st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

/// Mémoire libre en Ko (lecture de `/proc/meminfo`).
pub fn mem_free_kb() -> Result<u64> {
    let s = std::fs::read_to_string("/proc/meminfo")?;
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            let kb: u64 = rest
                .split_whitespace()
                .next()
                .context("meminfo")?
                .parse()
                .unwrap_or(0);
            return Ok(kb);
        }
    }
    Ok(0)
}

/// Adresse IP locale de l'interface donnée (ou de la première non-loopback).
pub fn local_ip(iface: Option<&str>) -> Option<String> {
    let out = Command::new("ip")
        .args(["-4", "-o", "addr", "show"])
        .output()
        .ok()?;
    parse_local_ip(&String::from_utf8_lossy(&out.stdout), iface)
}

/// Extrait la première adresse IPv4 non-loopback de la sortie de
/// `ip -4 -o addr show`.
///
/// Format : `2: eth0    inet 192.168.1.5/24 brd … scope global …` — le nom
/// d'interface est au champ **1** (0 = `2:`), l'adresse suit `inet`.
fn parse_local_ip(text: &str, iface: Option<&str>) -> Option<String> {
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let name = it.nth(1)?;
        if name == "lo" {
            continue;
        }
        if let Some(want) = iface {
            if name != want {
                continue;
            }
        }
        if let Some(rest) = line.split("inet ").nth(1) {
            let ip = rest.split('/').next()?.to_string();
            return Some(ip);
        }
    }
    None
}

/// Liste les réseaux Wi-Fi visibles (`nmcli -t -f SSID,SIGNAL dev wifi list`).
pub fn wifi_scan() -> Result<Vec<(String, u8)>> {
    let out = Command::new("nmcli")
        .args(["-t", "-f", "SSID,SIGNAL", "dev", "wifi", "list", "--rescan", "yes"])
        .output()
        .context("nmcli")?;
    let mut nets = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let mut it = line.splitn(2, ':');
        let ssid = it.next().unwrap_or("").to_string();
        let signal: u8 = it.next().unwrap_or("0").parse().unwrap_or(0);
        if !ssid.is_empty() {
            nets.push((ssid, signal));
        }
    }
    nets.sort_by(|a, b| b.1.cmp(&a.1));
    Ok(nets)
}

/// Se connecte à un réseau (`nmcli dev wifi connect <ssid> password <psk>`).
///
/// En cas d'échec, le message de `nmcli` (stdout + stderr) est conservé :
/// c'est lui qui permet de distinguer un refus de droits d'un vrai
/// problème réseau (voir [`is_auth_error`]).
pub fn wifi_connect(ssid: &str, psk: &str) -> Result<()> {
    run_argv(&wifi_connect_args(ssid, psk))
}

/// argv complet de connexion à un réseau — utilisé aussi sous `sudo`
/// quand polkit refuse (§10.5, [`crate::state::RootPending`]).
pub fn wifi_connect_args(ssid: &str, psk: &str) -> Vec<String> {
    let mut v: Vec<String> = ["nmcli", "dev", "wifi", "connect", ssid]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    if !psk.is_empty() {
        v.push("password".into());
        v.push(psk.into());
    }
    v
}

/// Point d'accès Wi-Fi (étape 4) : profil **partagé** de NetworkManager
/// (`ipv4.method shared` — NM fournit le DHCP lui-même) : aucun service
/// `hostapd` ni `dnsmasq` en arrière-plan, la règle de la famille (§10.5)
/// est respectée.
pub const HOTSPOT_CON: &str = "zerokiwix-hotspot";
pub const HOTSPOT_SSID: &str = "ZeroKiwix";
/// Interface Wi-Fi de la carte (wlan0, cf. `../zerostack-cardputer3d`).
pub const WIFI_IFACE: &str = "wlan0";

/// argv de création du profil point d'accès (à exécuter seulement s'il
/// manque : `con add` échoue sinon).
pub fn hotspot_add_args() -> Vec<String> {
    [
        "nmcli", "--wait", "15", "con", "add", "type", "wifi", "ifname", WIFI_IFACE, "con-name",
        HOTSPOT_CON, "autoconnect", "no", "ssid", HOTSPOT_SSID, "wifi.mode", "ap",
        "ipv4.method", "shared",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

/// argv d'activation du point d'accès.
pub fn hotspot_up_args() -> Vec<String> {
    ["nmcli", "--wait", "15", "con", "up", HOTSPOT_CON]
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

/// argv de désactivation du point d'accès.
pub fn hotspot_down_args() -> Vec<String> {
    ["nmcli", "--wait", "15", "con", "down", HOTSPOT_CON]
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

/// Le profil du point d'accès existe-t-il ? (lecture seule : autorisée à
/// tout utilisateur, même sans polkit.)
pub fn hotspot_exists() -> Result<bool> {
    let out = Command::new("nmcli")
        .args(["-t", "-f", "NAME", "con", "show"])
        .output()
        .context("nmcli con show")?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.lines().any(|l| l == HOTSPOT_CON))
}

/// Le point d'accès est-il actif ?
pub fn hotspot_active() -> Result<bool> {
    let out = Command::new("nmcli")
        .args(["-t", "-f", "NAME,TYPE,DEVICE", "con", "show", "--active"])
        .output()
        .context("nmcli con show --active")?;
    Ok(parse_active(&String::from_utf8_lossy(&out.stdout)))
}

/// Première colonne de `nmcli -t -f NAME,TYPE,DEVICE con show --active`
/// (le nom peut contenir des `:` échappés, pas le nôtre).
fn parse_active(text: &str) -> bool {
    text.lines().any(|l| l.split(':').next() == Some(HOTSPOT_CON))
}

/// Séquence d'activation du point d'accès : création du profil s'il
/// manque, puis activation. Appelée **avant** la saisie du mot de passe
/// (la lecture de `con show` ne demande pas root) pour figer la séquence
/// dans [`crate::state::RootPending`].
pub fn hotspot_up_seq() -> Vec<Vec<String>> {
    let mut seq = Vec::new();
    if !hotspot_exists().unwrap_or(false) {
        seq.push(hotspot_add_args());
    }
    seq.push(hotspot_up_args());
    seq
}

/// Active le point d'accès (chemin direct, sans sudo).
pub fn hotspot_up() -> Result<()> {
    if !hotspot_exists()? {
        run_argv(&hotspot_add_args())?;
    }
    run_argv(&hotspot_up_args())
}

/// Désactive le point d'accès (sans erreur s'il est déjà arrêté).
pub fn hotspot_down() -> Result<()> {
    if hotspot_active()? {
        run_argv(&hotspot_down_args())?;
    }
    Ok(())
}

/// Exécute une séquence d'argv dans l'ordre, en s'arrêtant à la première
/// erreur (chemin direct, quand le processus a déjà root).
pub fn run_seq(seq: &[Vec<String>]) -> Result<()> {
    for argv in seq {
        run_argv(argv)?;
    }
    Ok(())
}

/// Exécute une argv complète (programme compris) et lève une erreur
/// portant le texte de la commande — c'est lui que [`is_auth_error`]
/// classifiera.
fn run_argv(argv: &[String]) -> Result<()> {
    let Some((prog, rest)) = argv.split_first() else {
        anyhow::bail!("commande vide");
    };
    let out = Command::new(prog)
        .args(rest)
        .output()
        .with_context(|| prog.clone())?;
    if !out.status.success() {
        let msg = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let msg = msg.trim();
        anyhow::bail!(if msg.is_empty() {
            "commande échouée".to_string()
        } else {
            msg.to_string()
        });
    }
    Ok(())
}

/// Un refus de droits (polkit) plutôt qu'un problème réseau ? Si oui et
/// que le processus n'est pas root, il faut le mot de passe (§10.5).
pub fn is_auth_error(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("not authorized")
        || m.contains("not permitted")
        || m.contains("permission denied")
        || m.contains("polkit")
        || m.contains("not allowed to")
}

/// Le processus tourne-t-il en root ? (uid de `/proc/self`)
pub fn is_root() -> bool {
    std::fs::metadata("/proc/self")
        .map(|m| m.uid() == 0)
        .unwrap_or(false)
}

/// Éteint proprement la carte.
pub fn poweroff() -> Result<()> {
    let status = Command::new("poweroff").status().context("poweroff")?;
    if !status.success() {
        anyhow::bail!("poweroff a échoué");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "1: lo    inet 127.0.0.1/8 scope host lo       valid_lft forever preferred_lft forever\n2: wlan0    inet 192.168.1.42/24 brd 192.168.1.255 scope global wlan0       valid_lft forever preferred_lft forever\n3: eth0    inet 10.0.0.7/24 brd 10.0.0.255 scope global eth0       valid_lft forever preferred_lft forever\n";

    /// `lo` doit être ignoré (le bug initial renvoyait 127.0.0.1).
    #[test]
    fn skips_loopback() {
        assert_eq!(parse_local_ip(SAMPLE, None).as_deref(), Some("192.168.1.42"));
    }

    #[test]
    fn honours_interface() {
        assert_eq!(parse_local_ip(SAMPLE, Some("eth0")).as_deref(), Some("10.0.0.7"));
        assert_eq!(parse_local_ip(SAMPLE, Some("wlan0")).as_deref(), Some("192.168.1.42"));
        assert_eq!(parse_local_ip(SAMPLE, Some("tun0")), None);
    }

    #[test]
    fn loopback_only_is_none() {
        assert_eq!(parse_local_ip("1: lo    inet 127.0.0.1/8 scope host lo\n", None), None);
    }

    #[test]
    fn no_ipv4_is_none() {
        assert_eq!(parse_local_ip("", None), None);
    }

    #[test]
    fn auth_errors_are_recognised() {
        assert!(is_auth_error(
            "Error: Connection activation failed: Not authorized to control networking."
        ));
        assert!(is_auth_error("nmcli: Permission denied"));
        assert!(is_auth_error("not allowed to use this command"));
        assert!(!is_auth_error("Error: SSID not found"));
        assert!(!is_auth_error("timeout"));
    }

    #[test]
    fn root_check_does_not_panic() {
        // Résultat selon la machine : le test vérifie seulement que la
        // lecture de /proc/self est propre (ni panic, ni unsafe).
        let _ = is_root();
    }

    /// Le profil point d'accès est un argv de `nmcli` : pas de shell,
    /// pas de métacaractère, interface et nom imposés par la famille.
    #[test]
    fn hotspot_argv_has_no_shell() {
        for argv in [
            hotspot_add_args(),
            hotspot_up_args(),
            hotspot_down_args(),
            wifi_connect_args("Maison", ""),
            wifi_connect_args("Maison", "s3cret"),
        ] {
            assert!(!argv.is_empty());
            assert_eq!(argv[0], "nmcli", "programme direct, jamais sh -c");
            for a in &argv {
                assert!(
                    !a.contains(';') && !a.contains('|') && !a.contains('$')
                        && !a.contains('`') && !a.contains('\n'),
                    "métacaractère dans {a:?}"
                );
            }
        }
        let add = hotspot_add_args();
        assert!(add.contains(&HOTSPOT_CON.to_string()));
        assert!(add.contains(&WIFI_IFACE.to_string()));
        assert!(add.contains(&"shared".to_string()), "DHCP fait par NM");
        // Le mot de passe Wi-Fi ne passe que par l'argv de connexion.
        assert!(!hotspot_up_args().iter().any(|a| a == "password"));
        assert_eq!(
            wifi_connect_args("Maison", ""),
            ["nmcli", "dev", "wifi", "connect", "Maison"]
        );
        assert_eq!(
            wifi_connect_args("Maison", "s3cret"),
            [
                "nmcli",
                "dev",
                "wifi",
                "connect",
                "Maison",
                "password",
                "s3cret"
            ]
        );
    }

    /// `nmcli -t -f NAME,TYPE,DEVICE con show --active` : seul le profil
    /// du point d'accès compte, quoi qu'il y ait d'autre.
    #[test]
    fn active_hotspot_is_detected() {
        assert!(parse_active(
            "Wired connection 1:802-3-ethernet:eth0\nzerokiwix-hotspot:wifi:wlan0\n"
        ));
        assert!(!parse_active(
            "Wired connection 1:802-3-ethernet:eth0\nMaison:wifi:wlan0\n"
        ));
        assert!(!parse_active(""));
        // Un profil dont le nom *commence* pareil n'est pas le nôtre.
        assert!(!parse_active("zerokiwix-hotspot-2:wifi:wlan0\n"));
    }

    /// Une séquence s'arrête à la première erreur : on ne doit pas
    /// activer un profil qu'on n'a pas réussi à créer.
    #[test]
    fn a_sequence_stops_at_the_first_failure() {
        let ok = vec![vec!["true".to_string()]];
        assert!(run_seq(&ok).is_ok());

        let broken = vec![
            vec!["false".to_string()],
            vec!["true".to_string()],
        ];
        assert!(run_seq(&broken).is_err());

        let empty: Vec<Vec<String>> = Vec::new();
        assert!(run_seq(&empty).is_ok(), "séquence vide = rien à faire");
    }
}
