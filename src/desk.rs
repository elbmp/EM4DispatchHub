//! The dispatch's windows on the player's screens: which are open, and profiles that put a
//! set of them back where they stood.

use super::*;

const MOST: usize = 12;

/// Where a window stands, in pixels over all screens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub area: [i32; 4],
    pub max: bool,
}

impl Place {
    /// "x,y,width,height" and ",max", as `--window` takes it.
    pub fn read(text: &str) -> Option<Place> {
        let (numbers, max) = text.strip_suffix(",max").map_or((text, false), |t| (t, true));
        let area: Vec<i32> = numbers.split(',').map(str::parse).collect::<Result<_, _>>().ok()?;
        let area: [i32; 4] = area.try_into().ok()?;
        (area[2] > 0 && area[3] > 0).then_some(Place { area, max })
    }

    pub fn write(&self) -> String {
        let [x, y, w, h] = self.area;
        format!("{x},{y},{w},{h}{}", if self.max { ",max" } else { "" })
    }

    fn center(&self) -> (i32, i32) {
        let [x, y, w, h] = self.area;
        (x + w / 2, y + h / 2)
    }
}

/// One of the dispatch's pages, without the server and without code or PIN.
#[derive(Clone, Debug, PartialEq)]
struct Page {
    monitor: bool,
    /// The layout or the stations, as in the address.
    query: String,
}

impl Page {
    /// None for a page that isn't the dispatch's, such as the handbook.
    fn of(site: &str, url: &str) -> Option<Page> {
        let address = |url: &str| {
            let rest = url.split_once("://")?.1;
            let rest = rest.split('#').next()?;
            let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
            Some((path.to_ascii_lowercase(), query.to_string()))
        };
        let (home, _) = address(site)?;
        let (path, query) = address(url)?;
        let parts: Vec<&str> = query.split('&').filter(|p| !p.is_empty()).collect();
        let monitor = match path.strip_prefix(home.trim_end_matches('/'))?.trim_matches('/') {
            "monitor" | "frontend/monitor" => true,
            "" | "index.html" | "frontend" => parts.iter().any(|p| matches!(*p, "view=monitor" | "monitor=1")),
            _ => return None,
        };
        let keep = |p: &&str| p.starts_with("workspace=") || p.starts_with("wache=");
        Some(Page { monitor, query: parts.into_iter().filter(keep).collect::<Vec<_>>().join("&") })
    }

    fn url(&self, site: &str) -> String {
        let parts: Vec<&str> = [if self.monitor { "view=monitor" } else { "" }, &self.query].into_iter().filter(|p| !p.is_empty()).collect();
        let mark = if parts.is_empty() { "" } else { "?" };
        format!("{site}frontend{mark}{}", parts.join("&"))
    }

