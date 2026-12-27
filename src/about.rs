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
        text: "Elbstadt ist eine Großstadt an der Elbe, gebaut auf AUBMP, mit vier Feuerwachen, eigenem Rettungsdienst und einem Hafen. \
               Einer sitzt in der Leitstelle im Browser und alarmiert, die anderen fahren die Einsätze im Spiel. \
               Wer allein spielt, macht beides."
            .into(),
        color: String::new(),
        icon: "builtin:icon".into(),
        logo: "builtin:logo".into(),
        banner: "builtin:banner".into(),
        images: ["builtin:bridge", "builtin:station", "builtin:harbour"].map(String::from).into(),
        features: vec![
            feature(icon::HEADSET, "Leitstelle im Browser", "Karte, Funk und ein Alarmmonitor für jeden Spieler. Alarmiert wird mit oder ohne Sondersignal"),
            feature(icon::BUILDINGS, "Acht Wachen", "Vier Feuerwachen, Rettungswache 41, die Notarztwachen 21 und 42 und eine Betriebsfeuerwehr"),
            feature(icon::TRUCK, "Geordnet ausrücken", "Wird ein ganzer Zug alarmiert, sammelt er sich vor der Halle und fährt in Reihenfolge los"),
            feature(icon::AIRCRAFT, "Christoph Elbstadt", "Die H145 des ADAC steht an der Uniklinik. Bei Unwetter bleibt sie am Boden"),
            feature(icon::FIRST_AID, "OrgL Rettungsdienst", "Sichtet Verletzte, sieht die freien Betten und verteilt die Patienten auf die Kliniken"),
            feature(icon::CREW, "Springer", "Mehrere Fahrzeuge teilen sich eine Besatzung. Das zuerst alarmierte rückt aus"),
            feature(icon::PACKAGE, "Wechsellader", "Jeder bringt jeden Abrollbehälter. Der mit Kran lädt auch Holzkisten in die Mulde"),
            feature(icon::ANCHOR, "Hafen", "Höhenrettung auf Containerbrücken, Leitern an der Kaimauer, dazu Taucher und Boote"),
        ],
        links: vec![
            ("Handbuch".into(), "https://game.aublst.de/handbuch/".into()),
            ("Discord".into(), crate::DISCORD.into()),
        ],
    }
}
