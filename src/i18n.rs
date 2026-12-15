//! Chaînes de l'interface : **FR, EN, JA et ZH-Hans**, un seul module (§10.3).
//!
//! Règle de la famille : jamais de texte en dur dans un écran — tout passe
//! par ici. La langue est [`crate::state::LANG`] (index de [`Lang`]), basculée
//! par `Cmd::ToggleLang` depuis les écrans Système et Catalogue.
//!
//! Les textes fixes sont donnés à [`t`] dans l'ordre FR, EN, JA, ZH. Ceux
//! qui interpolent un nombre ou un nom renvoient `String` (l'ordre des mots
//! diffère d'une langue à l'autre).

use std::sync::atomic::Ordering;

use crate::state::LANG;

/// Langue de l'interface ; la valeur numérique est celle de [`LANG`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Fr,
    En,
    Ja,
    Zh,
}

impl Lang {
    pub const ALL: [Lang; 4] = [Lang::Fr, Lang::En, Lang::Ja, Lang::Zh];

    /// Langue d'index `i` ; français si l'index est inconnu.
    pub fn from_index(i: u8) -> Lang {
        Self::ALL.get(i as usize).copied().unwrap_or(Lang::Fr)
    }

    /// Code court (réglages, `--lang`).
    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
            Lang::Ja => "ja",
            Lang::Zh => "zh",
        }
    }

    /// Code de langue du catalogue OPDS (ISO 639-3).
    pub fn catalog(self) -> &'static str {
        match self {
            Lang::Fr => "fra",
            Lang::En => "eng",
            Lang::Ja => "jpn",
            Lang::Zh => "zho",
        }
    }

    /// Reconnaît un code court ou un code de catalogue.
    pub fn parse(s: &str) -> Option<Lang> {
        Self::ALL.into_iter().find(|l| l.code() == s || l.catalog() == s)
    }
}

/// Langue active (lecture de [`crate::state::LANG`]).
pub fn lang() -> Lang {
    Lang::from_index(LANG.load(Ordering::Relaxed))
}

/// Choisit le texte de la langue active (ordre FR, EN, JA, ZH).
fn t(all: [&'static str; 4]) -> &'static str {
    all[lang() as usize]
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
    match s {
        S_HOME => "Zerokiwix",
        S_LIBRARY => t(["Bibliothèque", "Library", "ライブラリ", "书库"]),
        S_SEARCH => t(["Recherche", "Search", "検索", "搜索"]),
        S_CATALOG => t(["Catalogue", "Catalog", "カタログ", "目录"]),
        S_DOWNLOADS => t(["Téléchargements", "Downloads", "ダウンロード", "下载"]),
        S_SERVER => t(["Serveur", "Server", "サーバー", "服务器"]),
        _ => t(["Système", "System", "システム", "系统"]),
    }
}

// --- Menu d'accueil --------------------------------------------------------

pub fn home_download() -> &'static str {
    t(["Télécharger", "Download", "ダウンロードする", "下载内容"])
}

pub fn home_downloads() -> &'static str {
    t(["Téléchargements", "Downloads", "ダウンロード一覧", "下载列表"])
}

pub fn home_server() -> &'static str {
    t(["Serveur", "Server", "サーバー", "服务器"])
}

pub fn home_system() -> &'static str {
    t(["Système", "System", "システム", "系统"])
}

/// Sous la tuile des téléchargements : ce qui reste à finir.
pub fn home_pending(n: usize) -> String {
    if n == 0 {
        return String::new();
    }
    match lang() {
        Lang::Fr => format!("{n} à finir"),
        Lang::En => format!("{n} unfinished"),
        Lang::Ja => format!("未完了 {n}"),
        Lang::Zh => format!("未完成 {n}"),
    }
}

/// Mémoire libre, sous la tuile Système.
pub fn memory(mb: u64) -> String {
    match lang() {
        Lang::Fr => format!("{mb} Mo"),
        Lang::En | Lang::Ja | Lang::Zh => format!("{mb} MB"),
    }
}