    fn name(&self, view: &str) -> String {
        if !self.monitor {
            return if view.is_empty() { "Leitstelle".into() } else { format!("Leitstelle, {view}") };
        }
        let stations = self.query.split('&').find_map(|p| p.strip_prefix("wache=")).unwrap_or_default().to_ascii_uppercase().replace("%2C", ",");
        let numbers: Vec<&str> = stations.split(',').filter(|s| s.parse::<u8>().is_ok()).collect();
        match numbers.as_slice() {
            [] if stations.contains("RD") => "Alarmmonitor, Rettungsdienst".into(),
            [] => "Alarmmonitor".into(),
            numbers => format!("Alarmmonitor, Wache {}", numbers.join(", ")),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Window {
    page: Page,
    /// The layout's name, only to show.
    view: String,
    place: Place,
}

#[derive(Clone, Debug, PartialEq)]
struct Profile {
    name: String,
    /// The screens it was saved on, to say where its windows stand.
    screens: Vec<[i32; 4]>,
    windows: Vec<Window>,
}

fn area(v: &Value) -> Option<[i32; 4]> {
    let list: Vec<i32> = v.as_array()?.iter().map(|n| n.as_i64().and_then(|n| i32::try_from(n).ok())).collect::<Option<_>>()?;
    list.try_into().ok()
}

impl Profile {
    fn read(v: &Value) -> Option<Profile> {
        let window = |v: &Value| {
            let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
            let place = Place::read(v["place"].as_str()?)?;
            Some(Window { page: Page { monitor: v["monitor"].as_bool()?, query: text("query") }, view: text("view"), place })
        };
        Some(Profile {
            name: v["name"].as_str()?.to_string(),
            screens: v["screens"].as_array()?.iter().filter_map(area).collect(),
            windows: v["windows"].as_array()?.iter().filter_map(window).take(MOST).collect(),
        })
    }

    fn write(&self) -> Value {
        let windows: Vec<Value> = self.windows.iter().map(|w| serde_json::json!({"monitor": w.page.monitor, "query": w.page.query, "view": w.view, "place": w.place.write()})).collect();
        serde_json::json!({"name": self.name, "screens": self.screens, "windows": windows})
    }
}

/// Which of the screens it stands on; nothing if there is only one.
fn side(screens: &[[i32; 4]], place: &Place) -> String {
    let (cx, cy) = place.center();
    let on = screens.iter().position(|[x, y, w, h]| (*x..x + w).contains(&cx) && (*y..y + h).contains(&cy));
    match (screens.len(), on) {
        (0 | 1, _) | (_, None) => String::new(),
        (2, Some(i)) => ["links", "rechts"][i].into(),
        (3, Some(i)) => ["links", "Mitte", "rechts"][i].into(),
        (_, Some(i)) => format!("Bildschirm {}", i + 1),
    }
}

/// "2 × Leitstelle Mitte, Alarmmonitor rechts"
fn sum(profile: &Profile) -> String {
    let mut groups: Vec<(String, usize)> = Vec::new();
    for w in &profile.windows {
        let name = if w.page.monitor { "Alarmmonitor" } else { "Leitstelle" };
        let text = format!("{name} {}", side(&profile.screens, &w.place)).trim_end().to_string();
        match groups.iter_mut().find(|g| g.0 == text) {
            Some(group) => group.1 += 1,
            None => groups.push((text, 1)),
        }
    }
    groups.into_iter().map(|(text, n)| if n > 1 { format!("{n} × {text}") } else { text }).collect::<Vec<_>>().join(", ")
}

/// An open window tells the hub's main window its address here, in a file per process.
fn list() -> PathBuf {
    window::data_dir().join("Fenster").join("offen")
}

pub fn announce(window: usize, url: &str, view: &str) {
    let _ = std::fs::create_dir_all(list());
    let text = serde_json::json!({"window": window, "url": url, "view": view}).to_string();
    let _ = std::fs::write(list().join(format!("{}.json", std::process::id())), text);
}

pub fn withdraw() {
    let _ = std::fs::remove_file(list().join(format!("{}.json", std::process::id())));
}

struct Open {
    handle: usize,
    window: Window,
}

fn open_windows(site: &str) -> Vec<Open> {
    let Ok(files) = std::fs::read_dir(list()) else { return Vec::new() };
    let mut open = Vec::new();
    for file in files.flatten().map(|f| f.path()) {
        let Some(pid) = file.file_stem().and_then(|s| s.to_str()?.parse::<u32>().ok()) else { continue };
        let Some(v) = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { continue };
        let handle = v["window"].as_u64().unwrap_or_default() as usize;
        // Left behind by a window that was killed.
        let Some(place) = window::place(handle, pid) else {
            let _ = std::fs::remove_file(&file);
            continue;
        };
        let Some(page) = Page::of(site, v["url"].as_str().unwrap_or_default()) else { continue };
        open.push(Open { handle, window: Window { page, view: v["view"].as_str().unwrap_or_default().to_string(), place } });
    }
    open.sort_by_key(|o| (o.window.page.monitor, o.window.place.area));
    open.truncate(MOST);
    open
}

enum Form {
    /// The open windows under a new name, or a new name for a profile.
    Name(String, Option<usize>),
    /// Asks for the host's code before profile `.0` opens.
    Code(usize, String, String),
}

#[derive(Default)]
pub struct Desk {
    profiles: Vec<Profile>,
    form: Option<Form>,
    /// The form was opened in this frame and takes the keyboard.
    fresh: bool,
    open: Vec<Open>,
    looked: Option<Instant>,
}

impl Desk {
    pub fn load() -> Desk {
        let saved = serde_json::from_str::<Value>(&read_setting(REG_PROFILES, "[]")).unwrap_or_default();
        Desk { profiles: saved.as_array().map(|l| l.iter().filter_map(Profile::read).collect()).unwrap_or_default(), ..Default::default() }
    }

    fn save(&self) {
        let list: Vec<Value> = self.profiles.iter().map(Profile::write).collect();
        write_setting(REG_PROFILES, &Value::from(list).to_string());
    }

    fn ask(&mut self, form: Form) {
        (self.form, self.fresh) = (Some(form), true);
    }

    fn look(&mut self, site: &str) {
        self.open = open_windows(site);
        self.looked = Some(Instant::now());
    }
}

enum Do {
    Open(usize),
    Replace(usize),
    Rename(usize),
    Delete(usize),
}

impl AdapterApp {
    /// Opens a page of the dispatch in a window of its own, with code and PIN already in it.
    fn open_page(&self, page: &Page, place: Option<Place>, code: &str, pin: &str) -> bool {
        web::open_with(&page.url(&self.site()), code, if page.monitor { "" } else { pin }, place)
    }

    fn open_profile(&mut self, i: usize, code: &str, pin: &str) {
        let Some(profile) = self.desk.profiles.get(i).cloned() else { return };
        self.desk.look(&self.site());
        for old in &self.desk.open {
            window::close(old.handle);
        }
        for w in &profile.windows {
            if !self.open_page(&w.page, Some(w.place), code, pin) {
                return self.fail("Die Leitstelle lässt sich nicht öffnen".into());
            }
        }
        self.note(Level::Info, &format!("Profil {} geöffnet", profile.name));
    }

    pub fn windows(&mut self, ui: &mut Ui) {
        if self.desk.looked.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.desk.look(&self.site());
        }
        if self.desk.form.is_some() {
            return self.form(ui);
        }
        let connected = self.session.is_some();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Fenster").size(14.5).family(theme::semibold()).color(theme::STRONG));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let save = ui.add_enabled(!self.desk.open.is_empty(), egui::Button::new(with_icon(icon::SAVE, "Als Profil speichern")));
                let hover = "Merkt sich, welche Fenster offen sind und wo sie stehen.";
                if save.on_hover_text(hover).on_disabled_hover_text("Öffne zuerst die Fenster und stell sie hin, wie du sie willst.").clicked() {
                    self.desk.ask(Form::Name(String::new(), None));
                }
                let monitor = ui.button(with_icon(icon::MONITOR, "Alarmmonitor"));
                let page = Page { monitor: true, query: String::new() };
                if monitor.on_hover_text("Öffnet den Alarmmonitor der Wachen in einem eigenen Fenster.").clicked() && !self.open_page(&page, None, &self.token, "") {
                    self.fail("Der Alarmmonitor lässt sich nicht öffnen".into());
                }
            });
        });
        if self.desk.profiles.is_empty() {
            let text = "Stell Leitstelle und Alarmmonitor hin, wie du sie brauchst, und speichere das als Profil. Ein Klick öffnet später alles wieder an seinem Platz.";
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme::dim())).wrap());
        }
        let mut chosen = None;
        egui::ScrollArea::vertical().id_salt("profiles").max_height(174.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, profile) in self.desk.profiles.iter().enumerate() {
                chosen = row(ui, i, profile, !self.desk.open.is_empty()).or(chosen.take());
            }
        });
        match chosen {
            Some(Do::Open(i)) if connected => {
                let (code, pin) = (self.token.clone(), self.pin.clone());
                self.open_profile(i, &code, &pin);
            }
            Some(Do::Open(i)) => self.desk.ask(Form::Code(i, String::new(), String::new())),
            Some(Do::Replace(i)) => {
                self.desk.look(&self.site());
                self.desk.profiles[i].windows = self.desk.open.iter().map(|o| o.window.clone()).collect();
                self.desk.profiles[i].screens = window::screens();
                self.desk.save();
            }
            Some(Do::Rename(i)) => {
                let name = self.desk.profiles[i].name.clone();
                self.desk.ask(Form::Name(name, Some(i)));
            }
            Some(Do::Delete(i)) => {
                self.desk.profiles.remove(i);
                self.desk.save();
            }
            None => {}
        }
    }

    fn form(&mut self, ui: &mut Ui) {
        let Some(mut form) = self.desk.form.take() else { return };
        let fresh = std::mem::take(&mut self.desk.fresh);
        let field = |ui: &mut Ui, text: &mut String, hint: &str, most: usize, width: f32| {
            let edit = egui::TextEdit::singleline(text).hint_text(RichText::new(hint).color(theme::hint())).font(egui::FontId::proportional(15.0));
            ui.add(edit.char_limit(most).margin(Margin::symmetric(10, 9)).desired_width(width))
        };
        let title = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).size(14.5).family(theme::semibold()).color(theme::STRONG));
        let small = |text: String| egui::Label::new(RichText::new(text).size(12.5).color(theme::dim())).wrap();
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let (mut yes, mut bare, mut no) = (false, false, ui.input(|i| i.key_pressed(egui::Key::Escape)));
        let main = |ui: &mut Ui, on: bool, text: &str, width: f32| {
            let label = RichText::new(text).size(14.0).color(theme::ON_PRIMARY);
            ui.add_enabled(on, egui::Button::new(label).fill(theme::PRIMARY).corner_radius(6).min_size(vec2(width, 36.0))).clicked()
        };
        let other = |ui: &mut Ui, text: &str| ui.add(egui::Button::new(text).corner_radius(6).min_size(vec2(110.0, 36.0))).clicked();
        match &mut form {
            Form::Name(name, which) => {
                title(ui, if which.is_some() { "Profil umbenennen" } else { "Profil speichern" });
                let edit = field(ui, name, "Name, z. B. Zwei Bildschirme", 30, ui.available_width());
                if fresh {
                    edit.request_focus();
                }
                if which.is_none() {
                    let screens = window::screens();
                    for w in self.desk.open.iter().map(|o| &o.window) {
                        ui.horizontal(|ui| {
                            ui.set_height(20.0);
                            ui.label(RichText::new(if w.page.monitor { icon::MONITOR } else { icon::WINDOW }).size(16.0).color(theme::dim()));
                            ui.label(RichText::new(w.page.name(&w.view)).size(13.0));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let max = if w.place.max { "maximiert" } else { "" };
                                let at = [side(&screens, &w.place).as_str(), max].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ");
                                ui.label(RichText::new(at).size(12.0).color(theme::dim()));
                            });
                        });
                    }
                }
                let ready = !name.trim().is_empty() && (which.is_some() || !self.desk.open.is_empty());
                ui.horizontal(|ui| {
                    let width = ui.available_width() - 118.0;
                    yes = main(ui, ready, "Speichern", width) || enter && ready;
                    no |= other(ui, "Abbrechen");
                });
            }
            Form::Code(i, code, pin) => {
                title(ui, &format!("{} öffnen", self.desk.profiles[*i].name));
                ui.add(small("Gib den Code vom Host ein. Er gilt für alle Fenster und wird nicht im Profil gespeichert.".into()));
                ui.horizontal(|ui| {
                    let half = (ui.available_width() - 8.0) / 2.0;
                    let edit = field(ui, code, "Code", 40, half);
                    if fresh {
                        edit.request_focus();
                    }
                    field(ui, pin, "PIN, falls nötig", 10, half);
                });
                let ready = !code.trim().is_empty();
                ui.horizontal(|ui| {
                    let width = ui.available_width() - 2.0 * 118.0;
                    yes = main(ui, ready, "Öffnen", width) || enter && ready;
                    bare = other(ui, "Ohne Code");
                    no |= other(ui, "Abbrechen");
                });
            }
        }
        if no {
            return;
        }
        match form {
            Form::Name(name, which) if yes => {
                let name = name.trim().to_string();
                match which {
                    Some(i) => self.desk.profiles[i].name = name,
                    None => {
                        self.desk.look(&self.site());
                        let windows = self.desk.open.iter().map(|o| o.window.clone()).collect();
                        self.desk.profiles.push(Profile { name, screens: window::screens(), windows });
                    }
                }
                self.desk.save();
            }
            Form::Code(i, code, pin) if yes => self.open_profile(i, code.trim(), pin.trim()),
            Form::Code(i, ..) if bare => self.open_profile(i, "", ""),
            form => self.desk.form = Some(form),
        }
    }
}

