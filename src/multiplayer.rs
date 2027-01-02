//! The page for playing together without an open port.

use super::*;
use crate::tunnel::{self, Found, Mod, OwnMod, Peer, Tunnel, Visit};

const ADDRESS: &str = "127.0.0.1";

pub struct Page {
    tunnel: Option<Tunnel>,
    /// The mod chosen below, for the others to compare.
    own: OwnMod,
    code: String,
    /// The code came from a link.
    invited: bool,
    error: Option<String>,
    /// The player wants to update the mod; the app opens its page.
    pub update_mod: bool,
    /// What was copied last.
    copied: Option<(String, Instant)>,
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

fn line(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        dot(ui, color);
        ui.label(text);
    });
}

/// How the way to the other side is, and what it carried so far. That tells what a relay has to bear.
fn way(ui: &mut Ui, name: &str, peer: &Peer) {
    let small = |text: String| RichText::new(text).size(12.0).color(theme::dim());
    ui.horizontal(|ui| {
        let way = match peer.direct {
            None => "Verbindung wird aufgebaut".into(),
            Some(true) => format!("Direkt verbunden, {} ms", peer.delay.as_millis()),
            Some(false) => format!("Über das Relay, {} ms", peer.delay.as_millis()),
        };
        ui.label(small(format!("{name}{way}")));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(small(with_icon(icon::UPLOAD, &mods::size_text(peer.sent)))).on_hover_text("Gesendet");
            ui.label(small(with_icon(icon::DOWNLOAD, &mods::size_text(peer.received)))).on_hover_text("Empfangen");
        });
    });
}

/// "12 Minuten"
fn span(time: Duration) -> String {
    let count = |n: u64, one: &str, more: &str| format!("{n} {}", if n == 1 { one } else { more });
    match time.as_secs() {
        s @ ..60 => count(s, "Sekunde", "Sekunden"),
        s @ ..3600 => count(s / 60, "Minute", "Minuten"),
        s => format!("{} Std. {} Min.", s / 3600, s / 60 % 60),
    }
}

/// Why the last try to join failed. Without it a game that only says "Server nicht gefunden" gives no hint where to look.
fn failure(found: Found) -> Option<&'static str> {
    Some(match found {
        Found::Game => return None,
        Found::NotRunning => "Beim Host läuft EM4 nicht.",
        Found::NotWaiting => "Beim Host läuft EM4, wartet aber nicht auf Mitspieler. Das tut es erst im Warteraum.",
        Found::Taken => "Beim Host belegt ein anderes Programm den Port 58282, vielleicht ein zweiter Companion. Schließ es und stell das Spiel neu.",
        Found::Reserved => "Windows hat beim Host den Port 58282 reserviert, EM4 kann dort nicht hosten. Oft hilft ein Neustart des PCs, oder jemand anderes hostet.",
        Found::Refused => "Beim Host wartet EM4, nimmt die Verbindung vom Companion aber nicht an. Vielleicht blockt sie dort ein Virenscanner.",
        Found::Silence => "Der Companion vom Host hat nicht geantwortet.",
    })
}

/// Where the round stands: colour, title, and what the player does about it.
fn standing(hosting: bool, connected: bool, visits: &[Arc<Visit>]) -> (Color32, String, String) {
    let playing: Vec<_> = visits.iter().filter(|v| v.found.get() == Some(&Found::Game) && v.over.get().is_none()).collect();
    let last = visits.last();
    if let Some(why) = last.and_then(|v| failure(*v.found.get()?)) {
        return (theme::WARN, "Beitritt ging nicht".into(), why.into());
    }
    if let Some(first) = playing.first() {
        let title = match (hosting, playing.len()) {
            (false, _) => "Du spielst mit".into(),
            (true, 1) => "Ein Mitspieler ist im Spiel".into(),
            (true, n) => format!("{n} Mitspieler sind im Spiel"),
        };
        return (theme::GOOD, title, format!("Seit {}. Lass den Companion offen.", span(first.began.elapsed())));
    }
    if last.is_some_and(|v| v.found.get().is_none()) {
        return (theme::WARN, "Beitritt läuft".into(), "Warte auf EM4 beim Host.".into());
    }
    if let Some(took) = last.and_then(|v| v.over.get()) {
        let title = if hosting { "Niemand ist im Spiel" } else { "Du bist nicht mehr im Spiel" };
        return (theme::OFF, title.into(), format!("Der letzte Beitritt endete nach {}.", span(*took)));
    }
    match (hosting, connected) {
        (true, false) => (theme::OFF, "Noch niemand verbunden".into(), "Sobald jemand deinen Link nutzt, siehst du es hier.".into()),
        (true, true) => (theme::WARN, "Verbunden, aber noch nicht im Spiel".into(), "Dein Mitspieler muss jetzt in EM4 beitreten.".into()),
        (false, _) => (theme::WARN, "Jetzt in EM4 beitreten".into(), "Geh auf Multiplayer, Spiel beitreten, LAN. Steht das Spiel dort nicht, nimm Direkt-IP mit der Adresse unten.".into()),
    }
}

