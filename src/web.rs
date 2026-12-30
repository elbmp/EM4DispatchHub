//! Dispatch and handbook in windows of the hub: `EM4DispatchHub.exe --window <url>` shows one
//! page under the hub's own title bar. Each window is a process of its own, so a page that
//! hangs doesn't take the connection to the game with it.

use std::cell::{Cell, RefCell};

use super::*;
use wry::dpi::{PhysicalPosition, PhysicalSize};

const BAR: f32 = 40.0;
/// Left around the page, because the page would swallow the mouse at the window's edges.
const RIM: f32 = 4.0;

/// Host and port of a web address, None for anything else: what a page wants opened may go to
/// ShellExecute, which would start programs as well.
fn host(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    let web = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http");
    let host = rest.split(['/', '\\', '?', '#']).next()?;
    (web && !host.is_empty()).then_some(host)
}

fn same_host(a: &str, b: &str) -> bool {
    matches!((host(a), host(b)), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
}

/// The name a window's size and place are kept under: one per page and dispatch layout.
fn place(url: &str) -> String {
    let (page, query) = url.split_once('?').unwrap_or((url, ""));
    let page = page.split('#').next().unwrap_or_default().trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let part = |start: &str| query.split(['&', '#']).find_map(|p| p.strip_prefix(start));
    let page = if part("view=") == Some("monitor") { "monitor" } else { page };
    let layout = part("workspace=").unwrap_or_default();
    format!("{page} {layout}").trim().chars().filter(|c| c.is_ascii_alphanumeric() || " -_".contains(*c)).take(80).collect()
}

/// Opens `url` in a window of the hub, or in the browser where Windows has no WebView2.
pub fn open(url: &str) -> bool {
    open_with(url, "", "", None)
}

/// Code and PIN go to the window through its environment, where no list of processes and no
/// server log shows them.
const CODE: &str = "EM4HUB_CODE";
const PIN: &str = "EM4HUB_PIN";

pub fn open_with(url: &str, code: &str, pin: &str, place: Option<desk::Place>) -> bool {
    if host(url).is_none() {
        return false;
    }
    let window = || {
        let mut hub = std::process::Command::new(std::env::current_exe().ok()?);
        hub.args(["--window", url]).args(place.map(|p| p.write()));
        // A window opened from another one doesn't inherit them.
        for (name, value) in [(CODE, code), (PIN, pin)] {
            if value.is_empty() { hub.env_remove(name) } else { hub.env(name, value) };
        }
        hub.spawn().ok()
    };
    if wry::webview_version().is_ok() && window().is_some() {
        return true;
    }
    let code = if code.is_empty() { String::new() } else { format!("{}session_token={code}", if url.contains('?') { "&" } else { "?" }) };
    shell_open(&format!("{url}{code}"))
}

/// Hands the page code and PIN as it reads them from its address, once, before it starts.
fn sign_in() -> String {
    let given = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    let Some(code) = given(CODE) else { return String::new() };
    let given = serde_json::json!({ "session_token": code, "pin": given(PIN) });
    format!(
        "try {{ if (/^http/.test(location.protocol) && !sessionStorage.getItem('hubCode')) {{ sessionStorage.setItem('hubCode', '1'); \
         const url = new URL(location.href); for (const [key, value] of Object.entries({given})) if (value) url.searchParams.set(key, value); \
         history.replaceState(null, '', url); }} }} catch {{}}"
    )
}

/// The page has the keyboard and the mouse, so it passes on F11 and a mouse at the top edge.
const EDGE: &str = "(() => { let last = 0; \
    addEventListener('keydown', (e) => { if (e.key !== 'F11') return; e.preventDefault(); if (!e.repeat) window.ipc.postMessage('{\"fullscreen\":true}'); }, true); \
    addEventListener('mousemove', (e) => { if (e.clientY > 2 || e.timeStamp - last < 300) return; last = e.timeStamp; window.ipc.postMessage('{\"top\":true}'); }, true); })();";

/// The dispatch site's own pages stay in the hub, everything else belongs in the browser.
fn open_from(home: &str, url: &str) {
    if same_host(home, url) {
        open(url);
    } else if host(url).is_some() {
        shell_open(url);
    }
}

/// What the dispatch reports for the window's bar: kind and text of each part.
type Status = Vec<(String, String)>;

/// Reads a page's message. Pages without one leave the bar as it is.
fn status(message: &serde_json::Value) -> Option<Status> {
    let list = message.get("status")?.as_array()?;
    let text = |v: &serde_json::Value, key| v.get(key)?.as_str().map(|s| s.chars().take(60).collect::<String>());
    Some(list.iter().take(3).filter_map(|v| Some((text(v, "kind")?, text(v, "text")?))).collect())
}

fn tint(kind: &str) -> Color32 {
    match kind {
        "error" => theme::BAD_TEXT,
        "warn" => theme::WARN_TEXT,
        "ok" => theme::GOOD_TEXT,
        _ => theme::dim(),
    }
}

/// The bar's gradient: the worst of what is reported, the theme's accent without a report.
fn glow(status: &Status) -> Color32 {
    let worst = ["error", "warn", "ok"].into_iter().find(|kind| status.iter().any(|(k, _)| k == kind));
    match worst {
        Some("error") => theme::BAD,
        Some("warn") => theme::WARN,
        Some(_) => theme::GOOD,
        None => theme::accent(),
    }
}

struct WebApp {
    view: wry::WebView,
    // The view uses it until it is gone, so it comes after the view.
    _context: wry::WebContext,
    title: Rc<RefCell<String>>,
    loading: Rc<Cell<bool>>,
    status: Rc<RefCell<Status>>,
    bounds: egui::Rect,
    clicks: std::sync::mpsc::Receiver<toast::Click>,
    logo: Option<egui::TextureHandle>,
    window: Option<usize>,
    /// Still to do: a window that isn't on screen yet would keep its small size.
    maximize: bool,
    /// On a full screen the bar shows until then.
    bar_until: Rc<Cell<Instant>>,
    full: bool,
    /// The address the hub's main window knows, and when it was last compared.
    told: (String, Option<Instant>),
}

impl WebApp {
    /// Pages change their address without loading, so it is looked at now and then.
    fn announce(&mut self) {
        let (Some(window), Ok(url)) = (self.window, self.view.url()) else { return };
        if self.told.1.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
            return;
        }
        self.told.1 = Some(Instant::now());
        if self.told.0 == url {
            return;
        }
        self.told.0 = url.clone();
        desk::announce(window, &url, "");
        // shortcut: the names of the layouts are read where the dispatch keeps them. If that moves, the profile only shows no name.
        let names = "(() => { try { const all = JSON.parse(localStorage.getItem('leitstelleWorkspaces:v2:last')); \
                     const id = new URLSearchParams(location.search).get('workspace'); return (all.find((w) => w.id === id) ?? all[0]).name; } catch { return ''; } })()";
        let _ = self.view.evaluate_script_with_callback(names, move |name| {
            let name = serde_json::from_str::<String>(&name).unwrap_or_default();
            desk::announce(window, &url, &name.chars().take(40).collect::<String>());
        });
    }

    fn new(cc: &eframe::CreationContext, url: &str) -> wry::Result<Self> {
        let title = Rc::new(RefCell::new(String::new()));
        let loading = Rc::new(Cell::new(true));
        let mut context = wry::WebContext::new(Some(window::data_dir().join("Browser")));
        let (shown, ctx) = (title.clone(), cc.egui_ctx.clone());
        let reported = Rc::new(RefCell::new(Status::new()));
        let (busy, stale, busy_ctx) = (loading.clone(), reported.clone(), cc.egui_ctx.clone());
        let (told, told_ctx, own) = (reported.clone(), cc.egui_ctx.clone(), cc.winit_window().cloned());
        let (toasts, clicks) = toast::Toasts::new(&cc.egui_ctx);
        let toasts = Rc::new(toasts);
        let old = toasts.clone();
        let bar_until = Rc::new(Cell::new(Instant::now()));
        let until = bar_until.clone();
        let (home, start) = (url.to_string(), url.to_string());
        let bg = theme::bg();
        let view = wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_url(url)
            .with_initialization_script(format!("{}\n{EDGE}", sign_in()))
            // Without it the window flashes white until the page has loaded.
            .with_background_color((bg.r(), bg.g(), bg.b(), 255))
            .with_hotkeys_zoom(true)
            .with_document_title_changed_handler(move |title| {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
                *shown.borrow_mut() = title;
                ctx.request_repaint();
            })
            .with_on_page_load_handler(move |event, _| {
                busy.set(matches!(event, wry::PageLoadEvent::Started));
                if busy.get() {
                    stale.borrow_mut().clear();
                    old.clear();
                }
                busy_ctx.request_repaint();
            })
            .with_ipc_handler(move |request| {
                let Ok(message) = serde_json::from_str::<serde_json::Value>(request.body()) else { return };
                if let Some(status) = status(&message) {
                    *told.borrow_mut() = status;
                    told_ctx.request_repaint();
                    if let Some(window) = &own {
                        window::mark_dispatch(window);
                    }
                }
                if message.get("fullscreen").is_some() {
                    window::toggle_full_screen(&told_ctx);
                }
                if message.get("top").is_some() {
                    until.set(Instant::now() + Duration::from_secs(1));
                    told_ctx.request_repaint();
                }
                // Whoever has another dispatch window in front sees it there.
                if message.get("notify").is_none() || !window::dispatch_in_front() {
                    toasts.handle(&message);
                }
                // A click on a desktop message; egui doesn't run while the window is minimized.
                if message.get("focus").is_some()
                    && let Some(window) = &own
                {
                    window.set_minimized(false);
                    window.focus_window();
                }
            })
            // The dispatch asks once its own switch for desktop messages is turned on.
            .with_permission_handler(|kind| match kind {
                wry::PermissionKind::Notifications => wry::PermissionResponse::Allow,
                _ => wry::PermissionResponse::Default,
            })
            .with_navigation_handler(move |to| {
                let stays = same_host(&start, &to) || to == "about:blank";
                if !stays {
                    open_from(&start, &to);
                }
                stays
            })
            .with_new_window_req_handler(move |to, _| {
                open_from(&home, &to);
                wry::NewWindowResponse::Deny
            })
            .build_as_child(cc)?;
        let logo = image::load_from_memory(LOGO).ok().map(|i| {
            let i = i.resize(64, 64, image::imageops::FilterType::Triangle).to_rgba8();
            let size = [i.width() as usize, i.height() as usize];
            cc.egui_ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied(size, &i), egui::TextureOptions::LINEAR)
        });
        Ok(WebApp { view, _context: context, title, loading, status: reported, bounds: egui::Rect::NOTHING, clicks, logo, window: window::handle(cc), maximize: false, bar_until, full: false, told: Default::default() })
    }

    fn bar(&self, ui: &mut Ui, frame: &eframe::Frame) {
        let bar = ui.max_rect();
        let status = self.status.borrow();
        let glow = glow(&status);
        shade(ui, bar, true, &[(0.0, glow.gamma_multiply(0.28)), (0.45, glow.gamma_multiply(0.0))]);
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, theme::border()));
        window::drag(ui, frame);
        let rest = window::buttons(ui, bar.with_max_y(bar.bottom() - 1.0));
        let row = |rect, layout| egui::UiBuilder::new().max_rect(rect).layout(layout);
        ui.scope_builder(row(rest, Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(8.0);
            ui.painter().vline(ui.cursor().right(), rest.shrink(12.0).y_range(), Stroke::new(1.0, theme::border()));
            ui.add_space(8.0);
            // The page covers whatever hangs below the bar, so a button's name shows inside it.
            let mut hint = None;
            let mut tool = |ui: &mut Ui, glyph, name| {
                let button = window::button(ui, glyph, name);
                if button.hovered() || button.has_focus() {
                    hint = Some(name);
                }
                button.clicked()
            };
            if tool(ui, icon::OPEN, "Im Browser öffnen")
                && let Ok(url) = self.view.url()
            {
                open_in_browser(&url);
            }
            if tool(ui, icon::REFRESH, "Neu laden") && self.view.reload().is_ok() {
                self.loading.set(true);
            }
            if tool(ui, icon::BACK, "Zurück") {
                let _ = self.view.evaluate_script("history.back()");
            }
            let screen = window::full_screen(ui.ctx());
            if tool(ui, icon::FULL_SCREEN, if screen { "Vollbild beenden (F11)" } else { "Vollbild (F11)" }) {
                window::toggle_full_screen(ui.ctx());
            }
            if let Some(hint) = hint.or(screen.then_some("F11 beendet das Vollbild")) {
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(hint).size(12.0).color(theme::dim())).selectable(false));
            }
            let left = egui::Rect::from_min_max(bar.min + vec2(12.0, 0.0), egui::pos2(ui.cursor().right() - 10.0, rest.bottom()));
            ui.scope_builder(row(left, Layout::left_to_right(Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if let Some(logo) = &self.logo {
                    ui.add(egui::Image::from_texture((logo.id(), Vec2::splat(22.0))));
                }
                let title = RichText::new(self.title.borrow().as_str()).size(13.5).family(theme::semibold()).color(theme::STRONG);
                ui.scope(|ui| {
                    // A long title gives way to the status, not the other way round.
                    ui.set_max_width((ui.available_width() - 150.0 * status.len() as f32).max(60.0));
                    ui.add(egui::Label::new(title).selectable(false).truncate());
                });
                for (kind, text) in status.iter() {
                    let mark = pill(ui.painter(), ui.cursor().left_center(), egui::Align2::LEFT_CENTER, text, tint(kind));
                    ui.advance_cursor_after_rect(mark);
                }
                let url = self.view.url().unwrap_or_default();
                ui.add(egui::Label::new(RichText::new(host(&url).unwrap_or_default()).size(12.0).color(theme::hint())).selectable(false).truncate());
            });
        });
        if self.loading.get() {
            let at = season::motion(ui.ctx(), 0.033).map_or(0.35, |time| (time * 0.8).fract() as f32 * 1.3 - 0.3);
            let (from, to) = (at.max(0.0), (at + 0.3).min(1.0));
            let strip = egui::Rect::from_x_y_ranges(bar.left() + bar.width() * from..=bar.left() + bar.width() * to, bar.bottom() - 2.0..=bar.bottom());
            ui.painter().rect_filled(strip, 0, theme::bright());
        }
    }

    /// Windows places the page itself, in pixels of the screen.
    fn fit(&mut self, ctx: &egui::Context, area: egui::Rect) {
        let area = area * ctx.pixels_per_point();
        if area == self.bounds || area.width() < 1.0 || area.height() < 1.0 {
            return;
        }
        let position = PhysicalPosition::new(area.left().round() as i32, area.top().round() as i32);
        let size = PhysicalSize::new(area.width().round() as u32, area.height().round() as u32);
        if self.view.set_bounds(wry::Rect { position: position.into(), size: size.into() }).is_ok() {
            self.bounds = area;
        }
    }
}

