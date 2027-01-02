//! The page for playing together without an open port.

use super::*;
use crate::tunnel::{self, Found, Peer, Tunnel, Visit};
use std::sync::atomic::Ordering::Relaxed;

const REG_RELAY: &str = "TunnelRelay";
const ADDRESS: &str = "127.0.0.1";

pub struct Page {
    tunnel: Option<Tunnel>,
    code: String,
    relay: String,
    error: Option<String>,
    copied: Option<Instant>,
}

fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(theme::dim())).wrap());
}

fn warning(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(with_icon(icon::WARN, text)).color(theme::WARN_TEXT)).wrap());
}

fn waiting(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        theme::spinner(ui, 18.0);
        ui.label(RichText::new(text).color(theme::dim()));
    });
    ui.ctx().request_repaint_after(Duration::from_millis(200));
}

fn primary(ui: &mut Ui, on: bool, glyph: &str, text: &str) -> bool {
    let label = RichText::new(with_icon(glyph, text)).size(14.5).color(theme::ON_PRIMARY);
    ui.add_enabled(on, egui::Button::new(label).fill(theme::PRIMARY).corner_radius(6).min_size(vec2(ui.available_width(), 40.0))).clicked()
}

fn stop(ui: &mut Ui, text: &str) -> bool {
    let label = RichText::new(with_icon(icon::DISCONNECT, text)).color(theme::BAD_TEXT);
    ui.add(egui::Button::new(label).min_size(vec2(ui.available_width(), 32.0))).clicked()
}

/// How the way to the other side is. What it carried so far tells what a relay has to bear.
fn way(peer: &Peer) -> (Color32, String) {
    let (color, way) = match peer.direct {
        None => return (theme::WARN, "Verbindung wird aufgebaut".into()),
        Some(true) => (theme::GOOD, "Direkt verbunden"),
        Some(false) => (theme::WARN, "Über das Relay verbunden"),
    };
    (color, format!("{way}, {} ms, {:.1} MB", peer.delay.as_millis(), peer.bytes as f64 / 1e6))
}

fn line(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        dot(ui, color);
        ui.label(text);
    });
}

/// How far the last try to join came. Without it a game that only says "Server nicht gefunden" gives no hint where to look.
fn last_visit(ui: &mut Ui, visit: &Visit) {
    match visit.found.get() {
        None => line(ui, theme::WARN, "EM4 will beitreten, warte auf EM4 beim Host"),
        Some(Found::NotRunning) => warning(ui, "Beitritt ging nicht: Beim Host läuft EM4 nicht."),
        Some(Found::NotWaiting) => warning(ui, "Beitritt ging nicht: Beim Host läuft EM4, wartet aber nicht auf Mitspieler. Das tut es erst im Warteraum."),
        Some(Found::Taken) => warning(ui, "Beitritt ging nicht: Beim Host belegt ein anderes Programm den Port 58282, vielleicht ein zweiter Hub. Schließ es und stell das Spiel neu."),
        Some(Found::Reserved) => warning(ui, "Beitritt ging nicht: Windows hat beim Host den Port 58282 reserviert, EM4 kann dort nicht hosten. Oft hilft ein Neustart des PCs, oder jemand anderes hostet."),
        Some(Found::Refused) => warning(ui, "Beitritt ging nicht: Beim Host wartet EM4, nimmt die Verbindung vom Hub aber nicht an. Vielleicht blockt sie dort ein Virenscanner."),
        Some(Found::Silence) => warning(ui, "Beitritt ging nicht: Der Hub vom Host hat nicht geantwortet."),
        Some(Found::Game) => {
            let (there, back) = (visit.to_host.load(Relaxed), visit.to_player.load(Relaxed));
            let (color, now) = match visit.over.get() {
                None => (theme::GOOD, "läuft".into()),
                Some(took) => (theme::OFF, format!("getrennt nach {} s", took.as_secs())),
            };
            line(ui, color, "Letzter Beitritt: EM4 beim Host erreicht");
            hint(ui, &format!("{there} Byte zum Host, {back} Byte zurück, {now}"));
        }
    }
}