#[derive(Debug, PartialEq)]
enum Fit {
    Fine,
    /// It can't work like this, and here an update helps.
    UpdateHere,
    Wrong,
}

/// What the mods of both sides mean for the round. EM4 itself gives no reason when they differ.
fn fit(hosting: bool, own: &Mod, theirs: &Mod) -> (Fit, String) {
    let ours = |m: &Mod| SUBMOD_IDS.contains(&m.id.as_str());
    let who = if hosting { "Dein Mitspieler" } else { "Der Host" };
    if own.id != theirs.id && !(ours(own) && ours(theirs)) {
        let fix = if hosting { "Einer von euch muss die Mod wechseln." } else { "Stell unten auf dieselbe Mod um." };
        return (Fit::Wrong, format!("{who} hat {} gewählt, du {}. {fix}", theirs.name, own.name));
    }
    let (Some(mine), Some(other)) = (&own.version, &theirs.version) else {
        return (Fit::Fine, format!("Ihr habt beide {}. Ob die Version gleich ist, lässt sich nicht prüfen.", own.name));
    };
    if mine == other {
        return (Fit::Fine, format!("Ihr habt beide {} {mine}.", own.name));
    }
    let (fit, fix) = match (update::newer(other, mine), hosting) {
        (true, _) => (Fit::UpdateHere, "Bring deine auf denselben Stand."),
        (false, true) => (Fit::Wrong, "Dort fehlt das Update."),
        (false, false) => (Fit::Wrong, "Beim Host fehlt das Update."),
    };
    (fit, format!("{who} hat {} {other}, du hast {mine}. {fix}", own.name))
}

/// True when the player wants to update the mod.
fn status(ui: &mut Ui, tunnel: &Tunnel, peers: &[Peer], own: Option<&Mod>) -> bool {
    let mut update = false;
    let (color, title, detail) = standing(tunnel.hosting, !peers.is_empty(), &tunnel.visits());
    egui::Frame::new().fill(theme::field()).stroke(Stroke::new(1.0, theme::border())).corner_radius(7).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            dot(ui, color);
            ui.label(RichText::new(title).size(15.0).family(theme::semibold()).color(theme::STRONG));
        });
        hint(ui, &detail);
        for (i, peer) in peers.iter().enumerate() {
            way(ui, &if peers.len() > 1 { format!("{}: ", i + 1) } else { String::new() }, peer);
            let Some((own, theirs)) = own.zip(peer.plays.as_ref()) else { continue };
            let (fit, text) = fit(tunnel.hosting, own, theirs);
            if fit == Fit::Fine {
                hint(ui, &text);
                continue;
            }
            warning(ui, &text);
            update |= fit == Fit::UpdateHere && ui.push_id(i, |ui| ui.button(with_icon(icon::DOWNLOAD, &format!("{} aktualisieren", own.name)))).inner.clicked();
        }
    });
    update
}

impl Page {
    pub fn new() -> Self {
        Page { tunnel: None, own: OwnMod::default(), code: String::new(), invited: false, error: None, update_mod: false, copied: None }
    }

    pub fn set_mod(&self, own: Option<Mod>) {
        *self.own.lock().unwrap() = own;
    }

    /// For Discord: whether the player hosts, how many play, and the link into the round.
    pub fn round(&self) -> Option<(bool, usize, Option<String>)> {
        let tunnel = self.tunnel.as_ref()?;
        let playing = tunnel.visits().iter().filter(|v| v.found.get() == Some(&Found::Game) && v.over.get().is_none()).count();
        Some((tunnel.hosting, playing, tunnel.code().map(|code| format!("{}{code}", invite::PAGE))))
    }

    pub fn busy(&self) -> bool {
        self.tunnel.is_some()
    }

