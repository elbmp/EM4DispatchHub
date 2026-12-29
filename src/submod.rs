//! Everything fed by the mod server's catalog: a page per submod, access codes, news.

use std::collections::HashSet;
use std::rc::Rc;

use super::*;
use mods::{About, Channel, Release};

/// One mod of the catalog. A new one on the server gets its page without a new hub.
pub struct Submod {
    pub id: String,
    pub name: String,
    pub about: About,
    pub channels: Vec<Channel>,
}

/// The counted download of one update, None while a thread still counts.
pub type SizeSlot = Arc<Mutex<Option<Result<u64, String>>>>;

/// What an entry of the news page is about.
enum Topic {
    Submod(Rc<Submod>),
    Hub,
    Dispatch,
}

struct News {
    about: Topic,
    release: Release,
    mark: Option<Mark>,
}

impl News {
    fn source(&self) -> &str {
        match &self.about {
            Topic::Submod(submod) => &submod.name,
            Topic::Hub => "Hub",
            Topic::Dispatch => mods::DISPATCH,
        }
    }

    /// The dispatch centre has no version numbers, its entries carry a title instead.
    fn key(&self) -> String {
        match self.about {
            Topic::Dispatch => self.release.version.clone(),
            _ => format!("{} {}", self.source(), self.release.version),
        }
    }
}

/// What the channel has instead of the installed version; after a switch from Test to
/// Stabil that can be an older one.
fn offer(channel: &Channel, installed: &mods::Installed) -> String {
    let what = if update::newer(&channel.version, &installed.version) { "Update" } else { mods::channel_label(&channel.name) };
    format!("{what} {}", channel.version)
}

