//! Colours and fonts of the AUBLst dispatch frontend (frontend/src/styles/app.css),
//! so the adapter looks like part of it.

use std::cell::Cell;
use std::path::Path;
use std::time::Duration;

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

/// The colours that follow the mod: surfaces, borders and the accent. Text and status
/// colours stay the same, so "verbunden" is green everywhere.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Palette {
    chrome: Color32,
    bg: Color32,
    card: Color32,
    boxed: Color32,
    field: Color32,
    border: Color32,
    button: Color32,
    hover: Color32,
    dim: Color32,
    hint: Color32,
    accent: Color32,
    /// The accent as text or a thin line on dark, light enough to read.
    pub bright: Color32,
    on_accent: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Grey with AUBMP's red.
pub const NEUTRAL: Palette = Palette {
    chrome: rgb(0x0D0F12),
    bg: rgb(0x14171B),
    card: rgb(0x1A1D22),
    boxed: rgb(0x1E2227),
    field: rgb(0x0E1013),
    border: rgb(0x2B2F36),
    button: rgb(0x272B32),
    hover: rgb(0x333841),
    dim: rgb(0xA3A8B2),
    hint: rgb(0x7B818C),
    accent: rgb(0xD3121D),
    bright: rgb(0xFF6B66),
    on_accent: Color32::WHITE,
};

/// Night blue and petrol, from Elbstadt's brand.
pub const ELBSTADT: Palette = Palette {
    chrome: rgb(0x0A1824),
    bg: rgb(0x0E202F),
    card: rgb(0x122A3D),
    boxed: rgb(0x143046),
    field: rgb(0x0A1A27),
    border: rgb(0x1F3F57),
    button: rgb(0x1A3A52),
    hover: rgb(0x23496A),
    dim: rgb(0x9FB4C4),
    hint: rgb(0x7891A3),
    accent: rgb(0x008578),
    bright: rgb(0x4FD0C2),
    on_accent: Color32::WHITE,
};

impl Palette {
    /// The grey surfaces with a submod's own accent, as "#rrggbb" from the catalog.
    pub fn tinted(color: &str) -> Option<Palette> {
        let hex = color.strip_prefix('#').filter(|h| h.len() == 6)?;
        let accent = rgb(u32::from_str_radix(hex, 16).ok()?);
        let luminance = |c: Color32| (299 * c.r() as u32 + 587 * c.g() as u32 + 114 * c.b() as u32) / 1000;
        let mut bright = accent;
        while luminance(bright) < 150 {
            bright = bright.lerp_to_gamma(Color32::WHITE, 0.15);
        }
        let on_accent = if luminance(accent) > 140 { NEUTRAL.chrome } else { Color32::WHITE };
        Some(Palette { accent, bright, on_accent, ..NEUTRAL })
    }

    pub fn accent(&self) -> Color32 {
        self.accent
    }

    pub fn on_accent(&self) -> Color32 {
        self.on_accent
    }
}

thread_local! {
    // Only the UI thread draws.
    static CURRENT: Cell<Palette> = const { Cell::new(NEUTRAL) };
}

pub fn use_palette(ctx: &egui::Context, palette: Palette) {
    if CURRENT.replace(palette) != palette {
        ctx.set_visuals_of(egui::Theme::Dark, visuals());
    }
}

macro_rules! palette_colors {
    ($($name:ident)*) => { $(pub fn $name() -> Color32 { CURRENT.get().$name })* };
}
palette_colors!(chrome bg card boxed field border button hover dim hint accent bright on_accent);

pub const TEXT: Color32 = rgb(0xE9EAEC);
pub const STRONG: Color32 = Color32::WHITE;
// Primary buttons and selected tabs are light with dark text, as in the frontend.
pub const PRIMARY: Color32 = rgb(0xE9EAEC);
pub const ON_PRIMARY: Color32 = rgb(0x101113);
pub const LINK: Color32 = rgb(0x8FB6FF);
pub const GOOD: Color32 = rgb(0x2EC98E);
pub const WARN: Color32 = rgb(0xF0A03C);
pub const BAD: Color32 = rgb(0xE8524A);
/// Behind the close button, as Windows has it.
pub const CLOSE: Color32 = rgb(0xC42B1C);
pub const OFF: Color32 = rgb(0x5A5C61);
// Status written as text, lighter than the dots (--good-text and friends).
pub const GOOD_TEXT: Color32 = rgb(0x62D9AD);
pub const WARN_TEXT: Color32 = rgb(0xFFC36B);
pub const BAD_TEXT: Color32 = rgb(0xFF8580);
pub const WARN_FILL: Color32 = rgb(0x906024);
pub const WARN_BG: Color32 = rgb(0x241E16);
pub const BAD_BG: Color32 = rgb(0x281616);

