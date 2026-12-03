//! Mode démo hors matériel (§10.9) : `zerokiwix --demo <scène> --png out.png`.
//!
//! Rend l'interface LVGL **dans un tampon mémoire** avec exactement le même
//! driver [`Flush`] que le framebuffer, puis écrit le résultat en PNG —
//! aucun accès à `/dev/fb0`, au clavier ni au réseau : les captures se
//! font sur la machine de développement.
//!
//! Scènes : `home`, `library`, `search`, `catalog`, `downloads`, `server`,
//! `system`, `help`, `confirm`, `password`.
//! Langue : `--lang fr|en` (défaut `fr`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use anyhow::{Context, Result, anyhow, bail};
use lvgl_rust::{
    Display, DisplayCell, DrawBuf, DrawBuffers, Flush, FlushRequest, RenderMode, init, tick_inc,
};

use crate::catalog::opds::CatalogItem;
use crate::hal::display::{MAX_H, MAX_W};
use crate::library::ZimEntry;
use crate::state::{self, UiMsg};
use crate::{Guard, LVGL_LOCK, ui};

/// Dimensions de l'écran de la carte (identiques au framebuffer).
const W: usize = 320;
const H: usize = 170;

/// Nombre de bytes de tampon LVGL (RGB565), dimensionné pour le grand écran.
const DRAW_BYTES: usize = MAX_W * MAX_H * 2;

static BUF_A: DrawBuf<DRAW_BYTES> = DrawBuf::new();
static BUF_B: DrawBuf<DRAW_BYTES> = DrawBuf::new();

/// Cellule du driver LVGL (statique, réclamée par `Display::create`).
static DEMO_CELL: DisplayCell<MemFlush> = DisplayCell::new();

/// Tampon image RGB565 320×170, rempli par [`MemFlush`].
static FRAME: std::sync::Mutex<Option<Vec<u8>>> = std::sync::Mutex::new(None);

// ---------------------------------------------------------------------------
// Arguments
// ---------------------------------------------------------------------------

/// Arguments du mode démo.
pub struct Args {
    pub scene: Scene,
    pub png: PathBuf,
    pub lang: u8,
    /// Nombre d'itérations de la boucle LVGL avant capture.
    pub frames: u32,
    /// Instant de la démo d'aide capturée, en secondes.
    pub at: f32,
}

/// Scènes rendables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    Home,
    Library,
    Search,
    Catalog,
    Downloads,
    Server,
    System,
    Help,
    Confirm,
    Password,
}

impl Scene {
    fn parse(s: &str) -> Result<Scene> {
        Ok(match s {
            "home" | "accueil" => Scene::Home,
            "library" | "lib" => Scene::Library,
            "search" | "recherche" => Scene::Search,
            "catalog" | "cat" => Scene::Catalog,
            "downloads" | "dl" => Scene::Downloads,
            "server" | "serveur" => Scene::Server,
            "system" | "sys" => Scene::System,
            "help" | "aide" => Scene::Help,
            "confirm" | "poweroff" => Scene::Confirm,
            "password" | "passwd" | "pw" => Scene::Password,
            _ => bail!(
                "scène inconnue : {s} (home, library, search, catalog, downloads, \
                 server, system, help, confirm, password)"
            ),
        })
    }

    /// Index d'écran (§13.1, tableaux `i18n::S_*`) affiché par la scène :
    /// les surcouches s'ouvrent sur leur écran d'origine (l'aide sur
    /// l'Accueil, la confirmation et le mot de passe sur Système).
    fn screen(self) -> u32 {
        match self {
            Scene::Home | Scene::Help => crate::i18n::S_HOME as u32,
            Scene::Library => crate::i18n::S_LIBRARY as u32,
            Scene::Search => crate::i18n::S_SEARCH as u32,
            Scene::Catalog => crate::i18n::S_CATALOG as u32,
            Scene::Downloads => crate::i18n::S_DOWNLOADS as u32,
            Scene::Server => crate::i18n::S_SERVER as u32,
            Scene::System | Scene::Confirm | Scene::Password => {
                crate::i18n::S_SYSTEM as u32
            }
        }
    }
}

/// Aide en ligne de commande.
fn usage() -> &'static str {
    "zerokiwix — lanceur Kiwix sans X11 (Cardputer Zero / CM0)\n\
     \n\
     Usage : zerokiwix [options]\n\
     \x20 (sans option)             lancement normal sur /dev/fb0\n\
     \x20 --sudo <cmd>              commande d'élévation (APPLaunch : --sudo sudo, §10.5)\n\
     \x20 --demo <scène> --png <f>  rend une scène hors matériel dans un PNG\n\
     \x20 --lang fr|en|ja|zh        langue du mode démo (défaut : fr)\n\
     \x20 --frames <n>              itérations LVGL avant capture (défaut : 300)\n\
     \x20 --at <s>                  instant de la démo d'aide (défaut : 2)\n\
     \x20 --help                    cette aide\n\
     \n\
     Scènes : home, library, search, catalog, downloads, server, system,\n\
     \x20       help, confirm, password\n"
}

