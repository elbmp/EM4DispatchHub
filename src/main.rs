#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod adapter;
mod cred;
mod desk;
mod discord;
mod dispatch;
mod game;
mod gamecfg;
mod images;
mod layout;
mod memory;
mod mods;
mod invite;
mod multiplayer;
mod notes;
mod presence;
mod publish;
mod report;
mod season;
mod settings;
mod setup;
mod submod;
mod switch;
mod theme;
mod toast;
mod tunnel;
mod update;
mod web;
mod window;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, Layout, Margin, RichText, Stroke, Ui, Vec2, vec2};
use serde_json::Value;

use adapter::{Api, Level, Session, Shared, log_error};
use gamecfg::{GameCfg, Settings};
use images::{Images, Picture};
use settings::{read_setting, write_setting};
use submod::{Submod, notes_view};
use theme::{icon, with_icon};

// The names of the settings, from when they were in the registry.
const REG_GAME_DIR: &str = "SelectedFolderPath";
const REG_CONFIG: &str = "HubConfigPath";
/// The submod's mod ids, today's and the ones before its renamings.
const SUBMOD_IDS: [&str; 3] = ["ELBMP", "AUBPlus", "AUBMP_Hypax_Submod"];
/// The config before the current one, for the switch.
const REG_LAST_CONFIG: &str = "HubLastConfig";
const REG_SEASON: &str = "SeasonalEffects";
const REG_FRAMELESS: &str = "FramelessWindow";
const REG_MOD_CODES: &str = "ModAccessCodes";
const REG_MOD_CHANNEL: &str = "ModChannel";
const REG_NEWS_SEEN: &str = "NewsSeen";
const REG_PROFILES: &str = "WindowProfiles";
const REG_DISCORD_JOIN: &str = "DiscordJoin";
const REG_PRESENCE: &str = "DiscordStatus";
const REG_PRESENCE_JOIN: &str = "DiscordStatusInvite";
const REG_LAYOUT: &str = "ElbstadtGui";
const REG_NARROW: &str = "NarrowRail";
const DEFAULT_GAME_DIR: &str = r"C:\Program Files\sixteentons entertainment\Emergency4";
const DEFAULT_SYNC_FILE: &str = "input.txt";
const BAR_BUTTON: f32 = 46.0;
const NAV_HEIGHT: f32 = 44.0;
const TITLE_HEIGHT: f32 = 48.0;
const LOGO: &[u8] = include_bytes!("../assets/logo.png");
const EM4P: &str = "https://github.com/annabelsandford/em4_mem_patch";
const DISCORD: &str = "https://discord.gg/elbmp";
// From steamapps\appmanifest_757210.acf and the game's steam_appid.txt.
const STEAM_VALIDATE: &str = "steam://validate/757210";
const STEAM_PATIENCE: Duration = Duration::from_secs(45);
/// Where the hub keeps logfile.txt of the last crash: the next game start overwrites the original.
const CRASH_LOG: &str = "absturz-logfile.txt";
const RECHECK: Duration = Duration::from_secs(15 * 60);
/// How long after the start an update still installs on its own. Later the player is busy already.
const STARTUP: Duration = Duration::from_secs(30);
const REPAIR_HINT: &str = "Prüft alle Dateien und ersetzt, was fehlt oder abweicht.";

struct Config {
    api: String,
    mod_id: Value,
    raw: Value,
}

fn load_config(path: &Path) -> Result<Config, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Lässt sich nicht lesen: {e}"))?;
    let raw: Value =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("Kein gültiges JSON: {e}"))?;
    let api = raw["server_path"].as_str().ok_or("In der Config fehlt server_path")?.to_string();
    Ok(Config { api, mod_id: raw["mod_id"].clone(), raw })
}

/// The mod id as the game and the sync payload expect it: a JSON string without quotes.
fn plain(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_string)
}

fn config_mod_id(path: &Path) -> Option<String> {
    load_config(path).ok().map(|c| plain(&c.mod_id))
}

/// AUBMP's config, when EmLst.exe was left with the submod's.
fn emlst_config(current: &Path, mods: &Path) -> Option<PathBuf> {
    let submod = config_mod_id(current).is_some_and(|id| SUBMOD_IDS.contains(&id.as_str()));
    submod.then(|| setup::config_of_mod(mods, "AUBMP", config_mod_id)).flatten()
}

/// The sync files of every other mod with a config, each once.
fn other_syncs(game_dir: &Path, own: &Path) -> Vec<PathBuf> {
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
    let mut files: Vec<PathBuf> = Vec::new();
    for (_, config) in setup::mod_configs(&game_dir.join("Mods"), |_| true, &config_mod_id) {
        let file = load_config(&config).ok().and_then(|c| c.raw["sync_path"].as_str().map(|p| game_dir.join(p)));
        if let Some(file) = file.filter(|f| norm(f) != norm(own) && files.iter().all(|o| norm(o) != norm(f))) {
            files.push(file);
        }
    }
    files
}