/// Codepoints in assets/Phosphor.ttf, from phosphoricons.com.
pub mod icon {
    pub const CONNECT: &str = "\u{EB5A}";
    pub const DISCONNECT: &str = "\u{EB56}";
    pub const COPY: &str = "\u{E1CA}";
    pub const CHECK: &str = "\u{E182}";
    pub const OPEN: &str = "\u{E5DE}";
    pub const FOLDER: &str = "\u{E256}";
    pub const FILE: &str = "\u{E23A}";
    pub const PLAY: &str = "\u{E3D0}";
    pub const GOOD: &str = "\u{E184}";
    pub const INFO: &str = "\u{E06C}";
    pub const WARN: &str = "\u{E4E0}";
    pub const BAD: &str = "\u{E4E4}";
    pub const MINIMIZE: &str = "\u{E32A}";
    pub const CLOSE: &str = "\u{E4F6}";
    pub const MAXIMIZE: &str = "\u{E45E}";
    pub const RESTORE: &str = "\u{E1CC}";
    pub const FULL_SCREEN: &str = "\u{E0A2}";
    pub const UPLOAD: &str = "\u{E4C0}";
    pub const BACK: &str = "\u{E058}";
    pub const SIDEBAR: &str = "\u{EC24}";
    pub const WINDOW: &str = "\u{E5DA}";
    pub const MONITOR: &str = "\u{E32E}";
    pub const SPEAKER: &str = "\u{E44A}";
    pub const MEMORY: &str = "\u{E9C4}";
    pub const SAVE: &str = "\u{E248}";
    pub const CARET_DOWN: &str = "\u{E136}";
    pub const WRENCH: &str = "\u{E5D4}";
    pub const SHIELD_CHECK: &str = "\u{E40C}";
    pub const DOWNLOAD: &str = "\u{E20C}";
    pub const REFRESH: &str = "\u{E036}";
    pub const DISCORD: &str = "\u{E61A}";
    pub const HEADSET: &str = "\u{E584}";
    pub const PACKAGE: &str = "\u{E390}";
    pub const GAME: &str = "\u{E26E}";
    pub const NEWS: &str = "\u{E344}";
    pub const KEY: &str = "\u{E2D6}";
    pub const BOOK: &str = "\u{E0E6}";
    pub const CARET_RIGHT: &str = "\u{E13A}";
    pub const BUILDINGS: &str = "\u{E102}";
    pub const FIRST_AID: &str = "\u{E56E}";
    pub const CREW: &str = "\u{E68E}";
    pub const ANCHOR: &str = "\u{E514}";
    pub const SERVER: &str = "\u{E2A0}";
    pub const SEND: &str = "\u{E398}";
    pub const LOCK: &str = "\u{E308}";
    pub const ARROW_DOWN: &str = "\u{E03E}";
    pub const PICTURE: &str = "\u{E2CA}";
    pub const SPARKLE: &str = "\u{E6A2}";
    pub const BUG: &str = "\u{E5F4}";
    pub const TRUCK: &str = "\u{E574}";
    pub const AIRCRAFT: &str = "\u{E5D6}";
    pub const MAP: &str = "\u{E31A}";
    pub const MORE: &str = "\u{E208}";
    pub const PENCIL: &str = "\u{E3B4}";
    pub const TRASH: &str = "\u{E4A6}";
    pub const SIREN: &str = "\u{E9B8}";
}

