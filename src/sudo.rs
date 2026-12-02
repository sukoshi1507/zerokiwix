//! Élévation de privilèges par `sudo -S` (§10.5), d'après le module
//! `root.rs` de `zeromount` :
//!
//! * **jamais de règle sudoers** — le mot de passe est saisi dans l'app,
//!   gardé en mémoire seulement et vidé dès que la commande part ;
//! * il transite par `stdin` (`sudo -S -k -p ""`), jamais dans un
//!   argument, une variable d'environnement ou un journal ;
//! * pas de shell : `sudo` reçoit directement les arguments de la
//!   commande à exécuter.
//!
//! Le lanceur APPLaunch transmet `--sudo sudo` (§10.6) : c'est le mot
//! `sudo` de la ligne `Exec` qui autorise Gh0st OS à lever la sandbox
//! bwrap (`NoNewPrivs=1` — sans ce mot, `sudo` refuse toujours).

use crate::i18n;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// Résultat d'une commande exécutée sous `sudo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    /// Mot de passe refusé : l'utilisateur peut réessayer.
    PasswordRefused,
    /// La sandbox « no new privileges » interdit l'élévation.
    Sandboxed,
    Failed(String),
}

/// Vrai quand ce processus ne peut pas gagner de privilèges
/// (`NoNewPrivs: 1`), comme dans la sandbox bwrap de Gh0st OS : `sudo`
/// ne peut pas y donner root.
pub fn no_new_privs() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .map(|t| parse_no_new_privs(&t))
        .unwrap_or(false)
}

fn parse_no_new_privs(status: &str) -> bool {
    status
        .lines()
        .find_map(|l| l.strip_prefix("NoNewPrivs:"))
        .is_some_and(|v| v.trim() == "1")
}

/// La commande d'élévation utilisée pour obtenir root : `sudo`, ou le
/// chemin donné par le lanceur avec `--sudo` quand c'est un sudo. Le
/// `.desktop` APPLaunch écrit `--sudo sudo` pour que l'OS sache, dès la
/// ligne `Exec`, que cette app demande root (§10.5/§10.6).
pub fn sudo_command(requested: Option<&str>) -> String {
    match requested {
        Some(c) if std::path::Path::new(c).file_name().is_some_and(|n| n == "sudo") => c.to_owned(),
        _ => "sudo".to_owned(),
    }
}

/// Commande d'élévation transmise par le lanceur (`--sudo sudo`).
static ELEVATION: Mutex<String> = Mutex::new(String::new());

/// Enregistre la commande d'élévation du lanceur ; toute autre valeur
/// que « un chemin dont le nom est `sudo` » est ignorée.
pub fn set_elevation(cmd: &str) {
    let ok = sudo_command(Some(cmd));
    if let Ok(mut e) = ELEVATION.lock() {
        *e = ok;
    }
}

/// Commande d'élévation à utiliser (`sudo` par défaut).
pub fn elevation() -> String {
    match ELEVATION.lock() {
        Ok(e) if !e.is_empty() => e.clone(),
        _ => "sudo".to_owned(),
    }
}

/// Mot de passe saisi par l'utilisateur : **mémoire seulement** (§10.5),
/// vidé dès que la commande part, jamais écrit nulle part.
static PASSWORD: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Conserve le mot de passe avant exécution (copie des octets).
pub fn store_password(pw: &str) {
    if let Ok(mut p) = PASSWORD.lock() {
        p.clear();
        p.extend_from_slice(pw.as_bytes());
    }
}

/// Reprend le mot de passe (la statique est vidée au passage).
pub fn take_password() -> Vec<u8> {
    PASSWORD
        .lock()
        .map(|mut p| std::mem::take(&mut *p))
        .unwrap_or_default()
}

/// Vide un tampon de mot de passe : les zéros restent dans l'allocation
/// jusqu'à sa réutilisation, la longueur retombe à zéro.
pub fn wipe(buf: &mut Vec<u8>) {
    buf.fill(0);
    buf.clear();
}