/// "7f3c9a1e5b2d4c86" as "7f3c 9a1e 5b2d 4c86", easier to read out and compare.
fn grouped(code: &str) -> String {
    code.chars().collect::<Vec<_>>().chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// What a folder or config box shows.
enum Pick {
    Ok,
    Missing,
    Broken(String),
}

#[derive(Clone, PartialEq)]
enum Tab {
    Dispatch,
    Multiplayer,
    /// By mod id, so the page survives a new catalog.
    Submod(String),
    Access,
    Publish,
    News,
    Game,
}

impl Tab {
    /// Heading and one line beside it, shown above the page. A banner says it itself.
    fn heading(&self) -> (&'static str, &'static str) {
        match self {
            Tab::Dispatch => ("Leitstelle", "Spiel mit der Web-Leitstelle verbinden"),
            Tab::Multiplayer => ("Mehrspieler", "Zusammen spielen ohne Portfreigabe"),
            Tab::Submod(_) => ("Modifikationen", "Installieren und aktuell halten"),
            Tab::Access => ("Zugänge", "Für Tester: Vorabversionen freischalten"),
            Tab::Publish => ("Veröffentlichen", "Neue Version einer Modifikation hochladen"),
            Tab::News => ("Neuigkeiten", "Änderungen an Modifikationen, Companion und Leitstelle"),
            Tab::Game => ("Spiel", "Ordner, Oberfläche und Einstellungen von Emergency 4"),
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Tab::Dispatch => icon::HEADSET,
            Tab::Multiplayer => icon::CREW,
            Tab::Submod(_) => icon::PACKAGE,
            Tab::Access => icon::KEY,
            Tab::Publish => icon::UPLOAD,
            Tab::News => icon::NEWS,
            Tab::Game => icon::GAME,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Hash)]
enum LogView {
    Hub,
    Problems,
    Game,
}

/// (colour, name, detail, what the folded status says when this row is the problem)
type StatusRow = (Color32, &'static str, String, &'static str);

type LoginSlot = Arc<Mutex<Option<Result<discord::Login, String>>>>;

/// A code on its way from the server, and what happens once it is there.
struct Request {
    answer: Arc<Mutex<Option<Result<adapter::Code, String>>>>,
    resume: Option<adapter::Resume>,
    start_game: bool,
    /// After `poll_wrong_mod`: the note to write, and whether the round has to start anew.
    switched: Option<(String, bool)>,
}

struct AdapterApp {
    pin: String,
    token: String,
    request: Option<Request>,
    game_dir: String,
    game_dir_state: Pick,
    config_path: String,
    config: Option<Config>,
    config_state: Pick,
    session: Option<Session>,
    desk: desk::Desk,
    seasonal: bool,
    /// Windowed, the game gets no frame and fills the screen. Beside it what is picked but not saved yet.
    frameless: bool,
    frameless_pick: bool,
    /// From `--date`, to look at another season.
    day: Option<chrono::NaiveDate>,
    http: ureq::Agent,
    shared: Arc<Mutex<Shared>>,
    // One guard for every session: threads of a session just disconnected may still
    // be finishing a write to the sync file.
    sync: Arc<Mutex<bool>>,
    game_running: bool,
    /// Since when Steam has been starting the game.
    steam_starting: Option<Instant>,
    /// What the game takes in a beta, for the crash log.
    memory: Arc<Mutex<memory::Track>>,
    game_checked: Option<Instant>,
    log_view: LogView,
    connected_at: String,
    copied: Option<(&'static str, Instant)>,
    images: Images,
    /// Every config in the mod folders, for the switch.
    configs: Vec<setup::ModConfig>,
    last_config: PathBuf,
    ask: Option<switch::Ask>,
    update: Arc<Mutex<Option<update::Ready>>>,
    update_busy: Arc<AtomicBool>,
    /// The new version runs on trial, nothing may begin here that its start would cut off.
    restarting: Arc<AtomicBool>,
    /// An update found right after this installs on its own; later finds wait for a click.
    started: Instant,
    /// When the hub and the catalog were last asked, for the next round and the hint.
    checked: (Instant, String),
    // The hub always opens on the dispatch tab: running a round is what it's for.
    tab: Tab,
    multiplayer: multiplayer::Page,
    /// What Discord shows, and whether the player wants that.
    presence: presence::Wanted,
    presence_on: bool,
    presence_join: bool,
    /// When the game started, or the round that waits for it. Unix seconds.
    playing_since: Option<i64>,
    publish: publish::Page,
    /// The page was on screen in the frame before.
    publish_shown: bool,
    game_cfg: Result<GameCfg, String>,
    /// The edited copy of `game_cfg`'s settings; saved only on "Speichern".
    settings: Option<Settings>,
    exe_info: Option<setup::ExeInfo>,
    gui: Option<setup::Gui>,
    compat: Option<game::Compat>,
    compat_failed: bool,
    /// The player may write to the game folder, without that EM4 needs administrator rights.
    game_writable: bool,
    /// Elbstadt's own interface: in the game's `Data` or not, and whether the player wants it there.
    layout: bool,
    /// It is there, but the chosen mod brings another one.
    layout_old: bool,
    layout_wanted: bool,
    /// The rail shows only icons.
    narrow: bool,
    /// Ticked while installing, put in place once the mod is there.
    layout_due: bool,
    // Everything that talks to the mod server runs in a thread, so the dispatch page never
    // waits on it. An answer waits here until the window takes it.
    catalog: Arc<Mutex<Option<Result<mods::Catalog, String>>>>,
    /// None until the first answer.
    catalog_state: Option<Result<(), String>>,
    submods: Vec<Rc<Submod>>,
    catalog_busy: Arc<AtomicBool>,
    codes: Vec<String>,
    /// The chosen channel by mod id.
    picks: Vec<(String, String)>,
    code_input: String,
    /// (went well, text)
    code_note: Option<(bool, String)>,
    /// The channels known before a code was entered, to tell which ones it opened.
    before_code: Option<HashSet<(String, String)>>,
    /// The running install, by mod id; one at a time.
    job: Option<(String, Arc<Mutex<mods::Job>>)>,
    job_result: Option<(String, Result<String, String>)>,
    /// What an update loads, by game folder, mod, version and installed version.
    sizes: HashMap<[String; 4], submod::SizeSlot>,
    /// What lies in the mod folders, by folder.
    installed: HashMap<String, mods::Installed>,
    installed_checked: Option<Instant>,
    /// The version open on a submod's page; empty when the player closed it.
    open_release: Option<String>,
    /// The hub's own releases from GitHub; the submod's come with the catalog.
    hub_news: Arc<Mutex<Vec<mods::Release>>>,
    dispatch_news: Arc<Mutex<Vec<mods::Release>>>,
    /// "Elbstadt 0.5.8" or "Hub 2.6.6", the entry open on the news page.
    news_pick: Option<String>,
    /// The submod or "Hub" the news page is narrowed to.
    news_filter: Option<String>,
    /// Date of the newest entry the news page has shown, for the dot in the rail.
    news_seen: String,
    /// The Discord login token; it lives in the Credential Manager, never in a log or text.
    login: Option<String>,
    login_name: Option<String>,
    join_guild: bool,
    login_job: Option<(Arc<AtomicBool>, LoginSlot)>,
    login_note: Option<String>,
}

impl AdapterApp {
    fn open_invite(&mut self, link: &str) {
        self.tab = Tab::Multiplayer;
        self.multiplayer.invite(link);
    }

    fn new(ctx: &egui::Context, publish: bool) -> Self {
        let mut app = AdapterApp {
            pin: String::new(),
            token: String::new(),
            request: None,
            game_dir: read_setting(REG_GAME_DIR, DEFAULT_GAME_DIR),
            game_dir_state: Pick::Missing,
            config_path: read_setting(REG_CONFIG, &settings::emlst_config().unwrap_or_else(|| "config.cfg".into())),
            config: None,
            config_state: Pick::Missing,
            session: None,
            desk: desk::Desk::load(),
            seasonal: read_setting(REG_SEASON, "1") == "1",
            frameless: read_setting(REG_FRAMELESS, "0") == "1",
            frameless_pick: false,
            day: None,
            http: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(10)))
                // AUBLst explains a 4xx in the body; `adapter::reply` reads it.
                .http_status_as_error(false)
                .build()
                .into(),
            shared: Arc::new(Mutex::new(Shared::default())),
            sync: Arc::new(Mutex::new(false)),
            game_running: false,
            steam_starting: None,
            memory: memory::watch(|| read_setting(REG_GAME_DIR, DEFAULT_GAME_DIR)),
            game_checked: None,
            log_view: LogView::Hub,
            connected_at: String::new(),
            copied: None,
            images: Images::new(ctx),
            configs: Vec::new(),
            last_config: PathBuf::from(read_setting(REG_LAST_CONFIG, "")),
            ask: None,
            update: Arc::new(Mutex::new(None)),
            update_busy: Arc::default(),
            restarting: Arc::default(),
            started: Instant::now(),
            checked: (Instant::now(), String::new()),
            tab: if publish { Tab::Publish } else { Tab::Dispatch },
            multiplayer: multiplayer::Page::new(),
            presence: presence::start(),
            presence_on: read_setting(REG_PRESENCE, "0") == "1",
            presence_join: read_setting(REG_PRESENCE_JOIN, "0") == "1",
            playing_since: None,
            publish: publish::Page::new(publish),
            publish_shown: false,
            game_cfg: Err(String::new()),
            settings: None,
            exe_info: None,
            gui: None,
            compat: None,
            compat_failed: false,
            game_writable: false,
            layout: false,
            layout_old: false,
            layout_wanted: read_setting(REG_LAYOUT, "1") != "0",
            narrow: read_setting(REG_NARROW, "0") == "1",
            layout_due: false,
            catalog: Arc::default(),
            catalog_state: None,
            submods: Vec::new(),
            catalog_busy: Arc::default(),
            codes: read_setting(REG_MOD_CODES, "").lines().map(str::to_string).filter(|c| !c.is_empty()).collect(),
            picks: Self::read_picks(),
            code_input: String::new(),
            code_note: None,
            before_code: None,
            job: None,
            job_result: None,
            sizes: HashMap::new(),
            installed: HashMap::new(),
            installed_checked: None,
            open_release: None,
            hub_news: Arc::default(),
            dispatch_news: Arc::default(),
            news_pick: None,
            news_filter: None,
            news_seen: read_setting(REG_NEWS_SEEN, ""),
            login: cred::load(discord::CRED_TARGET),
            login_name: None,
            join_guild: read_setting(REG_DISCORD_JOIN, "1") != "0",
            login_job: None,
            login_note: None,
        };
        app.check_game_dir();
        app.reload_config();
        app.auto_setup();
        app.leave_emlst_config();
        app.load_configs();
        app.check_updates();
        game::keep_frameless();
        app
    }

    /// Once, on the first start with a setting of the hub's own: later EmLst.exe's config is
    /// the player's choice.
    fn leave_emlst_config(&self) {
        if !read_setting(REG_CONFIG, "").is_empty() || self.config.is_none() {
            return;
        }
        write_setting(REG_CONFIG, &self.config_path);
        let current = settings::emlst_config().unwrap_or_default();
        if let Some(file) = emlst_config(Path::new(&current), &Path::new(&self.game_dir).join("Mods")) {
            settings::set_emlst_config(&file.display().to_string());
        }
    }

    /// Asks GitHub for a new hub and the mod server for new submod versions.
    fn check_updates(&mut self) {
        self.load_catalog();
        self.publish.retry();
        self.images.retry_missing();
        let news = self.hub_news.clone();
        std::thread::spawn(move || match update::history() {
            Ok(list) => *news.lock().unwrap() = list,
            Err(e) => log_error(&format!("Companion-Neuigkeiten: {e}")),
        });
        let news = self.dispatch_news.clone();
        std::thread::spawn(move || match mods::fetch_dispatch_news(&mods::server()) {
            Ok(list) => *news.lock().unwrap() = list,
            Err(e) => log_error(&format!("Leitstellen-Neuigkeiten: {e}")),
        });
        let idle = !self.restarting.load(Ordering::SeqCst) && self.update.lock().unwrap().is_none() && !self.update_busy.swap(true, Ordering::SeqCst);
        if idle {
            let (shared, slot, busy) = (self.shared.clone(), self.update.clone(), self.update_busy.clone());
            std::thread::spawn(move || {
                *slot.lock().unwrap() = update::fetch(&shared);
                busy.store(false, Ordering::SeqCst);
            });
        }
        self.checked = (Instant::now(), chrono::Local::now().format("%H:%M").to_string());
    }

    /// Why a downloaded update can't go in right now: the restart would drop the session or
    /// the round of the players, or cut the submod download.
    fn update_blocked(&self) -> Option<&'static str> {
        if self.session.is_some() || self.request.is_some() {
            Some("nach dem Trennen")
        } else if self.multiplayer.busy() {
            Some("nach der Mehrspielersitzung")
        } else if self.job.is_some() {
            Some("wenn die Mod fertig installiert ist")
        } else if self.publish.busy() {
            Some("nach dem Hochladen")
        } else {
            None
        }
    }

    fn apply_update(&mut self, clicked: bool) {
        let Some(ready) = self.update.lock().unwrap().clone() else { return };
        if self.update_blocked().is_some() || !(clicked || self.started.elapsed() < STARTUP) {
            return;
        }
        *self.update.lock().unwrap() = None;
        self.note(Level::Info, &format!("Version {} wird gestartet", ready.version));
        self.restarting.store(true, Ordering::SeqCst);
        let (shared, restarting) = (self.shared.clone(), self.restarting.clone());
        std::thread::spawn(move || match update::install(&ready) {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                adapter::fail(&shared, format!("Update auf {} fehlgeschlagen, Version {} läuft weiter: {e}", ready.version, env!("CARGO_PKG_VERSION")));
                restarting.store(false, Ordering::SeqCst);
            }
        });
    }

    fn fail(&self, text: String) {
        adapter::fail(&self.shared, text);
    }

    fn note(&self, level: Level, text: &str) {
        self.shared.lock().unwrap().push(level, text.into());
    }

    /// First start, or the game moved: look where a mod or Steam puts things before asking.
    /// A config that is there but broken stays, so its error stays visible.
    fn auto_setup(&mut self) {
        let Ok(exe) = std::env::current_exe() else { return };
        if !matches!(self.game_dir_state, Pick::Ok)
            && let Some(dir) = setup::find_game_dir(&exe)
        {
            self.game_dir = dir.display().to_string();
            write_setting(REG_GAME_DIR, &self.game_dir);
            self.check_game_dir();
            self.note(Level::Good, &format!("Spielordner gefunden: {}", self.game_dir));
        }
        if matches!(self.config_state, Pick::Missing) {
            let game = matches!(self.game_dir_state, Pick::Ok).then(|| PathBuf::from(&self.game_dir));
            if let Some(file) = setup::find_config(&exe, game.as_deref(), config_mod_id) {
                self.config_path = file.display().to_string();
                write_setting(REG_CONFIG, &self.config_path);
                self.reload_config();
                self.note(Level::Good, &format!("Config gefunden: {}", self.config_path));
            }
        }
    }

    fn check_game_dir(&mut self) {
        let dir = Path::new(&self.game_dir);
        self.game_dir_state = if !dir.is_dir() {
            Pick::Missing
        } else if !setup::is_game_dir(dir) {
            Pick::Broken("Hier liegt keine Em4.exe oder Em4Deluxe.exe".into())
        } else {
            Pick::Ok
        };
        self.load_game();
    }

    /// Reads em4.cfg and the exe header again: after a new folder, and after the game
    /// quits, because it writes its config on the way out.
    fn load_game(&mut self) {
        let dir = Path::new(&self.game_dir);
        let exe = setup::game_exe(dir);
        self.exe_info = exe.as_deref().and_then(setup::exe_info);
        self.compat = exe.as_deref().map(game::compat);
        self.compat_failed = false;
        self.game_writable = exe.is_some() && game::writable(dir);
        self.gui = setup::is_game_dir(dir).then(|| setup::gui_state(dir));
        self.check_layout();
        let dir = Path::new(&self.game_dir);
        self.game_cfg = if matches!(self.game_dir_state, Pick::Ok) && !dir.join(gamecfg::FILE).is_file() {
            Err("Noch keine em4.cfg. Das Spiel legt sie beim ersten Start an.".into())
        } else {
            GameCfg::load(dir)
        };
        self.settings = self.game_cfg.as_ref().ok().map(GameCfg::settings);
        self.frameless_pick = self.frameless;
    }

    fn reload_config(&mut self) {
        let path = adapter::beside_exe(&self.config_path);
        self.config = None;
        if !path.is_file() {
            self.config_state = Pick::Missing;
            return;
        }
        match load_config(&path) {
            Ok(c) => {
                self.config = Some(c);
                self.config_state = Pick::Ok;
            }
            Err(e) => {
                log_error(&format!("Config {}: {e}", path.display()));
                self.config_state = Pick::Broken(e);
            }
        }
    }

    fn ready(&self) -> bool {
        matches!(self.game_dir_state, Pick::Ok) && self.config.is_some()
    }

    /// The answer comes through `poll_request`.
    fn request_token(&mut self, resume: Option<adapter::Resume>, start_game: bool, switched: Option<(String, bool)>) {
        let Some(config) = &self.config else { return };
        let mut body = config.raw["request_data"].clone();
        if !body.is_object() {
            return self.fail("In der Config fehlt request_data".into());
        }
        if !self.pin.is_empty() {
            body["pin"] = Value::String(self.pin.clone());
        }
        let initial = config.raw.get("initial_data").filter(|v| v.is_object()).cloned().map(|mut initial| {
            initial["mod_id"] = config.mod_id.clone();
            initial
        });
        let (http, server, mod_id) = (self.http.clone(), config.api.clone(), plain(&config.mod_id));
        let answer = Arc::new(Mutex::new(None));
        self.request = Some(Request { answer: answer.clone(), resume, start_game, switched });
        std::thread::spawn(move || {
            let result = adapter::request_code(&http, &server, &mod_id, &body, initial.as_ref());
            *answer.lock().unwrap() = Some(result);
        });
    }

    fn poll_request(&mut self) {
        let Some(answer) = self.request.as_ref().and_then(|r| r.answer.lock().unwrap().take()) else { return };
        let Some(request) = self.request.take() else { return };
        let code = match answer {
            Ok(code) => code,
            Err(e) => return self.fail(e),
        };
        self.token = code.token;
        self.start(code.api, request.resume);
        if self.session.is_none() {
            return self.token.clear();
        }
        if let Some(e) = code.sync_error {
            self.fail(format!("Startdaten senden fehlgeschlagen: {e}"));
        }
        if let Some((text, late)) = request.switched {
            let text = format!("{text}, neuer Code: {}", self.token);
            if late {
                self.note(Level::Warn, &format!("{text}. Bitte die Runde neu starten, die Mod sucht die Leitstelle nur beim Rundenstart."));
            } else {
                self.note(Level::Good, &text);
            }
        }
        if request.start_game {
            self.run_game(None);
        }
    }

    fn start(&mut self, api: Api, resume: Option<adapter::Resume>) {
        let Some(config) = &self.config else { return };
        self.shared.lock().unwrap().reset();
        *self.sync.lock().unwrap() = false;
        let game_dir = PathBuf::from(&self.game_dir);
        let sync_name = config.raw["sync_path"].as_str().unwrap_or(DEFAULT_SYNC_FILE);
        let sync_file = game_dir.join(sync_name);
        let session = Session {
            api,
            other_syncs: other_syncs(&game_dir, &sync_file),
            sync_file,
            resume,
            game_dir,
            token: self.token.clone(),
            mod_id: plain(&config.mod_id),
            http: self.http.clone(),
            stop: Arc::new(AtomicBool::new(false)),
            sync: self.sync.clone(),
            shared: self.shared.clone(),
        };
        self.connected_at = chrono::Local::now().format("%H:%M").to_string();
        self.note(Level::Good, "Code erhalten");

        if session.resume.is_some() {
            session.set_round(true);
        }
        if let Err(e) = session.write_sync(&[], false) {
            self.fail(format!("Sync-Datei {}: {e}", session.sync_file.display()));
        }

        let log_session = session.clone();
        std::thread::spawn(move || adapter::run_log_monitor(log_session));
        // With v2 the log monitor's tick fetches commands and sends the log as well.
        if !matches!(session.api, Api::V2(_)) {
            let command_session = session.clone();
            std::thread::spawn(move || adapter::run_command_poller(command_session));
            let log_upload_session = session.clone();
            std::thread::spawn(move || adapter::run_log_uploader(log_upload_session));
        }
        self.session = Some(session);
    }

    /// The game runs another mod than the config's. The server fixes a session's mod and
    /// each config has its own sync file, so that mod's config needs a new code. The round
    /// itself goes on: its handshake was in that mod's sync file already.
    fn poll_wrong_mod(&mut self) {
        let Some(wrong) = self.shared.lock().unwrap().wrong_mod.take() else { return };
        let Some((old, server)) = self.config.as_ref().map(|c| (plain(&c.mod_id), c.api.clone())) else { return };
        let running = wrong.running;
        let mods = Path::new(&self.game_dir).join("Mods");
        let Some(file) = setup::config_of_mod(&mods, &running, config_mod_id) else {
            return self.fail(format!("Im Spiel läuft {running}, die Config gehört zu {old}. Für {running} ist keine Config zu finden, bitte selbst wählen."));
        };
        self.set_config(&file);
        // The player connected to this server; a mod's own config may name another.
        if let Some(c) = &mut self.config {
            c.api = server;
        }
        self.disconnect();
        let late = wrong.resume.is_none();
        let switched = format!("Im Spiel läuft {running}, die Config gehörte zu {old}. Config umgestellt");
        self.request_token(wrong.resume, false, Some((switched, late)));
    }

    fn disconnect(&mut self) {
        if let Some(s) = self.session.take() {
            s.stop.store(true, Ordering::Relaxed);
            // A command poll still running must not write into a round that is gone.
            *self.sync.lock().unwrap() = false;
            self.note(Level::Info, "Getrennt");
        }
        self.token.clear();
    }

    /// Where the dispatch and its station monitor lie, with a slash at the end.
    fn site(&self) -> String {
        match &self.config {
            Some(config) => config.api.replace("backend/api.php", ""),
            None => mods::server().replace("backend/adapter.php/v1", ""),
        }
    }

    /// With the code of the own session, if there is one; without it the page asks for one.
    fn dispatch_url(&self) -> String {
        let site = self.site();
        let code = if self.token.is_empty() { String::new() } else { format!("?session_token={}", self.token) };
        format!("{site}frontend{code}")
    }

    /// Starts `folder`, or without one the mod the dispatch config belongs to.
    fn run_game(&mut self, folder: Option<&str>) {
        let Some(exe) = setup::game_exe(Path::new(&self.game_dir)) else { return };
        let folder = match (folder, &self.config) {
            (Some(folder), _) => folder.to_string(),
            (None, Some(config)) => {
                setup::mod_folder(&adapter::beside_exe(&self.config_path)).unwrap_or_else(|| plain(&config.mod_id))
            }
            (None, None) => return,
        };
        match game::start(&exe, &folder, Path::new(&self.game_dir)) {
            Ok(by_steam) => self.steam_starting = by_steam.then(Instant::now),
            Err(e) => self.fail(format!("{} lässt sich nicht starten: {e}", exe.display())),
        }
    }

    fn status_rows(&self) -> [StatusRow; 4] {
        let sh = self.shared.lock().unwrap();
        let game = if self.game_running { (theme::GOOD, "Läuft") } else { (theme::OFF, "Nicht gestartet") };
        let game = (game.0, "Spiel", game.1.to_string(), "Spiel nicht gestartet");
        if self.session.is_none() {
            return [
                (theme::OFF, "Server", "Nicht verbunden".into(), "Nicht verbunden"),
                game,
                (theme::OFF, "Mod", "Keine Runde".into(), ""),
                (theme::OFF, "Befehle", "Keine".into(), ""),
            ];
        }
        let server = if let Some(t) = &sh.server_down_since {
            (theme::BAD, format!("Antwortet seit {t} nicht"), "Server antwortet nicht")
        } else if sh.rejecting {
            (theme::BAD, "Lehnt die Spieldaten ab".into(), "Server lehnt Daten ab")
        } else if let Some(t) = &sh.last_sent {
            (theme::GOOD, format!("Zuletzt um {t} gesendet"), "")
        } else {
            (theme::GOOD, "Noch keine Spieldaten".into(), "")
        };
        let round = match &sh.round_since {
            Some(t) => (theme::GOOD, format!("In der Runde seit {t}"), ""),
            None => (theme::WARN, "Wartet auf den Rundenstart".into(), "Wartet auf die Mod"),
        };
        let commands = if sh.unacked > 0 {
            let verb = if sh.unacked == 1 { "wartet" } else { "warten" };
            (theme::WARN, format!("{} {verb} auf Bestätigung", sh.unacked), "Befehle unbestätigt")
        } else if sh.round_since.is_none() {
            (theme::WARN, "Kommen an, sobald die Runde läuft".into(), "Befehle warten")
        } else if sh.delivered > 0 {
            (theme::GOOD, format!("{} ans Spiel übergeben", sh.delivered), "")
        } else {
            (theme::GOOD, "Noch keine".into(), "")
        };
        [
            (server.0, "Server", server.1, server.2),
            game,
            (round.0, "Mod", round.1, round.2),
            (commands.0, "Befehle", commands.1, commands.2),
        ]
    }

    /// Mark and name, then the pages; the submods in the middle grow with the catalog.
    fn rail(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        window::drag(ui, frame);
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 11.0;
            if self.narrow {
                ui.add_space(5.0);
            }
            if let Some(logo) = self.images.get("builtin:hub").ready() {
                ui.add(egui::Image::from_texture((logo.id(), Vec2::splat(34.0))));
            }
            if self.narrow {
                return;
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(egui::Label::new(RichText::new("EM4 Companion").size(15.0).family(theme::bold()).color(theme::STRONG)).selectable(false));
                ui.add(egui::Label::new(RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION"))).size(11.0).color(theme::dim())).selectable(false));
            });
        });
        ui.add_space(12.0);
        self.nav(ui, Tab::Dispatch, "Leitstelle", false);
        self.nav(ui, Tab::Multiplayer, "Mehrspieler", false);
        let submods = self.submods.clone();
        let group = if submods.len() == 1 { "Modifikation" } else { "Modifikationen" };
        ui.add_space(12.0);
        if !self.narrow {
            ui.add(egui::Label::new(RichText::new(group).size(12.0).family(theme::semibold()).color(theme::dim())).selectable(false));
            ui.add_space(2.0);
        }
        let publish = self.publish.operator() || self.publish.forced;
        let below = (4.0 + f32::from(u8::from(publish))) * (NAV_HEIGHT + 3.0) + 7.0;
        egui::ScrollArea::vertical().id_salt("rail").auto_shrink([false, true]).max_height((ui.available_height() - below).max(60.0)).show(ui, |ui| {
            for submod in &submods {
                self.nav_submod(ui, submod);
            }
            if submods.is_empty() {
                let label = if matches!(self.catalog_state, Some(Err(_))) { "Nicht erreichbar" } else { "Noch keine" };
                self.nav(ui, Tab::Submod(String::new()), label, false);
            }
        });
        self.nav(ui, Tab::Access, "Zugänge", false);
        if publish {
            self.nav(ui, Tab::Publish, "Veröffentlichen", false);
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let label = if self.narrow { "Leiste ausklappen" } else { "Leiste einklappen" };
            if self.nav_line(ui, false, icon::SIDEBAR, label, false) {
                self.narrow = !self.narrow;
                write_setting(REG_NARROW, if self.narrow { "1" } else { "0" });
            }
            self.nav(ui, Tab::Game, "Spiel", false);
            let unread = self.tab != Tab::News && self.unread_news();
            self.nav(ui, Tab::News, "Neuigkeiten", unread);
        });
    }

    /// The ground of an entry, the colour of its text and whether it was clicked. The narrow
    /// rail has no room for names, there they show on hover.
    fn nav_row(&self, ui: &mut Ui, on: bool, height: f32, name: &str) -> (egui::Rect, Color32, bool) {
        let (rect, mut item) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::click());
        item.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
        let lit = on || item.hovered() || item.has_focus();
        if lit {
            ui.painter().rect_filled(rect, 7, if on { theme::button() } else { theme::boxed() });
        }
        if on {
            let bar = egui::Rect::from_min_size(egui::pos2(rect.left() - 12.0, rect.top() + 8.0), vec2(4.0, rect.height() - 16.0));
            ui.painter().rect_filled(bar, egui::CornerRadius { ne: 2, se: 2, ..Default::default() }, theme::bright());
        }
        if self.narrow {
            item = item.on_hover_text(name);
        }
        let clicked = item.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        (rect, if lit { theme::STRONG } else { theme::TEXT }, clicked)
    }

    fn nav(&mut self, ui: &mut Ui, tab: Tab, label: &str, mark: bool) {
        if self.nav_line(ui, self.tab == tab, tab.icon(), label, mark) {
            self.tab = tab;
        }
    }

    fn nav_line(&self, ui: &mut Ui, on: bool, glyph: &str, label: &str, mark: bool) -> bool {
        let (rect, color, clicked) = self.nav_row(ui, on, NAV_HEIGHT, label);
        let painter = ui.painter();
        let icon_x = if self.narrow { rect.width() / 2.0 } else { 24.0 };
        painter.text(rect.left_center() + vec2(icon_x, 0.0), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(19.0), color);
        if !self.narrow {
            painter.text(rect.left_center() + vec2(50.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.5), color);
        }
        if mark {
            let at = if self.narrow { rect.right_top() + vec2(-9.0, 11.0) } else { rect.right_center() - vec2(16.0, 0.0) };
            painter.circle_filled(at, 4.0, theme::bright());
        }
        clicked
    }

    fn nav_submod(&mut self, ui: &mut Ui, submod: &Rc<Submod>) {
        let (glyph, state, state_color, spoken) = self.submod_state(submod);
        let tab = Tab::Submod(submod.id.clone());
        let height = if self.narrow { 46.0 } else { 58.0 };
        let (rect, color, clicked) = self.nav_row(ui, self.tab == tab, height, &format!("{}, {spoken}", submod.name));
        if clicked {
            self.tab = tab;
        }
        let picture = self.submod_icon(submod);
        let center = if self.narrow { rect.center() } else { rect.left_center() + vec2(26.0, 0.0) };
        let icon = egui::Rect::from_center_size(center, Vec2::splat(36.0));
        tile(ui, icon, picture.as_ref(), &submod.name);
        if self.narrow {
            ui.painter().circle(icon.right_bottom() - vec2(3.0, 3.0), 5.0, state_color, Stroke::new(2.0, theme::chrome()));
            return;
        }
        let painter = ui.painter().with_clip_rect(rect.shrink(4.0));
        painter.text(rect.left_center() + vec2(54.0, -10.0), egui::Align2::LEFT_CENTER, &submod.name, egui::FontId::new(13.5, theme::semibold()), color);
        pill(&painter, rect.left_center() + vec2(53.0, 11.0), egui::Align2::LEFT_CENTER, &format!("{glyph} {state}"), state_color);
    }

    /// Above the page: its name, the connection and the window buttons. `over` a banner it
    /// has no ground of its own.
    fn header(&mut self, ui: &mut Ui, rows: &[StatusRow; 4], over: bool, frame: &eframe::Frame) {
        window::drag(ui, frame);
        let hub_update = self.update.lock().unwrap().as_ref().map(|r| r.version.clone());
        let bar = ui.max_rect();
        let rest = window::buttons(ui, bar);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rest).layout(Layout::left_to_right(Align::Center)), |ui| {
            if !over {
                let (title, subtitle) = self.tab.heading();
                let (tile, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
                ui.painter().rect_filled(tile, 8, theme::accent().gamma_multiply(0.3));
                ui.painter().text(tile.center(), egui::Align2::CENTER_CENTER, self.tab.icon(), egui::FontId::proportional(17.0), theme::bright());
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(title).size(17.0).family(theme::semibold()).color(theme::STRONG)).selectable(false));
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(subtitle).size(12.5).color(theme::dim())).selectable(false));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                // On a banner the text needs a ground, the picture may be bright there.
                let fill = if over { theme::chrome().gamma_multiply(0.85) } else { theme::card() };
                let chip = |text: egui::text::LayoutJob| egui::Button::new(text).fill(fill).stroke(Stroke::new(1.0, theme::border())).corner_radius(15).min_size(vec2(0.0, 30.0));
                let line = |glyph: &str, color: Color32, text: &str| {
                    let mut job = egui::text::LayoutJob::default();
                    for (part, size, color) in [(glyph, 15.0, color), (text, 12.5, theme::TEXT)] {
                        let format = egui::TextFormat { font_id: egui::FontId::proportional(size), color, valign: Align::Center, ..Default::default() };
                        job.append(part, if part == glyph { 0.0 } else { 7.0 }, format);
                    }
                    job
                };
                // The dispatch page says the same in its status card.
                if self.tab != Tab::Dispatch {
                    let (color, state, todo) = self.next_step(rows);
                    let color = if color == theme::OFF { theme::dim() } else { color };
                    let hover = format!("Leitstelle: {state}. {todo}\nKlicken öffnet die Seite.");
                    if ui.add(chip(line(icon::HEADSET, color, &state))).on_hover_text(hover).clicked() {
                        self.tab = Tab::Dispatch;
                    }
                }
                if let Some(version) = hub_update {
                    let blocked = self.update_blocked();
                    let hover = match blocked {
                        Some(when) => format!("Version {version} ist geladen. Installieren kannst du sie {when}."),
                        None => format!("Version {version} installieren. Der Companion startet neu."),
                    };
                    let button = chip(line(icon::DOWNLOAD, theme::WARN_TEXT, &format!("Companion-Update {version}")));
                    if ui.add_enabled(blocked.is_none(), button).on_hover_text(&hover).on_disabled_hover_text(&hover).clicked() {
                        self.apply_update(true);
                    }
                }
            });
        });
    }

    /// Without folder and config there is no code; the dispatch tab says where to fix that.
    fn setup_hint(&mut self, ui: &mut Ui) {
        if self.ready() || self.session.is_some() {
            return;
        }
        if matches!(self.game_dir_state, Pick::Ok) && self.config.is_none() && !self.configs.is_empty() {
            let text = with_icon(icon::WARN, "Wähle unten neben dem Startknopf, welche Mod du spielst.");
            ui.add(egui::Label::new(RichText::new(text).color(theme::WARN_TEXT)).wrap());
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::WARN).color(theme::WARN));
            ui.label(RichText::new("Spielordner oder Config fehlt.").color(theme::WARN_TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Auf der Seite Spiel wählen").clicked() {
                    self.tab = Tab::Game;
                }
            });
        });
    }

    fn game_settings(&mut self, ui: &mut Ui) {
        let stored = match &self.game_cfg {
            Ok(cfg) => cfg.settings(),
            Err(e) => {
                ui.label(RichText::new(e).color(theme::dim()));
                return;
            }
        };
        let Some(s) = &mut self.settings else { return };
        let running = self.game_running;
        if running {
            ui.label(RichText::new("Ändern geht erst, wenn das Spiel beendet ist.").color(theme::dim()));
        }
        let changed = *s != stored || self.frameless_pick != self.frameless;
        let (mut save, mut reset) = (false, false);
        ui.add_enabled_ui(!running, |ui| {
            ui.spacing_mut().interact_size.y = 20.0;
            ui.spacing_mut().button_padding.y = 3.0;
            ui.spacing_mut().slider_width = (ui.available_width() - 210.0).clamp(80.0, 220.0);
            egui::Grid::new("game_settings").num_columns(2).spacing(vec2(18.0, 10.0)).show(ui, |ui| {
                ui.label(with_icon(icon::MONITOR, "Auflösung"));
                resolution_combo(ui, s);
                ui.end_row();
                ui.label("Anzeige");
                display_combo(ui, s, &mut self.frameless_pick);
                ui.end_row();
                ui.label("");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut s.shadows, "Schatten").on_hover_cursor(egui::CursorIcon::PointingHand);
                });
                ui.end_row();
                for ((_, label, max), v) in gamecfg::DETAILS.iter().zip(&mut s.details) {
                    ui.label(*label);
                    ui.add(egui::Slider::new(v, 0..=*max).custom_formatter(|n, _| gamecfg::level_name(n as u8, *max).into()));
                    ui.end_row();
                }
                for (i, ((_, label), v)) in gamecfg::VOLUMES.iter().zip(&mut s.volumes).enumerate() {
                    ui.label(if i == 0 { with_icon(icon::SPEAKER, label) } else { format!("      {label}") });
                    ui.add(egui::Slider::new(v, 0.0..=1.0).custom_formatter(|n, _| format!("{:.0} %", n * 100.0)));
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let flash = matches!(self.copied, Some(("cfg", at)) if at.elapsed() < Duration::from_millis(1500));
                    let label = if flash && !changed { with_icon(icon::CHECK, "Gespeichert") } else { with_icon(icon::SAVE, "Speichern") };
                    save = ui.add_enabled(changed, egui::Button::new(label)).clicked();
                    reset = ui.add_enabled(changed, egui::Button::new("Verwerfen")).clicked();
                });
            });
        });
        if reset {
            self.settings = Some(stored);
            self.frameless_pick = self.frameless;
        } else if save
            && let (Ok(cfg), Some(s)) = (&mut self.game_cfg, &self.settings)
        {
            cfg.apply(s);
            match cfg.save() {
                Ok(()) => {
                    self.frameless = self.frameless_pick;
                    write_setting(REG_FRAMELESS, if self.frameless { "1" } else { "0" });
                    self.copied = Some(("cfg", Instant::now()));
                    ui.ctx().request_repaint_after(Duration::from_millis(1600));
                }
                Err(e) => self.fail(e),
            }
        }
    }

    fn logs(&mut self, ui: &mut Ui) {
        let log = adapter::last_game_log(Path::new(&self.game_dir));
        let crash = adapter::beside_exe(CRASH_LOG);
        let crashed_at = std::fs::metadata(&crash).and_then(|m| m.modified()).ok();
        ui.horizontal(|ui| {
            let open_log = ui
                .add_enabled(log.is_some(), egui::Button::new(with_icon(icon::FILE, adapter::LOG_FILE)))
                .on_hover_text("Das Log des laufenden oder letzten Spiels. Der nächste Start überschreibt es.");
            if open_log.clicked()
                && let Some(log) = &log
            {
                shell_open(&log.display().to_string());
            }
            let open_crash = ui
                .add_enabled(crashed_at.is_some(), egui::Button::new(with_icon(icon::WARN, "Letzter Absturz")))
                .on_hover_text("Das Log vom letzten Absturz. War der Companion dabei mit der Leitstelle verbunden, hat er es auch an deren Betreiber geschickt, ohne Namen und IP-Adressen. Hast du eine Beta installiert, stehen am Ende auch der Grund, soweit Windows ihn kennt, und wie viel Speicher das Spiel belegt hat.")
                .on_disabled_hover_text("Noch kein Absturz. Stürzt das Spiel ab, während der Companion offen ist, liegt hier das Log.");
            if open_crash.clicked() {
                shell_open(&crash.display().to_string());
            }
            if let Some(at) = crashed_at {
                let at = chrono::DateTime::<chrono::Local>::from(at).format("vom %d.%m.%Y, %H:%M");
                ui.label(RichText::new(at.to_string()).size(11.5).color(theme::hint()));
            }
        });
        if ui.button(with_icon(icon::BUG, "Problem melden")).clicked() {
            self.report();
        }
        let hint = "Sammelt Logs, Versionen und Grafikeinstellungen in einer Datei, ohne Namen, IP-Adressen und Codes. Verschickt wird nichts: Der Ordner geht auf, und du ziehst die Datei selbst in Discord.";
        ui.add(egui::Label::new(RichText::new(hint).size(12.5).color(theme::dim())).wrap());
    }

    fn discord_status(&mut self, ui: &mut Ui) {
        let hand = egui::CursorIcon::PointingHand;
        let flag = |on: bool| if on { "1" } else { "0" };
        if ui.checkbox(&mut self.presence_on, "Discord zeigt, welche Mod ich spiele").on_hover_cursor(hand).changed() {
            write_setting(REG_PRESENCE, flag(self.presence_on));
        }
        let join = ui.add_enabled(self.presence_on, egui::Checkbox::new(&mut self.presence_join, "Mit Knopf „Mitspielen“, wenn ich hoste"));
        if join.on_hover_cursor(hand).on_disabled_hover_text("Erst den Status einschalten.").changed() {
            write_setting(REG_PRESENCE_JOIN, flag(self.presence_join));
        }
        if self.presence_on && self.presence_join {
            let text = with_icon(icon::WARN, "Jeder, der dein Discord-Profil sieht, kommt damit in dein Spiel.");
            ui.add(egui::Label::new(RichText::new(text).color(theme::WARN_TEXT)).wrap());
        }
    }

    fn steam_check(&self, ui: &mut Ui) {
        let hint = "Lässt Steam die Dateien von EMERGENCY 4 Deluxe prüfen und fehlerhafte neu laden. Prüft nur das Grundspiel, \
                    nicht AUBMP und nicht die Submods. Eine gepatchte Em4.exe (4-GB-Patch) ersetzt Steam dabei durch die Originaldatei.";
        let validate = ui
            .add_enabled(!self.game_running, egui::Button::new(with_icon(icon::SHIELD_CHECK, "Steam-Dateien prüfen")))
            .on_hover_text(hint)
            .on_disabled_hover_text("Erst das Spiel beenden.");
        if validate.clicked() && !shell_open(STEAM_VALIDATE) {
            self.fail("Steam lässt sich nicht öffnen".into());
        }
    }

    fn tell_discord(&mut self) {
        let round = self.multiplayer.round();
        if !self.game_running && round.is_none() {
            self.playing_since = None;
        }
        let game = self.played().filter(|_| self.presence_on && (self.game_running || round.is_some()));
        let presence = game.map(|game| {
            let icon = self.submods.iter().find(|s| s.id == game.id).map(|s| s.about.icon.clone()).filter(|url| url.starts_with("https://") && url.len() <= 256);
            let guest = round.as_ref().is_some_and(|r| !r.0);
            let (hosting, others, link) = round.unwrap_or_default();
            presence::Presence {
                game: game.version.map_or(game.name.clone(), |v| format!("{} {v}", game.name)),
                icon,
                since: *self.playing_since.get_or_insert_with(|| chrono::Utc::now().timestamp()),
                players: hosting.then_some(others + 1),
                guest,
                invite: link.filter(|_| hosting && self.presence_join),
            }
        });
        *self.presence.lock().unwrap() = presence;
    }

    /// Everything one asks for first, in one file to drop into Discord.
    fn report(&self) {
        let yes = |on: bool| if on { "ja" } else { "nein" }.to_string();
        let version = |m: &tunnel::Mod| format!("{} {}", m.name, m.version.as_deref().unwrap_or("(Version unbekannt)"));
        let mut facts = vec![
            ("Zeit", chrono::Local::now().format("%d.%m.%Y %H:%M").to_string()),
            ("Companion", env!("CARGO_PKG_VERSION").into()),
            ("Windows", report::windows()),
            ("Gewählte Mod", self.played().as_ref().map_or("keine".into(), version)),
            ("Spielordner", self.game_dir.clone()),
            ("Spiel läuft", yes(self.game_running)),
            ("4-GB-Patch", self.exe_info.map_or("Spiel-Exe nicht gefunden".into(), |i| yes(i.large_address))),
            ("Elbstadt-GUI", if self.layout_old { "veraltet".into() } else { yes(self.layout) }),
            ("Leitstelle verbunden", yes(self.session.is_some())),
            ("Mehrspieler", self.multiplayer.round().map_or("nein".into(), |(hosting, others, _)| format!("{}, {others} im Spiel", if hosting { "hostet" } else { "spielt mit" }))),
        ];
        // Not the file itself, the player's name stands in it.
        if let Ok(cfg) = &self.game_cfg {
            let s = cfg.settings();
            let details = gamecfg::DETAILS.iter().zip(s.details).map(|((_, name, max), level)| format!("{name} {}", gamecfg::level_name(level, *max)));
            facts.push(("Anzeige", format!("{}x{}, Vollbild {}, Schatten {}, {}", s.xres, s.yres, yes(s.fullscreen), yes(s.shadows), details.collect::<Vec<_>>().join(", "))));
        }
        let window: String = self.shared.lock().unwrap().log.iter().map(|e| format!("{} {}\n", e.time, e.text)).collect();
        let game = adapter::last_game_log(Path::new(&self.game_dir)).map(|f| report::tail(&f)).unwrap_or_default();
        let crash = report::tail(&adapter::beside_exe(CRASH_LOG));
        let mut secrets = vec![self.token.clone(), self.pin.clone(), std::env::var("USERNAME").unwrap_or_default()];
        secrets.extend(self.codes.iter().cloned().chain(self.login_name.clone()));
        // A code the hub got on its own stands in its log, see `poll_request`.
        secrets.extend(window.split("neuer Code: ").skip(1).filter_map(|t| t.split(['.', '\n']).next()).map(String::from));
        secrets.extend(self.game_cfg.as_ref().ok().and_then(|cfg| cfg.get("e4_playername")).map(String::from));
        let logs = vec![
            ("Log des Companions", window.into_bytes()),
            ("error.log", report::tail(&adapter::beside_exe("error.log"))),
            ("Log des letzten Spiels", game),
            ("Log vom letzten Absturz", crash),
        ];
        let (report, shared) = (report::Report { facts, logs, secrets }, self.shared.clone());
        std::thread::spawn(move || match report.save() {
            Ok(file) => _ = shell_run("explorer.exe", &format!("/select,\"{}\"", file.display()), ""),
            Err(e) => adapter::fail(&shared, e),
        });
    }

    /// EM4 writes no crash report of its own, only the end of logfile.txt knows.
    fn keep_crash_log(&self) {
        let Some(log) = adapter::last_game_log(Path::new(&self.game_dir)).and_then(|p| std::fs::read(p).ok()) else { return };
        if !gamecfg::crashed(&log) {
            return;
        }
        match std::fs::write(adapter::beside_exe(CRASH_LOG), &log) {
            Ok(()) => self.note(Level::Warn, "Das Spiel ist abgestürzt. Das Log liegt auf der Seite Spiel unter Letzter Absturz."),
            Err(e) => self.fail(format!("Absturz-Log nicht gesichert: {e}")),
        }
        let (memory, session) = (self.memory.clone(), self.session.clone());
        std::thread::spawn(move || {
            let report = memory::crash_report(&memory);
            let log = [log.as_slice(), report.as_bytes()].concat();
            if !report.is_empty()
                && let Err(e) = std::fs::write(adapter::beside_exe(CRASH_LOG), &log)
            {
                adapter::log_error(&format!("Absturzgrund nicht gesichert: {e}"));
            }
            if let Some(session) = session {
                adapter::send_crash_log(&session, &log);
            }
        });
    }

    /// The patch only gets told: applying it would mean shipping a modified game exe.
    fn game_checks(&mut self, ui: &mut Ui) {
        self.check_marks(ui);
        // Without a mod to complete a broken install from, removing it is what's left.
        let remove = self.layout || (self.layout_source().is_none() && layout::left_over(Path::new(&self.game_dir)));
        let lock = if self.game_running {
            Some("Erst das Spiel beenden.")
        } else if !self.layout && !remove && self.layout_source().is_none() {
            Some("Keine installierte Version von Elbstadt bringt die GUI mit.")
        } else {
            None
        };
        if self.layout_old {
            let button = egui::Button::new(with_icon(icon::DOWNLOAD, "Elbstadt-GUI aktualisieren"));
            if ui.add_enabled(lock.is_none(), button).on_disabled_hover_text(lock.unwrap_or_default()).clicked() {
                self.set_layout(true);
            }
        }
        let label = if remove { with_icon(icon::TRASH, "Elbstadt-GUI deinstallieren") } else { with_icon(icon::DOWNLOAD, "Elbstadt-GUI installieren") };
        if ui.add_enabled(lock.is_none(), egui::Button::new(label)).on_disabled_hover_text(lock.unwrap_or_default()).clicked() {
            self.set_layout(!remove);
        }
        ui.add(egui::Label::new(RichText::new(layout::ABOUT).size(12.5).color(theme::dim())).wrap());
    }

    fn check_marks(&self, ui: &mut Ui) {
        use setup::Gui;
        let no_exe = (theme::OFF, "Keine Spiel-Exe", "Erst den Spielordner wählen.");
        let patch = match self.exe_info {
            None => no_exe,
            Some(info) if info.large_address => (theme::GOOD, "4-GB-Patch aktiv", "Das Spiel kann bis zu 4 GB Arbeitsspeicher nutzen."),
            Some(info) if info.steam_drm => {
                (theme::WARN, "4-GB-Patch fehlt", "Steam-Fassung ohne Patch. Das Spiel kann höchstens 2 GB Arbeitsspeicher nutzen.")
            }
            Some(_) => (theme::WARN, "4-GB-Patch fehlt", "Das Spiel kann höchstens 2 GB Arbeitsspeicher nutzen."),
        };
        let gui = match (self.gui, self.layout) {
            (None, _) => no_exe,
            (_, true) if self.layout_old => (theme::WARN, "GUI veraltet", "Die gewählte Mod bringt eine andere Elbstadt-GUI mit. Ohne Aktualisierung sitzt zum Beispiel der Melder falsch."),
            (_, true) => (theme::GOOD, "GUI installiert", "Das ist die Elbstadt-GUI."),
            (Some(Gui::Missing), false) => (theme::BAD, "Keine GUI installiert", "Das Spiel zeigt seine eigene Oberfläche."),
            (Some(_), false) => (theme::WARN, "Veraltete GUI installiert", "Die GUI von Auenburg, oder die von Elbstadt ist unvollständig."),
        };
        let items = [(icon::MEMORY, patch, Some(EM4P)), (icon::MONITOR, gui, None)];
        ui.columns(2, |cols| {
            for (ui, (glyph, (color, title, detail), fix)) in cols.iter_mut().zip(items) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(glyph).size(20.0).color(color));
                    let fix = fix.filter(|_| color == theme::WARN);
                    let label = ui.add(egui::Label::new(RichText::new(title).size(14.5).color(theme::STRONG)).sense(egui::Sense::click()).selectable(false));
                    let hover = if fix.is_some() { format!("{detail}\nKlick: Patch im Browser öffnen") } else { detail.to_string() };
                    let label = label.on_hover_text(hover);
                    if let Some(fix) = fix
                        && label.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                        && !shell_open(fix)
                    {
                        self.fail(format!("{fix} lässt sich nicht öffnen"));
                    }
                });
            }
        });
    }

    fn set_compat(&mut self, on: bool) {
        let Some(exe) = setup::game_exe(Path::new(&self.game_dir)) else { return };
        let result = game::set_compat(&exe, on);
        self.compat = Some(game::compat(&exe));
        self.compat_failed = result.is_err();
        match result {
            Ok(()) => self.note(Level::Good, if on { "XP-Modus ohne Adminabfrage eingetragen" } else { "XP-Modus zurückgenommen, die vorige Einstellung gilt wieder" }),
            Err(e) => self.fail(format!("XP-Modus: {e}")),
        }
    }

    fn check_layout(&mut self) {
        let game = Path::new(&self.game_dir);
        self.layout = layout::active(game);
        let ours = self.active().filter(|c| SUBMOD_IDS.contains(&c.mod_id.as_str()));
        self.layout_old = self.layout && ours.is_some_and(|c| layout::outdated(game, &self.mods_dir().join(&c.folder)));
    }

    pub fn set_layout(&mut self, on: bool) {
        let game = Path::new(&self.game_dir);
        let result = match self.layout_source() {
            _ if !on => layout::remove(game),
            Some(source) => layout::install(game, &source),
            None => Err("Keine installierte Version von Elbstadt bringt die GUI mit".into()),
        };
        self.check_layout();
        match result {
            Ok(()) => {
                self.want_layout(on);
                self.note(Level::Good, if on { "Elbstadt-GUI installiert" } else { "Elbstadt-GUI deinstalliert, die vorigen Dateien sind zurück" });
            }
            Err(e) => self.fail(format!("Elbstadt-GUI: {e}")),
        }
    }

    pub fn want_layout(&mut self, on: bool) {
        self.layout_wanted = on;
        write_setting(REG_LAYOUT, if on { "1" } else { "0" });
    }

    /// Whether the chosen mod brings a layout the game doesn't show yet.
    pub fn layout_missing(&self) -> bool {
        !self.layout && self.active().is_some_and(|c| layout::brought_by(&self.mods_dir().join(&c.folder)))
    }

    /// The installed Elbstadt to take the layout from: the chosen one first, a working copy counts too.
    fn layout_source(&self) -> Option<PathBuf> {
        let mods = self.mods_dir();
        let ours = self.active().into_iter().chain(&self.configs).filter(|c| SUBMOD_IDS.contains(&c.mod_id.as_str()));
        ours.map(|c| mods.join(&c.folder)).find(|dir| layout::brought_by(dir))
    }

    /// A folder or config box: name large, full path below. Yellow while nothing is
    /// chosen, red when the choice is unusable.
    fn pick_box(ui: &mut Ui, title: &str, icons: (&str, &str), path: &str, state: &Pick, enabled: bool) -> bool {
        let name = Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
        let (accent, fill, big, small) = match state {
            Pick::Ok => (theme::dim(), theme::boxed(), (name, theme::STRONG), Some((path.to_string(), theme::dim()))),
            Pick::Missing => (theme::WARN, theme::WARN_BG, (format!("{title} nicht gewählt"), theme::WARN), None),
            Pick::Broken(e) => (theme::BAD, theme::BAD_BG, (name, theme::STRONG), Some((e.clone(), theme::BAD))),
        };
        let stroke = if matches!(state, Pick::Ok) { theme::border() } else { accent };
        let mut clicked = false;
        egui::Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(4)
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icons.0).size(20.0).color(accent));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut button = egui::Button::new(with_icon(icons.1, "Wählen"));
                        if !matches!(state, Pick::Ok) {
                            button = button.fill(theme::WARN_FILL);
                        }
                        clicked = ui.add_enabled(enabled, button).on_disabled_hover_text("Erst trennen").clicked();
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(egui::Label::new(RichText::new(big.0).size(14.5).color(big.1)).truncate())
                                .on_hover_text(path);
                            if let Some((text, color)) = small {
                                ui.add(egui::Label::new(RichText::new(text).size(11.5).color(color)).truncate());
                            }
                        });
                    });
                });
            });
        clicked
    }

    fn paths(&mut self, ui: &mut Ui) {
        let connected = self.session.is_some();
        let folder = (icon::FOLDER, icon::FOLDER);
        if Self::pick_box(ui, "Spielordner", folder, &self.game_dir, &self.game_dir_state, !connected)
            && let Some(dir) = rfd::FileDialog::new().set_directory(&self.game_dir).pick_folder()
        {
            self.game_dir = dir.display().to_string();
            write_setting(REG_GAME_DIR, &self.game_dir);
            self.check_game_dir();
            self.load_configs();
        }
        let shown = adapter::beside_exe(&self.config_path).display().to_string();
        if Self::pick_box(ui, "Config", (icon::FILE, icon::FILE), &shown, &self.config_state, !connected)
            && let Some(file) = self.pick_config()
        {
            self.set_config(&file);
        }
        let note = if connected {
            "Zum Ändern erst trennen."
        } else if !self.ready() {
            "Für einen Code fehlt noch Spielordner oder Config."
        } else {
            return;
        };
        ui.label(RichText::new(note).color(theme::dim()));
    }

}