// --- Bandeau de pastilles (§13.1 règle 2) ----------------------------------

/// Nombre de pastilles de touches en bas d'écran.
pub const PILL_COUNT: usize = 4;

/// Raccourci encadré de la pastille `i` (`F/X`, `Entrée`…).
pub fn pill_key(i: usize) -> &'static str {
    match i {
        0 => "F/X",
        1 => t(["Entrée", "Enter", "Enter", "Enter"]),
        2 => "H",
        _ => t(["Échap", "Esc", "Esc", "Esc"]),
    }
}

/// Mot en texte secondaire à droite du raccourci (`déplacer`, `choisir`…).
pub fn pill_label(i: usize) -> &'static str {
    match i {
        0 => t(["déplacer", "move", "移動", "移动"]),
        1 => t(["choisir", "select", "決定", "选择"]),
        2 => t(["aide", "help", "ヘルプ", "帮助"]),
        _ => t(["retour", "back", "戻る", "返回"]),
    }
}

// --- Bibliothèque ---------------------------------------------------------

pub fn lib_empty() -> &'static str {
    t(["Aucun fichier .zim", "No .zim file", ".zim ファイルがありません", "没有 .zim 文件"])
}

pub fn refresh_btn() -> &'static str {
    t(["Rafraîchir", "Refresh", "更新", "刷新"])
}

pub fn server(on: bool) -> &'static str {
    if on {
        t(["Serveur : ON", "Server: ON", "サーバー：ON", "服务器：开"])
    } else {
        t(["Serveur : OFF", "Server: OFF", "サーバー：OFF", "服务器：关"])
    }
}

/// Libellé de la ligne qui bascule le serveur (§13.1 : écran Serveur).
pub fn server_toggle(on: bool) -> &'static str {
    if on {
        t(["Arrêter le serveur", "Stop server", "サーバーを停止", "停止服务器"])
    } else {
        t(["Démarrer le serveur", "Start server", "サーバーを起動", "启动服务器"])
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
        Lang::Ja => format!("IP: {ip} — RAM: {mem_mb} MB"),
        Lang::Zh => format!("IP: {ip} — 内存: {mem_mb} MB"),
    }
}

// --- Catalogue ------------------------------------------------------------

pub fn search_hint() -> &'static str {
    t(["Recherche…", "Search…", "検索…", "搜索…"])
}

pub fn lang_btn() -> String {
    t(["Langue : Français", "Language: English", "言語：日本語", "语言：简体中文"]).to_string()
}

pub fn prev_btn() -> &'static str {
    t(["◀ Précédent", "◀ Previous", "◀ 前へ", "◀ 上一页"])
}

pub fn next_btn() -> &'static str {
    t(["Suivant ▶", "Next ▶", "次へ ▶", "下一页 ▶"])
}

pub fn page_info(page: usize, count: usize) -> String {
    // Une seule ligne de 100 px dans la colonne de droite du catalogue :
    // la version longue (`… résultat(s)`) y était tronquée par les points
    // de conduite. `count` = résultats de la page courante.
    match lang() {
        Lang::Fr | Lang::En => format!("Page {page} — {count}"),
        Lang::Ja => format!("{page}ページ — {count}件"),
        Lang::Zh => format!("第{page}页 — {count}"),
    }
}

// --- Téléchargements ------------------------------------------------------

pub fn dl_error() -> &'static str {
    t(["ERREUR", "ERROR", "エラー", "错误"])
}

pub fn dl_done(size: &str) -> String {
    format!("✓ {size}")
}

pub fn dl_paused(percent: u8) -> String {
    format!("‖ {percent}%")
}

/// Coupure réseau, nouvel essai à venir.
pub fn dl_retry(percent: u8) -> String {
    format!("{} {percent}%", t(["Réseau…", "Network…", "再接続…", "重连…"]))
}

