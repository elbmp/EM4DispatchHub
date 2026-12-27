//! What Windows would draw around a window and remember about it. The hub's windows have no
//! title bar of their own.

use super::*;

/// Outside the mod folder: what lies there would go out with the mod.
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("EM4 Dispatch Hub")
}

/// Size and place are kept under `name`.
pub fn options(name: &str, title: &str, size: [f32; 2], min: [f32; 2]) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default().with_title(title).with_decorations(false).with_inner_size(size).with_min_inner_size(min);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(LOGO) {
        viewport = viewport.with_icon(icon);
    }
    eframe::NativeOptions { viewport, persistence_path: Some(data_dir().join("Fenster").join(format!("{name}.ron"))), ..Default::default() }
}

pub fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, theme::visuals());
    ctx.set_fonts(theme::fonts());
}

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

/// Lets whatever isn't a button in `ui` move the window, as a title bar would. egui's own
/// StartDrag does nothing while the page in a dispatch window has the focus.
pub fn drag(ui: &mut Ui, frame: &eframe::Frame) {
    let drag = ui.interact(ui.max_rect(), ui.scope_id().with("drag"), egui::Sense::click_and_drag());
    if drag.double_clicked() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized(ui.ctx())));
    } else if drag.drag_started_by(egui::PointerButton::Primary)
        && let Some(window) = frame.winit_window()
    {
        let _ = window.drag_window();
    }
}

/// A button of its glyph alone; `hover` names it.
pub fn button(ui: &mut Ui, glyph: &str, hover: &str) -> egui::Response {
    let button = egui::Button::new(RichText::new(glyph).size(16.0).color(theme::dim())).frame_when_inactive(false).min_size(vec2(32.0, 28.0));
    let button = ui.add(button);
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hover));
    button.on_hover_text(hover)
}

/// Close, maximize and minimize, up to the corner of `bar` as Windows has them. Returns
/// what they leave of it.
pub fn buttons(ui: &mut Ui, bar: egui::Rect) -> egui::Rect {
    use egui::ViewportCommand as V;
    const WIDTH: f32 = 46.0;
    let full = maximized(ui.ctx());
    let (glyph, hover) = if full { (icon::RESTORE, "Verkleinern") } else { (icon::MAXIMIZE, "Maximieren") };
    let all = [(icon::CLOSE, "Schließen", V::Close), (glyph, hover, V::Maximized(!full)), (icon::MINIMIZE, "Minimieren", V::Minimized(true))];
    let mut rest = bar;
    for (i, (glyph, hover, command)) in all.into_iter().enumerate() {
        let rect = rest.with_min_x(rest.right() - WIDTH);
        rest.max.x = rect.left();
        let button = ui.interact(rect, ui.scope_id().with(("window", i)), egui::Sense::click());
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hover));
        let lit = button.hovered() || button.has_focus();
        if lit {
            ui.painter().rect_filled(rect, 0, if i == 0 { theme::CLOSE } else { theme::hover() });
        }
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(14.0), if lit { theme::STRONG } else { theme::TEXT });
        if button.on_hover_text(hover).clicked() {
            ui.ctx().send_viewport_cmd(command);
        }
    }
    rest
}

const DISPATCH: *const u16 = windows_sys::w!("EM4DispatchHub.Dispatch");

/// Marks a window that shows the dispatch, for the hub's other processes.
pub fn mark_dispatch(window: &impl wry::raw_window_handle::HasWindowHandle) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetPropW;
    use wry::raw_window_handle::RawWindowHandle;
    if let Ok(RawWindowHandle::Win32(window)) = window.window_handle().map(|w| w.as_raw()) {
        // SAFETY: the window is this process's own, and the value is never read as a pointer.
        unsafe { SetPropW(window.hwnd.get() as _, DISPATCH, 1 as _) };
    }
}

pub fn dispatch_in_front() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetPropW};
    // SAFETY: both only look, and take a window that is already gone or none at all.
    unsafe { !GetPropW(GetForegroundWindow(), DISPATCH).is_null() }
}

/// Round corners and a border in the theme's colour, which Windows draws from version 11 on.
fn round(ctx: &egui::Context, frame: &eframe::Frame) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let (id, color) = (egui::Id::unique("round"), theme::border());
    if let Some((done, ok)) = ctx.data(|d| d.get_temp::<(Color32, bool)>(id))
        && done == color
    {
        return ok;
    }
    let Ok(RawWindowHandle::Win32(window)) = frame.window_handle().map(|h| h.as_raw()) else { return false };
    let bgr = u32::from_le_bytes([color.r(), color.g(), color.b(), 0]);
    let set = |attribute: i32, value: u32| {
        // SAFETY: the window is this process's own, and both attributes are four bytes.
        unsafe { DwmSetWindowAttribute(window.hwnd.get() as _, attribute as u32, (&raw const value).cast(), 4) == 0 }
    };
    let ok = set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32) && set(DWMWA_BORDER_COLOR, bgr);
    ctx.data_mut(|d| d.insert_temp(id, (color, ok)));
    ok
}

/// The line around the window, and its edges as handles: without a title bar from Windows
/// they don't resize on their own.
pub fn edges(ctx: &egui::Context, frame: &eframe::Frame) {
    use egui::{CursorIcon as C, ResizeDirection as R};
    const EDGE: f32 = 5.0;
    let round = round(ctx, frame);
    if maximized(ctx) {
        return;
    }
    let rect = ctx.content_rect();
    if !round {
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("frame"));
        ctx.layer_painter(layer).rect_stroke(rect, 0, Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside);
    }
    let Some(pos) = ctx.pointer_hover_pos() else { return };
    let (w, e) = (pos.x < rect.left() + EDGE, pos.x > rect.right() - EDGE);
    let (n, s) = (pos.y < rect.top() + EDGE, pos.y > rect.bottom() - EDGE);
    let (dir, cursor) = match (n, s, w, e) {
        (true, _, true, _) => (R::NorthWest, C::ResizeNorthWest),
        (true, _, _, true) => (R::NorthEast, C::ResizeNorthEast),
        (_, true, true, _) => (R::SouthWest, C::ResizeSouthWest),
        (_, true, _, true) => (R::SouthEast, C::ResizeSouthEast),
        (true, ..) => (R::North, C::ResizeNorth),
        (_, true, ..) => (R::South, C::ResizeSouth),
        (.., true, _) => (R::West, C::ResizeWest),
        (.., true) => (R::East, C::ResizeEast),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}