    /// Only fills in the code: a click on a link somewhere must not connect to a stranger.
    pub fn invite(&mut self, link: &str) {
        self.error = None;
        if !tunnel::is_code(link) {
            self.error = Some("Der Einladungslink ist nicht vollständig. Lass ihn dir noch einmal schicken.".into());
            return;
        }
        self.code = tunnel::bare_code(link);
        self.invited = true;
        if self.busy() {
            self.error = Some("Beende zuerst die laufende Sitzung. Der Code aus der Einladung steht dann schon unter Mitspielen.".into());
        }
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
            hint(ui, "Du bekommst einen Link für deine Mitspieler. Einen Port musst du nicht freigeben.");
            if primary(ui, hosting.is_none(), icon::CREW, "Sitzung hosten") {
                self.error = None;
                self.tunnel = Some(Tunnel::host(self.own.clone()));
            }
            return;
        }
        let Some(tunnel) = &self.tunnel else { return };
        if let Some(code) = tunnel.code() {
            self.update_mod |= status(ui, tunnel, &tunnel.peers(), self.own.lock().unwrap().as_ref());
            hint(ui, "1. Schick den Link deinen Mitspielern. Wer ihn hat, kommt in dein Spiel.");
            let link = format!("{}{code}", invite::PAGE);
            let copied = self.copied(&link);
            if primary(ui, true, if copied { icon::CHECK } else { icon::COPY }, if copied { "Kopiert" } else { "Einladungslink kopieren" }) {
                self.copy(ui, &link);
            }
            hint(ui, "Geht der Link nicht, hilft der Code. Den tragen sie im Companion unter Mitspielen ein.");
            self.copy_field(ui, &code, 11.5);
            hint(ui, "2. Geh in EM4 auf Multiplayer, Spiel stellen und erstelle einen privaten Server. Lass den Companion offen.");
            if !code.contains('@') {
                hint(ui, &format!("{} antwortet gerade nicht, deshalb helfen die öffentlichen Relays von iroh aus.", tunnel::RELAY));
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
            if self.invited {
                line(ui, theme::GOOD, "Einladung übernommen");
                hint(ui, "Klick auf Verbinden, wenn du weißt, von wem sie ist. Du brauchst dieselbe Mod in derselben Version.");
            } else {
                hint(ui, "Du brauchst den Link oder Code vom Host und dieselbe Mod in derselben Version.");
            }
            let field = egui::TextEdit::singleline(&mut self.code)
                .hint_text(RichText::new("Link oder Code vom Host").color(theme::hint()))
                .margin(Margin::symmetric(10, 8))
                .desired_width(ui.available_width());
            let field = ui.add_enabled(hosting.is_none(), field);
            self.invited &= !field.changed();
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = hosting.is_none() && !self.code.trim().is_empty();
            if primary(ui, ready, icon::CONNECT, "Verbinden") || enter && ready {
                (self.error, self.invited) = (None, false);
                match Tunnel::join(&self.code, self.own.clone()) {
                    Ok(tunnel) => self.tunnel = Some(tunnel),
                    Err(e) => self.error = Some(e),
                }
            }
            return;
        }
        let Some(tunnel) = &self.tunnel else { return };
        let (peers, playing) = (tunnel.peers(), tunnel.visits().iter().any(|v| v.found.get() == Some(&Found::Game) && v.over.get().is_none()));
        if peers.is_empty() {
            waiting(ui, "Verbinde mit dem Host");
        } else {
            self.update_mod |= status(ui, tunnel, &peers, self.own.lock().unwrap().as_ref());
            if !playing {
                self.copy_field(ui, ADDRESS, 22.0);
            }
        }
        if stop(ui, "Trennen") {
            self.tunnel = None;
        }
    }

    fn copied(&self, text: &str) -> bool {
        self.copied.as_ref().is_some_and(|(what, at)| what == text && at.elapsed() < Duration::from_millis(1500))
    }

    fn copy(&mut self, ui: &Ui, text: &str) {
        ui.ctx().copy_text(text.into());
        self.copied = Some((text.into(), Instant::now()));
        ui.ctx().request_repaint_after(Duration::from_millis(1600));
    }