pub fn err_network() -> &'static str {
    t([
        "Réseau coupé : Entrée pour reprendre",
        "Network lost: Enter to resume",
        "通信切断：Enter で再開",
        "网络中断：按 Enter 继续",
    ])
}

pub fn err_http(code: u16) -> String {
    format!(
        "{} {code}",
        t(["Erreur du serveur : HTTP", "Server error: HTTP", "サーバーエラー：HTTP", "服务器错误：HTTP"])
    )
}

pub fn dl_paused_size(size: &str) -> String {
    format!("‖ {size}")
}
pub fn list_full() -> &'static str {
    t([
        "Liste pleine : supprimez une ligne (D)",
        "List full: delete a line (D)",
        "一覧がいっぱいです：D で削除してください",
        "列表已满：请按 D 删除一项",
    ])
}
pub fn not_in_catalog() -> &'static str {
    t([
        "Cette édition n'est plus au catalogue : D pour l'effacer",
        "This edition left the catalog: D to delete it",
        "この版はカタログにありません：D で削除",
        "目录中已无此版本：按 D 删除",
    ])
}
pub fn press_again_to_delete(name: &str) -> String {
    match lang() {
        Lang::Fr => format!("Encore D pour effacer {name}"),
        Lang::En => format!("D again to delete {name}"),
        Lang::Ja => format!("もう一度 D で削除：{name}"),
        Lang::Zh => format!("再按 D 删除：{name}"),
    }
}
pub fn deleted(name: &str) -> String {
    match lang() {
        Lang::Fr => format!("Effacé : {name}"),
        Lang::En => format!("Deleted: {name}"),
        Lang::Ja => format!("削除しました：{name}"),
        Lang::Zh => format!("已删除：{name}"),
    }
}
pub fn dl_running(percent: u8, kbps: u64) -> String {
    let unit = t(["Ko/s", "kB/s", "kB/s", "kB/s"]);
    format!("{percent}% — {kbps} {unit}")
}

/// Aucun téléchargement en cours (ligne 0 de l'écran Téléchargements,
/// visible pour que le groupe de focus reste navigable, §13.1).
pub fn dl_hint() -> &'static str {
    t([
        "F/X choisir  Entrée pause/reprise  D effacer  M son  Échap",
        "F/X select  Enter pause/resume  D delete  M sound  Esc",
        "F/X 選択  Enter 停止/再開  D 削除  M 音  Esc",
        "F/X 选择  Enter 暂停/继续  D 删除  M 声音  Esc",
    ])
}

pub fn dl_empty() -> &'static str {
    t(["Aucun téléchargement", "No download", "ダウンロードはありません", "没有下载任务"])
}

/// Téléchargement refusé faute de place (les tailles sont déjà formatées).
pub fn no_space(need: &str, free: &str) -> String {
    match lang() {
        Lang::Fr => format!("Espace insuffisant : {need}, libre {free}"),
        Lang::En => format!("Not enough space: {need}, free {free}"),
        Lang::Ja => format!("容量不足：必要 {need}、空き {free}"),
        Lang::Zh => format!("空间不足：需要 {need}，可用 {free}"),
    }
}

/// Le fichier de réglages n'a pas pu être écrit.
pub fn settings_failed(detail: &str) -> String {
    match lang() {
        Lang::Fr => format!("Réglages non enregistrés : {detail}"),
        Lang::En => format!("Settings not saved: {detail}"),
        Lang::Ja => format!("設定を保存できません：{detail}"),
        Lang::Zh => format!("设置未保存：{detail}"),
    }
}

// --- Système --------------------------------------------------------------

pub fn sys_info(mem_mb: u64, ip: &str) -> String {
    match lang() {
        Lang::Fr => format!("RAM: {mem_mb} Mo — IP: {ip}"),
        Lang::En => format!("RAM: {mem_mb} MB — IP: {ip}"),
        Lang::Ja => format!("RAM: {mem_mb} MB — IP: {ip}"),
        Lang::Zh => format!("内存: {mem_mb} MB — IP: {ip}"),
    }
}