/// "2026-12-04T10:00:00Z" as "04.12.2026".
fn german_date(iso: &str) -> Option<String> {
    let p: Vec<&str> = iso.get(..10)?.split('-').collect();
    (p.len() == 3).then(|| format!("{}.{}.{}", p[2], p[1], p[0]))
}

/// "2026-12-04T10:00:00Z" as "Dezember 2026".
fn german_month(iso: &str) -> Option<String> {
    const NAMES: [&str; 12] =
        ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    let month: usize = iso.get(5..7)?.parse().ok()?;
    Some(format!("{} {}", NAMES.get(month.checked_sub(1)?)?, iso.get(..4)?))
}

/// Left and right column of `rect` with a gap between, `share` of the width on the left.
fn columns(rect: egui::Rect, share: f32) -> (egui::Rect, egui::Rect) {
    const GAP: f32 = 14.0;
    let split = rect.left() + (rect.width() - GAP) * share;
    (rect.with_max_x(split), rect.with_min_x(split + GAP))
}

/// Some(true) to store the XP mode without the prompt, Some(false) to take it back.
fn compat_card(ui: &mut Ui, state: game::Compat, writable: bool, failed: bool) -> Option<bool> {
    use game::Compat;
    let warn = (icon::WARN, theme::WARN);
    let ((glyph, color), title, detail, action) = match state {
        _ if failed => (
            (icon::BAD, theme::BAD),
            "Das hat nicht geklappt",
            "Windows hat die Änderung nicht übernommen. Deine bisherige Einstellung gilt weiter.",
            Some((state != Compat::WithoutAdmin, "Noch einmal versuchen")),
        ),
        Compat::AsksAllUsers => (
            warn,
            "Windows fragt bei jedem Start nach",
            "Die Kompatibilität ist für alle Benutzer eingestellt, das kann der Companion nicht ändern. Nimm die Haken in den Eigenschaften der Spiel-Exe \
             unter „Kompatibilität“, „Einstellungen für alle Benutzer ändern“ heraus.",
            None,
        ),
        Compat::WithoutAdmin => (
            (icon::GOOD, theme::GOOD),
            "XP-Modus an, ohne Abfrage",
            "Gilt ab dem nächsten Start von EM4. Im Windows-Reiter „Kompatibilität“ bitte nichts ändern, sonst ist der Eintrag weg.",
            Some((false, "Zurücknehmen")),
        ),
        _ if !writable => (
            warn,
            "Hier geht es nicht ohne Adminrechte",
            "Im Spielordner darfst du nicht schreiben. Ohne Adminrechte würde Windows Spielstände und Log an einen anderen Ort legen. \
             In einem anderen Ordner, zum Beispiel einer zweiten Steam-Bibliothek, geht es.",
            None,
        ),
        Compat::Asks => (
            warn,
            "Windows fragt bei jedem Start nach",
            "Das liegt an der Kompatibilität, meist am XP-Modus. Der Companion kann ihn so eintragen, dass die Abfrage wegfällt, auch beim Start über Steam oder die Verknüpfung.",
            Some((true, "Abfrage abschalten")),
        ),
        Compat::NoXp => (
            warn,
            "XP-Modus ist nicht eingestellt",
            "Viele stellen ihn für EM4 ein. Der Companion trägt ihn so ein, dass Windows nicht nach Adminrechten fragt.",
            Some((true, "XP-Modus eintragen")),
        ),
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(glyph).size(20.0).color(color));
        ui.label(RichText::new(title).size(14.5).color(theme::STRONG));
    });
    ui.add(egui::Label::new(RichText::new(detail).size(12.5).color(theme::dim())).wrap());
    let (on, label) = action?;
    let button = if on { egui::Button::new(RichText::new(label).color(theme::ON_PRIMARY)).fill(theme::PRIMARY) } else { egui::Button::new(label) };
    ui.add(button).clicked().then_some(on)
}

