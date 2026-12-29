//! Snow, fireworks, pumpkins and the like, chosen by the calendar.

use super::*;
use chrono::{Datelike, NaiveDate};
use egui::{Painter, Pos2, Rect, Shape, pos2};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Season {
    Christmas,
    NewYear,
    Valentine,
    Easter,
    Halloween,
}

pub fn of(day: NaiveDate) -> Option<Season> {
    let to_easter = (easter(day.year()) - day).num_days();
    Some(match (day.month(), day.day()) {
        (12, 31) | (1, 1) => Season::NewYear,
        (12, _) | (1, 2..=6) => Season::Christmas,
        (2, 14) => Season::Valentine,
        (10, 24..) | (11, 1) => Season::Halloween,
        // From Palm Sunday to Easter Monday.
        _ if (-1..=7).contains(&to_easter) => Season::Easter,
        _ => return None,
    })
}

/// Easter Sunday by Gauss's rule, valid from 1900 to 2099.
fn easter(year: i32) -> NaiveDate {
    let d = (19 * (year % 19) + 24) % 30;
    let e = (2 * (year % 4) + 4 * (year % 7) + 6 * d + 5) % 7;
    let mut days = d + e;
    if days == 35 || (days == 34 && d == 28 && year % 19 > 10) {
        days -= 7;
    }
    NaiveDate::from_ymd_opt(year, 3, 22).unwrap_or_default() + chrono::Duration::days(days.into())
}

/// Off in Windows under "Animation effects".
fn animated() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on = 1i32;
    // SAFETY: this query writes one BOOL.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    on != 0
}

/// Counts frames that came too late against those in time: due after `step` seconds, there after `gap`.
fn strain(late: u32, gap: f64, step: f64) -> u32 {
    if gap > step + 0.03 { late + 1 } else { late.saturating_sub(1) }
}

/// Every step draws the whole window anew. A computer that cannot keep up for some seconds
/// gets a still picture until the next start.
fn too_slow(ctx: &egui::Context, step: f64, time: f64) -> bool {
    let id = egui::Id::unique("season_strain");
    let (last, mut late) = ctx.data(|d| d.get_temp::<(f64, u32)>(id)).unwrap_or((time, 0));
    // Two effects ask in the same frame.
    if late < LATE && time > last {
        late = strain(late, time - last, step);
    }
    ctx.data_mut(|d| d.insert_temp(id, (time, late)));
    late >= LATE
}

const LATE: u32 = 40;

/// Seconds for whatever moves, asking for the next picture after `step`; None while it should rest.
pub fn motion(ctx: &egui::Context, step: f64) -> Option<f64> {
    let (hidden, time) = ctx.input(|i| (i.viewport().minimized == Some(true), i.time));
    if hidden || !animated() || too_slow(ctx, step, time) {
        return None;
    }
    ctx.request_repaint_after(Duration::from_secs_f64(step));
    Some(time)
}

/// The game gets the graphics card to itself, so beside it nothing moves.
fn clock(ctx: &egui::Context, game: bool) -> Option<f64> {
    let step = if ctx.input(|i| i.focused) { 0.016 } else { 0.033 };
    if game { None } else { motion(ctx, step) }
}

/// The same number from 0 to 1 for the same two every time.
fn dice(i: usize, k: usize) -> f32 {
    let mut n = (i as u32 + 1).wrapping_mul(0x9E37_79B9) ^ (k as u32 + 1).wrapping_mul(0x85EB_CA6B);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) >> 8) as f32 / (1 << 24) as f32
}