/// How a release stands to what is installed.
type Mark = (&'static str, Color32);

fn mark(release: &str, installed: Option<&str>) -> Option<Mark> {
    match installed? {
        // By number, not by place in the history: builds from other channels sit in between.
        i if update::newer(release, i) => Some(("Neu", theme::WARN_TEXT)),
        i if i == release => Some(("Installiert", theme::GOOD_TEXT)),
        _ => None,
    }
}

fn submods(catalog: &mods::Catalog) -> Vec<Rc<Submod>> {
    let mut list: Vec<Submod> = Vec::new();
    for channel in &catalog.channels {
        // A mod's old ids may keep channels, the new one replaces them.
        if mods::renamed_away(&channel.folder, &catalog.channels) {
            continue;
        }
        if let Some(known) = list.iter_mut().find(|s| s.id == channel.mod_id) {
            known.channels.push(channel.clone());
            continue;
        }
        let told = catalog.about.get(&channel.mod_id).cloned().unwrap_or_default();
        // A server without a name for the mod repeats its id.
        let own_name = Some(channel.mod_name.clone()).filter(|n| !n.is_empty() && *n != channel.mod_id);
        let name = Some(told.title.clone()).filter(|t| !t.is_empty()).or(own_name);
        let about = told.or(about::built_in(&channel.mod_id));
        let name = name.or_else(|| Some(about.title.clone()).filter(|t| !t.is_empty())).unwrap_or_else(|| channel.folder.clone());
        list.push(Submod { id: channel.mod_id.clone(), name, about, channels: vec![channel.clone()] });
    }
    list.into_iter().map(Rc::new).collect()
}

/// The picked channels as stored, "<mod id>\t<channel>" per line. A line without an id is
/// from a hub that knew one mod only and counts for any mod without a line of its own.
fn parse_picks(text: &str) -> Vec<(String, String)> {
    let line = |l: &str| l.split_once('\t').map_or((String::new(), l.to_string()), |(id, name)| (id.into(), name.into()));
    text.lines().filter(|l| !l.is_empty()).map(line).collect()
}

impl Submod {
    /// The chosen channel, else the one with the newest version.
    fn channel(&self, picks: &[(String, String)]) -> Option<&Channel> {
        let own = picks.iter().find(|(id, _)| *id == self.id).or_else(|| picks.iter().find(|(id, _)| id.is_empty()));
        let picked = own.and_then(|(_, name)| self.channels.iter().find(|c| c.name == *name));
        picked.or_else(|| self.channels.iter().max_by(|a, b| a.published_at.cmp(&b.published_at)))
    }
}

impl AdapterApp {
    pub fn read_picks() -> Vec<(String, String)> {
        parse_picks(&read_setting(REG_MOD_CHANNEL, ""))
    }

    fn pick_channel(&mut self, mod_id: &str, name: &str) {
        self.picks.retain(|(id, _)| id != mod_id);
        self.picks.push((mod_id.into(), name.into()));
        let lines: Vec<String> = self.picks.iter().map(|(id, name)| if id.is_empty() { name.clone() } else { format!("{id}\t{name}") }).collect();
        write_setting(REG_MOD_CHANNEL, &lines.join("\n"));
    }

    pub fn load_catalog(&self) {
        let (slot, codes, busy, login) = (self.catalog.clone(), self.codes.clone(), self.catalog_busy.clone(), self.login.clone());
        busy.store(true, Ordering::SeqCst);
        std::thread::spawn(move || {
            *slot.lock().unwrap() = Some(mods::fetch_catalog(&mods::server(), &codes, login.as_deref()));
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// The last list stays on screen when the server doesn't answer.
    fn take_catalog(&mut self) {
        let Some(answer) = self.catalog.lock().unwrap().take() else { return };
        let catalog = match answer {
            Ok(catalog) => catalog,
            Err(e) => {
                self.catalog_state = Some(Err(e));
                return;
            }
        };
        self.catalog_state = Some(Ok(()));
        self.submods = submods(&catalog);
        self.sizes.retain(|_, size| !matches!(*size.lock().unwrap(), Some(Err(_))));
        self.installed_checked = None;
        if !catalog.unknown_codes.is_empty() {
            self.codes.retain(|c| !catalog.unknown_codes.contains(c));
            write_setting(REG_MOD_CODES, &self.codes.join("\n"));
            self.code_note = Some((false, format!("Den Code {} gibt es nicht.", catalog.unknown_codes.join(", "))));
        }
        if let Some(before) = self.before_code.take() {
            let opened: Vec<(String, String, String)> = self
                .submods
                .iter()
                .flat_map(|s| s.channels.iter().map(|c| (s.id.clone(), c.name.clone(), s.name.clone())))
                .filter(|(id, channel, _)| !before.contains(&(id.clone(), channel.clone())))
                .collect();
            // Whoever enters a code wants the channel it opens.
            for (id, channel, _) in &opened {
                self.pick_channel(id, channel);
            }
            if !opened.is_empty() {
                let names: Vec<String> = opened.iter().map(|(_, channel, name)| format!("{name}, {}", mods::channel_label(channel))).collect();
                self.code_note = Some((true, format!("Freigeschaltet: {}", names.join("; "))));
            } else if self.code_note.is_none() {
                self.code_note = Some((true, "Dieser Code war schon freigeschaltet.".into()));
            }
        }
        match mods::current_verdict(catalog.login, catalog.sent_with.as_deref(), self.login.as_deref()) {
            mods::LoginCheck::Valid(name) => self.login_name = Some(name),
            mods::LoginCheck::Rejected => {
                cred::forget(discord::CRED_TARGET);
                self.login = None;
                self.login_name = None;
                self.login_note = Some("Die Discord-Anmeldung ist abgelaufen. Bitte neu anmelden.".into());
            }
            mods::LoginCheck::NotSent => {}
        }
    }

    /// Picks up what worker threads finished: the catalog, a login, the end of an install.
    pub fn poll_submods(&mut self) {
        self.take_catalog();
        let done = self.login_job.as_ref().and_then(|(_, slot)| slot.lock().unwrap().take());
        if let Some(result) = done {
            self.login_job = None;
            match result {
                Ok(l) => match cred::store(discord::CRED_TARGET, &l.token) {
                    Ok(()) => {
                        self.login = Some(l.token);
                        self.login_name = Some(l.name);
                        self.login_note = None;
                        self.load_catalog();
                    }
                    Err(e) => self.login_note = Some(e),
                },
                Err(e) => self.login_note = Some(e),
            }
        }
        let finished = self.job.as_ref().and_then(|(id, j)| Some((id.clone(), j.lock().unwrap().result.clone()?)));
        if let Some((id, result)) = finished {
            self.job = None;
            // Also after a failed one, part of the files is there by then.
            self.sizes.clear();
            match &result {
                Ok(text) => self.note(Level::Good, text),
                Err(e) => self.note(Level::Bad, &format!("Installation: {e}")),
            }
            // The update may have renamed the folder the shortcut starts.
            if result.is_ok()
                && let Some(submod) = self.submods.iter().find(|s| s.id == id && shortcut::exists(&s.name)).cloned()
                && let Err(e) = self.put_shortcut(&submod)
            {
                self.note(Level::Warn, &format!("Verknüpfung auf dem Desktop: {e}"));
            }
            self.job_result = Some((id, result));
            self.installed_checked = None;
            if let Some(moved) = mods::moved_path(&self.last_config) {
                self.last_config = moved;
                write_setting(REG_LAST_CONFIG, &self.last_config.display().to_string());
            }
            if let Some(moved) = mods::moved_path(Path::new(&self.config_path)) {
                self.config_path = moved.display().to_string();
                write_setting(REG_CONFIG, &self.config_path);
                self.reload_config();
            }
            // A hub kept in the moved folder still points at the old one for updates and
            // its files beside the exe, so it starts again from where it now lies.
            if let Some(exe) = std::env::current_exe().ok().and_then(|e| mods::moved_path(&e))
                && std::process::Command::new(&exe).spawn().is_ok()
            {
                std::process::exit(0);
            }
            // A fresh install brings its dispatch config; take it if none is chosen yet.
            self.auto_setup();
            self.load_configs();
            self.images.retry_missing();
            if std::mem::take(&mut self.layout_due) && self.job_result.as_ref().is_some_and(|(_, r)| r.is_ok()) {
                if self.layout_source().is_some() {
                    self.set_layout(true);
                } else {
                    self.note(Level::Info, "Diese Version von Elbstadt bringt noch keine eigene GUI mit");
                }
            }
        }
        if self.installed_checked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            let mods_dir = self.mods_dir();
            let found = self.submods.iter().filter_map(|s| s.channel(&self.picks));
            self.installed = found.filter_map(|c| Some((c.folder.clone(), mods::installed_in(&mods_dir, &c.folder)?))).collect();
            self.installed_checked = Some(Instant::now());
        }
    }

    fn put_shortcut(&self, submod: &Submod) -> Result<(), String> {
        let exe = setup::game_exe(Path::new(&self.game_dir)).ok_or("Die Spiel-Exe fehlt")?;
        let channel = submod.channel(&self.picks).ok_or("Die Mod ist nicht mehr im Katalog")?;
        let dir = mods::current_folder(&self.mods_dir(), &channel.folder);
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        shortcut::create(&submod.name, &exe, &folder, SUBMOD_IDS.contains(&submod.id.as_str()))
    }

    fn installed(&self, submod: &Submod) -> Option<&mods::Installed> {
        self.installed.get(&submod.channel(&self.picks)?.folder)
    }

    /// The mark under a submod's name in the side bar: icon, text, colour, and the state in
    /// words for screen readers.
    pub fn submod_state(&self, submod: &Submod) -> (&'static str, String, Color32, String) {
        let Some(channel) = submod.channel(&self.picks) else { return (icon::INFO, "Unbekannt".into(), theme::dim(), "unbekannt".into()) };
        match self.installed(submod) {
            _ if self.job.as_ref().is_some_and(|(id, _)| *id == submod.id) => {
                (icon::DOWNLOAD, "Wird installiert".into(), theme::bright(), "wird installiert".into())
            }
            None => (icon::DOWNLOAD, "Nicht installiert".into(), theme::dim(), "nicht installiert".into()),
            Some(i) if i.version != channel.version => {
                (icon::DOWNLOAD, offer(channel, i), theme::WARN_TEXT, format!("{} installiert, {}", i.version, offer(channel, i)))
            }
            Some(i) => (icon::CHECK, i.version.clone(), theme::GOOD_TEXT, format!("{}, aktuell", i.version)),
        }
    }

    fn start_job(&mut self, submod: &Submod, channel: &Channel, trust: bool) {
        // The name the player knows, for the result.
        let channel = Channel { mod_name: submod.name.clone(), ..channel.clone() };
        let job = Arc::new(Mutex::new(mods::Job::default()));
        let (codes, game_dir, slot, login) = (self.codes.clone(), PathBuf::from(&self.game_dir), job.clone(), self.login.clone());
        let cache = adapter::beside_exe("hashcache.json");
        self.job = Some((channel.mod_id.clone(), job));
        self.job_result = None;
        std::thread::spawn(move || mods::run(mods::server(), codes, channel, game_dir, cache, trust, login, slot));
    }

    /// Why installing is not possible right now, if it isn't.
    fn submod_lock(&self, channel: &Channel) -> Option<String> {
        if self.session.is_some() {
            Some("Erst die Leitstelle trennen.".into())
        } else if self.game_running {
            Some("Erst das Spiel beenden.".into())
        } else if !matches!(self.game_dir_state, Pick::Ok) {
            Some("Erst den Spielordner auf der Seite Spiel wählen.".into())
        } else if !self.mods_dir().join(&channel.base_folder).is_dir() {
            Some(format!("Erst {} {} installieren, es fehlt im Ordner Mods.", channel.base_folder, channel.base_label))
        } else {
            None
        }
    }

    /// While the list is empty: what the server said, instead of a page.
    pub fn no_submods(&mut self, ui: &mut Ui) {
        card(ui, "Modifikationen", |ui| {
            let text = match &self.catalog_state {
                None => "Die Liste wird geladen.".to_string(),
                Some(Err(e)) => format!("Server nicht erreichbar: {e}"),
                Some(Ok(())) => "Auf dem Server liegt noch keine Mod.".into(),
            };
            ui.add(egui::Label::new(RichText::new(text).color(theme::dim())).wrap());
            let busy = self.catalog_busy.load(Ordering::SeqCst);
            if ui.add_enabled(!busy, egui::Button::new(with_icon(icon::REFRESH, "Erneut versuchen"))).clicked() {
                self.load_catalog();
            }
        });
    }

    pub fn submod_page(&mut self, ui: &mut Ui, submod: &Rc<Submod>) {
        let Some(channel) = submod.channel(&self.picks).cloned() else { return };
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        egui::ScrollArea::vertical().id_salt(("submod", &submod.id)).auto_shrink(false).show(ui, |ui| {
            self.banner(ui, submod, &channel);
            ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
            egui::Frame::new().inner_margin(Margin { left: 28, right: 22, top: 20, bottom: 26 }).show(ui, |ui| {
                let width = ui.available_width();
                if width < 700.0 {
                    self.pitch(ui, &submod.about);
                    ui.add_space(16.0);
                    self.releases(ui, submod, &channel);
                    return;
                }
                let left = (width - 30.0) * 0.55;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 30.0;
                    let column = |ui: &mut Ui, width: f32, add: &mut dyn FnMut(&mut Ui)| {
                        ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                            add(ui);
                        });
                    };
                    column(ui, left, &mut |ui| self.pitch(ui, &submod.about));
                    column(ui, width - 30.0 - left, &mut |ui| self.releases(ui, submod, &channel));
                });
            });
        });
    }

    /// Picture, logo and version with everything the player can do about it.
    fn banner(&mut self, ui: &mut Ui, submod: &Submod, channel: &Channel) {
        let running = self.job.as_ref().filter(|(id, _)| *id == submod.id).map(|(_, j)| j.lock().unwrap().clone());
        let lock = self.submod_lock(channel);
        let installed = self.installed(submod).cloned();
        let update = installed.as_ref().is_none_or(|i| i.version != channel.version);
        let result = self.job_result.clone().filter(|(id, _)| *id == submod.id).map(|(_, r)| r);
        // The lock only matters while there is something to install.
        let note = match (&running, &result, &lock) {
            (Some(_), ..) => None,
            (_, Some(Ok(text)), _) => Some((icon::GOOD, theme::GOOD_TEXT, text.clone())),
            (_, Some(Err(text)), _) => Some((icon::BAD, theme::BAD_TEXT, text.clone())),
            (.., Some(text)) if update => Some((icon::WARN, theme::WARN_TEXT, text.clone())),
            _ => None,
        };
        let extra = if note.is_some() || running.is_some() { 44.0 } else { 0.0 };
        let picture = Some(&submod.about.banner).filter(|b| !b.is_empty()).and_then(|b| self.images.get(b).ready());
        let height = if picture.is_some() { 296.0 } else { 236.0 } + extra;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
        let clear = theme::chrome().gamma_multiply(0.0);
        if let Some(picture) = &picture {
            cover(ui, rect, picture, (1.0, 0.3), 0.0);
            shade(ui, rect, true, &[(0.0, theme::chrome()), (0.34, theme::chrome().gamma_multiply(0.76)), (0.68, clear)]);
            shade(ui, rect, false, &[(0.0, theme::chrome().gamma_multiply(0.45)), (0.2, clear), (0.55, clear), (1.0, theme::bg())]);
        } else {
            shade(ui, rect, false, &[(0.0, theme::button()), (1.0, theme::bg())]);
        }

        let inner = egui::Rect::from_min_max(rect.min + vec2(28.0, 56.0), rect.max - vec2(22.0, 14.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(Layout::bottom_up(Align::Min)), |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
            if let Some(j) = &running {
                let numbers = match j.phase.as_str() {
                    _ if j.total == 0 => String::new(),
                    mods::CHECKING => format!("{} von {}", j.done, j.total),
                    _ => mods::size_progress(j.done, j.total),
                };
                let share = (j.total > 0).then(|| j.done as f32 / j.total as f32);
                theme::progress(ui, inner.width().min(560.0), share, &j.phase, &numbers);
            } else if let Some((glyph, color, text)) = &note {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(*glyph).size(15.0).color(*color));
                    ui.add(egui::Label::new(RichText::new(text).color(*color)).truncate()).on_hover_text(text);
                });
            }
            // From the bottom up a row's height has to be known, a taller button would hang over the row below.
            let row = |height: f32| vec2(inner.width(), height);
            let line = Layout::left_to_right(Align::Center);
            ui.allocate_ui_with_layout(row(42.0), line, |ui| self.actions(ui, submod, channel, installed.is_some(), update, lock.clone()));
            let size = if update { self.download_size(channel, installed.as_ref()) } else { None };
            ui.allocate_ui_with_layout(row(36.0), line, |ui| {
                self.version_line(ui, channel, installed.as_ref(), size);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.channel_switch(ui, submod, channel));
            });
            let room = ui.available_rect_before_wrap();
            let logo = Some(&submod.about.logo).filter(|l| !l.is_empty()).and_then(|l| self.images.get(l).ready());
            if let Some(logo) = logo {
                let size = logo.size_vec2();
                let scale = (100.0 / size.y).min(room.width() * 0.6 / size.x);
                ui.add(egui::Image::from_texture((logo.id(), size * scale)).alt_text(&submod.name));
            } else {
                ui.allocate_ui_with_layout(row(64.0), line, |ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(64.0), egui::Sense::hover());
                    let icon = self.submod_icon(submod);
                    tile(ui, rect, icon.as_ref(), &submod.name);
                    ui.label(RichText::new(&submod.name).size(34.0).family(theme::bold()).color(theme::STRONG));
                });
            }
        });
    }

    pub fn submod_icon(&mut self, submod: &Submod) -> Option<egui::TextureHandle> {
        if let Some(picture) = Some(&submod.about.icon).filter(|i| !i.is_empty()).and_then(|i| self.images.get(i).ready()) {
            return Some(picture);
        }
        let dir = mods::current_folder(&self.mods_dir(), &submod.channel(&self.picks)?.folder);
        ["e4mod.dds", "e4mod.jpg"].iter().find_map(|f| self.images.get(&dir.join(f).display().to_string()).ready())
    }

    /// What the update loads on this computer, counted in the background; None until then.
    fn download_size(&mut self, channel: &Channel, installed: Option<&mods::Installed>) -> Option<u64> {
        let version = installed.map(|i| i.version.clone()).unwrap_or_default();
        let key = [self.game_dir.clone(), channel.mod_id.clone(), channel.version.clone(), version];
        if let Some(slot) = self.sizes.get(&key) {
            return slot.lock().unwrap().as_ref()?.as_ref().ok().copied();
        }
        // Files not hashed yet are read in full, not while the game needs the disk.
        if self.game_running || self.job.is_some() || !matches!(self.game_dir_state, Pick::Ok) {
            return None;
        }
        let slot = SizeSlot::default();
        self.sizes.insert(key, slot.clone());
        let (codes, channel, mods_dir, login) = (self.codes.clone(), channel.clone(), self.mods_dir(), self.login.clone());
        std::thread::spawn(move || {
            let cache = adapter::beside_exe("hashcache.json");
            let size = mods::count_download(&mods::server(), &codes, &channel, &mods_dir, cache, login.as_deref());
            if let Err(e) = &size {
                adapter::log_error(&format!("Downloadgröße von {} {}: {e}", channel.mod_id, channel.version));
            }
            *slot.lock().unwrap() = Some(size);
        });
        None
    }

    fn version_line(&self, ui: &mut Ui, channel: &Channel, installed: Option<&mods::Installed>, size: Option<u64>) {
        let size = match size {
            Some(0) => "nichts herunterzuladen".into(),
            Some(bytes) => format!("{} Download", mods::size_text(bytes)),
            None => format!("etwa {} Download", mods::size_text(channel.download_bytes)),
        };
        let (version, state, color, more) = match installed {
            None => (&channel.version, "Nicht installiert".to_string(), theme::TEXT, size),
            Some(i) if i.version != channel.version => {
                let behind = channel.behind(&i.version).filter(|n| *n > 1).map(|n| format!("{n} Versionen zurück, "));
                (&i.version, offer(channel, i), theme::WARN_TEXT, format!("{}{size}", behind.unwrap_or_default()))
            }
            Some(i) => (&i.version, "Aktuell".into(), theme::GOOD_TEXT, String::new()),
        };
        ui.label(RichText::new(format!("Version {version}")).size(14.0).family(theme::semibold()).color(theme::STRONG));
        let mark = pill(ui.painter(), ui.available_rect_before_wrap().left_center(), egui::Align2::LEFT_CENTER, &state, color);
        ui.allocate_rect(mark, egui::Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &state));
        if !more.is_empty() {
            ui.label(RichText::new(more).size(12.5).color(theme::TEXT));
        }
    }

    fn channel_switch(&mut self, ui: &mut Ui, submod: &Submod, channel: &Channel) {
        if submod.channels.len() < 2 {
            return;
        }
        egui::Frame::new().fill(theme::chrome().gamma_multiply(0.85)).corner_radius(6).inner_margin(3).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for c in submod.channels.iter().rev() {
                let on = c.name == channel.name;
                let color = if on { theme::ON_PRIMARY } else { theme::TEXT };
                let button = egui::Button::new(RichText::new(mods::channel_label(&c.name)).size(12.5).color(color))
                    .fill(if on { theme::PRIMARY } else { Color32::TRANSPARENT })
                    .stroke(Stroke::NONE)
                    .corner_radius(4);
                let hover = if c.public { "Für alle" } else { "Privater Kanal, für dich freigeschaltet" };
                if ui.add_enabled(self.job.is_none(), button).on_hover_text(hover).clicked() && !on {
                    self.pick_channel(&submod.id, &c.name);
                    self.installed_checked = None;
                    self.job_result = None;
                }
            }
        });
    }

    fn actions(&mut self, ui: &mut Ui, submod: &Submod, channel: &Channel, installed: bool, update: bool, lock: Option<String>) {
        let idle = self.job.is_none();
        let big = |label: String, color: Color32, fill: Color32| {
            egui::Button::new(RichText::new(label).size(15.0).family(theme::semibold()).color(color)).fill(fill).stroke(Stroke::NONE).corner_radius(6).min_size(vec2(150.0, 42.0))
        };
        let quiet = |label: String| {
            egui::Button::new(label).fill(theme::chrome().gamma_multiply(0.85)).stroke(Stroke::new(1.0, theme::border())).corner_radius(6).min_size(vec2(0.0, 34.0))
        };
        if update {
            let label = with_icon(icon::DOWNLOAD, if installed { "Aktualisieren" } else { "Installieren" });
            let hover = lock.clone().unwrap_or_else(|| "Es läuft schon eine Installation.".into());
            let button = big(label, theme::ON_PRIMARY, Color32::WHITE);
            if ui.add_enabled(lock.is_none() && idle, button).on_disabled_hover_text(hover).clicked() {
                // An update may bring newer files for an interface that is already in the game.
                self.layout_due = (self.layout || (!installed && self.layout_wanted)) && SUBMOD_IDS.contains(&submod.id.as_str());
                self.start_job(submod, channel, true);
            }
            if !installed && !self.layout && SUBMOD_IDS.contains(&submod.id.as_str()) {
                let hint = format!("{} Deinstallieren kannst du sie auf der Seite Spiel.", crate::layout::ABOUT);
                if ui.checkbox(&mut self.layout_wanted, "Mit Elbstadt-GUI").on_hover_text(hint).changed() {
                    self.want_layout(self.layout_wanted);
                }
            }
        }
        let dir = mods::current_folder(&self.mods_dir(), &channel.folder);
        if installed {
            let button = if update { quiet(with_icon(icon::PLAY, "Spielen")) } else { big(with_icon(icon::PLAY, "Spielen"), theme::on_accent(), theme::accent()) };
            let lock = self.start_lock();
            let hover = format!("Startet das Spiel mit {0} und stellt die Leitstelle auf {0} um.", submod.name);
            if ui.add_enabled(lock.is_none(), button).on_hover_text(hover).on_disabled_hover_text(lock.unwrap_or_default()).clicked() {
                let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match self.configs.iter().find(|c| c.folder.eq_ignore_ascii_case(&folder)).map(|c| c.path.clone()) {
                    Some(config) => self.switch_to(config, true),
                    None => self.run_game(Some(&folder)),
                }
            }
        }
        for (label, url) in &submod.about.links {
            let glyph = match label.as_str() {
                "Discord" => icon::DISCORD,
                "Handbuch" => icon::BOOK,
                _ => icon::OPEN,
            };
            let open = if label == "Handbuch" { web::open } else { shell_open };
            if ui.add(quiet(with_icon(glyph, label))).on_hover_text(url).clicked() && !open(url) {
                self.fail("Der Browser lässt sich nicht öffnen".into());
            }
        }
        if installed {
            let hover = lock.clone().unwrap_or_else(|| "Es läuft schon eine Installation.".into());
            let repair = ui.add_enabled(lock.is_none() && idle, quiet(with_icon(icon::WRENCH, "Reparieren")));
            if repair.on_hover_text(REPAIR_HINT).on_disabled_hover_text(hover).clicked() {
                self.start_job(submod, channel, false);
            }
            let hover = format!("Legt {0} als Verknüpfung auf den Desktop. Sie startet das Spiel gleich mit {0}, auch ohne den Hub.", submod.name);
            if ui.add(quiet(icon::DESKTOP.into())).on_hover_text(hover).clicked() {
                match self.put_shortcut(submod) {
                    Ok(()) => self.note(Level::Good, &format!("{} liegt jetzt als Verknüpfung auf dem Desktop", submod.name)),
                    Err(e) => self.fail(format!("Verknüpfung: {e}")),
                }
            }
            if ui.add_enabled(dir.is_dir(), quiet(icon::FOLDER.into())).on_hover_text("Mod-Ordner öffnen").clicked() {
                shell_open(&dir.display().to_string());
            }
        }
        let busy = self.catalog_busy.load(Ordering::SeqCst) || self.update_busy.load(Ordering::SeqCst);
        let hover = format!("Nach Updates für Mod und Hub suchen. Zuletzt um {}.", self.checked.1);
        if ui.add_enabled(!busy, quiet(icon::REFRESH.into())).on_hover_text(&hover).on_disabled_hover_text("Suche läuft").clicked() {
            self.check_updates();
        }
    }

    /// What the submod is and what waits in the game.
    fn pitch(&mut self, ui: &mut Ui, about: &About) {
        if !about.tagline.is_empty() {
            ui.label(RichText::new(&about.tagline).size(19.0).family(theme::semibold()).color(theme::STRONG));
        }
        if about.text.is_empty() {
            ui.label(RichText::new("Zu dieser Mod gibt es noch keine Beschreibung.").color(theme::dim()));
        } else {
            ui.add(egui::Label::new(RichText::new(&about.text).size(14.0).line_height(Some(21.0))).wrap());
        }
        let pictures: Vec<_> = about.images.iter().take(3).filter_map(|i| self.images.get(i).ready()).collect();
        if !pictures.is_empty() {
            ui.add_space(4.0);
            let gap = 10.0;
            // An odd one out leads at full width, the others share a row.
            let (lead, pair) = pictures.split_at(pictures.len() % 2);
            for (row, shape) in [(lead, 0.46), (pair, 0.62)] {
                if row.is_empty() {
                    continue;
                }
                let each = (ui.available_width() - gap * (row.len() as f32 - 1.0)) / row.len() as f32;
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), (each * shape).min(300.0)), egui::Sense::hover());
                for (i, picture) in row.iter().enumerate() {
                    let left = rect.left() + i as f32 * (each + gap);
                    cover(ui, egui::Rect::from_min_size(egui::pos2(left, rect.top()), vec2(each, rect.height())), picture, (0.5, 0.6), 7.0);
                }
            }
        }
        if about.features.is_empty() {
            return;
        }
        ui.add_space(8.0);
        ui.label(RichText::new("Das erwartet dich im Spiel").size(16.0).family(theme::semibold()).color(theme::STRONG));
        for pair in about.features.chunks(2) {
            ui.columns(2, |cols| {
                for (ui, feature) in cols.iter_mut().zip(pair) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 11.0;
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 7, theme::button());
                        let glyph = if feature.icon.is_empty() { icon::CHECK } else { feature.icon };
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(18.0), theme::bright());
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(&feature.title).family(theme::semibold()).color(theme::STRONG));
                            ui.add(egui::Label::new(RichText::new(&feature.text).size(12.5).color(theme::dim())).wrap());
                        });
                    });
                }
            });
        }
    }

    /// The changelog: one version open, the older ones a click away.
    fn releases(&mut self, ui: &mut Ui, submod: &Submod, channel: &Channel) {
        ui.label(RichText::new("Was ist neu").size(19.0).family(theme::semibold()).color(theme::STRONG));
        let key = |r: &Release| format!("{} {}", submod.id, r.version);
        let open = self.open_release.clone().filter(|o| o.is_empty() || channel.history.iter().any(|r| key(r) == *o));
        let open = open.or_else(|| channel.history.first().map(key)).unwrap_or_default();
        for release in &channel.history {
            let shown = key(release) == open;
            egui::Frame::new().fill(theme::card()).corner_radius(7).inner_margin(Margin::symmetric(13, 0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (rect, head) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), egui::Sense::click());
                head.widget_info(|| egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, shown, format!("Version {}", release.version)));
                let painter = ui.painter();
                let caret = if shown { icon::CARET_DOWN } else { icon::CARET_RIGHT };
                let caret_color = if head.hovered() || head.has_focus() { theme::STRONG } else { theme::dim() };
                painter.text(rect.left_center() + vec2(6.0, 0.0), egui::Align2::CENTER_CENTER, caret, egui::FontId::proportional(13.0), caret_color);
                let mut end = painter.text(rect.left_center() + vec2(20.0, 0.0), egui::Align2::LEFT_CENTER, &release.version, egui::FontId::new(14.0, theme::bold()), theme::STRONG);
                let mut add = |text: &str, color: Color32| {
                    end = painter.text(end.right_center() + vec2(9.0, 0.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(12.0), color);
                };
                add(&german_date(&release.published_at).unwrap_or_default(), theme::dim());
                if !release.from.is_empty() {
                    add(mods::channel_label(&release.from), theme::dim());
                }
                if let Some((text, color)) = mark(&release.version, self.installed(submod).map(|i| i.version.as_str())) {
                    pill(painter, rect.right_center(), egui::Align2::RIGHT_CENTER, text, color);
                }
                if head.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.open_release = Some(if shown { String::new() } else { key(release) });
                }
                if shown {
                    notes_view(ui, &mut self.images, &release.notes);
                    ui.add_space(12.0);
                }
            });
        }
    }

    /// Testers get a code for a private channel; it stays in the registry.
    pub fn access(&mut self, ui: &mut Ui) {
        ui.add(egui::Label::new("Mit einem Zugangscode installierst du Versionen, die noch nicht für alle sichtbar sind.").wrap());
        let mut submit = false;
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.code_input)
                .hint_text(RichText::new("Zugangscode").color(theme::hint()))
                .char_limit(40)
                .margin(Margin::symmetric(10, 8))
                .desired_width((ui.available_width() - 130.0).max(100.0));
            let field = ui.add(field);
            submit = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let button = egui::Button::new("Hinzufügen").min_size(vec2(ui.available_width(), 34.0));
            submit |= ui.add_enabled(!self.code_input.trim().is_empty(), button).clicked();
        });
        if let Some((good, note)) = &self.code_note {
            let color = if *good { theme::GOOD_TEXT } else { theme::WARN_TEXT };
            ui.add(egui::Label::new(RichText::new(note).color(color)).wrap());
        }
        let text = match self.codes.len() {
            0 => return self.submit_code(submit),
            1 => "Ein Code ist gespeichert.".to_string(),
            n => format!("{n} Codes sind gespeichert."),
        };
        ui.label(RichText::new(text).size(12.0).color(theme::dim()));
        self.submit_code(submit);
    }

    fn submit_code(&mut self, submit: bool) {
        let code = self.code_input.trim().to_uppercase();
        if !submit || code.is_empty() {
            return;
        }
        self.code_input.clear();
        self.code_note = None;
        if !self.codes.contains(&code) {
            self.codes.push(code);
            write_setting(REG_MOD_CODES, &self.codes.join("\n"));
        }
        let known: HashSet<(String, String)> = self.submods.iter().flat_map(|s| s.channels.iter().map(|c| (s.id.clone(), c.name.clone()))).collect();
        self.before_code = Some(known);
        self.load_catalog();
    }

    pub fn discord_login(&mut self, ui: &mut Ui) {
        ui.add(egui::Label::new("Wer auf dem Discord-Server eine Testerrolle hat, meldet sich hier an und braucht keinen Code.").wrap());
        if let Some((cancel, _)) = &self.login_job {
            ui.horizontal(|ui| {
                theme::spinner(ui, 18.0);
                ui.label(RichText::new("Warte auf die Anmeldung im Browser").color(theme::dim()));
                if ui.button("Abbrechen").clicked() {
                    cancel.store(true, Ordering::SeqCst);
                }
            });
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        } else if let Some(token) = self.login.clone() {
            ui.horizontal(|ui| {
                // The name arrives with the catalog; offline it may never come.
                match &self.login_name {
                    Some(name) => {
                        ui.label("Angemeldet als");
                        ui.label(RichText::new(name).family(theme::semibold()).color(theme::STRONG));
                    }
                    None => {
                        ui.label("Angemeldet");
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(with_icon(icon::DISCONNECT, "Abmelden")).clicked() {
                        cred::forget(discord::CRED_TARGET);
                        self.login = None;
                        self.login_name = None;
                        std::thread::spawn(move || discord::logout(&mods::server(), &token));
                        self.load_catalog();
                    }
                });
            });
        } else {
            if ui.add(egui::Button::new(with_icon(icon::DISCORD, "Mit Discord anmelden")).min_size(vec2(0.0, 34.0))).clicked() {
                let (cancel, slot) = (Arc::new(AtomicBool::new(false)), LoginSlot::default());
                let (c, s, join) = (cancel.clone(), slot.clone(), self.join_guild);
                std::thread::spawn(move || *s.lock().unwrap() = Some(discord::login(&mods::server(), join, c, shell_open)));
                self.login_job = Some((cancel, slot));
                self.login_note = None;
            }
            if ui.checkbox(&mut self.join_guild, "Dabei dem Discord-Server beitreten").changed() {
                write_setting(REG_DISCORD_JOIN, if self.join_guild { "1" } else { "0" });
            }
            if let Some(note) = &self.login_note {
                ui.add(egui::Label::new(RichText::new(note).color(theme::WARN_TEXT)).wrap());
            }
        }
    }

    /// Releases of every submod, the hub and the dispatch centre in one list, newest first. A version without
    /// notes is no news.
    fn news(&self) -> Vec<News> {
        let mut list: Vec<News> = Vec::new();
        for submod in &self.submods {
            let history = submod.channel(&self.picks).map(|c| c.history.as_slice()).unwrap_or_default();
            let installed = self.installed(submod).map(|i| i.version.as_str());
            list.extend(history.iter().map(|r| News { about: Topic::Submod(submod.clone()), release: r.clone(), mark: mark(&r.version, installed) }));
        }
        let hub = self.hub_news.lock().unwrap();
        list.extend(hub.iter().map(|r| News { about: Topic::Hub, release: r.clone(), mark: mark(&r.version, Some(env!("CARGO_PKG_VERSION"))) }));
        let dispatch = self.dispatch_news.lock().unwrap();
        list.extend(dispatch.iter().map(|r| News { about: Topic::Dispatch, release: r.clone(), mark: None }));
        list.retain(|n| !n.release.notes.trim().is_empty());
        // GitHub and the mod server both write ISO dates, so the text sorts by time.
        list.sort_by(|a, b| b.release.published_at.cmp(&a.release.published_at));
        list
    }

    pub fn unread_news(&self) -> bool {
        self.news().first().is_some_and(|n| n.release.published_at > self.news_seen)
    }

    pub fn news_page(&mut self, ui: &mut Ui, list_rect: egui::Rect, body_rect: egui::Rect) {
        let mut news = self.news();
        if let Some(first) = news.first().filter(|n| n.release.published_at > self.news_seen) {
            self.news_seen = first.release.published_at.clone();
            write_setting(REG_NEWS_SEEN, &self.news_seen);
        }
        let mut sources: Vec<String> = Vec::new();
        for n in &news {
            if !sources.iter().any(|s| s == n.source()) {
                sources.push(n.source().to_string());
            }
        }
        // A filter for a source that is gone would leave an empty page without a way back.
        self.news_filter = self.news_filter.take().filter(|f| sources.contains(f));
        if let Some(filter) = &self.news_filter {
            news.retain(|n| n.source() == filter);
        }
        let pick = self.news_pick.clone().filter(|k| news.iter().any(|n| n.key() == *k));
        let pick = pick.or_else(|| news.first().map(News::key));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
            panel(ui, |ui| {
                if news.is_empty() {
                    ui.label(RichText::new("Noch nichts geladen.").color(theme::dim()));
                    return;
                }
                if sources.len() > 1 {
                    self.news_filters(ui, &sources);
                }
                egui::ScrollArea::vertical().id_salt(("news_list", &self.news_filter)).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut month = None;
                    for n in &news {
                        let this = german_month(&n.release.published_at);
                        if this != month {
                            if month.is_some() {
                                ui.add_space(8.0);
                            }
                            ui.label(RichText::new(this.clone().unwrap_or_default()).size(12.0).family(theme::semibold()).color(theme::dim()));
                            month = this;
                        }
                        if self.news_row(ui, n, pick.as_deref() == Some(n.key().as_str())) {
                            self.news_pick = Some(n.key());
                        }
                    }
                });
            });
        });
        let Some(open) = news.iter().find(|n| Some(n.key()) == pick) else { return };
        ui.scope_builder(egui::UiBuilder::new().max_rect(body_rect), |ui| panel(ui, |ui| self.news_body(ui, open)));
    }

    fn news_filters(&mut self, ui: &mut Ui, sources: &[String]) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for source in std::iter::once(None).chain(sources.iter().map(Some)) {
                let on = self.news_filter.as_ref() == source;
                let color = if on { theme::ON_PRIMARY } else { theme::TEXT };
                let button = egui::Button::selectable(on, RichText::new(source.map_or("Alle", |s| s)).size(12.5).color(color))
                    .fill(if on { theme::PRIMARY } else { theme::button() })
                    .stroke(Stroke::NONE)
                    .corner_radius(14)
                    .min_size(vec2(0.0, 28.0));
                if ui.add(button).clicked() {
                    self.news_filter = source.cloned();
                }
            }
        });
    }

    fn news_icon(&mut self, ui: &Ui, rect: egui::Rect, news: &News) {
        let picture = match &news.about {
            Topic::Submod(submod) => self.submod_icon(submod),
            Topic::Hub => self.images.get("builtin:hub").ready(),
            Topic::Dispatch => {
                ui.painter().rect_filled(rect, rect.width() * 0.19, theme::PRIMARY);
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon::HEADSET, egui::FontId::proportional(rect.width() * 0.58), theme::ON_PRIMARY);
                return;
            }
        };
        tile(ui, rect, picture.as_ref(), news.source());
    }

    fn news_row(&mut self, ui: &mut Ui, news: &News, on: bool) -> bool {
        let (rect, item) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), egui::Sense::click());
        item.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, news.key()));
        if on || item.hovered() || item.has_focus() {
            ui.painter().rect_filled(rect, 7, if on { theme::button() } else { theme::boxed() });
        }
        self.news_icon(ui, egui::Rect::from_center_size(rect.left_center() + vec2(25.0, 0.0), Vec2::splat(30.0)), news);
        let painter = ui.painter().with_clip_rect(rect.shrink(4.0));
        let left = rect.left_center() + vec2(50.0, 0.0);
        painter.text(left - vec2(0.0, 9.0), egui::Align2::LEFT_CENTER, news.key(), egui::FontId::new(13.5, theme::semibold()), theme::STRONG);
        painter.text(left + vec2(0.0, 9.0), egui::Align2::LEFT_CENTER, news_date(&news.release), egui::FontId::proportional(11.5), theme::dim());
        if let Some((text, color)) = news.mark {
            pill(&painter, rect.right_center() - vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, text, color);
        }
        item.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    fn news_body(&mut self, ui: &mut Ui, news: &News) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), egui::Sense::hover());
        self.news_icon(ui, egui::Rect::from_min_size(rect.min, Vec2::splat(48.0)), news);
        let left = rect.left_center() + vec2(62.0, 0.0);
        let title = egui::Rect::from_min_max(egui::pos2(left.x, rect.top()), rect.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(title).layout(Layout::right_to_left(Align::Center)), |ui| {
            if let Topic::Submod(submod) = &news.about
                && ui.button(format!("{} öffnen", submod.name)).clicked()
            {
                self.tab = Tab::Submod(submod.id.clone());
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(1.0);
                ui.add(egui::Label::new(RichText::new(news.key()).size(20.0).family(theme::bold()).color(theme::STRONG)).truncate());
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), egui::Sense::hover());
                let date = ui.painter().text(line.left_center(), egui::Align2::LEFT_CENTER, news_date(&news.release), egui::FontId::proportional(12.5), theme::dim());
                if let Some((text, color)) = news.mark {
                    pill(ui.painter(), date.right_center() + vec2(10.0, 0.0), egui::Align2::LEFT_CENTER, text, color);
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt(("news_body", news.key())).auto_shrink([false, true]).show(ui, |ui| {
            // Longer lines are hard to follow in a wide window.
            ui.set_max_width(ui.available_width().min(720.0));
            notes_view(ui, &mut self.images, &news.release.notes);
        });
    }
}

