//! Choosing the mod: the switch beside the start button, and what a change does to a
//! running session.

use super::*;
use setup::ModConfig;

/// A change of mod that waits for a yes, because it ends the session.
pub struct Ask {
    path: PathBuf,
    start: bool,
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

impl AdapterApp {
    pub fn mods_dir(&self) -> PathBuf {
        Path::new(&self.game_dir).join("Mods")
    }

    fn config_file(&self) -> PathBuf {
        adapter::beside_exe(&self.config_path)
    }

    /// Reads the mod folders, so only when something may have changed there.
    pub fn load_configs(&mut self) {
        let current = self.config_file();
        self.configs = setup::all_configs(&self.mods_dir(), config_mod_id);
        if let Some(config) = &self.config
            && !self.configs.iter().any(|c| same_path(&c.path, &current))
        {
            let name = current.file_name().map(|n| n.to_string_lossy().into_owned());
            let folder = setup::mod_folder(&current).or(name).unwrap_or_default();
            self.configs.push(ModConfig { folder, path: current, mod_id: plain(&config.mod_id) });
        }
    }

    /// The one place the config changes, so the switch always knows the way back.
    pub fn set_config(&mut self, path: &Path) {
        // A code still on its way belongs to the config before.
        self.request = None;
        let old = self.config_file();
        if self.config.is_some() && !same_path(&old, path) {
            self.last_config = old;
            write_setting(REG_LAST_CONFIG, &self.last_config.display().to_string());
        }
        self.config_path = path.display().to_string();
        write_setting(REG_CONFIG, &self.config_path);
        self.reload_config();
        self.load_configs();
    }

    pub fn active(&self) -> Option<&ModConfig> {
        let current = self.config_file();
        self.configs.iter().find(|c| same_path(&c.path, &current))
    }

    /// For the other players, see `tunnel::Mod`.
    pub fn played(&self) -> Option<tunnel::Mod> {
        let config = self.active()?;
        let version = mods::installed(&self.mods_dir().join(&config.folder)).map(|i| i.version);
        Some(tunnel::Mod { id: config.mod_id.clone(), name: self.config_name(config), version })
    }

    /// The submod's name for its installed folder, otherwise the folder: a working copy
    /// has the same mod id and would look like the real one.
    pub fn config_name(&self, config: &ModConfig) -> String {
        if let Some(submod) = self.submods.iter().find(|s| s.channels.iter().any(|c| c.folder.eq_ignore_ascii_case(&config.folder))) {
            return submod.name.clone();
        }
        let installed = SUBMOD_IDS.contains(&config.mod_id.as_str()) && setup::names_folder(&config.mod_id, &config.folder);
        if installed { about::NAME.to_string() } else { config.folder.clone() }
    }

    pub fn active_name(&self) -> Option<String> {
        self.active().map(|c| self.config_name(c))
    }

    fn config_picture(&mut self, config: &ModConfig) -> Option<egui::TextureHandle> {
        let named = self.submods.iter().find(|s| s.id == config.mod_id).map(|s| s.about.icon.clone());
        let icon = named.filter(|i| !i.is_empty()).unwrap_or_else(|| about::built_in(&config.mod_id).icon);
        if !icon.is_empty()
            && let Some(picture) = self.images.get(&icon).ready()
        {
            return Some(picture);
        }
        // What the game's own mod list shows.
        let dir = self.mods_dir().join(&config.folder);
        ["e4mod.dds", "e4mod.jpg"].iter().find_map(|f| self.images.get(&dir.join(f).display().to_string()).ready())
    }

    pub fn config_tile(&mut self, ui: &mut Ui, rect: egui::Rect, config: &ModConfig) {
        let picture = self.config_picture(config);
        tile(ui, rect, picture.as_ref(), &self.config_name(config));
    }

    pub fn palette_of(&self, mod_id: &str) -> theme::Palette {
        if let Some(own) = self.submods.iter().find(|s| s.id == mod_id).and_then(|s| theme::Palette::tinted(&s.about.color)) {
            return own;
        }
        if SUBMOD_IDS.contains(&mod_id) { theme::ELBSTADT } else { theme::NEUTRAL }
    }