/// A panel over the background, with a small heading.
fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    panel(ui, |ui| {
        ui.label(RichText::new(title).size(14.5).family(theme::semibold()).color(theme::STRONG));
        add(ui)
    })
}

fn panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shown = egui::Frame::new()
        .fill(theme::card().gamma_multiply(0.95))
        .stroke(Stroke::new(1.0, theme::border()))
        .corner_radius(8)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            add(ui)
        });
    season::mark(ui, shown.response.rect, season::Part::Card);
    shown.inner
}

fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// A mod's square mark, or its first letter where it has none.
fn tile(ui: &Ui, rect: egui::Rect, picture: Option<&egui::TextureHandle>, name: &str) {
    let radius = rect.width() * 0.19;
    if let Some(picture) = picture {
        return egui::Image::from_texture((picture.id(), rect.size())).corner_radius(radius).paint_at(ui, rect);
    }
    ui.painter().rect_filled(rect, radius, theme::hover());
    let letter = name.chars().next().unwrap_or('?').to_uppercase().to_string();
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, letter, egui::FontId::new(rect.width() * 0.5, theme::bold()), theme::STRONG);
}

/// Fills `rect` with the picture, cut rather than stretched. `focus` says which part stays,
/// 0 to 1 from the left and from the top.
fn cover(ui: &Ui, rect: egui::Rect, picture: &egui::TextureHandle, focus: (f32, f32), radius: f32) {
    let (have, want) = (picture.aspect_ratio(), rect.aspect_ratio());
    let part = |share: f32, focus: f32| (1.0 - share) * focus..=(1.0 - share) * focus + share;
    let uv = if want > have {
        egui::Rect::from_x_y_ranges(0.0..=1.0, part(have / want, focus.1))
    } else {
        egui::Rect::from_x_y_ranges(part(want / have, focus.0), 0.0..=1.0)
    };
    egui::Image::from_texture((picture.id(), rect.size())).uv(uv).corner_radius(radius).paint_at(ui, rect);
}