/// Nombre de fichiers (information de la barre de titre).
pub fn count_files(n: usize) -> String {
    match lang() {
        Lang::Fr => format!("{n} fichier(s)"),
        Lang::En => format!("{n} file(s)"),
        Lang::Ja => format!("{n} ファイル"),
        Lang::Zh => format!("{n} 个文件"),
    }
}

/// État bref ON/OFF (valeur à droite d'une ligne).
pub fn onoff(on: bool) -> &'static str {
    if on {
        "ON"
    } else {
        "OFF"
    }
}

/// Téléchargements en cours (information de la barre de titre).
pub fn dl_active(n: usize) -> String {
    match lang() {
        Lang::Fr => format!("{n} en cours"),
        Lang::En => format!("{n} running"),
        Lang::Ja => format!("{n} 件実行中"),
        Lang::Zh => format!("{n} 个进行中"),
    }
}

pub fn scan_btn() -> &'static str {
    t(["Scanner les réseaux", "Scan networks", "ネットワークを検索", "扫描网络"])
}

pub fn poweroff_btn() -> &'static str {
    t(["Éteindre", "Shut down", "電源を切る", "关机"])
}

// --- Point d'accès Wi-Fi (étape 4) -----------------------------------------

pub fn hotspot_btn() -> &'static str {
    t(["Point d'accès", "Wi-Fi hotspot", "Wi-Fi アクセスポイント", "Wi-Fi 热点"])
}

/// Journal après activation du point d'accès.
pub fn hotspot_on(ssid: &str) -> String {
    match lang() {
        Lang::Fr => format!("Point d'accès actif : {ssid}"),
        Lang::En => format!("Hotspot on: {ssid}"),
        Lang::Ja => format!("アクセスポイント有効：{ssid}"),
        Lang::Zh => format!("热点已开启：{ssid}"),
    }
}

/// Journal après désactivation du point d'accès.
pub fn hotspot_off() -> &'static str {
    t(["Point d'accès désactivé.", "Hotspot off.", "アクセスポイントを停止しました。", "热点已关闭。"])
}

pub fn wifi_row(ssid: &str, signal: u8) -> String {
    format!("{ssid} ({signal}%)")
}

// --- Aide et surcouches (§10.2, §13.1) ------------------------------------

pub fn help_title() -> &'static str {
    t(["Aide", "Help", "ヘルプ", "帮助"])
}

/// Corps de l'aide : une ligne par touche (§13.1 — plus d'onglets, la
/// navigation est écran par écran).
pub fn help_body() -> &'static str {
    t([
        "F/X, Z/C : déplacer\nEntrée : choisir\nÉchap : retour (Accueil : quitter)\nH : afficher / masquer cette aide",
        "F/X, Z/C : move\nEnter : select\nEsc : back (Home : quit)\nH : show / hide this help",
        "F/X、Z/C：移動\nEnter：決定\nEsc：戻る（ホームでは終了）\nH：ヘルプの表示 / 非表示",
        "F/X、Z/C：移动\nEnter：选择\nEsc：返回（主页：退出）\nH：显示 / 隐藏帮助",
    ])
}

pub fn confirm_title() -> &'static str {
    t(["Éteindre la carte ?", "Shut down the card?", "電源を切りますか？", "要关机吗？"])
}

pub fn confirm_body() -> &'static str {
    t([
        "Les téléchargements en cours seront interrompus.",
        "Running downloads will be interrupted.",
        "実行中のダウンロードは中断されます。",
        "正在进行的下载将被中断。",
    ])
}

pub fn confirm_yes() -> &'static str {
    t(["Oui, éteindre", "Yes, shut down", "はい、切ります", "是，关机"])
}