fn open_in_browser(url: &str) {
    if host(url).is_some() {
        shell_open(url);
    }
}

impl eframe::App for WebApp {
    /// Unlike `ui` this also runs while the window is minimized.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.announce();
        if self.maximize {
            self.maximize = !self.window.is_some_and(window::visible);
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!self.maximize));
            ctx.request_repaint();
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        for (tag, action) in self.clicks.try_iter() {
            let click = serde_json::json!({ "tag": tag, "action": action });
            let _ = self.view.evaluate_script(&format!("window.dispatchEvent(new CustomEvent('hub-toast', {{ detail: {click} }}))"));
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let screen = window::full_screen(&ctx);
        let full = screen || ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            window::toggle_full_screen(&ctx);
        }
        let now = Instant::now();
        if screen != self.full {
            self.full = screen;
            // winit leaves the top row to Windows for the shadow, and a mouse there would reach neither the page nor the bar.
            if screen && let Some(id) = self.window && let Some(at) = window::place(id, std::process::id()) {
                let [x, y, w, h] = at.area;
                window::put(id, [x, y - 1, w, h]);
            }
            self.bar_until.set(now + Duration::from_secs(4));
        } else if ctx.pointer_hover_pos().is_some_and(|at| at.y < BAR) {
            self.bar_until.set(self.bar_until.get().max(now + Duration::from_secs(1)));
        }
        let rest = self.bar_until.get().saturating_duration_since(now);
        let shown = !screen || !rest.is_zero();
        if screen && shown {
            ctx.request_repaint_after(rest);
        }
        let whole = ui.max_rect();
        if shown {
            let bar = egui::Frame::new().fill(theme::chrome());
            egui::Panel::top("bar").frame(bar).exact_size(BAR).show_separator_line(false).show(ui, |ui| self.bar(ui, frame));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::chrome())).show(ui, |ui| {
            let mut area = ui.max_rect();
            if !full {
                area = egui::Rect::from_min_max(area.min + vec2(RIM, 0.0), area.max - Vec2::splat(RIM));
            }
            if screen {
                // Pushed down with its size kept, so the page doesn't lay itself out again for the bar.
                area = whole.translate(vec2(0.0, if shown { BAR } else { 0.0 }));
            }
            self.fit(&ctx, area);
        });
        window::edges(&ctx, frame);
        // Coming back to the window lands on the title bar; typing is meant for the page.
        // Not while the button is down: losing the focus then would end a drag of the window.
        if ctx.input(|i| !i.pointer.any_down() && (i.focused && i.pointer.any_released() || i.events.contains(&egui::Event::WindowFocused(true)))) {
            let _ = self.view.focus();
        }
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

