//! Dispatch and handbook in windows of the hub: `EM4DispatchHub.exe --window <url>` shows one
//! page under the hub's own title bar. Each window is a process of its own, so a page that
//! hangs doesn't take the connection to the game with it.

use std::cell::RefCell;

use super::*;
use wry::dpi::{PhysicalPosition, PhysicalSize};

const BAR: f32 = 38.0;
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
    let layout = query.split(['&', '#']).find_map(|p| p.strip_prefix("workspace=")).unwrap_or_default();
    format!("{page} {layout}").trim().chars().filter(|c| c.is_ascii_alphanumeric() || " -_".contains(*c)).take(80).collect()
}

/// Opens `url` in a window of the hub, or in the browser where Windows has no WebView2.
pub fn open(url: &str) -> bool {
    if host(url).is_none() {
        return false;
    }
    let window = || std::process::Command::new(std::env::current_exe().ok()?).args(["--window", url]).spawn().ok();
    (wry::webview_version().is_ok() && window().is_some()) || shell_open(url)
}

/// The dispatch site's own pages stay in the hub, everything else belongs in the browser.
fn open_from(home: &str, url: &str) {
    if same_host(home, url) {
        open(url);
    } else if host(url).is_some() {
        shell_open(url);
    }
}

struct WebApp {
    view: wry::WebView,
    // The view uses it until it is gone, so it comes after the view.
    _context: wry::WebContext,
    title: Rc<RefCell<String>>,
    bounds: egui::Rect,
    logo: Option<egui::TextureHandle>,
}

impl WebApp {
    fn new(cc: &eframe::CreationContext, url: &str) -> wry::Result<Self> {
        let title = Rc::new(RefCell::new(String::new()));
        let mut context = wry::WebContext::new(Some(window::data_dir().join("Browser")));
        let (shown, ctx) = (title.clone(), cc.egui_ctx.clone());
        let (home, start) = (url.to_string(), url.to_string());
        let bg = theme::bg();
        let view = wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_url(url)
            // Without it the window flashes white until the page has loaded.
            .with_background_color((bg.r(), bg.g(), bg.b(), 255))
            .with_hotkeys_zoom(true)
            .with_document_title_changed_handler(move |title| {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
                *shown.borrow_mut() = title;
                ctx.request_repaint();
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
        Ok(WebApp { view, _context: context, title, bounds: egui::Rect::NOTHING, logo })
    }

    fn bar(&self, ui: &mut Ui) {
        window::drag(ui);
        ui.horizontal(|ui| {
            ui.set_min_height(BAR);
            ui.spacing_mut().item_spacing.x = 9.0;
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::from_texture((logo.id(), Vec2::splat(20.0))));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                window::buttons(ui);
                ui.add_space(8.0);
                if window::button(ui, icon::OPEN, "Im Browser öffnen")
                    && let Ok(url) = self.view.url()
                {
                    open_in_browser(&url);
                }
                if window::button(ui, icon::REFRESH, "Neu laden") {
                    let _ = self.view.reload();
                }
                if window::button(ui, icon::BACK, "Zurück") {
                    let _ = self.view.evaluate_script("history.back()");
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let title = RichText::new(self.title.borrow().as_str()).size(13.0).family(theme::semibold()).color(theme::STRONG);
                    ui.add(egui::Label::new(title).selectable(false).truncate());
                });
            });
        });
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
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let full = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let bar = egui::Frame::new().fill(theme::chrome()).inner_margin(Margin { left: 12, right: 6, top: 0, bottom: 0 });
        egui::Panel::top("bar").frame(bar).exact_size(BAR).show_separator_line(false).show(ui, |ui| self.bar(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::chrome())).show(ui, |ui| {
            let mut area = ui.max_rect();
            if !full {
                area = egui::Rect::from_min_max(area.min + vec2(RIM, 0.0), area.max - Vec2::splat(RIM));
            }
            self.fit(&ctx, area);
        });
        window::edges(&ctx);
        // Coming back to the window lands on the title bar; typing is meant for the page.
        if ctx.input(|i| i.focused && i.pointer.any_released() || i.events.contains(&egui::Event::WindowFocused(true))) {
            let _ = self.view.focus();
        }
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

pub fn run(url: &str) -> eframe::Result {
    if host(url).is_none() {
        return Ok(());
    }
    let config = adapter::beside_exe(&read_setting(REG_CONFIG, ""));
    let elbstadt = config_mod_id(&config).is_some_and(|id| SUBMOD_IDS.contains(&id.as_str()));
    let options = window::options(&place(url), "EM4 Dispatch Hub", [1280.0, 800.0], [420.0, 320.0]);
    let shown = eframe::run_native(
        "EM4 Dispatch Hub",
        options,
        Box::new(|cc| {
            window::style(&cc.egui_ctx);
            theme::use_palette(&cc.egui_ctx, if elbstadt { theme::ELBSTADT } else { theme::NEUTRAL });
            Ok(Box::new(WebApp::new(cc, url)?))
        }),
    );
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
        assert_eq!(place("https://game.aublst.de/monitor?workspace=..%2F..%5Cx"), "monitor 2F5Cx", "no way out of the folder");
    }
}