fn turn(v: Vec2, angle: f32) -> Vec2 {
    let (s, c) = angle.sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// Any outline that `center` sees all of; egui itself fills only convex ones.
fn fill(p: &Painter, center: Pos2, outline: Vec<Pos2>, color: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for at in &outline {
        mesh.colored_vertex(*at, color);
    }
    let n = outline.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(mesh);
    p.add(Shape::closed_line(outline, Stroke::new(1.0, color)));
}

fn glow(p: &Painter, at: Pos2, size: f32, color: Color32) {
    let shadow = egui::Shadow { offset: [0, 0], blur: size.min(255.0) as u8, spread: 0, color: color.additive() };
    p.add(shadow.as_shape(Rect::from_center_size(at, Vec2::splat(size * 0.3)), (size * 0.15) as u8));
}

struct Bit {
    at: Pos2,
    /// 0 far away to 1 close by.
    near: f32,
    angle: f32,
    i: usize,
}

/// `count` things sinking through `area` (rising with a negative speed), near ones faster.
fn drift(area: Rect, t: f64, count: usize, salt: usize, speed: f32) -> impl Iterator<Item = Bit> {
    let area = area.expand(24.0);
    let wind = 9.0 * t + 70.0 * (t * 0.13).sin();
    (0..count).map(move |i| {
        let r = |k| dice(i, salt + k);
        let near = r(0);
        let way = |px: f64, long: f32, start: f32| (px / long as f64 + start as f64).rem_euclid(1.0) as f32 * long;
        let y = way(t * (speed * (0.4 + near)) as f64, area.height(), r(1));
        let x = way(wind * (0.3 + near) as f64, area.width(), r(2));
        let sway = (t * (0.5 + r(3)) as f64 + (r(4) * TAU) as f64).sin() as f32;
        let angle = r(5) * TAU + (t * (r(6) - 0.5) as f64 * 1.6).rem_euclid(TAU as f64) as f32 + sway * 0.4;
        Bit { at: area.min + vec2(x + sway * 14.0, y), near, angle, i }
    })
}

fn flakes(p: &Painter, area: Rect, t: f64, count: usize, salt: usize) {
    for b in drift(area, t, count, salt, 48.0) {
        let color = Color32::from_rgb(0xEE, 0xF6, 0xFF).gamma_multiply(0.25 + 0.6 * b.near);
        if b.near < 0.82 {
            let r = 1.0 + 2.2 * b.near;
            p.circle_filled(b.at, r * 1.9, color.gamma_multiply(0.18));
            p.circle_filled(b.at, r, color);
            continue;
        }
        let long = 6.0 + 22.0 * (b.near - 0.82);
        for arm in 0..6 {
            let out = turn(vec2(long, 0.0), b.angle + arm as f32 * TAU / 6.0);
            p.line_segment([b.at, b.at + out], Stroke::new(1.3, color));
            for side in [-1.0, 1.0] {
                p.line_segment([b.at + out * 0.55, b.at + out * 0.55 + turn(out * 0.35, side * TAU / 6.0)], Stroke::new(1.0, color));
            }
        }
    }
}

/// Snow on the upper edge of `on`, rounded off at both ends and never the same twice.
fn cap(p: &Painter, on: Rect, high: f32) {
    let salt = on.left() * 0.37 + on.top() * 0.71;
    let steps = (on.width() / 3.0).max(8.0) as usize;
    let mut mesh = egui::Mesh::default();
    let (mut crest, mut hem) = (Vec::new(), Vec::new());
    let (white, blue) = (Color32::from_rgb(0xF6, 0xFA, 0xFF), Color32::from_rgb(0xB4, 0xCC, 0xE4));
    for i in 0..=steps {
        let x = on.left() + 1.0 + (on.width() - 2.0) * i as f32 / steps as f32;
        let end = ((x - on.left()).min(on.right() - x) / 16.0).min(1.0);
        let end = (1.0 - (1.0 - end).powi(2)).sqrt();
        let wave = |long: f32, shift: f32| (x / long + salt * shift).sin();
        let up = high * end * (0.72 + 0.17 * wave(23.0, 1.0) + 0.11 * wave(9.0, 2.3));
        // Here and there it hangs over the edge.
        let down = end * (1.5 + 0.7 * high * (wave(13.0, 1.7) * wave(37.0, 0.6)).max(0.0));
        hem.push(pos2(x, on.top() + down));
        crest.push(pos2(x, on.top() - up));
        mesh.colored_vertex(pos2(x, on.top() - up), white);
        mesh.colored_vertex(pos2(x, on.top() + down), blue);
        if i > 0 {
            let n = i as u32 * 2;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    p.add(mesh);
    // A mesh alone has no smooth edges.
    p.add(Shape::line(crest, Stroke::new(1.2, white)));
    p.add(Shape::line(hem, Stroke::new(1.2, blue)));
}

/// Hoarfrost creeping in from the upper corners.
fn frost(p: &Painter, on: Rect) {
    for (corner, side) in [(on.left_top(), 1.0f32), (on.right_top(), -1.0)] {
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(corner + vec2(side, 1.0), Color32::from_rgb(0xDC, 0xEE, 0xFF).gamma_multiply(0.2));
        for i in 0..=10 {
            let out = Vec2::angled(i as f32 / 10.0 * TAU / 4.0) * vec2(120.0, 46.0) * (0.75 + 0.25 * dice(i, corner.x as usize));
            mesh.colored_vertex(corner + vec2(out.x * side, out.y), Color32::TRANSPARENT);
            if i > 0 {
                mesh.add_triangle(0, i as u32, i as u32 + 1);
            }
        }
        p.add(mesh);
    }
}

fn cobweb(p: &Painter, on: Rect) {
    let size = 44.0;
    let thread = Stroke::new(0.9, Color32::from_rgb(0xC9, 0xD2, 0xDE).gamma_multiply(0.3));
    let corner = on.right_top() + vec2(-1.0, 1.0);
    let spoke = |i: usize, far: f32| {
        let a = TAU / 4.0 * (1.0 + i as f32 / 4.0);
        corner + Vec2::angled(a) * size * far * [1.25, 0.9, 1.0, 0.88, 1.2][i]
    };
    for i in 0..5 {
        p.line_segment([corner, spoke(i, 1.0)], thread);
    }
    for ring in [0.3, 0.52, 0.76] {
        for i in 0..4 {
            let (a, b) = (spoke(i, ring), spoke(i + 1, ring));
            let sag = a.lerp(b, 0.5).lerp(corner, 0.16);
            p.add(Shape::line(vec![a, a.lerp(sag, 0.55), sag, b.lerp(sag, 0.55), b], thread));
        }
    }
}

fn fireworks(p: &Painter, area: Rect, t: f64) {
    const EVERY: f64 = 0.95;
    const RISE: f32 = 1.0;
    let colors = [0xFF5A5F, 0xFFC24B, 0x5AD1FF, 0x8CFF9B, 0xD98CFF, 0xFFF1C9].map(|c: u32| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    let newest = (t / EVERY) as usize;
    for k in newest.saturating_sub(4)..=newest {
        let r = |n: usize| dice(k, 900 + n);
        let age = (t - k as f64 * EVERY) as f32 - 0.6 * r(0);
        let top = area.min + area.size() * vec2(0.08 + 0.84 * r(1), 0.12 + 0.38 * r(2));
        let color = colors[(r(3) * 5.99) as usize];
        if (0.0..RISE).contains(&age) {
            let rise = |a: f32| {
                let left = (1.0 - a / RISE).clamp(0.0, 1.0);
                pos2(top.x + 12.0 * left * (a * 9.0).sin() * (r(4) - 0.5), top.y + (area.bottom() - top.y) * left * left)
            };
            for tail in 0..9 {
                let fade = 1.0 - tail as f32 / 9.0;
                let a = age - tail as f32 * 0.018;
                p.line_segment([rise(a), rise(a - 0.02)], Stroke::new(2.2 * fade, colors[1].gamma_multiply(0.8 * fade).additive()));
            }
            continue;
        }
        let willow = r(5) > 0.75;
        let long = if willow { 2.3 } else { 1.7 };
        let a = age - RISE;
        if !(0.0..long).contains(&a) {
            continue;
        }
        if a < 0.3 {
            glow(p, top, 170.0, color.gamma_multiply(0.75 * (1.0 - a / 0.3)));
        }
        let ring = r(5) < 0.25;
        let wide = 90.0 + 90.0 * r(6);
        let count = if ring { 40 } else { 90 };
        for i in 0..count {
            // As on a ball seen from the front, so the middle fills up too.
            let share = if ring { 1.0 } else { (1.0 - (2.0 * dice(i, k) - 1.0).powi(2)).sqrt() * (0.85 + 0.15 * dice(i, k + 7)) };
            let way = turn(vec2(wide * share, 0.0), i as f32 * if ring { TAU / 40.0 } else { 2.399_963 });
            let at = |a: f32| {
                let a = a.max(0.0);
                top + way * (1.0 - (-3.0 * a).exp()) + vec2(0.0, if willow { 46.0 } else { 30.0 } * a * a)
            };
            let left = 1.0 - a / long;
            let twinkle = if left < 0.5 { 0.55 + 0.45 * (a * 38.0 + i as f32 * 2.1).sin() } else { 1.0 };
            let own = if willow { colors[1] } else if !ring && i % 3 == 0 { colors[5] } else { color };
            let own = own.gamma_multiply(left.powf(0.6) * twinkle).additive();
            let tail = if willow { 0.32 } else { 0.16 };
            p.line_segment([at(a - tail), at(a - tail / 2.0)], Stroke::new(1.4, own.gamma_multiply(0.4)));
            p.line_segment([at(a - tail / 2.0), at(a)], Stroke::new(2.0, own.gamma_multiply(0.85)));
            p.circle_filled(at(a), 4.5, own.gamma_multiply(0.22));
            p.circle_filled(at(a), 2.0, own);
        }
    }
}

fn bats(p: &Painter, area: Rect, t: f64) {
    for i in 0..3 {
        let r = |k: usize| dice(i, 300 + k);
        let long = area.width() + 160.0;
        let gone = (t * (70.0 + 60.0 * r(0)) as f64 / (long * 1.6) as f64 + r(1) as f64).rem_euclid(1.0) as f32 * 1.6;
        if gone > 1.0 {
            continue;
        }
        let right = i % 2 == 0;
        let x = if right { gone } else { 1.0 - gone } * long - 80.0;
        let s = t * (1.1 + r(2)) as f64;
        let y = area.height() * (0.12 + 0.6 * r(3)) + 34.0 * s.sin() as f32 + 10.0 * (s * 2.7).sin() as f32;
        let at = area.min + vec2(x, y);
        let size = 9.0 + 8.0 * r(4);
        let flap = (t * (11.0 + 4.0 * r(5)) as f64).sin() as f32;
        let color = Color32::from_rgb(0x6A, 0x5A, 0x8E).gamma_multiply(0.8);
        for side in [-1.0f32, 1.0] {
            let wing = [(0.0, -0.12), (0.55, -0.34 - 0.3 * flap), (1.3, -0.12 - 0.42 * flap), (1.02, 0.2 - 0.3 * flap), (0.72, 0.1 - 0.2 * flap), (0.46, 0.32 - 0.12 * flap), (0.2, 0.18), (0.0, 0.3)];
            let wing: Vec<Pos2> = wing.iter().map(|(x, y)| at + vec2(x * side, *y) * size).collect();
            fill(p, at + vec2(0.3 * side, -0.02 - 0.12 * flap) * size, wing, color);
            let ear = [(0.02, -0.25), (0.19, -0.56), (0.2, -0.2)].map(|(x, y)| at + vec2(x * side, y) * size);
            p.add(Shape::convex_polygon(ear.to_vec(), color, Stroke::NONE));
        }
        p.add(egui::epaint::EllipseShape::filled(at, vec2(0.2, 0.36) * size, color));
    }
}

/// Leaves and petals, tumbling: they get narrow while they show their edge.
fn leaves(p: &Painter, area: Rect, t: f64, count: usize, colors: &[u32]) {
    for b in drift(area, t, count, 40, 38.0) {
        let c = colors[b.i % colors.len()];
        let color = Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8).gamma_multiply(0.45 + 0.5 * b.near);
        let flat = (t * (0.8 + dice(b.i, 60)) as f64 * 1.7).cos() as f32;
        let (long, wide) = (5.0 + 5.0 * b.near, (2.4 + 2.4 * b.near) * (0.2 + 0.8 * flat.abs()));
        let outline = (0..14).map(|i| {
            let a = i as f32 * TAU / 14.0;
            b.at + turn(vec2(long * a.cos(), wide * a.sin() * (1.0 - 0.35 * a.cos())), b.angle)
        });
        fill(p, b.at, outline.collect(), color);
        p.line_segment([b.at - turn(vec2(long * 1.25, 0.0), b.angle), b.at + turn(vec2(long * 0.6, 0.0), b.angle)], Stroke::new(0.8, color.gamma_multiply(0.6)));
    }
}

fn heart(p: &Painter, at: Pos2, size: f32, angle: f32, color: Color32) {
    let outline = (0..36).map(|i| {
        let (s, c) = (i as f32 * TAU / 36.0).sin_cos();
        let y = 13.0 * c - 5.0 * (2.0 * c * c - 1.0) - 2.0 * (4.0 * c.powi(3) - 3.0 * c) - (8.0 * c.powi(4) - 8.0 * c * c + 1.0);
        at + turn(vec2(16.0 * s.powi(3), -y) * (size / 16.0), angle)
    });
    fill(p, at, outline.collect(), color);
}

fn pumpkin(p: &Painter, floor: Pos2, wide: f32, t: f64, k: usize) {
    let mid = floor - vec2(0.0, wide * 0.36);
    let at = |x: f32, y: f32| mid + vec2(x, y) * wide;
    let s = t * 7.0 + k as f64 * 5.0;
    let candle = (0.78 + 0.12 * s.sin() + 0.1 * (s * 2.3 + 1.0).sin()) as f32;
    let light = Color32::from_rgb(0xFF, 0xB3, 0x30);
    glow(p, mid, wide * 1.7, light.gamma_multiply(0.3 * candle));
    p.add(Shape::convex_polygon(vec![at(-0.05, -0.3), at(-0.02, -0.5), at(0.09, -0.52), at(0.06, -0.3)], Color32::from_rgb(0x4F, 0x7A, 0x36), Stroke::NONE));
    for (x, shade) in [(-0.32, 0xB9500F), (0.32, 0xB9500F), (-0.18, 0xD76414), (0.18, 0xD76414), (0.0, 0xEE7B1E)] {
        let color = Color32::from_rgb((shade >> 16) as u8, (shade >> 8) as u8, shade as u8);
        p.add(egui::epaint::EllipseShape::filled(at(x, 0.0), vec2(0.2, 0.36 - x.abs() * 0.12) * wide, color));
    }
    let face = Color32::from_rgb(0x5A, 0x1E, 0x05).lerp_to_gamma(Color32::from_rgb(0xFF, 0xE0, 0x6A), candle);
    for side in [-1.0, 1.0] {
        p.add(Shape::convex_polygon(vec![at(0.16 * side, -0.17), at(0.07 * side, -0.02), at(0.27 * side, -0.02)], face, Stroke::NONE));
    }
    p.add(Shape::convex_polygon(vec![at(0.0, 0.0), at(-0.04, 0.06), at(0.04, 0.06)], face, Stroke::NONE));
    let mouth = [(-0.31, 0.06), (-0.2, 0.12), (-0.15, 0.18), (-0.09, 0.14), (0.0, 0.15), (0.09, 0.14), (0.15, 0.18), (0.2, 0.12), (0.31, 0.06), (0.2, 0.22), (0.09, 0.27), (0.05, 0.21), (-0.05, 0.21), (-0.09, 0.27), (-0.2, 0.22)];
    let mut mesh = egui::Mesh::default();
    for (x, y) in mouth {
        mesh.colored_vertex(at(x, y), face);
    }
    for [a, b, c] in [[0, 1, 14], [1, 2, 14], [2, 3, 13], [2, 13, 14], [3, 4, 12], [3, 12, 13], [4, 5, 11], [4, 11, 12], [5, 6, 10], [5, 10, 11], [6, 7, 9], [6, 9, 10], [7, 8, 9]] {
        mesh.add_triangle(a, b, c);
    }
    p.add(mesh);
}

/// Two small eggs in a tuft of grass, about 60 wide.
fn eggs(p: &Painter, floor: Pos2, t: f64) {
    let grass = |from: usize, dark: bool| {
        for i in (from..34).step_by(2) {
            let x = -30.0 + i as f32 * 1.8;
            let high = 4.0 + 6.0 * dice(i, 5);
            let lean = 3.0 * (dice(i, 6) - 0.5) + 1.2 * (t * 1.3 + x as f64 * 0.05).sin() as f32;
            let color = if dark { Color32::from_rgb(0x2C, 0x7A, 0x3F) } else { Color32::from_rgb(0x4C, 0xAE, 0x58) };
            p.add(Shape::convex_polygon(vec![floor + vec2(x - 1.3, 0.5), floor + vec2(x + lean, -high), floor + vec2(x + 1.3, 0.5)], color, Stroke::NONE));
        }
    };
    grass(0, true);
    for (i, (x, size, color, band)) in [(-9.0, 8.5, 0x7FB9DC, 0xFFFFFF), (10.0, 7.2, 0xE58AA6, 0xFFE9B0)].into_iter().enumerate() {
        let rgb = |c: u32| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
        // One after the other gives a little shake.
        let own = (t + i as f64 * 1.7).rem_euclid(5.1) as f32;
        let rock = if own < 1.2 { 0.16 * (own * 16.0).sin() * (1.0 - own / 1.2) } else { 0.0 };
        let foot = floor + vec2(x, 0.0);
        let at = |x: f32, y: f32| foot + turn(vec2(x, y - 1.25) * size, rock);
        let half = |y: f32| (1.0 - (y / 1.28).powi(2)).max(0.0).sqrt() * (1.0 + 0.16 * y);
        let outline = (0..40).map(|i| {
            let (s, c) = (i as f32 * TAU / 40.0).sin_cos();
            at(c * (1.0 + 0.16 * s * 1.28), s * 1.28)
        });
        fill(p, at(0.0, 0.0), outline.collect(), rgb(color));
        for y in [-0.42f32, 0.3] {
            let zigzag = (0..=10).map(|n| {
                let y = y + if n % 2 == 0 { 0.11 } else { -0.11 };
                at((n as f32 / 5.0 - 1.0) * half(y) * 0.98, y)
            });
            p.add(Shape::line(zigzag.collect(), Stroke::new(size * 0.13, rgb(band))));
        }
        for n in -2..=2 {
            p.circle_filled(at(n as f32 * 0.38, -0.06), size * 0.085, rgb(band));
        }
        p.add(egui::epaint::EllipseShape::filled(at(-0.36, -0.72), vec2(0.13, 0.2) * size, Color32::WHITE.gamma_multiply(0.45)));
    }
    grass(1, false);
}

fn marks() -> egui::Id {
    egui::Id::unique("season_marks")
}

#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Card,
    Bar,
    /// The start button; there is room above it for something to stand on.
    Shelf,
}

/// Something the season may dress.
pub fn mark(ui: &Ui, on: Rect, part: Part) {
    let seen = ui.clip_rect();
    if seen.contains(on.left_top()) && seen.contains(on.right_top()) {
        ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Vec<(Rect, Part)>>(marks()).push((on, part)));
    }
}

/// Over the whole window, but under menus and questions, and never in the way of a click.
pub fn front(ctx: &egui::Context, season: Option<Season>, game: bool) {
    let marks = ctx.data_mut(|d| d.remove_temp::<Vec<(Rect, Part)>>(marks())).unwrap_or_default();
    let Some(season) = season else { return };
    let area = ctx.content_rect();
    let p = &ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("season")));
    let moving = clock(ctx, game);
    let t = moving.unwrap_or(60.0);
    for (on, part) in marks {
        match (season, part) {
            (Season::Christmas, _) => {
                let full = 0.5 + 0.5 * (t / 40.0).min(1.0) as f32;
                if part == Part::Card {
                    frost(p, on);
                }
                cap(p, on, full * if part == Part::Card { 8.0 } else { 6.5 });
            }
            (Season::Halloween, Part::Shelf) => {
                let foot = on.right_top() - vec2(30.0, -1.0);
                pumpkin(p, foot + vec2(-22.0, 0.0), 19.0, t, 1);
                pumpkin(p, foot, 27.0, t, 0);
            }
            (Season::Halloween, Part::Card) => cobweb(p, on),
            (Season::Easter, Part::Shelf) => eggs(p, on.right_top() - vec2(42.0, 0.0), t),
            _ => {}
        }
    }
    let Some(t) = moving else { return };
    match season {
        Season::Christmas => flakes(p, area, t, 48, 0),
        Season::NewYear => fireworks(p, area, t),
        Season::Halloween => {
            leaves(p, area, t, 9, &[0xD9702B, 0xB5482A, 0xE0A030]);
            bats(p, area, t);
        }
        Season::Easter => leaves(p, area, t, 20, &[0xFFC4D6, 0xFFE3EC, 0xF79DBB]),
        Season::Valentine => {
            for b in drift(area, t, 14, 80, -42.0) {
                let color = [Color32::from_rgb(0xFF, 0x4D, 0x6D), Color32::from_rgb(0xFF, 0x8F, 0xA3)][b.i % 2];
                heart(p, b.at, 3.5 + 5.0 * b.near, 0.25 * b.angle.sin(), color.gamma_multiply(0.3 + 0.45 * b.near));
            }
        }
    }
}