pub fn confirm_no() -> &'static str {
    t(["Annuler", "Cancel", "キャンセル", "取消"])
}

// --- Mot de passe root (§10.5) ---------------------------------------------

pub fn pw_title() -> &'static str {
    t(["Mot de passe root", "Root password", "root パスワード", "root 密码"])
}

pub fn pw_hint() -> &'static str {
    t(["Mot de passe…", "Password…", "パスワード…", "密码…"])
}

pub fn pw_ok() -> &'static str {
    t(["Valider", "OK", "OK", "确定"])
}

pub fn pw_empty() -> &'static str {
    t(["Saisissez le mot de passe.", "Enter the password.", "パスワードを入力してください。", "请输入密码。"])
}

pub fn pw_refused() -> &'static str {
    t(["Mot de passe refusé.", "Password refused.", "パスワードが違います。", "密码被拒绝。"])
}

pub fn pw_sandbox() -> &'static str {
    t([
        "sudo bloqué : désactivez Isolation (Réglages > Apps).",
        "sudo blocked: turn Isolation off (Settings > Apps).",
        "sudo 不可：設定 > Apps で Isolation をオフ",
        "sudo 被拦截：请在 设置 > Apps 关闭 Isolation",
    ])
}

/// Échec `sudo` : le détail de la commande vient du backend.
pub fn pw_failed(msg: &str) -> String {
    match lang() {
        Lang::Fr => format!("sudo : {msg}"),
        Lang::En => format!("sudo: {msg}"),
        Lang::Ja => format!("sudo：{msg}"),
        Lang::Zh => format!("sudo：{msg}"),
    }
}

// --- Journal et erreurs -----------------------------------------------------

pub fn result_missing() -> &'static str {
    t(["Résultat introuvable", "Result not found", "結果が見つかりません", "未找到结果"])
}

pub fn max_downloads() -> &'static str {
    t(["4 téléchargements maximum", "4 downloads at most", "同時ダウンロードは 4 件まで", "最多同时下载 4 个"])
}

pub fn no_zim_selected() -> &'static str {
    t(["Aucun ZIM sélectionné", "No ZIM selected", "ZIM が選択されていません", "未选择 ZIM"])
}

pub fn server_crashed() -> &'static str {
    t([
        "Serveur : kiwix-serve a planté (5 tentatives)",
        "Server: kiwix-serve crashed (5 attempts)",
        "サーバー：kiwix-serve が異常終了（5 回）",
        "服务器：kiwix-serve 崩溃（5 次）",
    ])
}

pub fn cmd_failed() -> &'static str {
    t(["la commande a échoué", "the command failed", "コマンドが失敗しました", "命令执行失败"])
}

pub fn sudo_forbidden() -> &'static str {
    t([
        "cet utilisateur ne peut pas utiliser sudo",
        "this user may not use sudo",
        "このユーザーは sudo を使えません",
        "该用户无法使用 sudo",
    ])
}

pub fn sudo_missing() -> &'static str {
    t(["sudo absent du système", "sudo is not installed", "sudo がありません", "系统未安装 sudo"])
}

pub fn timed_out() -> &'static str {
    t(["délai dépassé", "timed out", "タイムアウトしました", "超时"])
}

pub fn no_answer() -> &'static str {
    t(["aucune réponse", "no answer", "応答がありません", "无响应"])
}

pub fn already_running(name: &str) -> String {
    match lang() {
        Lang::Fr => format!("Déjà en cours : {name}"),
        Lang::En => format!("Already running: {name}"),
        Lang::Ja => format!("ダウンロード中：{name}"),
        Lang::Zh => format!("正在下载：{name}"),
    }
}

pub fn connected(name: &str) -> String {
    match lang() {
        Lang::Fr => format!("Connecté à {name}"),
        Lang::En => format!("Connected to {name}"),
        Lang::Ja => format!("{name} に接続しました"),
        Lang::Zh => format!("已连接到 {name}"),
    }
}