/// A small coloured mark with its left edge at `at`, or its right edge with RIGHT_CENTER.
fn pill(painter: &egui::Painter, at: egui::Pos2, anchor: egui::Align2, text: &str, color: Color32) -> egui::Rect {
    let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::new(11.0, theme::semibold()), color);
    let rect = anchor.anchor_size(at, galley.size() + vec2(14.0, 4.0));
    painter.rect_filled(rect, rect.height() / 2.0, color.gamma_multiply(0.17));
    painter.galley(rect.min + vec2(7.0, 2.0), galley, color);
    rect
}

/// A gradient through `stops` (share of the way, colour), left to right or top to bottom.
fn shade(ui: &Ui, rect: egui::Rect, across: bool, stops: &[(f32, Color32)]) {
    let mut mesh = egui::Mesh::default();
    for (share, color) in stops {
        let (a, b) = if across {
            let x = rect.left() + rect.width() * share;
            (egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom()))
        } else {
            let y = rect.top() + rect.height() * share;
            (egui::pos2(rect.left(), y), egui::pos2(rect.right(), y))
        };
        mesh.colored_vertex(a, *color);
        mesh.colored_vertex(b, *color);
    }
    for band in 0..stops.len() as u32 - 1 {
        let i = band * 2;
        mesh.add_triangle(i, i + 1, i + 3);
        mesh.add_triangle(i, i + 3, i + 2);
    }
    ui.painter().add(mesh);
}