/// Analyse les arguments du processus (options de démo **et** options du
/// lanceur, par ex. `--sudo sudo` transmis par APPLaunch §10.6).
///
/// `Ok(None)` = mode normal (aucun argument de démo) ; `Ok(Some)` = mode démo.
pub fn parse() -> Result<Option<Args>> {
    let mut scene: Option<String> = None;
    let mut png: Option<PathBuf> = None;
    let mut lang: u8 = 0;
    let mut frames: u32 = 300;
    let mut at: f32 = 2.0;

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--sudo" => {
                // §10.5 : seul un chemin dont le nom est `sudo` est retenu.
                let v = it.next().ok_or_else(|| anyhow!("--sudo attend un chemin"))?;
                crate::sudo::set_elevation(&v);
            }
            "--demo" => {
                scene = Some(
                    it.next()
                        .ok_or_else(|| anyhow!("--demo attend une scène"))?,
                )
            }
            "--png" => {
                png = Some(PathBuf::from(
                    it.next().ok_or_else(|| anyhow!("--png attend un fichier"))?,
                ))
            }
            "--lang" => {
                let v = it.next().ok_or_else(|| anyhow!("--lang attend fr|en|ja|zh"))?;
                lang = match v.as_str() {
                    s if crate::i18n::Lang::parse(s).is_some() => {
                        crate::i18n::Lang::parse(s).map_or(0, |l| l as u8)
                    }
                    _ => bail!("langue inconnue : {v} (fr|en)"),
                };
            }
            "--frames" => {
                let v = it.next().ok_or_else(|| anyhow!("--frames attend un nombre"))?;
                frames = v.parse().context("--frames : nombre invalide")?;
            }
            "--at" => {
                let v = it.next().ok_or_else(|| anyhow!("--at attend des secondes"))?;
                at = v.parse().context("--at : nombre invalide")?;
            }
            "--help" | "-h" => {
                print!("{}", usage());
                std::process::exit(0);
            }
            other => bail!("argument inconnu : {other} (voir --help)"),
        }
    }

    match (scene, png) {
        (None, None) => Ok(None),
        (Some(scene), Some(png)) => Ok(Some(Args { scene: Scene::parse(&scene)?, png, lang, frames, at })),
        (Some(_), None) => bail!("--demo demande aussi --png <fichier>"),
        (None, Some(_)) => bail!("--png demande aussi --demo <scène>"),
    }
}

// ---------------------------------------------------------------------------
// Driver mémoire (mêmes coordonnées que `FbFlush`)
// ---------------------------------------------------------------------------

/// Recopie les zones rendues par LVGL dans [`FRAME`] (RGB565, une ligne
/// d'écran = une ligne de tampon), logique identique à `FbFlush`.
pub struct MemFlush;

impl Flush for MemFlush {
    fn flush(&mut self, mut req: FlushRequest<'_>) {
        let area = req.area();
        let stride = req.stride();
        let pixels = req.pixels();

        let Ok(mut guard) = FRAME.lock() else { return };
        let Some(buf) = guard.as_mut() else { return };

        let x1 = area.x1.max(0) as usize;
        let y1 = area.y1.max(0) as usize;
        let x2 = (area.x2 as usize).min(W - 1);
        let y2 = (area.y2 as usize).min(H - 1);
        if x2 < x1 || y2 < y1 {
            return;
        }
        let rows = y2 - y1 + 1;
        let cols = x2 - x1 + 1;
        let src_row_bytes = cols * 2;
        let line_length = W * 2;

        // Mode Direct/Full : `pixels` couvre tout l'écran → la zone commence
        // à (x1, y1) ; mode Partial : la zone est à l'origine du tampon.
        let plein = pixels.len() >= stride.saturating_mul(H);
        let src_base = if plein { y1 * stride + x1 * 2 } else { 0 };

        for row in 0..rows {
            let src_off = src_base + row * stride;
            let dst_off = (y1 + row) * line_length + x1 * 2;
            if src_off + src_row_bytes > pixels.len() || dst_off + src_row_bytes > buf.len() {
                break;
            }
            buf[dst_off..dst_off + src_row_bytes]
                .copy_from_slice(&pixels[src_off..src_off + src_row_bytes]);
        }
    }
}