pub fn err_library(e: &str) -> String {
    match lang() {
        Lang::Fr => format!("Bibliothèque : {e}"),
        Lang::En => format!("Library: {e}"),
        Lang::Ja => format!("ライブラリ：{e}"),
        Lang::Zh => format!("书库：{e}"),
    }
}

pub fn err_catalog(e: &str) -> String {
    match lang() {
        Lang::Fr => format!("Catalogue : {e}"),
        Lang::En => format!("Catalog: {e}"),
        Lang::Ja => format!("カタログ：{e}"),
        Lang::Zh => format!("目录：{e}"),
    }
}

pub fn err_download(e: &str) -> String {
    match lang() {
        Lang::Fr => format!("Téléchargement : {e}"),
        Lang::En => format!("Download: {e}"),
        Lang::Ja => format!("ダウンロード：{e}"),
        Lang::Zh => format!("下载：{e}"),
    }
}

pub fn err_server(e: &str) -> String {
    match lang() {
        Lang::Fr => format!("Serveur : {e}"),
        Lang::En => format!("Server: {e}"),
        Lang::Ja => format!("サーバー：{e}"),
        Lang::Zh => format!("服务器：{e}"),
    }
}

pub fn err_start(e: &str) -> String {
    match lang() {
        Lang::Fr => format!("Démarrage : {e}"),
        Lang::En => format!("Start: {e}"),
        Lang::Ja => format!("起動：{e}"),
        Lang::Zh => format!("启动：{e}"),
    }
}

pub fn err_stop(e: &str) -> String {
    match lang() {
        Lang::Fr => format!("Arrêt : {e}"),
        Lang::En => format!("Stop: {e}"),
        Lang::Ja => format!("停止：{e}"),
        Lang::Zh => format!("停止：{e}"),
    }
}

pub fn err_wifi_scan(e: &str) -> String {
    match lang() {
        Lang::Fr => format!("Scan Wi-Fi : {e}"),
        Lang::En => format!("Wi-Fi scan: {e}"),
        Lang::Ja => format!("Wi-Fi 検索：{e}"),
        Lang::Zh => format!("Wi-Fi 扫描：{e}"),
    }
}

pub fn err_wifi(e: &str) -> String {
    match lang() {
        Lang::Fr => format!("Connexion : {e}"),
        Lang::En => format!("Connection: {e}"),
        Lang::Ja => format!("接続：{e}"),
        Lang::Zh => format!("连接：{e}"),
    }
}

/// L'étape d'un téléchargement ou d'un lancement qui a échoué : le contexte
/// d'une erreur, traduit au moment de l'afficher (`anyhow` accepte tout `Display`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Request,
    Rename,
    Open,
    Create,
    Interrupted,
    WriteSd,
    Lock,
    MissingJob,
    Launch,
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Step::Request => t(["requête HTTP", "HTTP request", "HTTP リクエスト", "HTTP 请求"]),
            Step::Rename => t(["renommage", "rename", "名前の変更", "重命名"]),
            Step::Open => t(["ouverture du fichier", "opening the file", "ファイルを開く", "打开文件"]),
            Step::Create => t(["création du fichier", "creating the file", "ファイルの作成", "创建文件"]),
            Step::Interrupted => t(["flux interrompu", "stream interrupted", "通信が中断されました", "数据流中断"]),
            Step::WriteSd => t(["écriture SD", "SD write", "SD への書き込み", "写入 SD 卡"]),
            Step::Lock => t(["verrou", "lock", "ロック", "锁定"]),
            Step::MissingJob => t([
                "fiche de téléchargement absente",
                "download sheet missing",
                "ダウンロード情報がありません",
                "缺少下载信息",
            ]),
            Step::Launch => t(["lancement", "launch", "起動", "启动"]),
        })
    }
}