/// Behind the cards, where it can be denser without covering any text.
pub fn back(ui: &Ui, season: Season, game: bool) {
    if season == Season::Christmas
        && let Some(t) = clock(ui.ctx(), game)
    {
        flakes(ui.painter(), ui.max_rect(), t, 90, 20);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lasting_lag_stops_the_snow() {
        let run = |gaps: &[f64]| gaps.iter().fold(0, |late, gap| strain(late, *gap, 0.016).min(LATE));
        assert_eq!(run(&[0.07; 40]), LATE);
        assert!(run(&[0.016, 0.016, 0.016, 0.3].repeat(50)) < LATE);
        assert_eq!(run(&[0.033; 200]), 0);
    }

    #[test]
    fn the_calendar_picks_the_season() {
        let day = |text: &str| of(text.parse().unwrap());
        for (from, to, season) in [
            ("2026-12-01", "2026-12-30", Season::Christmas),
            ("2026-12-31", "2027-01-01", Season::NewYear),
            ("2027-01-02", "2027-01-06", Season::Christmas),
            ("2027-02-14", "2027-02-14", Season::Valentine),
            ("2027-03-21", "2027-03-29", Season::Easter),
            ("2027-10-24", "2027-11-01", Season::Halloween),
        ] {
            assert_eq!((day(from), day(to)), (Some(season), Some(season)), "{from}");
        }
        for none in ["2027-01-07", "2027-02-13", "2027-03-20", "2027-03-30", "2027-10-23", "2027-11-02", "2027-11-30"] {
            assert_eq!(day(none), None, "{none}");
        }
        for (year, sunday) in [(1954, "1954-04-18"), (1981, "1981-04-19"), (2024, "2024-03-31"), (2025, "2025-04-20"), (2038, "2038-04-25")] {
            assert_eq!(easter(year).to_string(), sunday);
        }
    }
}