    /// A click copies it.
    fn copy_field(&mut self, ui: &mut Ui, text: &str, size: f32) {
        let copied = self.copied(text);
        let (shown, color) = if copied { (with_icon(icon::CHECK, "Kopiert"), theme::GOOD_TEXT) } else { (text.to_string(), theme::STRONG) };
        let font = if copied { egui::FontId::proportional(14.0) } else { egui::FontId::monospace(size) };
        let label = egui::Button::new(RichText::new(shown).font(font).color(color)).wrap().fill(theme::field()).corner_radius(6);
        if ui.add(label.min_size(vec2(ui.available_width(), 52.0))).on_hover_text("Klicken kopiert").clicked() {
            self.copy(ui, text);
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

    /// Left edges of the columns in the smallest window the hub allows.
    const COLUMNS: [f32; 2] = [40.0, 400.0];

    fn drawn(tunnel: Option<Tunnel>) -> String {
        shown(Page { tunnel, ..Page::new() })
    }

    fn shown(mut page: Page) -> String {
        let columns = COLUMNS.map(|x| egui::Rect::from_min_size(egui::pos2(x, 0.0), vec2(330.0, 900.0)));
        let ctx = egui::Context::default();
        window::style(&ctx);
        let mut found = Vec::new();
        for _ in 0..3 {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(960.0, 900.0));
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| page.show(ui, columns[0], columns[1]));
            out.textures_delta.clear();
            found.clear();
            for s in &out.shapes {
                let from = found.len();
                texts(&s.shape, &mut found);
                // A field shows only part of a long code.
                found[from..].iter_mut().for_each(|(_, at)| *at = at.intersect(s.clip_rect));
            }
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
        let code = format!("{}@{}", "a1".repeat(32), tunnel::RELAY);
        let hosting = drawn(Some(Tunnel::pretend(true, Some(&code))));
        assert!(hosting.contains(&code) && hosting.contains("Noch niemand verbunden") && hosting.contains("Sitzung beenden"), "{hosting}");
        assert!(drawn(Some(Tunnel::pretend(true, None))).contains("Code wird geholt"));
        assert!(!hosting.contains("öffentlichen Relays") && hosting.contains("Einladungslink kopieren"), "{hosting}");
        assert!(drawn(Some(Tunnel::pretend(true, Some(&code[..64])))).contains("öffentlichen Relays"));
        let visited = |found, over| drawn(Some(Tunnel::pretend(true, Some(&code)).pretend_visit(found, over)));
        assert!(visited(Found::Game, false).contains("Ein Mitspieler ist im Spiel\nSeit 0 Sekunden."));
        assert!(visited(Found::Game, true).contains("endete nach 0 Sekunden"));
        for found in Found::ALL.into_iter().filter(|f| *f != Found::Game) {
            assert!(visited(found, true).contains("Beitritt ging nicht"), "{found:?}");
        }
        assert!(drawn(Some(Tunnel::pretend(false, None))).contains("Trennen"));
    }

    #[test]
    fn a_link_fills_in_the_code_but_does_not_connect() {
        let code = "a1".repeat(32);
        let mut page = Page::new();
        page.invite(&format!("em4hub://mitspielen/{code}"));
        assert!(page.code == code && !page.busy());
        assert!(shown(page).contains("Einladung übernommen"));

        let mut page = Page { tunnel: Some(Tunnel::pretend(false, None)), ..Page::new() };
        page.invite(&code);
        assert!(shown(page).contains("Beende zuerst die laufende Sitzung"));
        let mut page = Page::new();
        page.invite("em4hub://mitspielen/abc");
        assert!(page.code.is_empty() && shown(page).contains("nicht vollständig"));
    }

    #[test]
    fn who_has_to_update_is_said() {
        let plays = |id: &str, version: Option<&str>| Mod { id: id.into(), name: id.into(), version: version.map(Into::into) };
        let said = |hosting, own, theirs| fit(hosting, &own, &theirs);
        let (old, new) = (|| plays("ELBMP", Some("0.7.1")), || plays("ELBMP", Some("0.7.10")));
        assert_eq!(said(false, old(), new()), (Fit::UpdateHere, "Der Host hat ELBMP 0.7.10, du hast 0.7.1. Bring deine auf denselben Stand.".into()));
        assert_eq!(said(true, new(), old()), (Fit::Wrong, "Dein Mitspieler hat ELBMP 0.7.1, du hast 0.7.10. Dort fehlt das Update.".into()));
        assert!(said(false, new(), old()).1.ends_with("Beim Host fehlt das Update."));
        assert_eq!(said(true, new(), new()), (Fit::Fine, "Ihr habt beide ELBMP 0.7.10.".into()));
        assert_eq!(said(false, plays("AUBMP", None), new()).0, Fit::Wrong);
        assert_eq!(said(false, plays("AUBMP", None), plays("AUBMP", None)).0, Fit::Fine);
        assert_eq!(said(false, plays("AUBPlus", Some("0.7.1")), old()).0, Fit::Fine, "the same mod before its new id");
    }

    #[test]
    fn the_way_fits_with_four_players() {
        let ctx = egui::Context::default();
        window::style(&ctx);
        let (mut found, mut width) = (Vec::new(), 0.0);
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_max_width(270.0);
                width = ui.max_rect().width();
                way(ui, "3: ", &Peer { direct: Some(false), delay: Duration::from_millis(188), received: 104_333_312, sent: 104_333_312, plays: None });
            });
            out.textures_delta.clear();
            found.clear();
            out.shapes.iter().for_each(|s| texts(&s.shape, &mut found));
        }
        assert!(found.len() == 3 && found[0].1.right() < found[2].1.left() && width <= 270.0, "{found:?}");
    }

    #[test]
    fn a_time_reads_as_one_says_it() {
        let text = |s| span(Duration::from_secs(s));
        assert_eq!([text(1), text(59), text(60), text(719), text(3900)], ["1 Sekunde", "59 Sekunden", "1 Minute", "11 Minuten", "1 Std. 5 Min."]);
    }
}