// ---------------------------------------------------------------------------
// Données de démonstration
// ---------------------------------------------------------------------------

fn zim(name: &str, size: u64, selected: bool) -> ZimEntry {
    ZimEntry {
        path: PathBuf::from(format!("/srv/zim/{name}.zim")),
        name: name.into(),
        size,
        selected,
    }
}

/// Remplit les statiques d'état avec des données réalistes (aucun réseau).
fn seed(lang: u8) {
    state::LANG.store(lang, Ordering::Relaxed);
    state::MEM_KB.store(412_000, Ordering::Relaxed);
    state::SERVER_RUNNING.store(true, Ordering::Relaxed);
    if let Ok(mut ip) = state::IP.lock() {
        *ip = "10.42.0.1".into(); // point d'accès de démonstration
    }
    if let Ok(mut lq) = state::LAST_QUERY.lock() {
        *lq = ("wikipedia".into(), 0);
    }
    state::PAGE.store(0, Ordering::Relaxed);

    // Les noms suivent la langue : les captures anglaises ne montrent pas de
    // données françaises (les autres langues partagent le jeu anglais).
    let fr = lang == 0;
    let code = if fr { "fr" } else { "en" };
    let name = |stem: &str, end: &str| format!("{stem}_{code}{end}");
    let wikipedia = name("wikipedia", "_all_maxi");
    let wiktionary = name("wiktionary", "_2025-01");
    let gutenberg = name("gutenberg", "");

    if let Ok(mut lib) = state::LIBRARY.lock() {
        *lib = vec![
            zim(&wikipedia, 82_300_000, true),
            zim(&wiktionary, 1_240_000_000, true),
            zim(&gutenberg, 68_400_000, false),
            zim(&name("wikibooks", ""), 15_400_000, false),
        ];
    }

    if let Ok(mut cat) = state::CATALOG.lock() {
        let english: [(&str, &str); 10] = [
            ("Wikipedia — no pictures", "eng"),
            ("Wiktionary", "eng"),
            ("Wikibooks", "eng"),
            ("Project Gutenberg", "eng"),
            ("Wikiversity", "eng"),
            ("wikiHow (pictures)", "eng"),
            ("OpenStreetMap Wiki", "eng"),
            ("Stack Exchange — Super User", "eng"),
            ("Wikinews", "eng"),
            ("Vikidia", "eng"),
        ];
        let french: [(&str, &str); 10] = [
            ("Wikipedia FR — sans images", "fra"),
            ("Wictionnaire FR", "fra"),
            ("Wikilivres FR", "fra"),
            ("Gutenberg FR", "fra"),
            ("Wikiversité FR", "fra"),
            ("Wikihow (images)", "eng"),
            ("OpenStreetMap FR", "fra"),
            ("Stack Exchange — Super User", "eng"),
            ("Wikinews FR", "fra"),
            ("Wikijunior FR", "fra"),
        ];
        let items = if fr { french } else { english };
        *cat = items
            .iter()
            .enumerate()
            .map(|(i, (title, lang))| CatalogItem {
                id: format!("demo-{i}"),
                title: (*title).into(),
                language: (*lang).into(),
                download_url: format!("https://example.org/{i}.zim"),
                size: Some(50_000_000 + i as u64 * 7_000_000),
                url: format!("https://example.org/entry/{i}"),
            })
            .collect();
    }

    if let Ok(mut wifi) = state::WIFI_NETS.lock() {
        *wifi = vec![
            ("ZeroStack-5G".into(), 88),
            ("Livebox-4C2A".into(), 54),
            ("Kiwix-Hotspot".into(), 31),
        ];
    }

    // Messages de démo : état des slots de téléchargement + journal.
    state::push_msg(UiMsg::Downloads(vec![
        state::DlInfo {
            name: wikipedia.clone(),
            percent: 42,
            speed: 512 * 1024,
            done: 34_500_000,
            total: 82_300_000,
            paused: false,
            finished: false,
            error: false,
            retrying: false,
        },
        state::DlInfo {
            name: wiktionary,
            percent: 17,
            speed: 0,
            done: 210_000_000,
            total: 1_240_000_000,
            paused: true,
            finished: false,
            error: false,
            retrying: false,
        },
        state::DlInfo {
            name: gutenberg,
            percent: 100,
            speed: 0,
            done: 68_400_000,
            total: 68_400_000,
            paused: false,
            finished: true,
            error: false,
            retrying: false,
        },
    ]));
    state::push_msg(UiMsg::Log(format!("{wikipedia} — 42 %")));
}

// ---------------------------------------------------------------------------
// Exécution
// ---------------------------------------------------------------------------

