//! A mod's own place for the loading bar. The game reads `loading.xml` only from `Data`, never
//! from a mod, but style sheets named in it do come from the running mod first. So the page
//! gets one more of those and takes the places from there. The copy in `Data` holds what the
//! page said before, which keeps every mod without its own sheet as it was.

use std::fs;
use std::path::{Path, PathBuf};

const PAGE: &str = r"UI\Game\Loading\loading.xml";
/// What the layout does, for every place that offers it.
pub const ABOUT: &str = "Setzt die Ladeleiste nach unten, damit das Ladebild frei bleibt. Andere Mods sehen aus wie vorher.";
const SHEET: &str = r"UI\Game\Loading\hub_loading.xml";
const BACKUP: &str = r"UI\Game\Loading\loading.xml.hub-backup";
const LINK: &str = "\r\n\t<stylesheet file=\"mod:UI/Game/Loading/hub_loading.xml\" />";
/// The elements that move, and the names the mod's sheet uses for them.
const PARTS: [(&str, &str); 3] = [("loading", "hubLoadingText"), ("progressbar", "hubLoadingBar"), (".", "hubLoadingBox")];

pub fn brought_by(mod_dir: &Path) -> bool {
    mod_dir.join(SHEET).is_file()
}

pub fn active(game_dir: &Path) -> bool {
    let data = game_dir.join("Data");
    data.join(SHEET).is_file() && read(&data.join(PAGE)).is_ok_and(|page| page.contains(LINK))
}

pub fn install(game_dir: &Path) -> Result<(), String> {
    if active(game_dir) {
        return Ok(());
    }
    let data = game_dir.join("Data");
    let page = data.join(PAGE);
    let (new, sheet) = split(&read(&page)?).ok_or("Die loading.xml des Spiels ist anders aufgebaut als erwartet")?;
    // The page last: until then the game doesn't look at the other two.
    fs::copy(&page, data.join(BACKUP)).map_err(|e| format!("Sicherung der loading.xml: {e}"))?;
    write(&data.join(SHEET), &sheet)?;
    write(&page, &new)
}

pub fn remove(game_dir: &Path) -> Result<(), String> {
    let data = game_dir.join("Data");
    // Anything else there came from the GUI installer meanwhile and is newer than the backup.
    if active(game_dir) {
        let part = data.join(PAGE).with_extension("part");
        fs::copy(data.join(BACKUP), &part)
            .and_then(|_| fs::rename(&part, data.join(PAGE)))
            .map_err(|e| format!("Die alte loading.xml lässt sich nicht zurückholen: {e}"))?;
    }
    for file in [SHEET, BACKUP] {
        let _ = fs::remove_file(data.join(file));
    }
    Ok(())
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

fn write(path: &Path, text: &str) -> Result<(), String> {
    let bytes: Vec<u8> = [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    let part: PathBuf = path.with_extension("part");
    fs::write(&part, bytes).and_then(|()| fs::rename(&part, path)).map_err(|e| format!("{}: {e}", path.display()))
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

    #[test]
    fn removing_brings_back_the_same_file_but_never_over_a_newer_one() {
        let game = std::env::temp_dir().join(format!("aublst-layout-{}", std::process::id()));
        let at = |file: &str| game.join("Data").join(file);
        fs::create_dir_all(at(PAGE).parent().unwrap()).unwrap();
        write(&at(PAGE), GAME).unwrap();
        let before = fs::read(at(PAGE)).unwrap();
        assert!(!active(&game));
        install(&game).unwrap();
        install(&game).unwrap();
        assert!(active(&game));
        remove(&game).unwrap();
        assert_eq!(fs::read(at(PAGE)).unwrap(), before);
        assert!(!at(SHEET).exists() && !at(BACKUP).exists());

        install(&game).unwrap();
        let newer = GAME.replace("374", "300");
        write(&at(PAGE), &newer).unwrap();
        assert!(!active(&game));
        remove(&game).unwrap();
        assert_eq!(read(&at(PAGE)).unwrap(), newer);
        let _ = fs::remove_dir_all(&game);
    }
}