/// Un programme ou un fichier est introuvable.
pub fn not_found(what: &str) -> String {
    match lang() {
        Lang::Fr => format!("{what} : introuvable"),
        Lang::En => format!("{what}: not found"),
        Lang::Ja => format!("{what}：見つかりません"),
        Lang::Zh => format!("{what}：未找到"),
    }
}

pub fn empty_command() -> &'static str {
    t(["commande vide", "empty command", "コマンドが空です", "命令为空"])
}

/// Le travailleur d'un téléchargement ne s'est pas arrêté : rien n'a été effacé.
pub fn cannot_stop(name: &str) -> String {
    match lang() {
        Lang::Fr => format!("Impossible d'arrêter {name}"),
        Lang::En => format!("Could not stop {name}"),
        Lang::Ja => format!("停止できません：{name}"),
        Lang::Zh => format!("无法停止：{name}"),
    }
}

/// Le dernier fichier a été décoché pendant que le serveur tournait.
pub fn server_stopped_empty() -> &'static str {
    t([
        "Aucun ZIM coché : serveur arrêté",
        "No ZIM checked: server stopped",
        "ZIM が選択されていないためサーバーを停止しました",
        "未勾选 ZIM：服务器已停止",
    ])
}

// --- Démo d'aide ------------------------------------------------------------

pub fn intro_tagline() -> &'static str {
    t(["Le savoir, même hors ligne", "Knowledge, even offline", "オフラインでも知識を", "离线也有知识"])
}

pub fn intro_how() -> &'static str {
    t(["Mode d'emploi", "How it works", "使い方", "使用方法"])
}

/// Trois lignes ; l'adresse du serveur est affichée dessous.
pub fn intro_steps() -> &'static str {
    t([
        "1. Télécharger un fichier ZIM\n2. Le cocher dans la bibliothèque\n3. Démarrer le serveur, puis ouvrir :",
        "1. Download a ZIM file\n2. Tick it in the library\n3. Start the server, then open:",
        "1. ZIM ファイルをダウンロード\n2. ライブラリで選択\n3. サーバーを起動して開く：",
        "1. 下载 ZIM 文件\n2. 在书库中勾选\n3. 启动服务器，然后打开：",
    ])
}

pub fn intro_thanks() -> &'static str {
    t(["Merci à la famille", "Greetings to the family", "ファミリーに感謝", "向大家庭致意"])
}

pub fn intro_scroller() -> &'static str {
    t([
        "ZEROKIWIX présente : Wikipédia dans la poche, sans réseau ... LVGL, Rust et quelques mégaoctets de RAM ... salut à ZeroMount, ZeroTag, ZeroCart, ZeroTier et ZeroPtimize !",
        "ZEROKIWIX presents: Wikipedia in your pocket, no network needed ... LVGL, Rust and a few megabytes of RAM ... greetings to ZeroMount, ZeroTag, ZeroCart, ZeroTier and ZeroPtimize!",
        "ZEROKIWIX がお届け：ネットなしでポケットに Wikipedia ... LVGL と Rust、数メガバイトの RAM ... ZeroMount、ZeroTag、ZeroCart、ZeroTier、ZeroPtimize によろしく！",
        "ZEROKIWIX 呈现：无需网络，口袋里的维基百科 ... LVGL、Rust 和几兆内存 ... 向 ZeroMount、ZeroTag、ZeroCart、ZeroTier、ZeroPtimize 问好！",
    ])
}