/// Interprète la sortie de `sudo` et de la commande exécutée.
pub fn interpret(status_ok: bool, stdout: &str, stderr: &str) -> Outcome {
    if status_ok {
        return Outcome::Ok;
    }
    let e = stderr.to_lowercase();
    if e.contains("no new privileges") {
        return Outcome::Sandboxed;
    }
    if e.contains("try again")
        || e.contains("incorrect password")
        || e.contains("no password was provided")
        || e.contains("authentication failure")
    {
        return Outcome::PasswordRefused;
    }
    if e.contains("not in the sudoers") || e.contains("not allowed") {
        return Outcome::Failed(i18n::sudo_forbidden().into());
    }
    let last = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .or_else(|| stdout.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("");
    if last.is_empty() {
        Outcome::Failed(i18n::cmd_failed().into())
    } else {
        Outcome::Failed(last.chars().take(80).collect())
    }
}

/// Un job sudo : le résultat arrive par canal, l'appelant sonde.
pub struct RootJob {
    rx: Receiver<Outcome>,
    pub result: Option<Outcome>,
}

impl RootJob {
    /// Vrai si le job vient de finir.
    pub fn poll(&mut self) -> bool {
        if self.result.is_none() {
            if let Ok(r) = self.rx.try_recv() {
                self.result = Some(r);
                return true;
            }
        }
        false
    }
}

/// Lance `sudo -S -k -p "" <args…>` sur un thread propre. `password` est
/// vidé avant le retour ; le résultat se lit par [`RootJob::poll`].
pub fn spawn(password: &mut Vec<u8>, args: &[&str], timeout: Duration) -> RootJob {
    spawn_command(
        Command::new(elevation()),
        &["-S", "-k", "-p", ""],
        password,
        args,
        timeout,
    )
}

/// Exécute `cmd prefix… args…` avec le mot de passe sur `stdin`.
pub fn spawn_command(
    mut cmd: Command,
    prefix: &[&str],
    password: &mut Vec<u8>,
    args: &[&str],
    timeout: Duration,
) -> RootJob {
    let (tx, rx) = mpsc::channel();
    cmd.args(prefix)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut input = std::mem::take(password);
    input.push(b'\n');
    wipe(password); // déjà vide après `take` : par sécurité

    std::thread::spawn(move || {
        let outcome = (|| {
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Outcome::Failed(i18n::sudo_missing().into());
                }
                Err(e) => return Outcome::Failed(e.to_string()),
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&input);
            }
            wipe(&mut input);

            // Lecture dans des threads dédiés : une pipe pleine bloquerait
            // sinon l'enfant, et donc `try_wait` ci-dessous.
            let out_pipe = child.stdout.take();
            let t_out = std::thread::spawn(move || {
                let mut s = String::new();
                if let Some(mut p) = out_pipe {
                    let _ = p.read_to_string(&mut s);
                }
                s
            });
            let err_pipe = child.stderr.take();
            let t_err = std::thread::spawn(move || {
                let mut s = String::new();
                if let Some(mut p) = err_pipe {
                    let _ = p.read_to_string(&mut s);
                }
                s
            });

            let start = Instant::now();
            let status = loop {
                match child.try_wait() {
                    Ok(Some(s)) => break s,
                    Ok(None) if start.elapsed() > timeout => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Outcome::Failed(i18n::timed_out().into());
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                    Err(e) => return Outcome::Failed(e.to_string()),
                }
            };
            interpret(
                status.success(),
                &t_out.join().unwrap_or_default(),
                &t_err.join().unwrap_or_default(),
            )
        })();
        let _ = tx.send(outcome);
    });
    RootJob { rx, result: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_understood() {
        let _lock = crate::i18n::tests::lang_lock();
        assert_eq!(interpret(true, "", ""), Outcome::Ok);
        assert_eq!(
            interpret(false, "", "Sorry, try again.\nsudo: no password was provided\n"),
            Outcome::PasswordRefused
        );
        assert_eq!(
            interpret(false, "", "sukoshi is not in the sudoers file."),
            Outcome::Failed(i18n::sudo_forbidden().into())
        );
        assert_eq!(
            interpret(false, "", ""),
            Outcome::Failed("la commande a échoué".into())
        );
        let boxed = "sudo: The \"no new privileges\" flag is set, which prevents sudo from running as root.\nsudo: If sudo is running in a container, you may need to adjust the container configuration to disable the flag.\n";
        assert_eq!(interpret(false, "", boxed), Outcome::Sandboxed);
        assert_eq!(
            interpret(false, "", "nmcli: erreur fatale\n"),
            Outcome::Failed("nmcli: erreur fatale".into())
        );
        // Une sortie stdout sert de repli quand stderr est vide.
        assert_eq!(
            interpret(false, "Error: SSID introuvable\n", ""),
            Outcome::Failed("Error: SSID introuvable".into())
        );
    }

    fn run(script: &str, password: &str) -> (Outcome, Vec<u8>) {
        let mut pw = password.as_bytes().to_vec();
        let mut cmd = Command::new("sh");
        cmd.arg("-c");
        let mut job = spawn_command(cmd, &[script], &mut pw, &[], Duration::from_secs(10));
        while !job.poll() {
            std::thread::sleep(Duration::from_millis(10));
        }
        (
            job.result.unwrap_or_else(|| Outcome::Failed("pas de résultat".into())),
            pw,
        )
    }

    #[test]
    fn password_goes_to_stdin_and_is_wiped() {
        let _lock = crate::i18n::tests::lang_lock();
        let script = r#"read p; if [ "$p" = secret ]; then echo ok; else echo 'Sorry, try again.' >&2; exit 1; fi"#;
        let (o, left) = run(script, "secret");
        assert_eq!(o, Outcome::Ok);
        assert!(left.is_empty(), "le mot de passe doit être vidé");
        let (o, _) = run(script, "nope");
        assert_eq!(o, Outcome::PasswordRefused);
    }

    #[test]
    fn a_hung_helper_times_out() {
        let _lock = crate::i18n::tests::lang_lock();
        let mut pw = Vec::new();
        let mut cmd = Command::new("sh");
        cmd.arg("-c");
        let mut job = spawn_command(cmd, &["sleep 5"], &mut pw, &[], Duration::from_millis(200));
        while !job.poll() {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(job.result, Some(Outcome::Failed("délai dépassé".into())));
    }

    #[test]
    fn the_sandbox_flag_is_read_from_proc_status() {
        let _lock = crate::i18n::tests::lang_lock();
        assert!(parse_no_new_privs("Name:\tx\nNoNewPrivs:\t1\nSeccomp:\t0\n"));
        assert!(!parse_no_new_privs("Name:\tx\nNoNewPrivs:\t0\n"));
        assert!(!parse_no_new_privs("Name:\tx\n"));
    }

    #[test]
    fn only_a_sudo_is_accepted_as_the_elevation_command() {
        let _lock = crate::i18n::tests::lang_lock();
        assert_eq!(sudo_command(None), "sudo");
        assert_eq!(sudo_command(Some("sudo")), "sudo");
        assert_eq!(sudo_command(Some("/usr/bin/sudo")), "/usr/bin/sudo");
        assert_eq!(sudo_command(Some("rm")), "sudo", "tout le reste est ignoré");
        assert_eq!(sudo_command(Some("/tmp/evil")), "sudo");
    }

    #[test]
    fn the_password_buffer_is_wiped() {
        let _lock = crate::i18n::tests::lang_lock();
        let mut v = b"secret".to_vec();
        wipe(&mut v);
        assert!(v.is_empty());
        assert_eq!(v.capacity(), 6, "l'allocation garde les zéros");
    }

    #[test]
    fn stored_passwords_are_taken_once() {
        let _lock = crate::i18n::tests::lang_lock();
        store_password("azerty");
        assert_eq!(take_password(), b"azerty");
        assert!(take_password().is_empty(), "une seule reprise");
    }
}