pub fn with_icon(icon: &str, text: &str) -> String {
    format!("{icon}  {text}")
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// The step on the left, its numbers on the right, the bar below. Without a share there is
/// nothing to count yet, then a light runs along the empty bar.
pub fn progress(ui: &mut Ui, width: f32, share: Option<f32>, step: &str, numbers: &str) {
    const BAR: f32 = 8.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    let share = share.map(|s| s.clamp(0.0, 1.0));
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, step);
        info.value = share.map(|s| f64::from(s * 100.0).floor());
        info
    });
    let format = |family, color| TextFormat { font_id: FontId::new(13.0, family), color, ..Default::default() };
    let mut right = LayoutJob::default();
    right.append(numbers, 0.0, format(FontFamily::Proportional, dim()));
    if let Some(share) = share {
        right.append(&format!("{:.0} %", (share * 100.0).floor()), 12.0, format(semibold(), STRONG));
    }
    let right = ui.painter().layout_job(right);
    let mut left = LayoutJob::single_section(step.into(), format(semibold(), STRONG));
    left.wrap = TextWrapping::truncate_at_width((width - right.size().x - 16.0).max(0.0));
    let left = ui.painter().layout_job(left);
    ui.painter().galley(rect.left_top(), left, STRONG);
    ui.painter().galley(pos2(rect.right() - right.size().x, rect.top()), right, STRONG);

    let track = Rect::from_min_max(pos2(rect.left(), rect.bottom() - BAR), rect.max);
    ui.painter().rect(track, BAR / 2.0, field(), Stroke::new(1.0, border()), StrokeKind::Outside);
    let now = crate::season::motion(ui.ctx(), 0.033);
    // A resting bar still shows how far the job is.
    ui.ctx().request_repaint_after(Duration::from_millis(250));
    let clip = ui.clip_rect();
    let light = |ui: &mut Ui, area: Rect, color: Color32| {
        let Some(now) = now else { return };
        // Across the whole track, so the light keeps its pace while the bar grows.
        let at = track.left() - 70.0 + (width + 140.0) * (now / 1.8).fract() as f32;
        ui.set_clip_rect(clip.intersect(area.shrink2(vec2(BAR / 2.0, 0.0))));
        let clear = color.gamma_multiply(0.0);
        let band = Rect::from_center_size(pos2(at, area.center().y), vec2(140.0, BAR));
        crate::shade(ui, band, true, &[(0.0, clear), (0.5, color), (1.0, clear)]);
        ui.set_clip_rect(clip);
    };
    match share {
        Some(share) => {
            // An id per step: the next step starts at its own share instead of running back.
            let share = ui.ctx().animate_value_with_time(response.id.with(step), share, 0.3);
            if share > 0.0 {
                let mut fill = track;
                fill.set_width((width * share).max(BAR));
                let (from, to) = (accent(), accent().lerp_to_gamma(bright(), 0.7));
                let round = BAR / 2.0;
                ui.painter().circle_filled(fill.left_center() + vec2(round, 0.0), round, from);
                ui.painter().circle_filled(fill.right_center() - vec2(round, 0.0), round, to);
                crate::shade(ui, fill.shrink2(vec2(round, 0.0)), true, &[(0.0, from), (1.0, to)]);
                light(ui, fill, Color32::from_white_alpha(70));
            }
        }
        None => light(ui, track, bright()),
    }
}

pub fn spinner(ui: &mut Ui, size: f32) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, "Bitte warten"));
    spin(ui, rect, bright());
}

/// egui's own spinner redraws the window as fast as the screen allows.
pub fn spin(ui: &Ui, rect: Rect, color: Color32) {
    let turn = crate::season::motion(ui.ctx(), 0.033).unwrap_or(0.0) * std::f64::consts::TAU / 1.2;
    let arc = (0..=20).map(|i| rect.center() + Vec2::angled((turn % std::f64::consts::TAU) as f32 + i as f32 * 0.22) * (rect.width() / 2.0 - 2.0));
    ui.painter().line(arc.collect(), Stroke::new(2.5, color));
}

pub fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = bg();
    v.window_fill = card();
    v.faint_bg_color = card();
    v.extreme_bg_color = field();
    v.text_edit_bg_color = Some(field());
    v.hyperlink_color = LINK;
    v.weak_text_color = Some(dim());
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v.selection.bg_fill = PRIMARY;
    v.selection.stroke = Stroke::new(1.0, ON_PRIMARY);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border());
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    for (w, fill) in [(&mut v.widgets.inactive, button()), (&mut v.widgets.hovered, hover()), (&mut v.widgets.active, hover())] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.fg_stroke = Stroke::new(1.0, TEXT);
    }
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, border());
    v
}

/// Segoe UI as in the frontend, read from Windows at runtime so the exe doesn't carry
/// it; egui's own font stays as the fallback. The icon font comes after the text fonts.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert("phosphor".into(), FontData::from_static(include_bytes!("../assets/Phosphor.ttf")).into());
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let mut load = |name: &str, file: &str| {
        let bytes = std::fs::read(Path::new(&windows).join("Fonts").join(file)).ok()?;
        fonts.font_data.insert(name.into(), FontData::from_owned(bytes).into());
        Some(name.to_string())
    };
    let regular = load("segoe", "segoeui.ttf");
    let bold = load("segoe-semibold", "seguisb.ttf");
    // The wordmark's weight, as in the frontend's top bar (700).
    let wordmark = [("bold", load("segoe-bold", "segoeuib.ttf"))];

    let mut proportional = fonts.families[&FontFamily::Proportional].clone();
    proportional.splice(0..0, regular);
    proportional.push("phosphor".into());
    let mut strong = proportional.clone();
    strong.splice(0..0, bold);
    for (family, font) in wordmark {
        let mut list = proportional.clone();
        list.splice(0..0, font);
        fonts.families.insert(FontFamily::Name(family.into()), list);
    }
    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(semibold(), strong);
    fonts.families.get_mut(&FontFamily::Monospace).unwrap().push("phosphor".into());
    fonts
}
