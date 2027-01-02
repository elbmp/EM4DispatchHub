//! Elbstadt's interface. The game reads the pages of its windows only from `Data`, never from a
//! mod, so the hub puts the mod's `2_GUI\Data` there. Those pages fetch pictures and style sheets
//! from the running mod first. What was there before is kept beside `Data` and comes back when the
//! interface is removed.
//!
//! The loading bar gets a style sheet of its own: the running mod's says where it sits, and the
//! copy in `Data` holds what the page said before, which keeps the bar of every other mod.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::mods::{sha256_reader, walk};

const PAGE: &str = "UI/Game/Loading/loading.xml";
/// What the layout does, for every place that offers it.
pub const ABOUT: &str = "Setzt die Oberfläche von Elbstadt ins Spiel: Ladeleiste unten, Melder statt Disponent, Knöpfe und Symbole der Mod. Den Melder zeigen dann auch andere Mods.";
const SHEET: &str = "UI/Game/Loading/hub_loading.xml";
const SOURCE: &str = "2_GUI/Data";
const KEPT: &str = "EM4DispatchHub/GUI-Sicherung";
const LIST: &str = "dateien.json";
/// Hub 2.16 only moved the loading bar and kept the page beside itself.
const BACKUP_2_16: &str = "UI/Game/Loading/loading.xml.hub-backup";
const LINK: &str = "\r\n\t<stylesheet file=\"mod:UI/Game/Loading/hub_loading.xml\" />";
/// The elements that move, and the names the mod's sheet uses for them.
const PARTS: [(&str, &str); 3] = [("loading", "hubLoadingText"), ("progressbar", "hubLoadingBar"), (".", "hubLoadingBox")];

/// A file the hub put into `Data`, and whether another one was there before.
struct Placed {
    size: u64,
    sha256: String,
    had: bool,
}

type List = BTreeMap<String, Placed>;

pub fn brought_by(mod_dir: &Path) -> bool {
    mod_dir.join(SHEET).is_file() && mod_dir.join(SOURCE).join(PAGE).is_file()
}

/// Asked every second, so the videos only get compared by size.
pub fn active(game_dir: &Path) -> bool {
    let data = game_dir.join("Data");
    let list = load(game_dir);
    !list.is_empty() && list.iter().all(|(rel, placed)| is_placed(&data.join(rel), placed, rel.ends_with(".xml")))
}

/// Whether the mod brings another interface than the one the hub put into `Data`. Its own sheet for
/// the loading bar comes from the game and says nothing about that.
pub fn outdated(game_dir: &Path, mod_dir: &Path) -> bool {
    let (list, source) = (load(game_dir), mod_dir.join(SOURCE));
    let Some((page, _)) = read(&source.join(PAGE)).ok().and_then(|page| split(&page)) else { return false };
    let files: Vec<_> = walk(&source).into_iter().filter(|rel| ![PAGE, SHEET].iter().any(|own| rel.eq_ignore_ascii_case(own))).collect();
    let same_page = list.get(PAGE).is_some_and(|placed| sha256_reader(&encode(&page)[..]).is_ok_and(|sha| sha == placed.sha256));
    let same = |rel: &String| list.get(rel).is_some_and(|placed| is_placed(&source.join(rel), placed, !rel.ends_with(".mpg")));
    !(same_page && files.len() + 2 == list.len() && files.iter().all(same))
}

/// Whether the hub still keeps files of an install, complete or not.
pub fn left_over(game_dir: &Path) -> bool {
    !load(game_dir).is_empty()
}

pub fn install(game_dir: &Path, mod_dir: &Path) -> Result<(), String> {
    put(game_dir, mod_dir).inspect_err(|_| {
        let _ = remove(game_dir);
    })
}

fn put(game_dir: &Path, mod_dir: &Path) -> Result<(), String> {
    // Starting from the game's own files, an update never takes an older copy of the mod for one of them.
    remove(game_dir)?;
    let (data, kept, source) = (game_dir.join("Data"), game_dir.join(KEPT), mod_dir.join(SOURCE));
    let (page, own) = split(&read(&source.join(PAGE))?).ok_or("Die loading.xml der Mod ist anders aufgebaut als erwartet")?;
    let sheet = read(&data.join(PAGE)).ok().and_then(|page| split(&page)).map_or(own, |(_, sheet)| sheet);
    let mut files: Vec<_> = walk(&source).into_iter().filter(|rel| !rel.eq_ignore_ascii_case(PAGE)).map(|rel| (rel, None)).collect();
    files.extend([(PAGE.to_string(), Some(encode(&page))), (SHEET.to_string(), Some(encode(&sheet)))]);
    let mut list = List::new();
    for (rel, text) in files {
        let bytes = text.map_or_else(|| fs::read(source.join(&rel)).map_err(|e| format!("{rel}: {e}")), Ok)?;
        let target = data.join(&rel);
        let had = target.is_file();
        if had {
            write(&kept.join(&rel), &fs::read(&target).map_err(|e| format!("{rel}: {e}"))?)?;
        }
        // Listed before the file changes: whatever breaks off in between, the way back is known.
        list.insert(rel, Placed { size: bytes.len() as u64, sha256: sha256_reader(&bytes[..]).map_err(|e| e.to_string())?, had });
        save(game_dir, &list)?;
        write(&target, &bytes)?;
    }
    Ok(())
}

