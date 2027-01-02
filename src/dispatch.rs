//! The dispatch page: the code, where the connection stands, and the log.

use super::*;

/// (glyph, when all is well). The chain runs in the order the data takes.
const LINKS: [&str; 4] = [icon::SERVER, icon::GAME, icon::PACKAGE, icon::SEND];

impl AdapterApp {
    /// Swaps the label for `done` for a moment instead of showing a separate notice.
    fn copy_button(&mut self, ui: &mut Ui, key: &'static str, label: &str, text: String, width: f32) {
        let done = matches!(self.copied, Some((k, at)) if k == key && at.elapsed() < Duration::from_millis(1500));
        let shown = if done { with_icon(icon::CHECK, "Kopiert") } else { with_icon(icon::COPY, label) };
        if ui.add_enabled(!text.is_empty(), egui::Button::new(shown).min_size(vec2(width, 32.0))).clicked() {
            self.copy(ui, key, text);
        }
    }

    fn copy(&mut self, ui: &Ui, key: &'static str, text: String) {
        ui.ctx().copy_text(text);
        self.copied = Some((key, Instant::now()));
        ui.ctx().request_repaint_after(Duration::from_millis(1600));
    }

    pub fn connection(&mut self, ui: &mut Ui) {
        self.active_mod(ui);
        if self.session.is_some() {
            self.connected(ui);
        } else {
            self.disconnected(ui);
        }
    }

