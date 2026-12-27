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

/// Lets whatever isn't a button in `ui` move the window, as a title bar would.
pub fn drag(ui: &mut Ui) {
    let drag = ui.interact(ui.max_rect(), ui.scope_id().with("drag"), egui::Sense::click_and_drag());
    if drag.double_clicked() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized(ui.ctx())));
    } else if drag.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

pub fn button(ui: &mut Ui, glyph: &str, hover: &str) -> bool {
    let button = egui::Button::new(RichText::new(glyph).size(15.0).color(theme::STRONG)).frame_when_inactive(false).min_size(vec2(38.0, 32.0));
    let button = ui.add(button);
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hover));
    button.on_hover_text(hover).clicked()
}

/// Close, maximize and minimize, for a layout from the right.
pub fn buttons(ui: &mut Ui) {
    let full = maximized(ui.ctx());
    if button(ui, icon::CLOSE, "Schließen") {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    }
    let (glyph, hover) = if full { (icon::RESTORE, "Verkleinern") } else { (icon::MAXIMIZE, "Maximieren") };
    if button(ui, glyph, hover) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!full));
    }
    if button(ui, icon::MINIMIZE, "Minimieren") {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
}

/// The line around the window, and its edges as handles: without a title bar from Windows
/// they don't resize on their own.
pub fn edges(ctx: &egui::Context) {
    use egui::{CursorIcon as C, ResizeDirection as R};
    const EDGE: f32 = 5.0;
    if maximized(ctx) {
        return;
    }
    let rect = ctx.content_rect();
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("frame"));
    ctx.layer_painter(layer).rect_stroke(rect, 0, Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside);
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