pub fn remove(game_dir: &Path) -> Result<(), String> {
    remove_2_16(game_dir)?;
    let (data, kept) = (game_dir.join("Data"), game_dir.join(KEPT));
    let mut list = load(game_dir);
    while let Some((rel, placed)) = list.pop_first() {
        let target = data.join(&rel);
        // Anything else there came from another installer meanwhile and is newer than the kept file.
        if is_placed(&target, &placed, true) {
            if placed.had {
                let old = fs::read(kept.join(&rel)).map_err(|e| format!("Die Sicherung von {rel} fehlt: {e}"))?;
                write(&target, &old)?;
            } else {
                fs::remove_file(&target).map_err(|e| format!("{rel}: {e}"))?;
            }
        }
        save(game_dir, &list)?;
    }
    if kept.is_dir() {
        fs::remove_dir_all(&kept).map_err(|e| format!("{}: {e}", kept.display()))?;
        // Only goes when nothing else lies in there.
        let _ = kept.parent().map(fs::remove_dir);
    }
    Ok(())
}

fn remove_2_16(game_dir: &Path) -> Result<(), String> {
    let data = game_dir.join("Data");
    let backup = data.join(BACKUP_2_16);
    if !backup.is_file() {
        return Ok(());
    }
    if read(&data.join(PAGE)).is_ok_and(|page| page.contains(LINK)) {
        let old = fs::read(&backup).map_err(|e| format!("{}: {e}", backup.display()))?;
        write(&data.join(PAGE), &old)?;
    }
    let _ = fs::remove_file(data.join(SHEET));
    fs::remove_file(&backup).map_err(|e| format!("{}: {e}", backup.display()))
}

fn is_placed(path: &Path, placed: &Placed, whole: bool) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() == placed.size)
        && (!whole || fs::File::open(path).and_then(sha256_reader).is_ok_and(|sha| sha == placed.sha256))
}

fn load(game_dir: &Path) -> List {
    let Ok(text) = fs::read(game_dir.join(KEPT).join(LIST)) else { return List::new() };
    let list: Value = serde_json::from_slice(&text).unwrap_or_default();
    let entry = |(rel, v): (&String, &Value)| {
        let placed = Placed { size: v["size"].as_u64()?, sha256: v["sha256"].as_str()?.into(), had: v["had"].as_bool()? };
        crate::mods::safe_rel(rel).then(|| (rel.clone(), placed))
    };
    list.as_object().into_iter().flatten().filter_map(entry).collect()
}

fn save(game_dir: &Path, list: &List) -> Result<(), String> {
    let list: serde_json::Map<_, _> =
        list.iter().map(|(rel, p)| (rel.clone(), json!({"size": p.size, "sha256": p.sha256, "had": p.had}))).collect();
    write(&game_dir.join(KEPT).join(LIST), Value::from(list).to_string().as_bytes())
}

/// The page with its places taken out, and the sheet that holds them.
fn split(page: &str) -> Option<(String, String)> {
    let mut new = page.to_string();
    let mut sheet = String::from("<?xml version=\"1.0\" ?>\r\n<stylesheet version=\"1\">\r\n");
    for (id, name) in PARTS {
        let range = element(&new, id)?;
        let tag = &new[range.clone()];
        let (mut stays, mut moves, mut call) = (String::new(), String::new(), String::new());
        for (key, value) in attributes(tag)? {
            match key {
                "call" => call = format!("{value};"),
                "id" | "text" => stays += &format!(" {key}=\"{value}\""),
                _ => moves += &format!(" {key}=\"{value}\""),
            }
        }
        let kind = tag[1..].split_whitespace().next()?;
        // Of several templates the last one wins.
        let short = format!("<{kind}{stays} call=\"{call}{name}\"/>");
        sheet += &format!("\t<define id=\"{name}\"{moves}/>\r\n");
        new.replace_range(range, &short);
    }
    let root = new.find("<page")?;
    let end = root + new[root..].find('>')? + 1;
    new.insert_str(end, LINK);
    Some((new, sheet + "</stylesheet>\r\n"))
}

