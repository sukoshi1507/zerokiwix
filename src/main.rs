//! Point d'entrée : initialisation matérielle + boucle LVGL.

mod app;
mod catalog;
mod compat;
#[cfg(feature = "demo")]
mod demo;
mod download;
#[rustfmt::skip] // la même copie que les autres applications : on ne la reformate pas
mod gh0st;
mod hal;
mod i18n;
mod library;
mod music;
mod server;
mod settings;
mod state;
mod sudo;
mod system;
mod ui;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use lvgl_rust::{init, tick_inc, LvglAccess};

/// Verrou LVGL (toutes les appels LVGL passent par ce token).
static LVGL_LOCK: Mutex<()> = Mutex::new(());

/// Trace de diagnostic : affichée seulement si `ZK_DEBUG` est défini dans
/// l'environnement (§10.9 — le journal reste propre en fonctionnement normal).
#[macro_export]
macro_rules! zlog {
    ($($t:tt)*) => {{
        static ACTIF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *ACTIF.get_or_init(|| std::env::var_os("ZK_DEBUG").is_some()) {
            println!($($t)*);
        }
    }};
}

#[allow(dead_code)]
struct Guard(std::sync::MutexGuard<'static, ()>);
unsafe impl LvglAccess for Guard {}

fn main() -> Result<()> {
    // Runtime tokio mono-thread (RAM minimale).
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;

    rt.block_on(async { run().await })
}

async fn run() -> Result<()> {
    // Processus de téléchargement détaché (`download::jobs`) : ni écran ni
    // clavier.
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "--worker") {
        let dest = args.next().ok_or_else(|| anyhow::anyhow!("--worker attend un fichier"))?;
        if let Some(p) = settings::path() {
            state::set_lang(settings::load_lang(&p));
        }
        return download::jobs::work(std::path::Path::new(&dest)).await;
    }

    // 0. Mode démo (§10.9) : rendu hors matériel, aucun accès au
    //    framebuffer ni au clavier — les captures se font en local.
    //    Absent du binaire livré : `cargo build --features demo`.
    #[cfg(feature = "demo")]
    if let Some(args) = demo::parse()? {
        return demo::run(args);
    }

    // 1. Framebuffer
    let named = || gh0st::screen(320, 170).map(|(path, _)| path);
    let fb_path = std::env::var("ZK_FB").ok().or_else(named).unwrap_or_else(|| "/dev/fb0".into());
    let (fb, driver) = hal::display::FbFlush::open(&fb_path)?;
    let (w, h) = driver.size();
    crate::zlog!("[zk] framebuffer {fb_path} : {w}x{h} {}bpp", fb.var_screen_info.bits_per_pixel);

    // 2. LVGL
    crate::zlog!("[zk] phase: lvgl init");
    let mut guard = Guard(LVGL_LOCK.lock().unwrap());
    let mut session = init(&mut guard).map_err(|e| anyhow::anyhow!("lvgl init: {e:?}"))?;

    // 3. Groupe de focus (défaut AVANT toute création de widget), display,
    //    clavier.
    crate::zlog!("[zk] phase: group");
    let group = ui::init_group(&mut session)?;
    crate::zlog!("[zk] phase: display");
    let (_disp, _w, _h) = hal::create_display(&mut session, driver, w as u32, h as u32)?;
    let key_state = Arc::new(hal::KeyState::default());
    crate::zlog!("[zk] phase: keypad");
    let mut keypad = hal::keyboard::create_keypad(&mut session, Arc::clone(&key_state))?;
    keypad.set_group(&mut session, Some(group)).map_err(|e| anyhow::anyhow!("lvgl: {e:?}"))?;
    crate::zlog!("[zk] phase: evdev");
    let _evdev_threads = hal::spawn_keyboard(Arc::clone(&key_state));

    // 4. Interface + backend. La langue mémorisée est posée **avant** la
    //    construction : les widgets écrivent leurs textes fixes avec elle.
    if let Some(p) = settings::path() {
        state::set_lang(settings::load_lang(&p));
    }
    crate::zlog!("[zk] phase: build");
    ui::build(&mut session)?;
    crate::zlog!("[zk] build OK");
    tokio::spawn(app::run());
    // Gh0st OS: leave on SIGTERM, pause on the shell link while the server and the downloads go on behind.
    gh0st::catch_signals();
    let mut link = gh0st::Link::from_env();
    ui::set_linked(link.fd().is_some());
    let mut behind = false;
    let mut last_turn = Instant::now();
    let mut last_key = Instant::now();

    // 5. Boucle LVGL
    //
    // `ZK_KEYS` (§10.9, test hors-ligne) : liste de codes LVGL séparés par
    // des virgules, injectés dans `KeyState` exactement comme le ferait la
    // thread evdev (appui puis relâchement) — permet de tester la
    // navigation au clavier sans appareil physique.
    let sim_keys: Vec<u32> = std::env::var("ZK_KEYS")
        .ok()
        .map(|s| s.split(',').filter_map(|t| t.trim().parse().ok()).collect())
        .unwrap_or_default();
    if !sim_keys.is_empty() {
        crate::zlog!("[zk] ZK_KEYS : {sim_keys:?}");
    }
    let mut sim_i = 0usize;
    // Depuis quand la touche courante est dans son état (`true` = enfoncée).
    let mut sim_t: Option<(Instant, bool)> = None;
    const SIM_PRESS: Duration = Duration::from_millis(150);
    const SIM_RELEASE: Duration = Duration::from_millis(350);
    // `ZK_TAB` (§10.9) : affiche directement l'écran demandé (0-6, index
    // `i18n::S_*`) au bout de 50 itérations — vérifie le rendu de chaque
    // page sans simuler toute la navigation du groupe.
    let sim_tab: Option<u32> = std::env::var("ZK_TAB").ok().and_then(|s| s.parse().ok());
    let mut iter: u64 = 0;
    loop {
        // Injection simulée : appui puis relâchement, mesurés en **temps**.
        // Des itérations de 1 ms feraient durer un état moins qu'une lecture
        // LVGL (33 ms) : des touches se perdraient ou fusionneraient.
        if sim_i < sim_keys.len() {
            match sim_t {
                None => {
                    key_state.set(sim_keys[sim_i], true);
                    sim_t = Some((Instant::now(), true));
                }
                Some((since, true)) if since.elapsed() >= SIM_PRESS => {
                    key_state.set(0, false);
                    sim_t = Some((Instant::now(), false));
                }
                Some((since, false)) if since.elapsed() >= SIM_RELEASE => {
                    sim_i += 1;
                    sim_t = None;
                }
                _ => {}
            }
        }
        if gh0st::quit_requested() {
            ui::quit();
        }
        match link.poll() {
            Some(gh0st::Change::Pause) => {
                behind = true;
                ui::set_behind(true);
                link.paused();
            }
            Some(gh0st::Change::Resume) => {
                behind = false;
                ui::set_behind(false);
                ui::redraw_all();
                last_key = Instant::now();
            }
            None => {}
        }
        // LVGL's clock follows the real one, however long the last sleep was.
        tick_inc(last_turn.elapsed().as_millis() as u32);
        last_turn = Instant::now();
        ui::refresh(&mut session);
        link.awake(ui::keeps_awake() && !behind);
        if behind {
            // nothing is drawn; the backend task goes on
            tokio::time::sleep(gh0st::BEHIND_STEP).await;
            continue;
        }
        if let Some(t) = sim_tab {
            if iter == 50 {
                ui::goto_screen_idx(&mut session, t);
            }
        }
        let next = session.timer_handler();
        // A quiet page needs far fewer turns; a key ends the long sleep at once.
        if key_state.is_down() {
            last_key = Instant::now();
        }
        let quiet = last_key.elapsed() > Duration::from_secs(3) && !ui::animating() && sim_keys.is_empty();
        let ms = if quiet { 80 } else { next.clamp(1, 30) }; // a pause is answered within 100 ms
        iter += 1;
        if iter <= 5 || iter.is_multiple_of(2000) {
            crate::zlog!("[zk] boucle it={iter} next={next}");
        }
        if iter.is_multiple_of(100) {
            ui::diag_nav(&session);
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(ms as u64)) => {}
            _ = key_state.woken(), if quiet => last_key = Instant::now(),
        }
    }
}

#[cfg(test)]
mod store_tests {
    /// La fiche du store et le paquet doivent porter la même version.
    #[test]
    fn store_manifest_has_the_crate_version() {
        let manifest = include_str!("../app-builder.json");
        let wanted = format!("\"version\": \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(manifest.contains(&wanted), "app-builder.json : attendu {wanted}");
    }
}