fn news_date(release: &Release) -> String {
    let date = german_date(&release.published_at).unwrap_or_default();
    if release.from.is_empty() { date } else { format!("{date}, {}", mods::channel_label(&release.from)) }
}

/// Icon and colour of a section in the notes, by the words Elbstadt and the hub use.
fn section_look(title: &str) -> (&'static str, Color32) {
    let title = title.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| title.contains(w));
    if has(&["behoben", "fehler"]) {
        (icon::BUG, theme::GOOD_TEXT)
    } else if has(&["verbessert", "geändert"]) {
        (icon::WRENCH, theme::LINK)
    } else if has(&["fahrzeug"]) {
        (icon::TRUCK, theme::bright())
    } else if has(&["wache"]) {
        (icon::BUILDINGS, theme::bright())
    } else if has(&["karte"]) {
        (icon::MAP, theme::bright())
    } else if has(&["luftrettung"]) {
        (icon::AIRCRAFT, theme::bright())
    } else if has(&["leitstelle"]) {
        (icon::HEADSET, theme::bright())
    } else if has(&["einsatz", "einsätze", "feuerwehr", "rettungsdienst"]) {
        (icon::SIREN, theme::bright())
    } else if has(&["neu"]) {
        (icon::SPARKLE, theme::bright())
    } else {
        (icon::INFO, theme::bright())
    }
}