    /// Dispatch shows this mod's vehicles, so it has to be the one the game runs.
    fn active_mod(&mut self, ui: &mut Ui) {
        let Some(config) = self.active().cloned() else { return };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 7, theme::boxed());
        self.config_tile(ui, egui::Rect::from_center_size(rect.left_center() + vec2(32.0, 0.0), Vec2::splat(42.0)), &config);
        let text = ui.painter().with_clip_rect(rect.shrink(8.0));
        let left = rect.left_center() + vec2(64.0, 0.0);
        text.text(left - vec2(0.0, 9.0), egui::Align2::LEFT_CENTER, self.config_name(&config), egui::FontId::new(16.0, theme::semibold()), theme::STRONG);
        let path = config.path.strip_prefix(&self.game_dir).unwrap_or(&config.path).display().to_string();
        text.text(left + vec2(0.0, 11.0), egui::Align2::LEFT_CENTER, path, egui::FontId::proportional(11.5), theme::dim());
        response.on_hover_text(format!(
            "Mod-ID {}\nIm Spiel muss dieselbe Mod laufen, sonst passen die Fahrzeuge nicht. Wechseln kannst du unten neben dem Startknopf.",
            config.mod_id
        ));
    }

    fn disconnected(&mut self, ui: &mut Ui) {
        let waiting = self.request.is_some();
        ui.horizontal(|ui| {
            let button = 170.0;
            egui::Frame::new()
                .fill(theme::field())
                .stroke(Stroke::new(1.0, theme::border()))
                .corner_radius(6)
                .inner_margin(Margin::symmetric(12, 0))
                .show(ui, |ui| {
                    ui.set_height(44.0);
                    ui.label(RichText::new(icon::LOCK).size(17.0).color(theme::dim()));
                    let field = egui::TextEdit::singleline(&mut self.pin)
                        .hint_text(RichText::new("PIN (optional)").size(14.0).color(theme::hint()))
                        .font(egui::FontId::proportional(16.0))
                        .char_limit(10)
                        .align(egui::Align2::LEFT_CENTER)
                        .frame(egui::Frame::NONE)
                        .desired_width((ui.available_width() - button - 30.0).max(60.0));
                    ui.add(field);
                });
            let size = vec2(ui.available_width(), 46.0);
            let label = |text: String| RichText::new(text).size(15.0).color(theme::ON_PRIMARY);
            if waiting {
                // Not disabled: that fades the button, and then it looks dead instead of busy.
                let turning = egui::IdSalt::new("turning");
                let busy = egui::Button::new((egui::Atom::custom(turning, Vec2::splat(18.0)), label("Code wird erstellt".into())));
                let busy = busy.sense(egui::Sense::hover()).fill(theme::PRIMARY).corner_radius(6).min_size(size).atom_ui(ui);
                if let Some(rect) = busy.rect(turning) {
                    theme::spin(ui, rect, theme::ON_PRIMARY);
                }
                return;
            }
            let request = egui::Button::new(label(with_icon(icon::CONNECT, "Code anfordern"))).fill(theme::PRIMARY).corner_radius(6).min_size(size);
            let hover = "Für einen Code fehlt noch Spielordner oder Config.";
            if ui.add_enabled(self.ready(), request).on_disabled_hover_text(hover).clicked() {
                // the .cfg may have changed since the hub started; poll_wrong_mod skips this to keep its server
                self.reload_config();
                self.request_token(None, false, None);
            }
        });
        let hint = |ui: &mut Ui, text: &str| ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme::dim())).wrap());
        hint(ui, "Einen Code braucht nur, wer das Spiel hostet. Setzt du eine PIN, kann nur disponieren, wer sie kennt.");
        ui.separator();
        self.open_dispatch(ui);
        hint(ui, "Zum Disponieren reicht der Code vom Host, den gibst du dort ein.");
    }

    /// Always there: whoever dispatches doesn't need to be the one whose game holds the code.
    fn open_dispatch(&mut self, ui: &mut Ui) {
        let (gap, browser) = (8.0, 124.0);
        let url = self.dispatch_url();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let size = vec2(ui.available_width() - browser - gap, 40.0);
            let label = RichText::new(with_icon(icon::WINDOW, "Leitstelle öffnen")).size(14.5);
            // Without a code the request for one stays the eye-catcher.
            let open = if self.session.is_some() {
                egui::Button::new(label.color(theme::ON_PRIMARY)).fill(theme::PRIMARY)
            } else {
                egui::Button::new(label)
            };
            let in_browser = egui::Button::new(with_icon(icon::OPEN, "Im Browser")).corner_radius(6).min_size(vec2(browser, 40.0));
            let hover = "In einem Fenster des Companions. Größe und Platz merkt er sich.";
            let opened = ui.add(open.corner_radius(6).min_size(size)).on_hover_text(hover).clicked().then(|| web::open(&url));
            let opened = ui.add(in_browser).on_hover_text(&url).clicked().then(|| shell_open(&url)).or(opened);
            if opened == Some(false) {
                self.fail("Die Leitstelle lässt sich nicht öffnen".into());
            }
        });
    }

    fn connected(&mut self, ui: &mut Ui) {
        // AUBLst lowercases every code it reads, so capitals are safe there and can't be
        // misread; other servers may compare as is.
        let legacy = self.session.as_ref().is_some_and(|s| matches!(s.api, Api::Legacy(_)));
        let code = if legacy { self.token.clone() } else { self.token.to_uppercase() };
        let hover = "Klicken kopiert den Code";
        let gap = 8.0;
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(vec2(width, 72.0), egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Code {code}")));
        let edge = if response.hovered() || response.has_focus() { theme::GOOD } else { theme::GOOD.gamma_multiply(0.45) };
        let field = |rect: egui::Rect, text: String, size: f32| {
            ui.painter().rect(rect, 8, theme::field(), Stroke::new(1.0, edge), egui::StrokeKind::Inside);
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::monospace(size), theme::GOOD_TEXT);
        };
        let count = code.chars().count();
        // AUBLst's four characters get a box each. Older servers may hand out longer codes,
        // those stay one grouped line.
        if count <= 8 {
            let each = (width - gap * (count as f32 - 1.0)) / count as f32;
            for (i, c) in code.chars().enumerate() {
                let left = rect.left() + i as f32 * (each + gap);
                field(egui::Rect::from_min_size(egui::pos2(left, rect.top()), vec2(each, rect.height())), c.to_string(), 40.0f32.min(each * 0.8));
            }
        } else {
            field(rect, grouped(&code), 19.0f32.min(width / count as f32 * 1.3));
        }
        if response.on_hover_text(hover).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.copy(ui, "code", self.token.clone());
        }

        ui.horizontal(|ui| {
            let (text, hover) = if self.pin.is_empty() {
                ("Ohne PIN".to_string(), "Wer den Code kennt, darf disponieren.")
            } else {
                (format!("PIN {}", self.pin), "Wer die PIN nicht kennt, kann nur zuschauen.")
            };
            ui.label(RichText::new(icon::LOCK).size(14.0).color(theme::dim()));
            ui.label(RichText::new(text).color(theme::TEXT)).on_hover_text(hover);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("Verbunden seit {}", self.connected_at)).size(12.0).color(theme::dim()));
            });
        });

        self.open_dispatch(ui);
        let url = self.dispatch_url();
        let each = (width - 2.0 * gap) / 3.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            self.copy_button(ui, "code", "Code", self.token.clone(), each);
            self.copy_button(ui, "link", "Link", url, each);
            let label = RichText::new(with_icon(icon::DISCONNECT, "Trennen")).color(theme::BAD_TEXT);
            if ui.add(egui::Button::new(label).min_size(vec2(each, 32.0))).clicked() {
                self.disconnect();
            }
        });
    }

    /// Where it stands in one line, and what the player does about it.
    pub fn next_step(&self, rows: &[StatusRow; 4]) -> (Color32, String, String) {
        let name = self.active_name().unwrap_or_else(|| "der Mod".into());
        if self.session.is_none() && !self.ready() {
            return (theme::OFF, "Nicht verbunden".into(), "Wähl zuerst den Spielordner auf der Seite Spiel und unten eine Mod.".into());
        }
        if self.session.is_none() {
            if self.request.is_some() {
                return (theme::WARN, "Code wird erstellt".into(), "Der Companion wartet auf die Leitstelle.".into());
            }
            return (theme::OFF, "Nicht verbunden".into(), "Fordere einen Code an und starte dann das Spiel.".into());
        }
        if let Some(bad) = rows.iter().find(|r| r.0 == theme::BAD) {
            return (theme::BAD, bad.3.into(), "Der Companion versucht es weiter. Mehr steht im Log.".into());
        }
        if !self.game_running {
            return (theme::WARN, "Jetzt das Spiel starten".into(), format!("Unten rechts, mit {name}."));
        }
        if rows[2].0 != theme::GOOD {
            return (theme::WARN, "Jetzt eine Runde starten".into(), "Sobald sie läuft, verbindet sich die Mod von selbst.".into());
        }
        if rows[3].0 != theme::GOOD {
            return (theme::WARN, rows[3].3.into(), rows[3].2.clone());
        }
        (theme::GOOD, "Alles verbunden".into(), "Spiel und Leitstelle tauschen Daten aus.".into())
    }

    /// Server, game, mod and commands as links of one chain: the first one that isn't
    /// green is where it hangs.
    pub fn status(&mut self, ui: &mut Ui, rows: &[StatusRow; 4]) {
        let (color, title, detail) = self.next_step(rows);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.spacing_mut().interact_size.y = 20.0;
        ui.horizontal(|ui| {
            dot(ui, color);
            ui.label(RichText::new(title).size(15.0).family(theme::semibold()).color(theme::STRONG));
        });
        ui.add(egui::Label::new(RichText::new(detail).size(12.5).color(theme::dim())).wrap());
        ui.add_space(6.0);
        const ROW: f32 = 40.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW * 4.0 - 8.0), egui::Sense::hover());
        let hangs = rows.iter().position(|r| r.0 != theme::GOOD).filter(|_| self.session.is_some());
        for (i, (color, name, value, _)) in rows.iter().enumerate() {
            let center = egui::pos2(rect.left() + 17.0, rect.top() + 17.0 + i as f32 * ROW);
            let good = *color == theme::GOOD;
            if i + 1 < rows.len() {
                let line = if good { theme::GOOD } else { theme::border() };
                ui.painter().vline(center.x, center.y + 18.0..=center.y + ROW - 18.0, Stroke::new(2.0, line));
            }
            let (fill, glyph) = if good {
                (theme::GOOD, theme::chrome())
            } else if *color == theme::BAD || hangs == Some(i) {
                (if *color == theme::BAD { theme::BAD } else { theme::WARN }, theme::chrome())
            } else {
                (theme::button(), theme::dim())
            };
            ui.painter().circle_filled(center, 16.0, fill);
            ui.painter().text(center, egui::Align2::CENTER_CENTER, LINKS[i], egui::FontId::proportional(16.0), glyph);
            let text = ui.painter().with_clip_rect(rect);
            let left = center + vec2(28.0, 0.0);
            text.text(left - vec2(0.0, 8.0), egui::Align2::LEFT_CENTER, name, egui::FontId::new(13.0, theme::semibold()), theme::STRONG);
            text.text(left + vec2(0.0, 8.0), egui::Align2::LEFT_CENTER, value, egui::FontId::proportional(12.0), theme::dim());
        }
    }

    pub fn log(&mut self, ui: &mut Ui) {
        let style = |level: Level| match level {
            Level::Info => (icon::INFO, theme::dim(), theme::TEXT),
            Level::Good => (icon::GOOD, theme::GOOD, theme::TEXT),
            Level::Warn => (icon::WARN, theme::WARN, theme::WARN_TEXT),
            Level::Bad => (icon::BAD, theme::BAD, theme::BAD_TEXT),
        };
        let bad = |level: Level| matches!(level, Level::Warn | Level::Bad);
        let shared = self.shared.clone();
        let sh = shared.lock().unwrap();
        let problems = sh.log.iter().filter(|e| bad(e.level)).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Log").size(14.5).family(theme::semibold()).color(theme::STRONG));
            ui.add_space(6.0);
            let mut view = |ui: &mut Ui, view: LogView, label: String| {
                let on = self.log_view == view;
                let text = RichText::new(label).size(12.5).color(if on { theme::STRONG } else { theme::dim() });
                let button = egui::Button::new(text).fill(if on { theme::button() } else { Color32::TRANSPARENT }).stroke(Stroke::NONE);
                if ui.add(button.corner_radius(5)).clicked() {
                    self.log_view = view;
                }
            };
            view(ui, LogView::Hub, "Companion".into());
            view(ui, LogView::Problems, if problems > 0 { format!("Probleme ({problems})") } else { "Probleme".into() });
            view(ui, LogView::Game, "Spiel".into());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let all: Vec<String> = match self.log_view {
                    LogView::Game => sh.game_log.iter().cloned().collect(),
                    LogView::Problems => sh.log.iter().filter(|e| bad(e.level)).map(|e| format!("{} {}", e.time, e.text)).collect(),
                    LogView::Hub => sh.log.iter().map(|e| format!("{} {}", e.time, e.text)).collect(),
                };
                self.copy_button(ui, "log", "Kopieren", all.join("\r\n"), 0.0);
            });
        });

        let entries: Vec<&adapter::Entry> = sh.log.iter().filter(|e| self.log_view == LogView::Hub || bad(e.level)).collect();
        let empty = match self.log_view {
            LogView::Game => sh.game_log.is_empty().then_some("Hier steht, was die Mod aus dem Spiel meldet."),
            LogView::Problems => entries.is_empty().then_some("Keine Probleme."),
            LogView::Hub => entries.is_empty().then_some("Hier steht, was der Companion gerade macht."),
        };
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 7, theme::field());
        let inner = area.shrink(6.0);
        if let Some(text) = empty {
            ui.painter().text(area.center() - vec2(0.0, 14.0), egui::Align2::CENTER_CENTER, icon::NEWS, egui::FontId::proportional(26.0), theme::border());
            ui.painter().text(area.center() + vec2(0.0, 14.0), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), theme::hint());
            ui.advance_cursor_after_rect(area);
            return;
        }
        let salt = ("log", self.log_view);
        // Where "Zum Ende" goes, from the click in the frame before.
        let end = egui::Id::unique("log_end");
        let jump = ui.ctx().data_mut(|d| d.remove_temp::<f32>(end));
        let sticky = |area: egui::ScrollArea| {
            let area = area.id_salt(salt).auto_shrink(false).stick_to_bottom(true);
            if let Some(to) = jump { area.vertical_scroll_offset(to) } else { area }
        };
        let scroll = ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            // Sticks to the newest line until the player scrolls up.
            if self.log_view == LogView::Game {
                ui.spacing_mut().item_spacing.y = 2.0;
                let height = ui.text_style_height(&egui::TextStyle::Monospace);
                sticky(egui::ScrollArea::both()).show_rows(ui, height, sh.game_log.len(), |ui, range| {
                    for line in sh.game_log.range(range) {
                        ui.add(egui::Label::new(RichText::new(line).monospace().color(theme::dim())).extend());
                    }
                })
            } else {
                sticky(egui::ScrollArea::vertical()).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
                    for entry in &entries {
                        let (glyph, mark, color) = style(entry.level);
                        let fill = if bad(entry.level) { mark.gamma_multiply(0.09) } else { Color32::TRANSPARENT };
                        egui::Frame::new().fill(fill).corner_radius(5).inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                ui.label(RichText::new(glyph).size(14.0).color(mark));
                                ui.label(RichText::new(&entry.time).size(12.5).color(theme::hint()));
                                ui.vertical(|ui| {
                                    ui.set_width(ui.available_width());
                                    ui.add(egui::Label::new(RichText::new(&entry.text).size(12.5).color(color)).wrap());
                                });
                            });
                        });
                    }
                })
            }
        });
        ui.expand_to_include_rect(area);
        let out = scroll.inner;
        let last = out.content_size.y - out.inner_rect.height();
        if last - out.state.clamped_offset().y > 24.0 {
            let rect = egui::Rect::from_center_size(egui::pos2(area.center().x, area.bottom() - 24.0), vec2(120.0, 28.0));
            if ui.put(rect, egui::Button::new(with_icon(icon::ARROW_DOWN, "Zum Ende")).corner_radius(14)).clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(end, last));
            }
        }
    }
}