fn screen_size() -> (u32, u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    // SAFETY: no arguments to get wrong, returns 0 on failure.
    unsafe { (GetSystemMetrics(SM_CXSCREEN) as u32, GetSystemMetrics(SM_CYSCREEN) as u32) }
}

/// Full screen, window, or a window the hub takes the frame off. The game itself only knows the
/// first two.
fn display_combo(ui: &mut Ui, s: &mut Settings, frameless: &mut bool) {
    const MODES: [(&str, bool, bool); 3] = [("Vollbild", true, false), ("Fenster", false, false), ("Randloses Fenster", false, true)];
    let shown = MODES[if s.fullscreen { 0 } else if *frameless { 2 } else { 1 }].0;
    egui::ComboBox::from_id_salt("display").width(200.0).selected_text(shown).show_ui(ui, |ui| {
        for (label, fullscreen, no_frame) in MODES {
            if ui.selectable_label(shown == label, label).clicked() {
                (s.fullscreen, *frameless) = (fullscreen, no_frame);
                if no_frame && screen_size().0 > 0 {
                    (s.xres, s.yres) = screen_size();
                }
            }
        }
    }).response.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Randlos füllt das Spiel den Bildschirm und du wechselst ohne Umschalten zu anderen Fenstern. Der Companion muss dafür offen sein, minimiert reicht.");
}

