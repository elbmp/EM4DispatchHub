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
        text: "Elbstadt ist eine Großstadt an der Elbe mit vier Feuerwachen, eigenem Rettungsdienst und einem Hafen. Grundlage ist die Mod AUBMP. \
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
            feature(icon::BUILDINGS, "Acht Wachen", "Vier Feuerwachen, die Rettungswache des ASB, zwei Notarztwachen und eine Betriebsfeuerwehr"),
            feature(icon::TRUCK, "Geordnet ausrücken", "ELW, HLF und Drehleiter warten vor ihren Toren aufeinander und fahren dann hintereinander los"),
            feature(icon::AIRCRAFT, "Christoph Elbstadt", "Der Hubschrauber des ADAC steht an der Uniklinik. Bei Unwetter bleibt er am Boden"),
            feature(icon::FIRST_AID, "OrgL Rettungsdienst", "Der Organisatorische Leiter sichtet Verletzte, sieht die freien Betten und verteilt die Patienten auf die Kliniken"),
            feature(icon::CREW, "Springer", "Mehrere Fahrzeuge teilen sich eine Besatzung. Das zuerst alarmierte rückt aus"),
            feature(icon::PACKAGE, "Wechsellader", "Jeder Wechsellader kann jeden Abrollbehälter bringen. Der mit Kran lädt auch Holzkisten in die Mulde"),
            feature(icon::ANCHOR, "Hafen", "Höhenrettung auf Containerbrücken, Leitern an der Kaimauer, dazu Taucher und Boote"),
        ],
        links: vec![
            ("Handbuch".into(), "https://elbmp.de/handbuch/".into()),
            ("Discord".into(), crate::DISCORD.into()),
        ],
    }
}
