//! The window's pictures by key: built in, a mod's list icon from the game folder, or a
//! file from the web named by the catalog or by release notes.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::mods;

const MAX_BYTES: u64 = 8 << 20;
/// Bigger pictures are scaled down, the window never shows more.
const MAX_SIDE: u32 = 1600;

/// "builtin:<name>". Swap a file in assets/elbstadt to change it.
const BUILTIN: [(&str, &[u8]); 8] = [
    ("builtin:hub", include_bytes!("../assets/logo.png")),
    // The submod's multiplayer loading screen (UI/Game/Loading/bg_multiplayer.dds).
    ("builtin:background", include_bytes!("../assets/background.png")),
    ("builtin:banner", include_bytes!("../assets/elbstadt/banner.jpg")),
    ("builtin:logo", include_bytes!("../assets/elbstadt/logo.png")),
    ("builtin:icon", include_bytes!("../assets/elbstadt/icon.png")),
    ("builtin:station", include_bytes!("../assets/elbstadt/station.png")),
    ("builtin:truck", include_bytes!("../assets/elbstadt/truck.png")),
    ("builtin:helicopter", include_bytes!("../assets/elbstadt/helicopter.png")),
];

#[derive(Clone)]
pub enum Picture {
    Loading,
    Ready(TextureHandle),
    Missing,
}

impl Picture {
    pub fn ready(self) -> Option<TextureHandle> {
        match self {
            Picture::Ready(texture) => Some(texture),
            _ => None,
        }
    }
}

type Loaded = (String, Result<ColorImage, String>);

pub struct Images {
    ctx: egui::Context,
    map: HashMap<String, Picture>,
    done: (Sender<Loaded>, Receiver<Loaded>),
}

impl Images {
    pub fn new(ctx: &egui::Context) -> Self {
        Images { ctx: ctx.clone(), map: HashMap::new(), done: channel() }
    }

    /// The picture for `key`: "builtin:…", a web address, or a file path. The first call for
    /// a web address starts the download.
    pub fn get(&mut self, key: &str) -> Picture {
        while let Ok((key, result)) = self.done.1.try_recv() {
            self.keep(&key, result);
        }
        if let Some(picture) = self.map.get(key) {
            return picture.clone();
        }
        if let Some((_, bytes)) = BUILTIN.iter().find(|(name, _)| *name == key) {
            self.keep(key, decode(bytes));
        } else if web(key, &mods::server()) {
            self.map.insert(key.to_string(), Picture::Loading);
            let (key, done, ctx) = (key.to_string(), self.done.0.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let image = download(&key).and_then(|bytes| decode(&bytes));
                let _ = done.send((key, image));
                ctx.request_repaint();
            });
        } else if Path::new(key).is_absolute() {
            self.keep(key, std::fs::read(key).map_err(|e| e.to_string()).and_then(|b| decode(&b)));
        } else {
            self.map.insert(key.to_string(), Picture::Missing);
        }
        self.map.get(key).cloned().unwrap_or(Picture::Missing)
    }

    fn keep(&mut self, key: &str, image: Result<ColorImage, String>) {
        let picture = match image {
            Ok(image) => {
                // Icons are drawn far below their size, without mipmaps they get jagged.
                let options = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
                Picture::Ready(self.ctx.load_texture(key, image, options))
            }
            Err(e) => {
                // Most mods have only one of the two icon files, that is no error.
                if key.contains("://") {
                    crate::adapter::log_error(&format!("Bild {key}: {e}"));
                }
                Picture::Missing
            }
        };
        self.map.insert(key.to_string(), picture);
    }

    /// Asks again for what was missing: the server was away, or a mod got installed.
    pub fn retry_missing(&mut self) {
        self.map.retain(|_, p| !matches!(p, Picture::Missing));
    }
}

/// Notes and catalog come from the mod server, so only https, or that server itself when
/// it is a local one.
pub fn web(url: &str, server: &str) -> bool {
    let origin = server.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
    url.starts_with("https://") || url.strip_prefix(origin.as_str()).is_some_and(|rest| rest.starts_with('/'))
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut res = mods::agent(Duration::from_secs(20)).get(url).header("User-Agent", "AUBLstHub").call().map_err(|e| e.to_string())?;
    if res.status().as_u16() >= 400 {
        return Err(format!("Server antwortet {}", res.status().as_u16()));
    }
    res.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(|e| e.to_string())
}

fn decode(bytes: &[u8]) -> Result<ColorImage, String> {
    if let Some(image) = plain_dds(bytes) {
        return Ok(image);
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    // A few kilobytes can claim to be gigapixels.
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let mut image = reader.decode().map_err(|e| e.to_string())?;
    if image.width().max(image.height()) > MAX_SIDE {
        image = image.thumbnail(MAX_SIDE, MAX_SIDE);
    }
    let rgba = image.into_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], &rgba))
}

/// The game's uncompressed 32-bit DDS, which the image crate can't read. DXT goes there.
fn plain_dds(b: &[u8]) -> Option<ColorImage> {
    let word = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    if b.get(..4)? != b"DDS " || word(84)? != 0 || word(88)? != 32 {
        return None;
    }
    let (height, width) = (word(12)? as usize, word(16)? as usize);
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let at = |mask: u32| (mask != 0).then(|| (mask.trailing_zeros() / 8) as usize);
    let (red, green, blue, alpha) = (at(word(92)?)?, at(word(96)?)?, at(word(100)?)?, at(word(104)?));
    let pixels = b.get(128..128 + width * height * 4)?;
    let rgba: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [p[red], p[green], p[blue], alpha.map_or(255, |a| p[a])]).collect();
    Some(ColorImage::from_rgba_unmultiplied([width, height], &rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_picture_opens() {
        for (name, bytes) in BUILTIN {
            assert!(decode(bytes).is_ok(), "{name}");
        }
    }

    #[test]
    fn only_https_or_the_mod_server_itself() {
        let live = "https://game.aublst.de/backend/adapter.php/v1";
        assert!(web("https://dl.aublst.de/a.jpg", live));
        assert!(!web("http://game.aublst.de/a.jpg", live));
        assert!(!web("file:///C:/a.png", live) && !web(r"C:\a.png", live) && !web("", live));
        let local = "http://127.0.0.1:8099/v1";
        assert!(web("http://127.0.0.1:8099/a.png", local));
        assert!(!web("http://127.0.0.1:80990/a.png", local) && !web("http://10.0.0.1/a.png", local));
    }

    #[test]
    fn the_games_plain_dds_keeps_its_colours() {
        let mut b = vec![0u8; 128];
        b[..4].copy_from_slice(b"DDS ");
        for (at, v) in [(12, 1u32), (16, 2), (88, 32), (92, 0xFF0000), (96, 0xFF00), (100, 0xFF), (104, 0xFF000000)] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        b.extend([1, 2, 3, 255, 4, 5, 6, 255]);
        let image = decode(&b).unwrap();
        assert_eq!((image.size, image.pixels[0].to_array(), image.pixels[1].to_array()), ([2, 1], [3, 2, 1, 255], [6, 5, 4, 255]));
        b.truncate(130);
        assert!(decode(&b).is_err());
    }
}