impl Page {
    pub fn new() -> Self {
        Page { tunnel: None, code: String::new(), relay: read_setting(REG_RELAY, ""), error: None, copied: None }
    }

    pub fn busy(&self) -> bool {
        self.tunnel.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, left: egui::Rect, right: egui::Rect) {
        if let Some(why) = self.tunnel.as_ref().and_then(Tunnel::ended) {
            self.error = Some(why);
            self.tunnel = None;
        }
        let hosting = self.tunnel.as_ref().map(|t| t.hosting);
        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            egui::ScrollArea::vertical().id_salt("multiplayer_left").show(ui, |ui| {
                if let Some(error) = &self.error {
                    panel(ui, |ui| warning(ui, error));
                }
                card(ui, "Spiel hosten", |ui| self.host(ui, hosting));
                card(ui, "Relay (zum Testen)", |ui| self.relay(ui, hosting.is_some()));
            });
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            egui::ScrollArea::vertical().id_salt("multiplayer_right").show(ui, |ui| {
                card(ui, "Mitspielen", |ui| self.join(ui, hosting));
            });
        });
    }

    fn host(&mut self, ui: &mut Ui, hosting: Option<bool>) {
        if hosting != Some(true) {
            hint(ui, "Du bekommst einen Code für deine Mitspieler. Einen Port musst du nicht freigeben.");
            if primary(ui, hosting.is_none(), icon::CREW, "Sitzung hosten") {
                self.error = None;
                self.tunnel = Some(Tunnel::host(tunnel::read_relay(&self.relay)));
            }
            return;
        }
        let Some(tunnel) = &self.tunnel else { return };
        let (code, visit, peers) = (tunnel.code(), tunnel.visit(), tunnel.peers());
        if let Some(code) = code {
            hint(ui, "1. Schick diesen Code deinen Mitspielern. Wer ihn hat, kommt in dein Spiel.");
            self.copy_field(ui, &code, 11.5);
            hint(ui, "2. Geh in EM4 auf Multiplayer, Spiel stellen und erstelle einen privaten Server. Lass den Hub offen.");
            ui.separator();
            if let Some(visit) = visit {
                last_visit(ui, &visit);
            }
            if peers.is_empty() {
                line(ui, theme::OFF, "Noch niemand verbunden");
            }
            for (i, (color, text)) in peers.iter().map(way).enumerate() {
                line(ui, color, &format!("Mitspieler {}: {text}", i + 1));
            }
        } else {
            waiting(ui, "Code wird geholt");
        }
        if stop(ui, "Sitzung beenden") {
            self.tunnel = None;
        }
    }

    fn join(&mut self, ui: &mut Ui, hosting: Option<bool>) {
        if hosting != Some(false) {
            hint(ui, "Du brauchst den Code vom Host und dieselbe Mod in derselben Version.");
            let field = egui::TextEdit::singleline(&mut self.code)
                .hint_text(RichText::new("Code vom Host").color(theme::hint()))
                .margin(Margin::symmetric(10, 8))
                .desired_width(ui.available_width());
            let field = ui.add_enabled(hosting.is_none(), field);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = hosting.is_none() && !self.code.trim().is_empty();
            if primary(ui, ready, icon::CONNECT, "Verbinden") || enter && ready {
                self.error = None;
                match Tunnel::join(&self.code) {
                    Ok(tunnel) => self.tunnel = Some(tunnel),
                    Err(e) => self.error = Some(e),
                }
            }
            return;
        }
        match self.tunnel.as_ref().and_then(|t| t.peers().first().map(way)) {
            Some((color, text)) => {
                line(ui, color, &text);
                hint(ui, "Geh in EM4 auf Multiplayer, Spiel beitreten, LAN. Steht das Spiel dort nicht, nimm Direkt-IP und gib diese Adresse ein. Lass den Hub offen.");
                self.copy_field(ui, ADDRESS, 22.0);
                if let Some(visit) = self.tunnel.as_ref().and_then(Tunnel::visit) {
                    last_visit(ui, &visit);
                }
            }
            None => waiting(ui, "Verbinde mit dem Host"),
        }
        if stop(ui, "Trennen") {
            self.tunnel = None;
        }
    }

    fn relay(&mut self, ui: &mut Ui, busy: bool) {
        hint(ui, "Klappt keine direkte Verbindung, läuft das Spiel über ein Relay. Leer nimmt der Hub die öffentlichen von iroh. Nur der Host stellt das ein, der Code sagt es den anderen.");
        let field = egui::TextEdit::singleline(&mut self.relay)
            .hint_text(RichText::new("relay.beispiel.de").color(theme::hint()))
            .margin(Margin::symmetric(10, 8))
            .desired_width(ui.available_width());
        if ui.add_enabled(!busy, field).changed() {
            write_setting(REG_RELAY, self.relay.trim());
        }
        if !self.relay.trim().is_empty() && tunnel::read_relay(&self.relay).is_none() {
            warning(ui, "Das ist keine gültige Adresse, der Hub nimmt die öffentlichen Relays.");
        }
    }

    /// A click copies it.
    fn copy_field(&mut self, ui: &mut Ui, text: &str, size: f32) {
        let copied = self.copied.is_some_and(|at| at.elapsed() < Duration::from_millis(1500));
        let (shown, color) = if copied { (with_icon(icon::CHECK, "Kopiert"), theme::GOOD_TEXT) } else { (text.to_string(), theme::STRONG) };
        let font = if copied { egui::FontId::proportional(14.0) } else { egui::FontId::monospace(size) };
        let label = egui::Button::new(RichText::new(shown).font(font).color(color)).wrap().fill(theme::field()).corner_radius(6);
        if ui.add(label.min_size(vec2(ui.available_width(), 52.0))).on_hover_text("Klicken kopiert").clicked() {
            ui.ctx().copy_text(text.into());
            self.copied = Some(Instant::now());
            ui.ctx().request_repaint_after(Duration::from_millis(1600));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(shape: &egui::Shape, found: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, found)),
            egui::Shape::Text(text) if !text.galley.text().is_empty() => found.push((text.galley.text().into(), text.visual_bounding_rect())),
            _ => {}
        }
    }

    /// The columns of the smallest window the hub allows.
    fn drawn(tunnel: Option<Tunnel>) -> String {
        let columns = [40.0, 400.0].map(|x| egui::Rect::from_min_size(egui::pos2(x, 0.0), vec2(330.0, 900.0)));
        let mut page = Page { tunnel, code: String::new(), relay: String::new(), error: None, copied: None };
        let ctx = egui::Context::default();
        window::style(&ctx);
        let mut found = Vec::new();
        for _ in 0..3 {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(960.0, 900.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| page.show(ui, columns[0], columns[1]));
            out.textures_delta.clear();
            found.clear();
            out.shapes.iter().for_each(|s| texts(&s.shape, &mut found));
        }
        for (text, at) in &found {
            assert!(columns.iter().any(|c| at.left() >= c.left() - 1.0 && at.right() <= c.right() + 1.0), "sticks out: {text}");
        }
        found.into_iter().map(|(text, _)| text + "\n").collect()
    }

    #[test]
    fn every_state_fits_and_says_what_to_do() {
        let idle = drawn(None);
        assert!(idle.contains("Sitzung hosten") && idle.contains("Verbinden"), "{idle}");
        let code = format!("{}@relay.example.org", "a1".repeat(32));
        let hosting = drawn(Some(Tunnel::pretend(true, Some(&code))));
        assert!(hosting.contains(&code) && hosting.contains("Noch niemand verbunden") && hosting.contains("Sitzung beenden"), "{hosting}");
        assert!(drawn(Some(Tunnel::pretend(true, None))).contains("Code wird geholt"));
        let visited = |found| drawn(Some(Tunnel::pretend(true, Some(&code)).pretend_visit(found)));
        let played = visited(Found::Game);
        assert!(played.contains("75 Byte zum Host, 0 Byte zurück, getrennt nach 0 s"), "{played}");
        for found in Found::ALL.into_iter().filter(|f| *f != Found::Game) {
            assert!(visited(found).contains("Beitritt ging nicht"), "{found:?}");
        }
        assert!(drawn(Some(Tunnel::pretend(false, None))).contains("Trennen"));
    }
}