/// Rend la scène puis écrit le PNG. Aucun accès matériel.
pub fn run(args: Args) -> Result<()> {
    // 1. Tampon image.
    if let Ok(mut f) = FRAME.lock() {
        *f = Some(vec![0u8; W * H * 2]);
    }

    // 2. LVGL (même amorçage que le mode réel, sans framebuffer ni clavier).
    crate::zlog!("[zk] demo: lvgl init");
    let mut guard = Guard(LVGL_LOCK.lock().unwrap());
    let mut session = init(&mut guard).map_err(|e| anyhow!("lvgl init: {e:?}"))?;

    let _group = ui::init_group(&mut session)?;
    let buffers = DrawBuffers::double(&BUF_A, &BUF_B);
    let _disp = Display::create(
        &mut session,
        &DEMO_CELL,
        MemFlush,
        W as u32,
        H as u32,
        buffers,
        RenderMode::Direct,
    )
    .map_err(|e| anyhow!("Display::create: {e:?}"))?;

    // 3. Données de démonstration **avant** la construction : la langue
    //    doit être posée quand les widgets écrivent leurs textes fixes.
    seed(args.lang);

    ui::demo_intro_at(args.at);
    ui::build(&mut session)?;

    // 4. Boucle LVGL : on laisse la scène se peindre, puis on capture.
    let overlay = matches!(
        args.scene,
        Scene::Help | Scene::Confirm | Scene::Password
    );
    let mut iter: u32 = 0;
    loop {
        ui::refresh(&mut session);
        if iter == 30 {
            ui::goto_screen_idx(&mut session, args.scene.screen());
        }
        if overlay && iter == 90 {
            // Les surcouches s'ouvrent par `post` (même chemin que le clavier).
            let r = if args.scene == Scene::Help {
                session.post(ui::demo_help, ())
            } else if args.scene == Scene::Confirm {
                session.post(ui::demo_confirm, ())
            } else {
                session.post(ui::demo_password, ())
            };
            r.map_err(|e| anyhow!("post surcouche: {e:?}"))?;
        }
        let next = session.timer_handler();
        tick_inc(next.clamp(1, 30));
        iter += 1;
        if iter >= args.frames {
            break;
        }
    }

    // 5. Capture du tampon → PNG.
    ui::diag_system(&session);
    let frame = FRAME
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .ok_or_else(|| anyhow!("tampon de capture absent"))?;
    write_png(&args.png, W, H, &frame)
        .with_context(|| format!("écriture de {}", args.png.display()))?;
    println!(
        "capture {} : scène {:?}, {} itérations",
        args.png.display(),
        args.scene,
        args.frames
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// PNG minimal (aucune dépendance) : IHDR + IDAT stocké + IEND
// ---------------------------------------------------------------------------

fn chunk(out: &mut Vec<u8>, typ: &[u8; 4], data: &[u8]) {
    // Format PNG : longueur, type, données, CRC (sur type+données).
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(typ);
    out.extend_from_slice(data);
    let mut crc_in = Vec::with_capacity(4 + data.len());
    crc_in.extend_from_slice(typ);
    crc_in.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

/// Écrit le tampon RGB565 en PNG RVB 8 bits (filtre 0, deflate stocké).
fn write_png(path: &Path, w: usize, h: usize, rgb565: &[u8]) -> std::io::Result<()> {
    // RGB565 -> RGB8 + octet de filtre par ligne.
    let mut raw = Vec::with_capacity(h * (1 + w * 3));
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let o = (y * w + x) * 2;
            let v = u16::from_le_bytes([rgb565[o], rgb565[o + 1]]);
            let r = ((v >> 11) & 0x1F) as u8;
            let g = ((v >> 5) & 0x3F) as u8;
            let b = (v & 0x1F) as u8;
            raw.push((r << 3) | (r >> 2));
            raw.push((g << 2) | (g >> 4));
            raw.push((b << 3) | (b >> 2));
        }
    }

    let mut out = Vec::with_capacity(raw.len() + 128);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8 bits, RGB, filtre 0
    chunk(&mut out, b"IHDR", &ihdr);

    // zlib : en-tête 0x78 0x01 puis blocs deflate « stockés » de 64 Ko max.
    let mut z = vec![0x78u8, 0x01];
    let mut off = 0usize;
    while off < raw.len() {
        let n = (raw.len() - off).min(0xFFFF);
        let last = off + n >= raw.len();
        z.push(if last { 1 } else { 0 });
        z.extend_from_slice(&(n as u16).to_le_bytes());
        z.extend_from_slice(&(!(n as u16)).to_le_bytes());
        z.extend_from_slice(&raw[off..off + n]);
        off += n;
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);

    let mut f = std::fs::File::create(path)?;
    f.write_all(&out)
}