pub fn intro_hint() -> &'static str {
    t([
        "Z/C scène   M son   Échap retour",
        "Z/C scene   M sound   Esc back",
        "Z/C シーン   M 音   Esc 戻る",
        "Z/C 场景   M 声音   Esc 返回",
    ])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    /// [`LANG`] est global : les tests qui le changent ou en dépendent
    /// prennent ce verrou.
    pub(crate) fn lang_lock() -> MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set(l: Lang) {
        LANG.store(l as u8, Ordering::Relaxed);
    }

    /// Toutes les chaînes sans argument existent dans les quatre langues et
    /// ne sont pas vides (§10.9 : test hors-ligne, sans appareil).
    #[test]
    fn all_languages_have_strings() {
        let _lock = lang_lock();
        for l in Lang::ALL {
            set(l);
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
                intro_tagline(),
                intro_how(),
                intro_steps(),
                intro_thanks(),
                intro_scroller(),
                intro_hint(),
                dl_hint(),
                list_full(),
                not_in_catalog(),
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
            assert!(!home_pending(3).is_empty());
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
            for step in [
                Step::Request,
                Step::Rename,
                Step::Open,
                Step::Create,
                Step::Interrupted,
                Step::WriteSd,
                Step::Lock,
                Step::MissingJob,
                Step::Launch,
            ] {
                assert!(!step.to_string().is_empty(), "{step:?} vide en {l:?}");
            }
            assert!(!not_found("x").is_empty() && !cannot_stop("x").is_empty());
            assert!(!empty_command().is_empty() && !server_stopped_empty().is_empty());
        }
        LANG.store(0, Ordering::Relaxed);
    }

    /// Les quatre langues diffèrent réellement (aucune table copiée).
    #[test]
    fn languages_differ() {
        let _lock = lang_lock();
        let all: Vec<_> = Lang::ALL
            .into_iter()
            .map(|l| {
                set(l);
                [screen_title(S_LIBRARY), lib_empty(), confirm_yes(), help_body(), home_download()]
            })
            .collect();
        set(Lang::Fr);
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                for (x, y) in a.iter().zip(b) {
                    assert_ne!(x, y);
                }
            }
        }
    }

    #[test]
    fn codes_round_trip() {
        for l in Lang::ALL {
            assert_eq!(Lang::parse(l.code()), Some(l));
            assert_eq!(Lang::parse(l.catalog()), Some(l));
            assert_eq!(Lang::from_index(l as u8), l);
        }
        assert_eq!(Lang::parse("xx"), None);
    }

    /// Les titres d'écran tiennent dans la barre de titre (§13.1 règle 1 :
    /// le nom à gauche cohabite avec l'information à droite). Le plus long
    /// est « Téléchargements » (15) : le nom reste en flex grow et l'info
    /// est en police 10 px, la barre fait 304 px utiles.
    #[test]
    fn screen_titles_are_short() {
        let _lock = lang_lock();
        for i in 0..SCREEN_COUNT {
            for l in Lang::ALL {
                set(l);
                assert!(screen_title(i).chars().count() <= 15, "titre {i} trop long en {l:?}");
            }
        }
        LANG.store(0, Ordering::Relaxed);
    }

    /// Les quatre pastilles du bandeau (§13.1 règle 2, verbatim) :
    /// `F/X déplacer  Entrée choisir  H aide  Échap retour` / `F/X move
    /// Enter select  H help  Esc back`.
    #[test]
    fn pills_match_spec() {
        let _lock = lang_lock();
        LANG.store(0, Ordering::Relaxed);
        let fr: Vec<String> = (0..PILL_COUNT).map(|i| format!("{} {}", pill_key(i), pill_label(i))).collect();
        LANG.store(1, Ordering::Relaxed);
        let en: Vec<String> = (0..PILL_COUNT).map(|i| format!("{} {}", pill_key(i), pill_label(i))).collect();
        LANG.store(0, Ordering::Relaxed);
        assert_eq!(fr, ["F/X déplacer", "Entrée choisir", "H aide", "Échap retour"]);
        assert_eq!(en, ["F/X move", "Enter select", "H help", "Esc back"]);
    }

    /// Le menu d'accueil n'affiche **jamais** « Éteindre » (§13.1) : la
    /// fermeture est en dernière ligne de l'écran Système, confirmée.
    #[test]
    fn home_menu_never_shuts_down() {
        let _lock = lang_lock();
        for l in Lang::ALL {
            set(l);
            for s in [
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