pub fn run(url: &str, at: Option<desk::Place>) -> eframe::Result {
    if host(url).is_none() {
        return Ok(());
    }
    let config = adapter::beside_exe(&read_setting(REG_CONFIG, ""));
    let elbstadt = config_mod_id(&config).is_some_and(|id| SUBMOD_IDS.contains(&id.as_str()));
    // A profile says where its windows go. Under a name that is never saved, nothing remembered gets in the way.
    let name = if at.is_some() { "profil".into() } else { place(url) };
    let mut options = window::options(&name, "EM4 Dispatch Hub", [1280.0, 800.0], [420.0, 320.0]);
    options.persist_window = at.is_none();
    let shown = eframe::run_native(
        "EM4 Dispatch Hub",
        options,
        Box::new(|cc| {
            window::style(&cc.egui_ctx);
            theme::use_palette(&cc.egui_ctx, if elbstadt { theme::ELBSTADT } else { theme::NEUTRAL });
            if let (Some(at), Some(window)) = (at, window::handle(cc)) {
                window::put(window, at.area);
            }
            let mut app = WebApp::new(cc, url)?;
            app.maximize = at.is_some_and(|at| at.max);
            Ok(Box::new(app))
        }),
    );
    desk::withdraw();
    if let Err(e) = &shown {
        log_error(&format!("Fenster für {}: {e}", place(url)));
        shell_open(url);
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_takes_the_color_of_the_worst_status() {
        let read = |text: &str| status(&serde_json::from_str(text).unwrap());
        let ok = read(r#"{"status":[{"kind":"ok","text":"Verbunden"}]}"#).unwrap();
        assert_eq!((ok.len(), glow(&ok)), (1, theme::GOOD));
        let mixed = read(r#"{"status":[{"kind":"ok","text":"Spiel"},{"kind":"error","text":"Nicht verbunden"},{"kind":7}]}"#).unwrap();
        assert_eq!((mixed.len(), glow(&mixed)), (2, theme::BAD));
        assert_eq!(glow(&read(r#"{"status":[{"kind":"off","text":"Keine Sitzung"}]}"#).unwrap()), theme::accent());
        assert!(read(r#"{"focus":true}"#).is_none());
        assert!(read(r#"{"status":"ok"}"#).is_none());
    }

    #[test]
    fn only_pages_of_the_same_site_stay_in_the_hub() {
        let home = "https://game.aublst.de/frontend?session_token=ab";
        assert!(same_host(home, "https://game.aublst.de/monitor?wache=1"));
        assert!(same_host("http://game.aublst.de/frontend", home), "a redirect to https stays");
        assert!(!same_host(home, "https://game.aublst.de.example.com/"));
        assert!(!same_host(home, "https://game.aublst.de@example.com/"));
        assert!(!same_host("http://localhost:8080/", "http://localhost:9090/"));
        for no in ["file:///C:/Windows/System32/calc.exe", "steam://run/1", r"C:\Windows\calc.exe", "ms-settings:", "https://", ""] {
            assert_eq!(host(no), None, "{no}");
        }
    }

    #[test]
    fn every_page_and_layout_keeps_its_own_place() {
        assert_eq!(place("https://game.aublst.de/frontend?session_token=ab12"), "frontend");
        assert_eq!(place("https://game.aublst.de/frontend?session_token=ab&workspace=funkmonitor&workspace_layout=%7B%7D"), "frontend funkmonitor");
        assert_eq!(place("https://game.aublst.de/handbuch/#wachen"), "handbuch");
        assert_eq!(place("https://game.aublst.de/frontend?view=monitor"), "monitor");
        assert_eq!(place("https://game.aublst.de/monitor?workspace=..%2F..%5Cx"), "monitor 2F5Cx", "no way out of the folder");
    }
}