/// The element with this id that isn't commented out; the page itself is called "loading" too.
fn element(page: &str, id: &str) -> Option<std::ops::Range<usize>> {
    page.match_indices(&format!("id=\"{id}\"")).find_map(|(at, _)| {
        let start = page[..at].rfind('<')?;
        let before = &page[..start];
        let commented = before.rfind("<!--").is_some_and(|open| before.rfind("-->").is_none_or(|close| close < open));
        let end = start + page[start..].find('>')? + 1;
        (!commented && page[start..].starts_with("<static") && page[..end].ends_with("/>")).then_some(start..end)
    })
}

fn attributes(tag: &str) -> Option<Vec<(&str, &str)>> {
    let mut rest = tag.trim_end_matches("/>").split_once(char::is_whitespace)?.1.trim();
    let mut found = Vec::new();
    while !rest.is_empty() {
        let (key, after) = rest.split_once('=')?;
        let (value, after) = after.trim_start().strip_prefix('"')?.split_once('"')?;
        found.push((key.trim(), value));
        rest = after.trim_start();
    }
    Some(found)
}

fn read(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let wide = bytes.strip_prefix(b"\xff\xfe").ok_or_else(|| format!("{}: kein UTF-16", path.display()))?;
    let units: Vec<u16> = wide.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16(&units).map_err(|e| format!("{}: {e}", path.display()))
}