fn row(ui: &mut Ui, i: usize, profile: &Profile, replace: bool) -> Option<Do> {
    let mut chosen = None;
    egui::Frame::new().fill(theme::boxed()).corner_radius(7).inner_margin(Margin { left: 12, right: 6, top: 8, bottom: 8 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.set_width(ui.available_width());
            ui.label(RichText::new(icon::WINDOW).size(20.0).color(theme::dim()));
            ui.add_space(2.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = ui.add(egui::Button::new(RichText::new(icon::MORE).size(17.0)).frame_when_inactive(false).min_size(vec2(30.0, 32.0)));
                more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Mehr zu {}", profile.name)));
                egui::Popup::menu(&more).align(egui::RectAlign::BOTTOM_END).show(|ui| {
                    ui.set_width(250.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut item = |ui: &mut Ui, on: bool, label: RichText, what: Do| {
                        let item = egui::Button::new(label).frame_when_inactive(false).min_size(vec2(250.0, 32.0));
                        if ui.add_enabled(on, item).clicked() {
                            chosen = Some(what);
                            ui.close();
                        }
                    };
                    item(ui, replace, RichText::new(with_icon(icon::SAVE, "Mit offenen Fenstern ersetzen")), Do::Replace(i));
                    item(ui, true, RichText::new(with_icon(icon::PENCIL, "Umbenennen")), Do::Rename(i));
                    item(ui, true, RichText::new(with_icon(icon::TRASH, "Löschen")).color(theme::BAD_TEXT), Do::Delete(i));
                });
                if ui.add(egui::Button::new("Öffnen").min_size(vec2(76.0, 32.0))).clicked() {
                    chosen = Some(Do::Open(i));
                }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.spacing_mut().interact_size.y = 0.0;
                    let line = |text: RichText| egui::Label::new(text).truncate().selectable(false);
                    ui.add(line(RichText::new(&profile.name).size(13.5).family(theme::semibold()).color(theme::STRONG)));
                    ui.add(line(RichText::new(sum(profile)).size(12.0).color(theme::dim())));
                });
            });
        });
    });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "https://game.aublst.de/";

    #[test]
    fn a_profile_keeps_pages_and_places_but_no_code() {
        let page = |url: &str| Page::of(SITE, url);
        let map = page("https://game.aublst.de/?session_token=7kq2&pin=1234&workspace=ansicht-x&workspace_data=%7B%7D#a").unwrap();
        assert_eq!(map, Page { monitor: false, query: "workspace=ansicht-x".into() });
        assert_eq!(map.url(SITE), "https://game.aublst.de/frontend?workspace=ansicht-x");
        let monitor = page("https://GAME.aublst.de/monitor?session_token=7kq2&wache=1%2C2").unwrap();
        assert_eq!(monitor.name(""), "Alarmmonitor, Wache 1, 2");
        assert_eq!(page(&monitor.url(SITE)), Some(monitor.clone()));
        assert_eq!(Page::of("https://x.de/lst/", "https://x.de/lst/frontend").map(|p| p.url("https://x.de/lst/")), Some("https://x.de/lst/frontend".into()));
        for other in ["https://game.aublst.de/handbuch/", "https://example.com/", "https://game.aublst.de.example.com/", "about:blank"] {
            assert_eq!(page(other), None, "{other}");
        }

        let windows = vec![
            Window { page: map, view: "Karte".into(), place: Place { area: [-1920, 0, 1600, 900], max: true } },
            Window { page: monitor, view: String::new(), place: Place { area: [960, 0, 960, 1080], max: false } },
        ];
        let profile = Profile { name: "Zwei \"Bildschirme\"".into(), screens: vec![[-1920, 0, 1920, 1080], [0, 0, 1920, 1080]], windows };
        let text = profile.write().to_string();
        assert!(!text.contains("7kq2") && !text.contains("1234"), "{text}");
        assert_eq!(Profile::read(&serde_json::from_str(&text).unwrap()), Some(profile.clone()));
        assert_eq!(sum(&profile), "Leitstelle links, Alarmmonitor rechts");
        let one = Profile { screens: vec![[-1920, 0, 3840, 1080]], windows: vec![profile.windows[0].clone(); 2], ..profile };
        assert_eq!(sum(&one), "2 × Leitstelle");
    }

    #[test]
    fn a_place_survives_the_command_line() {
        for place in [Place { area: [-1920, 12, 800, 600], max: false }, Place { area: [0, 0, 1, 1], max: true }] {
            assert_eq!(Place::read(&place.write()), Some(place));
        }
        for bad in ["", "1,2,3", "1,2,0,4", "1,2,3,4,5", "a,b,c,d"] {
            assert_eq!(Place::read(bad), None, "{bad}");
        }
    }
}