    pub fn active_palette(&self) -> theme::Palette {
        self.config.as_ref().map_or(theme::NEUTRAL, |c| self.palette_of(&plain(&c.mod_id)))
    }

    /// Takes `path` for dispatch and game. With a session open it asks first: the server
    /// fixes a session's mod, so another one needs a new code.
    pub fn switch_to(&mut self, path: PathBuf, start: bool) {
        let change = !same_path(&self.config_file(), &path);
        if change && self.session.is_some() {
            self.ask = Some(Ask { path, start });
            return;
        }
        if change {
            self.change(&path);
        }
        if start {
            self.run_game(None);
        }
    }

    fn change(&mut self, path: &Path) {
        self.set_config(path);
        if let Some(name) = self.active_name() {
            self.note(Level::Info, &format!("Gewechselt auf {name}"));
        }
    }

    pub fn ask_dialog(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.ask else { return };
        let (path, start) = (ask.path.clone(), ask.start);
        let old = self.active_name().unwrap_or_default();
        let new = self.configs.iter().find(|c| same_path(&c.path, &path)).map(|c| self.config_name(c)).unwrap_or_default();
        let (mut yes, mut no) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("switch_ask"))
            .frame(egui::Frame::new().fill(theme::card()).stroke(Stroke::new(1.0, theme::border())).corner_radius(8).inner_margin(20))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.label(RichText::new(format!("Zu {new} wechseln?")).size(17.0).family(theme::semibold()).color(theme::STRONG));
                let running = if self.game_running { format!(" Das Spiel läuft noch, starte es danach mit {new} neu.") } else { String::new() };
                let text = format!("Die laufende Sitzung mit {old} endet. Du bekommst einen neuen Code, den alle Mitspieler brauchen.{running}");
                ui.add(egui::Label::new(RichText::new(text).size(13.5)).wrap());
                ui.add_space(4.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = RichText::new("Wechseln").size(14.0).color(theme::ON_PRIMARY);
                    yes = ui.add(egui::Button::new(label).fill(theme::PRIMARY).min_size(vec2(170.0, 34.0))).clicked();
                    no = ui.add(egui::Button::new("Abbrechen").min_size(vec2(100.0, 34.0))).clicked();
                });
            });
        if no || modal.should_close() {
            self.ask = None;
        } else if yes {
            self.ask = None;
            self.disconnect();
            self.change(&path);
            self.request_token(None, start, None);
        }
    }

    /// The same on every page, like a launcher's: which mod, and off you go.
    pub fn bottom_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(BAR_BUTTON);
            let folder = ui.add_enabled(Path::new(&self.game_dir).is_dir(), egui::Button::new(with_icon(icon::FOLDER, "Spielordner")).min_size(vec2(0.0, 32.0)));
            if folder.on_hover_text("Im Explorer öffnen").clicked() {
                shell_open(&self.game_dir);
            }
            let discord = ui.add(egui::Button::new(with_icon(icon::DISCORD, "Discord")).min_size(vec2(0.0, 32.0)));
            if discord.on_hover_text(DISCORD).clicked() && !shell_open(DISCORD) {
                self.fail("Der Browser lässt sich nicht öffnen".into());
            }
            if self.layout_old || (self.layout_wanted && self.layout_missing()) {
                self.layout_hint(ui);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.start_button(ui);
                ui.add_space(4.0);
                self.switch(ui);
            });
        });
    }

    fn layout_hint(&mut self, ui: &mut Ui) {
        let (title, hover, action) = if self.layout_old {
            ("GUI-Update", "Die gewählte Mod bringt eine andere Elbstadt-GUI mit als die installierte", "Aktualisieren")
        } else {
            ("Elbstadt-GUI", "Empfohlen für Elbstadt, noch nicht installiert", "Installieren")
        };
        let label = RichText::new(with_icon(icon::DOWNLOAD, title)).color(theme::WARN_TEXT);
        let button = ui.add(egui::Button::new(label).min_size(vec2(0.0, 32.0))).on_hover_text(hover);
        egui::Popup::menu(&button).align(egui::RectAlign::TOP_START).gap(8.0).show(|ui| {
            ui.set_width(290.0);
            ui.add(egui::Label::new(crate::layout::ABOUT).wrap());
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.game_running, egui::Button::new(action).min_size(vec2(0.0, 32.0))).on_disabled_hover_text("Erst das Spiel beenden.").clicked() {
                    self.set_layout(true);
                    ui.close();
                }
                if !self.layout_old && ui.add(egui::Button::new("Nicht mehr anzeigen").min_size(vec2(0.0, 32.0))).on_hover_text("Installieren kannst du sie weiterhin auf der Seite Spiel.").clicked() {
                    self.want_layout(false);
                    ui.close();
                }
            });
        });
    }

    pub fn start_lock(&self) -> Option<&'static str> {
        if !matches!(self.game_dir_state, Pick::Ok) {
            Some("Erst den Spielordner auf der Seite Spiel wählen")
        } else if self.game_running {
            Some("Das Spiel läuft schon")
        } else if self.steam_starting.is_some() {
            Some("Steam startet das Spiel gerade")
        } else if self.job.is_some() {
            Some("Die Mod wird gerade installiert")
        } else {
            None
        }
    }

    fn start_button(&mut self, ui: &mut Ui) {
        // The active mod's colour even on another mod's page.
        let palette = self.active_palette();
        let name = self.active_name();
        let lock = self.start_lock().or_else(|| name.is_none().then_some("Erst eine Mod wählen"));
        let button = egui::Button::new("").fill(palette.accent()).stroke(Stroke::NONE).corner_radius(8).min_size(vec2(200.0, BAR_BUTTON));
        let response = ui.add_enabled(lock.is_none(), button).on_disabled_hover_text(lock.unwrap_or_default());
        let detail = if self.game_running {
            "läuft gerade".to_string()
        } else if self.steam_starting.is_some() {
            "Steam startet es".to_string()
        } else {
            name.map_or("keine Mod gewählt".into(), |n| format!("mit {n}"))
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, lock.is_none(), format!("Spiel starten {detail}")));
        let color = if lock.is_none() { palette.on_accent() } else { palette.on_accent().gamma_multiply(0.55) };
        let rect = response.rect;
        season::mark(ui, rect, season::Part::Shelf);
        let painter = ui.painter().with_clip_rect(rect.shrink(6.0));
        painter.text(rect.left_center() + vec2(26.0, 0.0), egui::Align2::CENTER_CENTER, icon::PLAY, egui::FontId::proportional(20.0), color);
        painter.text(rect.left_center() + vec2(46.0, -8.0), egui::Align2::LEFT_CENTER, "Spiel starten", egui::FontId::new(15.0, theme::semibold()), color);
        painter.text(rect.left_center() + vec2(46.0, 10.0), egui::Align2::LEFT_CENTER, detail, egui::FontId::proportional(11.5), color);
        if response.clicked() {
            self.run_game(None);
        }
    }

    /// The last two mods side by side, everything else behind the arrow.
    fn switch(&mut self, ui: &mut Ui) {
        let pair = setup::switch_pair(&self.configs, &self.config_file(), &self.last_config, &SUBMOD_IDS);
        let pair: Vec<ModConfig> = pair.into_iter().map(|i| self.configs[i].clone()).collect();
        let mut chosen = None;
        let shown = egui::Frame::new()
            .fill(theme::field())
            .stroke(Stroke::new(1.0, theme::border()))
            .corner_radius(9)
            .inner_margin(4)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                // Laid out from the right, so the arrow comes first.
                let arrow = ui.add(egui::Button::new(RichText::new(icon::CARET_DOWN).size(14.0)).frame_when_inactive(false).min_size(vec2(30.0, BAR_BUTTON - 8.0)));
                arrow.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Alle Mods"));
                let arrow = arrow.on_hover_text("Alle Mods");
                if arrow.clicked() {
                    // Another tool may have copied a mod folder meanwhile.
                    self.load_configs();
                }
                egui::Popup::menu(&arrow).align(egui::RectAlign::TOP_END).gap(8.0).show(|ui| chosen = self.config_menu(ui));
                for config in pair.iter().rev() {
                    let on = self.active().is_some_and(|a| a.path == config.path);
                    if self.segment(ui, config, on).clicked() && !on {
                        chosen = Some(config.path.clone());
                    }
                }
                if pair.is_empty() {
                    ui.label(RichText::new("Keine Mod gefunden").color(theme::dim()));
                }
            });
        season::mark(ui, shown.response.rect, season::Part::Bar);
        if let Some(path) = chosen {
            self.switch_to(path, false);
        }
    }

    fn segment(&mut self, ui: &mut Ui, config: &ModConfig, on: bool) -> egui::Response {
        let name = self.config_name(config);
        let color = if on { theme::STRONG } else { theme::dim() };
        let font = egui::FontId::new(13.5, if on { theme::semibold() } else { egui::FontFamily::Proportional });
        let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(130.0);
        let galley = ui.painter().layout_job(job);
        let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 54.0, BAR_BUTTON - 8.0), egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &name));
        if on || response.hovered() || response.has_focus() {
            ui.painter().rect_filled(rect, 6, if on { theme::button() } else { theme::boxed() });
        }
        if on {
            let line = egui::Rect::from_min_max(egui::pos2(rect.left() + 8.0, rect.bottom() - 2.5), egui::pos2(rect.right() - 8.0, rect.bottom()));
            ui.painter().rect_filled(line, 1, self.active_palette().bright);
        }
        self.config_tile(ui, egui::Rect::from_center_size(rect.left_center() + vec2(22.0, 0.0), Vec2::splat(28.0)), config);
        ui.painter().galley(egui::pos2(rect.left() + 44.0, rect.center().y - galley.size().y / 2.0), galley, color);
        let hover = if on { format!("{name} ist aktiv\n{}", config.path.display()) } else { format!("Zu {name} wechseln\n{}", config.path.display()) };
        response.on_hover_text(hover).on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn config_menu(&mut self, ui: &mut Ui) -> Option<PathBuf> {
        ui.set_width(330.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut chosen = None;
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for config in self.configs.clone() {
                let on = self.active().is_some_and(|a| a.path == config.path);
                let name = self.config_name(&config);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), egui::Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &name));
                if on || response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(rect, 6, if on { theme::button() } else { theme::boxed() });
                }
                self.config_tile(ui, egui::Rect::from_center_size(rect.left_center() + vec2(24.0, 0.0), Vec2::splat(32.0)), &config);
                let text = ui.painter().with_clip_rect(rect.with_max_x(rect.right() - 34.0));
                text.text(rect.left_center() + vec2(50.0, -8.0), egui::Align2::LEFT_CENTER, &name, egui::FontId::new(13.5, theme::semibold()), theme::STRONG);
                let path = config.path.strip_prefix(&self.game_dir).unwrap_or(&config.path).display().to_string();
                text.text(rect.left_center() + vec2(50.0, 9.0), egui::Align2::LEFT_CENTER, path, egui::FontId::proportional(11.0), theme::dim());
                if on {
                    ui.painter().text(rect.right_center() - vec2(18.0, 0.0), egui::Align2::CENTER_CENTER, icon::CHECK, egui::FontId::proportional(15.0), theme::bright());
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    chosen = Some(config.path);
                    ui.close();
                }
            }
        });
        ui.separator();
        let other = egui::Button::new(with_icon(icon::FILE, "Andere Config wählen")).frame_when_inactive(false).min_size(vec2(ui.available_width(), 32.0));
        if ui.add(other).clicked() {
            ui.close();
            chosen = self.pick_config();
        }
        chosen
    }

    pub fn pick_config(&self) -> Option<PathBuf> {
        // The configs live in the mod folders, so without one yet the game folder is the better start.
        let start = self.config_file().parent().filter(|_| self.config.is_some()).map_or_else(|| self.mods_dir(), Path::to_path_buf);
        rfd::FileDialog::new().add_filter("Config", &["cfg"]).set_directory(start).pick_file()
    }
}
