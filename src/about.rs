//! What the hub knows about Elbstadt without asking the server. Shown only for the
//! submod's own mod ids; whatever the catalog says about it comes first.

use crate::SUBMOD_IDS;
use crate::mods::{About, Feature};
use crate::theme::icon;

pub const NAME: &str = "Elbstadt";

pub fn built_in(mod_id: &str) -> About {
    if !SUBMOD_IDS.contains(&mod_id) {
        return About::default();
    }
    let feature = |icon, title: &str, text: &str| Feature { icon, title: title.into(), text: text.into() };
    About {
        title: NAME.into(),
        tagline: "Zwei Ufer. Eine Stadt.".into(),
        text: "Elbstadt baut auf AUBMP auf und bringt neue Wachen, neue Fahrzeuge und eine eigene Leitstelle im Browser mit. \
               Einer disponiert, die anderen fahren, allein oder im Mehrspieler."
            .into(),
        color: String::new(),
        icon: "builtin:icon".into(),
        logo: "builtin:logo".into(),
        banner: "builtin:banner".into(),
        images: ["builtin:station", "builtin:truck", "builtin:helicopter"].map(String::from).into(),
        features: vec![
            feature(icon::HEADSET, "Eigene Leitstelle", "Karte, Funk und Einsätze im Browser, dazu ein Alarmmonitor für jeden Spieler"),
            feature(icon::BUILDINGS, "Acht Standorte", "Vier Feuerwachen, Rettungswache, zwei Notarztwachen und eine Betriebsfeuerwehr"),
            feature(icon::FIRST_AID, "OrgL Rettungsdienst", "Verteilt Patienten auf die Kliniken und sieht, wo Betten frei sind"),
            feature(icon::CREW, "Springer", "Fahrzeuge teilen sich Personal, der erste Alarm bekommt die Besatzung"),
            feature(icon::PACKAGE, "Wechsellader", "Jeder Wechsellader kann jeden Abrollbehälter bringen"),
            feature(icon::ANCHOR, "Einsätze im Hafen", "Höhenrettung auf Containerbrücken und Leitern an der Kaimauer"),
        ],
        links: vec![
            ("Handbuch".into(), "https://game.aublst.de/handbuch/".into()),
            ("Discord".into(), crate::DISCORD.into()),
        ],
    }
}