fn encode(text: &str) -> Vec<u8> {
    [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect()
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let part: PathBuf = path.with_extension("part");
    let dir = path.parent().map_or(Ok(()), fs::create_dir_all);
    dir.and_then(|()| fs::write(&part, bytes)).and_then(|()| fs::rename(&part, path)).map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("{}: {e}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "<?xml version=\"1.0\" ?>\r\n<page version=\"1\" id=\"loading\" x=\"0\" y=\"0\">\r\n\
        <!-- <statictext id=\"loading\" x=\"192\" y=\"240\"/>-->\r\n\
        <statictext id=\"loading\" text=\"ID_WAIT\" x=\"0\" y=\"260\" call=\"defHeaderFont\" texthalign=\"right\"/>\r\n\
        <staticbitmap id=\"progressbar\" image=\"mod:bar.dds\" x=\"374\" height=\"7\"/>\r\n\
        <staticbitmap id=\".\" image=\"mod:box.dds\" x=\"0\" width=\"1024\" />\r\n\
        <staticbitmap id=\"background\" image=\"mod:black.dds\" x=\"0\"/>\r\n</page>\r\n";

    #[test]
    fn the_places_move_into_the_sheet() {
        let (page, sheet) = split(GAME).unwrap();
        assert!(page.contains("x=\"0\" y=\"0\">\r\n\t<stylesheet file=\"mod:UI/Game/Loading/hub_loading.xml\" />"));
        assert!(page.contains("<!-- <statictext id=\"loading\" x=\"192\" y=\"240\"/>-->"));
        assert!(page.contains("<statictext id=\"loading\" text=\"ID_WAIT\" call=\"defHeaderFont;hubLoadingText\"/>"));
        assert!(page.contains("<staticbitmap id=\"progressbar\" call=\"hubLoadingBar\"/>"));
        assert!(page.contains("<staticbitmap id=\"background\" image=\"mod:black.dds\" x=\"0\"/>"));
        assert!(sheet.contains("<define id=\"hubLoadingText\" x=\"0\" y=\"260\" texthalign=\"right\"/>"));
        assert!(sheet.contains("<define id=\"hubLoadingBox\" image=\"mod:box.dds\" x=\"0\" width=\"1024\"/>"));
        assert!(split("<page id=\"loading\"></page>").is_none());
    }

    /// A game with its own files and a mod that brings two pages and a video.
    fn bench(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("aublst-layout-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (game, elb) = (root.join("Game"), root.join("Game/Mods/ELBMP"));
        write(&game.join("Data").join(PAGE), &encode(GAME)).unwrap();
        write(&game.join("Data/UI/Game/Radar/radar.xml"), b"radar of the game").unwrap();
        write(&elb.join(SHEET), b"sheet").unwrap();
        write(&elb.join(SOURCE).join(PAGE), &encode(&GAME.replace("374", "500").replace("bar.dds", "new.dds"))).unwrap();
        write(&elb.join(SOURCE).join("UI/Game/Radar/radar.xml"), b"radar of the mod").unwrap();
        write(&elb.join(SOURCE).join("Lang/de/Supervisor/A.mpg"), b"video").unwrap();
        (game, elb)
    }

    fn all(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        walk(dir).into_iter().map(|rel| (rel.clone(), fs::read(dir.join(rel)).unwrap())).collect()
    }

    #[test]
    fn removing_brings_back_every_file_and_leaves_nothing_behind() {
        let (game, elb) = bench("back");
        let data = game.join("Data");
        let before = all(&data);
        assert!(brought_by(&elb) && !active(&game));
        install(&game, &elb).unwrap();
        install(&game, &elb).unwrap();
        assert!(active(&game));
        assert_eq!(fs::read(data.join("UI/Game/Radar/radar.xml")).unwrap(), b"radar of the mod");
        assert_eq!(fs::read(data.join("Lang/de/Supervisor/A.mpg")).unwrap(), b"video");
        // Other mods keep the bar where the game had it.
        let sheet = read(&data.join(SHEET)).unwrap();
        assert!(sheet.contains("x=\"374\"") && sheet.contains("bar.dds"));

        // An update of the mod replaces the files, not what is kept of the game.
        assert!(!outdated(&game, &elb));
        write(&elb.join(SOURCE).join("UI/Game/Radar/radar.xml"), b"RADAR of the mod").unwrap();
        assert!(active(&game) && outdated(&game, &elb), "same size, other content");
        write(&elb.join(SOURCE).join("UI/Game/Radar/radar.xml"), b"newer radar of the mod").unwrap();
        install(&game, &elb).unwrap();
        assert!(!outdated(&game, &elb));
        assert_eq!(fs::read(data.join("UI/Game/Radar/radar.xml")).unwrap(), b"newer radar of the mod");
        assert!(read(&data.join(SHEET)).unwrap().contains("x=\"374\""));

        remove(&game).unwrap();
        assert_eq!(all(&data), before);
        assert!(!active(&game) && !game.join("EM4DispatchHub").exists());
        let _ = fs::remove_dir_all(game.parent().unwrap());
    }

    #[test]
    fn a_file_changed_meanwhile_stays_and_is_kept_by_the_next_install() {
        let (game, elb) = bench("newer");
        let radar = game.join("Data/UI/Game/Radar/radar.xml");
        install(&game, &elb).unwrap();
        fs::write(&radar, "radar of an installer").unwrap();
        assert!(!active(&game) && left_over(&game));
        install(&game, &elb).unwrap();
        assert!(active(&game));
        remove(&game).unwrap();
        assert_eq!(fs::read(&radar).unwrap(), b"radar of an installer");

        install(&game, &elb).unwrap();
        fs::write(&radar, "radar of an installer").unwrap();
        remove(&game).unwrap();
        assert_eq!(fs::read(&radar).unwrap(), b"radar of an installer");
        let _ = fs::remove_dir_all(game.parent().unwrap());
    }

    #[test]
    fn a_file_more_or_less_or_another_loading_page_is_an_update() {
        let (game, elb) = bench("update");
        let source = elb.join(SOURCE);
        install(&game, &elb).unwrap();
        write(&source.join("UI/Game/Supervisor/elb_pager.xml"), b"pager").unwrap();
        assert!(outdated(&game, &elb));
        install(&game, &elb).unwrap();
        assert!(!outdated(&game, &elb));
        fs::remove_file(source.join("UI/Game/Supervisor/elb_pager.xml")).unwrap();
        assert!(outdated(&game, &elb));
        install(&game, &elb).unwrap();
        assert!(!game.join("Data/UI/Game/Supervisor/elb_pager.xml").exists());
        write(&source.join(PAGE), &encode(&GAME.replace("black.dds", "blue.dds"))).unwrap();
        assert!(outdated(&game, &elb));
        assert!(!outdated(&game, &game.join("Mods/AUBMP")), "a mod without an interface has no newer one");
        let _ = fs::remove_dir_all(game.parent().unwrap());
    }

    #[test]
    fn a_failed_install_undoes_itself() {
        let (game, elb) = bench("fail");
        let before = all(&game.join("Data"));
        // A folder in the way of the last file.
        fs::create_dir_all(game.join("Data").join(SHEET)).unwrap();
        assert!(install(&game, &elb).is_err());
        assert!(!active(&game));
        fs::remove_dir(game.join("Data").join(SHEET)).unwrap();
        assert_eq!(all(&game.join("Data")), before);
        let _ = fs::remove_dir_all(game.parent().unwrap());
    }

    #[test]
    fn the_loading_bar_of_hub_2_16_gives_way() {
        let (game, elb) = bench("2_16");
        let data = game.join("Data");
        let before = all(&data);
        let (page, sheet) = split(GAME).unwrap();
        fs::copy(data.join(PAGE), data.join(BACKUP_2_16)).unwrap();
        write(&data.join(SHEET), &encode(&sheet)).unwrap();
        write(&data.join(PAGE), &encode(&page)).unwrap();
        assert!(!active(&game));
        install(&game, &elb).unwrap();
        assert!(active(&game) && !data.join(BACKUP_2_16).exists());
        remove(&game).unwrap();
        assert_eq!(all(&data), before);
        let _ = fs::remove_dir_all(game.parent().unwrap());
    }
}