/// Lists every common size, plus the screen's own and whatever the config holds now.
fn resolution_combo(ui: &mut Ui, s: &mut Settings) {
    let screen = screen_size();
    let mut sizes = vec![(1280, 720), (1366, 768), (1600, 900), (1920, 1080), (2560, 1440), (3840, 2160)];
    for size in [screen, (s.xres, s.yres)] {
        if size.0 > 0 && !sizes.contains(&size) {
            sizes.push(size);
        }
    }
    sizes.sort();
    egui::ComboBox::from_id_salt("resolution").width(200.0).selected_text(format!("{} × {}", s.xres, s.yres)).show_ui(ui, |ui| {
        for (w, h) in sizes {
            let label = if (w, h) == screen { format!("{w} × {h}  (Bildschirm)") } else { format!("{w} × {h}") };
            if ui.selectable_label((s.xres, s.yres) == (w, h), label).clicked() {
                (s.xres, s.yres) = (w, h);
            }
        }
    }).response.on_hover_cursor(egui::CursorIcon::PointingHand);
}

/// Opens a URL in the browser or a folder in Explorer. explorer.exe itself drops URLs
/// with a query string and opens Documents instead.
fn shell_open(url: &str) -> bool {
    shell_run(url, "", "").is_ok()
}

/// Windows asks for administrator rights if the program needs them. An empty `dir` keeps the hub's own.
fn shell_run(file: &str, args: &str, dir: &str) -> std::io::Result<()> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, file, args, folder) = (wide("open"), wide(file), wide(args), wide(dir));
    let folder = if dir.is_empty() { std::ptr::null() } else { folder.as_ptr() };
    // SAFETY: all strings are NUL-terminated and outlive the call.
    let result = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), args.as_ptr(), folder, SW_SHOWNORMAL)
    };
    if result as usize > 32 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

