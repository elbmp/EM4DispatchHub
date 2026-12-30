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

/// The window covers the whole screen, the taskbar too.
pub fn full_screen(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
}

pub fn toggle_full_screen(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full_screen(ctx)));
}

/// Lets whatever isn't a button in `ui` move the window, as a title bar would. egui's own
/// StartDrag does nothing while the page in a dispatch window has the focus.
pub fn drag(ui: &mut Ui, frame: &eframe::Frame) {
    if full_screen(ui.ctx()) {
        return;
    }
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
    let size = match full {
        _ if full_screen(ui.ctx()) => (icon::RESTORE, "Vollbild beenden", V::Fullscreen(false)),
        true => (icon::RESTORE, "Verkleinern", V::Maximized(false)),
        false => (icon::MAXIMIZE, "Maximieren", V::Maximized(true)),
    };
    let all = [(icon::CLOSE, "Schließen", V::Close), size, (icon::MINIMIZE, "Minimieren", V::Minimized(true))];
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

pub fn handle(window: &impl wry::raw_window_handle::HasWindowHandle) -> Option<usize> {
    use wry::raw_window_handle::RawWindowHandle;
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(window) => Some(window.hwnd.get() as usize),
        _ => None,
    }
}

/// Marks a window that shows the dispatch, for the hub's other processes.
pub fn mark_dispatch(window: &impl wry::raw_window_handle::HasWindowHandle) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetPropW;
    if let Some(window) = handle(window) {
        // SAFETY: the window is this process's own, and the value is never read as a pointer.
        unsafe { SetPropW(window as _, DISPATCH, 1 as _) };
    }
}

/// Every screen, from left to right.
pub fn screens() -> Vec<[i32; 4]> {
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    unsafe extern "system" fn add(_: HMONITOR, _: HDC, rect: *mut RECT, list: LPARAM) -> i32 {
        // SAFETY: Windows passes a valid rect, and `list` is the Vec below, alive until the call returns.
        unsafe { (*(list as *mut Vec<[i32; 4]>)).push(area(&*rect)) };
        1
    }
    let mut list: Vec<[i32; 4]> = Vec::new();
    // SAFETY: `add` runs only during this call.
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(add), &raw mut list as LPARAM) };
    list.sort();
    list
}

fn area(r: &windows_sys::Win32::Foundation::RECT) -> [i32; 4] {
    [r.left, r.top, r.right - r.left, r.bottom - r.top]
}

/// Where a window of process `pid` stands, None once it is gone.
pub fn place(window: usize, pid: u32) -> Option<desk::Place> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let window = window as _;
    // SAFETY: all of these only look, and fail for a window that is gone; both structs are plain data.
    unsafe {
        let mut owner = 0;
        if GetWindowThreadProcessId(window, &mut owner) == 0 || owner != pid {
            return None;
        }
        let mut rect = std::mem::zeroed();
        let mut max = IsZoomed(window) != 0;
        if IsIconic(window) != 0 {
            let mut at: WINDOWPLACEMENT = std::mem::zeroed();
            at.length = size_of::<WINDOWPLACEMENT>() as u32;
            GetWindowPlacement(window, &mut at);
            rect = at.rcNormalPosition;
            max = at.flags & WPF_RESTORETOMAXIMIZED != 0;
        } else {
            GetWindowRect(window, &mut rect);
        }
        let mut area = area(&rect);
        if max && IsIconic(window) == 0 {
            // It fills the screen; this is the size it goes back to.
            area = [area[0] + area[2] / 10, area[1] + area[3] / 10, area[2] * 4 / 5, area[3] * 4 / 5];
        }
        Some(desk::Place { area, max })
    }
}

/// Puts the window there, or on the main screen if there is none any more.
pub fn put(window: usize, [mut x, mut y, mut w, mut h]: [i32; 4]) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    // SAFETY: the window is this process's own, and both calls read or write one RECT.
    unsafe {
        let bar = RECT { left: x, top: y, right: x.saturating_add(w), bottom: y.saturating_add(40) };
        if MonitorFromRect(&bar, MONITOR_DEFAULTTONULL).is_null() {
            let mut work = std::mem::zeroed::<RECT>();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0);
            let [left, top, width, height] = area(&work);
            (w, h) = (w.min(width), h.min(height));
            (x, y) = (left + (width - w) / 2, top + (height - h) / 2);
        }
        // On a screen with another scale Windows resizes it on arrival, so the size goes in again.
        for _ in 0..2 {
            SetWindowPos(window as _, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

pub fn visible(window: usize) -> bool {
    // SAFETY: only looks, and is false for a window that is gone.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(window as _) != 0 }
}

pub fn close(window: usize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    // SAFETY: the same as a click on the window's close button.
    unsafe { PostMessageW(window as _, WM_CLOSE, 0, 0) };
}

pub fn dispatch_in_front() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetPropW};
    // SAFETY: both only look, and take a window that is already gone or none at all.
    unsafe { !GetPropW(GetForegroundWindow(), DISPATCH).is_null() }
}

/// Round corners and a border in the theme's colour, which Windows draws from version 11 on.
/// It would draw both on a full screen as well.
fn round(ctx: &egui::Context, frame: &eframe::Frame) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmSetWindowAttribute};
    let (id, look) = (egui::Id::unique("round"), (theme::border(), full_screen(ctx)));
    if let Some((done, ok)) = ctx.data(|d| d.get_temp::<((Color32, bool), bool)>(id))
        && done == look
    {
        return ok;
    }
    let Some(window) = handle(frame) else { return false };
    let (color, full) = look;
    let bgr = u32::from_le_bytes([color.r(), color.g(), color.b(), 0]);
    let (corners, border) = if full { (DWMWCP_DONOTROUND, DWMWA_COLOR_NONE) } else { (DWMWCP_ROUND, bgr) };
    let set = |attribute: i32, value: u32| {
        // SAFETY: the window is this process's own, and both attributes are four bytes.
        unsafe { DwmSetWindowAttribute(window as _, attribute as u32, (&raw const value).cast(), 4) == 0 }
    };
    let ok = set(DWMWA_WINDOW_CORNER_PREFERENCE, corners as u32) && set(DWMWA_BORDER_COLOR, border);
    ctx.data_mut(|d| d.insert_temp(id, (look, ok)));
    ok
}

/// The line around the window, and its edges as handles: without a title bar from Windows
/// they don't resize on their own.
pub fn edges(ctx: &egui::Context, frame: &eframe::Frame) {
    use egui::{CursorIcon as C, ResizeDirection as R};
    const EDGE: f32 = 5.0;
    let round = round(ctx, frame);
    if maximized(ctx) || full_screen(ctx) {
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