/// Release notes with their sections, points and pictures, see notes.rs.
pub fn notes_view(ui: &mut Ui, images: &mut Images, text: &str) {
    if text.trim().is_empty() {
        ui.label(RichText::new("Zu dieser Version gibt es keine Notizen.").color(theme::dim()));
        return;
    }
    let rich = |line: &str| {
        let mut job = egui::text::LayoutJob::default();
        for (part, bold) in notes::spans(line) {
            let (family, color) = if bold { (theme::semibold(), theme::STRONG) } else { (egui::FontFamily::Proportional, theme::TEXT) };
            job.append(part, 0.0, egui::TextFormat { font_id: egui::FontId::new(13.5, family), color, line_height: Some(20.0), ..Default::default() });
        }
        egui::Label::new(job).wrap()
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        for (n, block) in notes::parse(text).into_iter().enumerate() {
            match block {
                notes::Block::Heading(title) => {
                    if n > 0 {
                        ui.add_space(12.0);
                    }
                    let (glyph, color) = section_look(&title);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(RichText::new(glyph).size(17.0).color(color));
                        ui.add(egui::Label::new(RichText::new(title).size(15.0).family(theme::semibold()).color(theme::STRONG)).wrap());
                    });
                }
                notes::Block::Point(line) => {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 9.0;
                        ui.add_space(6.0);
                        ui.label(RichText::new("•").line_height(Some(20.0)).color(theme::dim()));
                        ui.vertical(|ui| ui.add(rich(&line)));
                    });
                }
                notes::Block::Text(line) => {
                    ui.add(rich(&line));
                }
                notes::Block::Picture { alt, url } => note_picture(ui, images, &alt, &url),
            }
        }
    });
}