impl eframe::App for AdapterApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Worker threads only update shared state; repaint now and then to show it.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        if self.game_checked.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            let was_running = self.game_running;
            self.game_running = adapter::game_running();
            // Steam may also refuse, then the button has to come back.
            if self.game_running || self.steam_starting.is_some_and(|since| since.elapsed() > STEAM_PATIENCE) {
                self.steam_starting = None;
            }
            let windowed = self.game_cfg.as_ref().is_ok_and(|cfg| !cfg.settings().fullscreen);
            game::FRAMELESS.store(self.frameless && windowed, Ordering::Relaxed);
            self.game_checked = Some(Instant::now());
            if let Some(link) = invite::take() {
                self.open_invite(&link);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if was_running && !self.game_running {
                self.load_game();
                self.keep_crash_log();
            }
            // Catches AUBMP's installer run while the hub is open.
            if self.gui.is_some() {
                self.gui = Some(setup::gui_state(Path::new(&self.game_dir)));
            }
            self.check_layout();
            self.multiplayer.set_mod(self.played());
            self.tell_discord();
            // Or the player's own change in Windows.
            self.compat = setup::game_exe(Path::new(&self.game_dir)).map(|exe| game::compat(&exe));
        }
        if self.checked.0.elapsed() >= RECHECK {
            self.check_updates();
        }
        self.apply_update(false);
        if self.restarting.load(Ordering::SeqCst) {
            ui.disable();
        }
        self.poll_submods();
        self.poll_request();
        self.poll_wrong_mod();
        if self.request.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if let Some(result) = self.publish.poll(self.login.as_deref(), self.game_running) {
            match &result {
                Ok(text) => {
                    self.note(Level::Good, text);
                    self.load_catalog();
                }
                Err(e) => self.fail(format!("Veröffentlichen: {e}")),
            }
        }
        // Signed out, or the rights are gone.
        if self.tab == Tab::Publish && !(self.publish.operator() || self.publish.forced) {
            self.tab = Tab::Access;
        }
        let publishing = self.tab == Tab::Publish && self.publish.operator();
        if publishing && !self.publish_shown {
            self.publish.open(&self.game_dir);
        }
        self.publish_shown = publishing;
        // The page's submod may be gone from the catalog, or have come with it.
        let page = match &self.tab {
            Tab::Submod(id) => self.submods.iter().find(|s| s.id == *id).or(self.submods.first()).cloned(),
            _ => None,
        };
        if let Some(submod) = &page {
            self.tab = Tab::Submod(submod.id.clone());
        }
        let palette = page.as_ref().map_or_else(|| self.active_palette(), |s| self.palette_of(&s.id));
        theme::use_palette(ui.ctx(), palette);
        let rows = self.status_rows();
        let season = self.seasonal.then(|| season::of(self.day.unwrap_or_else(|| chrono::Local::now().date_naive()))).flatten();
        ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
        ui.spacing_mut().button_padding = vec2(11.0, 6.0);
        // As tall as a button, so a row's labels sit on its middle from the start.
        ui.spacing_mut().interact_size.y = 30.0;
        let bar = |m: Margin| egui::Frame::new().fill(theme::chrome()).inner_margin(m);
        egui::Panel::left("rail")
            .frame(bar(Margin { left: 12, right: 12, top: 12, bottom: 12 }))
            .exact_size(if self.narrow { 68.0 } else { 228.0 })
            .resizable(false)
            .show_separator_line(false)
            .show(ui, |ui| self.rail(ui, frame));
        let title = Margin { left: 16, ..Margin::ZERO };
        if page.is_none() {
            egui::Panel::top("title").frame(bar(title)).exact_size(TITLE_HEIGHT).show_separator_line(false).show(ui, |ui| self.header(ui, &rows, false, frame));
        }
        egui::Panel::bottom("bar")
            .frame(bar(Margin { left: 16, right: 16, top: 12, bottom: 12 }))
            .show_separator_line(false)
            .show(ui, |ui| self.bottom_bar(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::bg())).show(ui, |ui| {
            if let Some(submod) = &page {
                let area = ui.max_rect();
                self.submod_page(ui, submod);
                let strip = area.with_max_y(area.top() + TITLE_HEIGHT);
                shade(ui, area.with_max_y(strip.bottom()), false, &[(0.0, theme::chrome().gamma_multiply(0.75)), (1.0, theme::chrome().gamma_multiply(0.0))]);
                ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| self.header(ui, &rows, true, frame));
                return;
            }
            // Elbstadt's skyline stands behind the pages only while Elbstadt is chosen.
            let elbstadt = self.config.as_ref().is_some_and(|c| SUBMOD_IDS.contains(&plain(&c.mod_id).as_str()));
            if elbstadt && let Some(picture) = self.images.get("builtin:background").ready() {
                let rect = ui.max_rect();
                cover(ui, rect, &picture, (0.5, 0.0), 0.0);
                shade(ui, rect, false, &[(0.0, theme::bg().gamma_multiply(0.9)), (0.55, theme::bg().gamma_multiply(0.6)), (1.0, theme::chrome())]);
            }
            if let Some(season) = season {
                season::back(ui, season, self.game_running);
            }
            let page = ui.max_rect().shrink(18.0);
            let share = match self.tab {
                Tab::News => 290.0 / page.width(),
                Tab::Dispatch => 0.46,
                _ => 0.5,
            };
            let (left, right) = columns(page, share);
            let in_rect = |rect| egui::UiBuilder::new().max_rect(rect);
            match self.tab.clone() {
                Tab::Dispatch => {
                    ui.scope_builder(in_rect(left), |ui| {
                        egui::ScrollArea::vertical().id_salt("dispatch_left").show(ui, |ui| {
                            panel(ui, |ui| {
                                self.setup_hint(ui);
                                self.connection(ui);
                            });
                            panel(ui, |ui| self.status(ui, &rows));
                        });
                    });
                    ui.scope_builder(in_rect(right), |ui| {
                        panel(ui, |ui| self.windows(ui));
                        panel(ui, |ui| self.log(ui));
                    });
                }
                Tab::Multiplayer => {
                    self.multiplayer.show(ui, left, right);
                    if std::mem::take(&mut self.multiplayer.update_mod)
                        && let Some(folder) = self.active().map(|c| c.folder.clone())
                        && let Some(submod) = self.submods.iter().find(|s| s.channels.iter().any(|c| c.folder.eq_ignore_ascii_case(&folder)))
                    {
                        self.tab = Tab::Submod(submod.id.clone());
                    }
                }
                Tab::Submod(_) => {
                    ui.scope_builder(in_rect(left), |ui| self.no_submods(ui));
                }
                Tab::Access => {
                    ui.scope_builder(in_rect(left), |ui| card(ui, "Zugangscodes", |ui| self.access(ui)));
                    ui.scope_builder(in_rect(right), |ui| card(ui, "Discord", |ui| self.discord_login(ui)));
                }
                Tab::Publish => self.publish.show(ui, &mut self.images, page),
                Tab::Game => {
                    ui.scope_builder(in_rect(left), |ui| {
                        egui::ScrollArea::vertical().id_salt("game_left").show(ui, |ui| {
                            card(ui, "Ordner und Config", |ui| self.paths(ui));
                            card(ui, "Speicher-Patch und GUI", |ui| self.game_checks(ui));
                            if let Some(state) = self.compat {
                                let clicked = card(ui, "Start ohne Adminabfrage", |ui| compat_card(ui, state, self.game_writable, self.compat_failed));
                                if let Some(on) = clicked {
                                    self.set_compat(on);
                                }
                            }
                            card(ui, "Spieldateien", |ui| self.steam_check(ui));
                        });
                    });
                    ui.scope_builder(in_rect(right), |ui| {
                        egui::ScrollArea::vertical().id_salt("game_right").show(ui, |ui| {
                            card(ui, "Grafik und Ton (em4.cfg)", |ui| self.game_settings(ui));
                            card(ui, "Logs", |ui| self.logs(ui));
                            card(ui, "Companion", |ui| {
                                let hint = "Neben dem laufenden Spiel und auf langsamen Rechnern steht die Bewegung still.";
                                if ui.checkbox(&mut self.seasonal, "Schnee, Feuerwerk und Ähnliches zur Jahreszeit").on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).changed() {
                                    write_setting(REG_SEASON, if self.seasonal { "1" } else { "0" });
                                }
                                self.discord_status(ui);
                            });
                        });
                    });
                }
                Tab::News => self.news_page(ui, left, right),
            }
        });
        let ctx = ui.ctx().clone();
        season::front(&ctx, season, self.game_running);
        self.ask_dialog(&ctx);
        window::edges(&ctx, frame);
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

impl Drop for AdapterApp {
    fn drop(&mut self) {
        if let Some(s) = &self.session {
            s.stop.store(true, Ordering::Relaxed);
            // Leaves the file ending in the "+" marker so the game doesn't wait on a half batch.
            let _ = s.write_sync(&[], false);
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [mode, url, place @ ..] = args.as_slice()
        && mode == "--window"
    {
        return web::run(url, place.first().and_then(|p| desk::Place::read(p)));
    }
    if update::take_new_name() {
        return Ok(());
    }
    let link = invite::from_args(&args);
    if link.is_some_and(invite::hand_over) {
        return Ok(());
    }
    update::forget_shown_name();
    invite::register();
    settings::move_in();
    let publish = args.iter().any(|a| a == "--publish");
    let day = args.iter().skip_while(|a| *a != "--date").nth(1).and_then(|d| d.parse().ok());
    eframe::run_native(
        "AUBLst Adapter",
        window::options("Hub", "EM4 Companion", [1140.0, 730.0], [960.0, 560.0]),
        Box::new(|cc| {
            window::style(&cc.egui_ctx);
            let mut app = AdapterApp::new(&cc.egui_ctx, publish);
            app.day = day;
            if let Some(link) = link {
                app.open_invite(link);
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_hand_shows_over_buttons_only() {
        let over = |add: &dyn Fn(&mut egui::Ui) -> egui::Response| {
            let ctx = egui::Context::default();
            crate::window::style(&ctx);
            let (mut events, mut cursor) = (vec![], egui::CursorIcon::Default);
            for _ in 0..3 {
                let input = egui::RawInput { events: std::mem::take(&mut events), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| events = vec![egui::Event::PointerMoved(add(ui).rect.center())]);
                out.textures_delta.clear();
                cursor = out.platform_output.cursor_icon;
            }
            cursor
        };
        assert_eq!(over(&|ui| ui.button("Spielen").on_hover_text("Startet das Spiel")), egui::CursorIcon::PointingHand);
        assert_ne!(over(&|ui| ui.add_enabled(false, egui::Button::new("Spielen"))), egui::CursorIcon::PointingHand);
        assert_ne!(over(&|ui| ui.label("Text")), egui::CursorIcon::PointingHand);
    }

    use super::*;

    #[test]
    fn aubmp_keeps_its_own_config_and_sync_file_beside_the_submod() {
        let game = std::env::temp_dir().join(format!("aublst-both-mods-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&game);
        let mods = game.join("Mods");
        let put = |folder: &str, id: &str| {
            let file = mods.join(folder).join(r"4_LST\AUBMP.cfg");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let config = format!(r#"{{"server_path":"https://x/api.php","mod_id":"{id}","sync_path":"mods/{id}/LST.sync"}}"#);
            std::fs::write(&file, config).unwrap();
            file
        };
        let (aubmp, submod, wip) = (put("AUBMP", "AUBMP"), put("ELBMP", "ELBMP"), put("ELBMP WIP", "ELBMP"));
        let other = put("Other", "Other");

        assert_eq!(emlst_config(&submod, &mods), Some(aubmp.clone()));
        assert_eq!(emlst_config(&wip, &mods), Some(aubmp.clone()));
        assert_eq!(emlst_config(&aubmp, &mods), None);
        assert_eq!(emlst_config(&other, &mods), None, "the player's own choice");

        let sync = |id: &str| game.join(format!("mods/{id}/LST.sync"));
        let mut others = other_syncs(&game, &game.join(r"Mods\elbmp\LST.sync"));
        others.sort();
        assert_eq!(others, [sync("AUBMP"), sync("Other")]);
        std::fs::remove_dir_all(&game).unwrap();
    }
}