fn note_picture(ui: &mut Ui, images: &mut Images, alt: &str, url: &str) {
    let width = ui.available_width();
    match images.get(url) {
        Picture::Ready(picture) => {
            let size = picture.size_vec2();
            // Small ones stay sharp, tall ones don't push the text off the page.
            let scale = (width / size.x).min(420.0 / size.y).min(1.0);
            let image = egui::Image::from_texture((picture.id(), size * scale)).corner_radius(6).alt_text(alt).sense(egui::Sense::click());
            let hover = if alt.is_empty() { "Im Browser öffnen".to_string() } else { format!("{alt}\nKlicken öffnet das Bild im Browser") };
            if ui.add(image).on_hover_text(hover).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                shell_open(url);
            }
        }
        Picture::Loading => {
            let (rect, _) = ui.allocate_exact_size(vec2(width, 120.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 6, theme::boxed());
            let middle = egui::Rect::from_center_size(rect.center(), Vec2::splat(22.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(middle), |ui| theme::spinner(ui, 22.0));
        }
        Picture::Missing => {
            let text = if alt.is_empty() { "Bild nicht geladen".to_string() } else { format!("Bild nicht geladen: {alt}") };
            ui.label(RichText::new(with_icon(icon::PICTURE, &text)).size(12.5).color(theme::dim()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog(mods: Value) -> Vec<Rc<Submod>> {
        submods(&mods::parse_catalog(&json!({ "mods": mods })))
    }

    fn entry(id: &str, name: &str, folder: &str, channels: &[(&str, &str, &str)]) -> Value {
        let channel = |(name, version, at): &(&str, &str, &str)| {
            json!({ "name": name, "public": true, "version": { "version": version, "folder": folder, "published_at": at } })
        };
        json!({ "mod_id": id, "name": name, "channels": channels.iter().map(channel).collect::<Vec<_>>() })
    }

    #[test]
    fn every_mod_of_the_catalog_gets_a_page() {
        let list = catalog(json!([
            entry("AUBPlus", "AUBPlus", "AUBPlus", &[("Stabil", "0.5.7", "2026-12-21")]),
            entry("ELBMP", "ELBMP", "ELBMP", &[("Stabil", "0.6.0", "2026-12-28"), ("Testing", "0.6.1", "2026-12-29")]),
            entry("X_1", "X_1", "Hafen Mod", &[("Stabil", "1.0", "2026-01-01")]),
            entry("Y", "Nordstadt", "Y", &[("Stabil", "2.0", "2026-01-01")]),
        ]));
        let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Elbstadt", "Hafen Mod", "Nordstadt"], "the renamed id is gone, unnamed mods show their folder");
        assert_eq!(list[0].about.logo, "builtin:logo");
        assert_eq!(list[1].about, About::default(), "Elbstadt's brand is only for Elbstadt");
    }

    #[test]
    fn a_release_is_marked_against_the_installed_version() {
        let text = |release, installed| mark(release, installed).map(|m| m.0);
        assert_eq!(text("0.5.8", Some("0.5.7")), Some("Neu"));
        assert_eq!(text("0.5.7", Some("0.5.7")), Some("Installiert"));
        assert_eq!(text("0.5.6", Some("0.5.7")), None);
        assert_eq!(text("0.5.8", None), None);
    }

    #[test]
    fn an_older_version_of_the_channel_is_no_update() {
        let list = catalog(json!([entry("Y", "", "Y", &[("Stabil", "0.5.7", "2026-12-21")])]));
        let installed = |version: &str| mods::Installed { version: version.into(), ..Default::default() };
        assert_eq!(offer(&list[0].channels[0], &installed("0.5.6")), "Update 0.5.7");
        assert_eq!(offer(&list[0].channels[0], &installed("0.5.8")), "Stable 0.5.7");
    }

    #[test]
    fn a_picked_channel_counts_for_its_mod_and_an_old_pick_for_all() {
        let list = catalog(json!([
            entry("ELBMP", "", "ELBMP", &[("Stabil", "0.6.0", "2026-12-28"), ("Testing", "0.6.1", "2026-12-29")]),
            entry("Y", "", "Y", &[("Stabil", "2.0", "2026-01-02"), ("Testing", "2.1", "2026-01-01")]),
        ]));
        let shown = |stored: &str| -> Vec<String> { list.iter().map(|s| s.channel(&parse_picks(stored)).unwrap().name.clone()).collect() };
        assert_eq!(shown(""), ["Testing", "Stabil"], "the newest version without a pick");
        assert_eq!(shown("Testing"), ["Testing", "Testing"]);
        assert_eq!(shown("Testing\nELBMP\tStabil"), ["Stabil", "Testing"]);
        assert_eq!(shown("Weg"), ["Testing", "Stabil"], "a closed channel falls back");
    }
}
