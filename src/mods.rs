//! Installs, updates and repairs a mod from the AUBLst mod server. A version is a
//! target manifest: every file of the mod folder with its SHA-256, either copied from
//! the player's own AUBMP ("base") or downloaded ("mod"). Nothing downloaded is ever run.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{Value, json};

pub const SERVER: &str = "https://game.aublst.de/backend/adapter.php/v1";
/// Written into the mod folder after an install; says which version is there.
pub const MARKER: &str = "aublst-version.json";
/// Never published and never deleted: the author's working files and what the game
/// or the hub write into a mod folder. The hub may sit in 4_LST and keeps its hash cache
/// and update leftovers beside itself.
pub const LOCAL_ONLY: &[&str] = &[
    ".git/**",
    ".gitignore",
    MARKER,
    "LST.sync",
    "4_LST/*.exe",
    "4_LST/*.new",
    "4_LST/*.old",
    // Tools in the mod write logs, e.g. the FMS client beside its exe.
    "**/*.log",
    "**/hashcache.json",
    "**/hashcache.tmp",
    "**/absturz-logfile.txt",
    "Scripts/**/*.py",
    "Scripts/Source/**",
    "**/Texture Studio Sicherung/**",
    // EM4's editor/debug mode copies loaded models to <model>.__em4debug_<pid>_<n>.v3o.
    "**/*.__em4debug_*",
];
/// Mod folders that got a new name, (old, new), the latest old name first. An update moves
/// the player's copy over, so only what changed is loaded.
const RENAMED: &[(&str, &str)] =
    &[("AUBPlus", "ELBMP"), ("AUBMP Hypax Submod", "ELBMP"), ("AUBMP Hypax Submod", "AUBPlus")];
/// Inside a backup folder the hub made, so pruning never touches backups of the mod's own scripts.
const BACKUP_MARK: &str = "aublst-hub-backup.txt";
const TEMP_SUFFIX: &str = ".aublst-tmp";

/// A local test server via `AUBLST_MOD_SERVER`, otherwise game.aublst.de.
pub fn server() -> String {
    std::env::var("AUBLST_MOD_SERVER").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| SERVER.into())
}

// ------------------------------------------------------------------ paths

/// The server's rules again: relative, "/" only, no "..", no drive, nothing Windows
/// would store under another name. A manifest breaking them is refused as a whole.
pub fn safe_rel(rel: &str) -> bool {
    if rel.is_empty() || rel.len() > 400 || rel.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c)) {
        return false;
    }
    rel.split('/').all(|part| {
        let stem = part.split('.').next().unwrap_or_default().to_ascii_lowercase();
        let reserved = ["con", "prn", "aux", "nul"].contains(&stem.as_str())
            || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.as_bytes()[3].is_ascii_digit());
        !part.is_empty() && part != "." && part != ".." && !part.ends_with(['.', ' ']) && !reserved
    })
}

fn join(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part))
}

/// `*` stays inside one folder, `**` crosses folders, `**/` may also match nothing.
/// Case-insensitive like Windows.
pub fn glob(pattern: &str, path: &str) -> bool {
    fn m(p: &[u8], s: &[u8]) -> bool {
        match p {
            [] => s.is_empty(),
            [b'*', b'*', b'/', rest @ ..] => m(rest, s) || (0..s.len()).any(|i| s[i] == b'/' && m(rest, &s[i + 1..])),
            [b'*', b'*', rest @ ..] => (0..=s.len()).any(|i| m(rest, &s[i..])),
            [b'*', rest @ ..] => (0..=s.len()).take_while(|&i| i == 0 || s[i - 1] != b'/').any(|i| m(rest, &s[i..])),
            [c, rest @ ..] => s.first().is_some_and(|d| d.eq_ignore_ascii_case(c)) && m(rest, &s[1..]),
        }
    }
    m(pattern.as_bytes(), path.as_bytes())
}

fn matches_any(patterns: &[impl AsRef<str>], rel: &str) -> bool {
    patterns.iter().any(|p| glob(p.as_ref(), rel))
}

/// Every file below `root` as a relative "/" path, without LOCAL_ONLY and without links.
pub fn walk(root: &Path) -> Vec<String> {
    fn go(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            if kind.is_dir() {
                if !matches_any(LOCAL_ONLY, &format!("{rel}/x")) {
                    go(&entry.path(), &rel, out);
                }
            } else if kind.is_file() && !matches_any(LOCAL_ONLY, &rel) {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    go(root, "", &mut out);
    out.sort();
    out
}

// ------------------------------------------------------------------ hashing

pub fn sha256_reader(mut reader: impl Read) -> io::Result<String> {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0; 1 << 20];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    Ok(hex(ctx.finish().as_ref()))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hashes by path, size and modification time. Hashing 2 GB takes minutes, a lookup
/// seconds; a file changed in place gets a new time and is hashed again.
pub struct HashCache {
    file: PathBuf,
    map: HashMap<String, (u64, u64, String)>,
}

impl HashCache {
    pub fn load(file: PathBuf) -> Self {
        let map = fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.as_object().cloned())
            .map(|o| {
                o.into_iter()
                    .filter_map(|(k, v)| Some((k, (v[0].as_u64()?, v[1].as_u64()?, v[2].as_str()?.to_string()))))
                    .collect()
            })
            .unwrap_or_default();
        HashCache { file, map }
    }

    pub fn save(&self) -> io::Result<()> {
        // An install, a count and a comparison may all end at once, on one temp file.
        static SAVING: Mutex<()> = Mutex::new(());
        let _one = SAVING.lock();
        let v: serde_json::Map<String, Value> = self.map.iter().map(|(k, (s, t, h))| (k.clone(), json!([s, t, h]))).collect();
        write_atomic(&self.file, Value::Object(v).to_string().as_bytes())
    }

    fn stamp(path: &Path) -> io::Result<(String, u64, u64)> {
        let meta = fs::metadata(path)?;
        let time = meta.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
        Ok((path.to_string_lossy().to_lowercase(), meta.len(), time))
    }

    /// `trust` off is "Reparieren": every file read again.
    pub fn hash(&mut self, path: &Path, trust: bool) -> io::Result<String> {
        let (key, size, time) = Self::stamp(path)?;
        if trust && let Some((s, t, h)) = self.map.get(&key) && (*s, *t) == (size, time) {
            return Ok(h.clone());
        }
        let hash = sha256_reader(fs::File::open(path)?)?;
        self.map.insert(key, (size, time, hash.clone()));
        Ok(hash)
    }

    fn remember(&mut self, path: &Path, hash: &str) {
        if let Ok((key, size, time)) = Self::stamp(path) {
            self.map.insert(key, (size, time, hash.to_string()));
        }
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension("tmp");
    fs::write(&temp, bytes)?;
    fs::rename(&temp, path)
}

// ------------------------------------------------------------------ manifest

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    Base,
    Mod,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub origin: Origin,
    /// On a base file: the server hands it out to players without the AUBMP.
    pub url: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Manifest {
    pub mod_id: String,
    pub version: String,
    pub channel: String,
    pub folder: String,
    pub base_folder: String,
    pub base_label: String,
    pub base: Vec<Entry>,
    pub files: Vec<Entry>,
    pub keep: Vec<String>,
}

pub fn folder_name(name: &str) -> bool {
    safe_rel(name) && !name.contains('/')
}

fn entries(list: &Value, with_origin: bool) -> Result<Vec<Entry>, String> {
    let list = list.as_array().ok_or("Dateiliste fehlt")?;
    let mut seen = HashSet::new();
    list.iter()
        .map(|e| {
            let path = e["path"].as_str().unwrap_or_default();
            if !safe_rel(path) {
                return Err(format!("Unzulässiger Pfad im Manifest: {path}"));
            }
            if !seen.insert(path.to_lowercase()) {
                return Err(format!("Doppelter Pfad im Manifest: {path}"));
            }
            let sha = e["sha256"].as_str().filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
            let (Some(sha256), Some(size)) = (sha, e["size"].as_u64()) else {
                return Err(format!("Größe oder SHA-256 fehlt bei {path}"));
            };
            let origin = match (with_origin, e["origin"].as_str()) {
                (false, _) | (true, Some("base")) => Origin::Base,
                (true, Some("mod")) => Origin::Mod,
                _ => return Err(format!("Unbekannte Herkunft bei {path}")),
            };
            let url = e["url"].as_str().map(str::to_string);
            if origin == Origin::Mod && !url.as_deref().is_some_and(|u| u.starts_with("https://") || u.starts_with("http://")) {
                return Err(format!("Kein Link für {path}"));
            }
            Ok(Entry { path: path.into(), size, sha256: sha256.into(), origin, url })
        })
        .collect()
}

pub fn parse_manifest(v: &Value) -> Result<Manifest, String> {
    let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
    let (folder, base_folder) = (text("folder"), v["base"]["folder"].as_str().unwrap_or_default().to_string());
    if !folder_name(&folder) || !folder_name(&base_folder) || folder.eq_ignore_ascii_case(&base_folder) {
        return Err("Mod- oder Basis-Ordner im Manifest ist unzulässig".into());
    }
    let keep = v["keep"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect()).unwrap_or_default();
    Ok(Manifest {
        mod_id: text("mod_id"),
        version: text("version"),
        channel: text("channel"),
        folder,
        base_folder,
        base_label: v["base"]["label"].as_str().unwrap_or_default().to_string(),
        base: entries(&v["base"]["files"], false)?,
        files: entries(&v["files"], true)?,
        keep,
    })
}

// ------------------------------------------------------------------ installed version

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installed {
    pub version: String,
    pub channel: String,
}

pub fn installed(mod_dir: &Path) -> Option<Installed> {
    let v: Value = serde_json::from_str(&fs::read_to_string(mod_dir.join(MARKER)).ok()?).ok()?;
    Some(Installed { version: v["version"].as_str()?.to_string(), channel: v["channel"].as_str().unwrap_or_default().to_string() })
}

/// The installed version in `folder`, or in the folder it had before RENAMED, which the next
/// install moves; otherwise the hub would offer a full install instead of the update.
pub fn installed_in(mods_dir: &Path, folder: &str) -> Option<Installed> {
    installed(&mods_dir.join(folder)).or_else(|| installed(&old_folder(mods_dir, folder)?))
}

/// A catalog entry still pointing at a folder name the mod gave up. Only once the catalog
/// also has the new name: until its first version is out, players keep the old entry.
pub fn renamed_away(folder: &str, channels: &[Channel]) -> bool {
    RENAMED.iter().any(|(old, new)| old.eq_ignore_ascii_case(folder) && channels.iter().any(|c| c.folder.eq_ignore_ascii_case(new)))
}

/// Only a folder the hub installed (with MARKER): the author's own copies stay put.
fn old_folder(mods_dir: &Path, folder: &str) -> Option<PathBuf> {
    RENAMED.iter().filter(|(_, n)| n.eq_ignore_ascii_case(folder)).map(|(o, _)| mods_dir.join(o)).find(|o| o.join(MARKER).is_file())
}

/// Where the mod lies today: under its name, or still under the one before it.
pub fn current_folder(mods_dir: &Path, folder: &str) -> PathBuf {
    let new = mods_dir.join(folder);
    if new.is_dir() { new } else { old_folder(mods_dir, folder).unwrap_or(new) }
}

/// Renames an installed mod folder to `folder` when RENAMED says it had another name.
pub fn move_renamed(mods_dir: &Path, folder: &str) -> Result<(), String> {
    let new = mods_dir.join(folder);
    if new.exists() {
        return Ok(());
    }
    let Some(old) = old_folder(mods_dir, folder) else { return Ok(()) };
    // Any open file inside blocks the rename; a virus scanner lets go after a moment.
    let mut result = fs::rename(&old, &new);
    for _ in 0..10 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
        result = fs::rename(&old, &new);
    }
    result.map_err(|e| {
        format!("{} ließ sich nicht umbenennen ({e}), {folder} ist deshalb neu angelegt. Den alten Ordner kannst du löschen.", old.display())
    })
}

/// A path inside a renamed mod folder, moved to the new name once that is there.
pub fn moved_path(path: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = path.components().collect();
    let at = parts.iter().rposition(|c| c.as_os_str().eq_ignore_ascii_case("Mods"))? + 1;
    let names = RENAMED.iter().filter(|(old, _)| parts.get(at).is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(old)));
    let mut moved = names.map(|(_, new)| -> PathBuf {
        parts.iter().enumerate().map(|(i, c)| if i == at { std::ffi::OsStr::new(new) } else { c.as_os_str() }).collect()
    });
    if path.exists() { None } else { moved.find(|m| m.exists()) }
}

// ------------------------------------------------------------------ plan and apply

#[derive(Debug, Default)]
pub struct Plan {
    /// (source in the base folder, target)
    pub copy: Vec<(PathBuf, Entry)>,
    pub download: Vec<Entry>,
    pub delete: Vec<String>,
    pub unchanged: usize,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.copy.is_empty() && self.download.is_empty() && self.delete.is_empty()
    }

    pub fn download_bytes(&self) -> u64 {
        self.download.iter().map(|e| e.size).sum()
    }
}

/// Whether `entry` lies in `mod_dir` as the release wants it.
fn present(m: &Manifest, entry: &Entry, mod_dir: &Path, cache: &mut HashCache, trust: bool) -> bool {
    let target = join(mod_dir, &entry.path);
    let kept = matches_any(&m.keep, &entry.path) && !is_config(&entry.path);
    target.is_file() && (kept || cache.hash(&target, trust).is_ok_and(|h| h == entry.sha256))
}

/// What `plan` would download, without reading the base folder: files lying there cost no download.
pub fn download_size(m: &Manifest, mods_dir: &Path, cache: &mut HashCache) -> u64 {
    let dir = current_folder(mods_dir, &m.folder);
    let base_dir = mods_dir.join(&m.base_folder);
    let base_by_hash: HashMap<&str, &str> = m.base.iter().map(|e| (e.sha256.as_str(), e.path.as_str())).collect();
    let in_base = |e: &Entry| base_by_hash.get(e.sha256.as_str()).is_some_and(|rel| join(&base_dir, rel).is_file());
    let loads = |e: &&Entry| e.origin == Origin::Mod || e.url.is_some() && !in_base(e);
    let own = m.files.iter().filter(|e| !matches_any(LOCAL_ONLY, &e.path)).filter(loads);
    own.filter(|e| !present(m, e, &dir, cache, true)).map(|e| e.size).sum()
}

/// "38,4 MB"
pub fn size_text(bytes: u64) -> String {
    let (unit, _, _) = unit(bytes);
    format!("{} {unit}", in_unit_of(bytes, bytes))
}

/// "12,0 von 38,4 MB"
pub fn size_progress(done: u64, total: u64) -> String {
    format!("{} von {}", in_unit_of(done, total), size_text(total))
}

fn unit(bytes: u64) -> (&'static str, f64, usize) {
    match bytes {
        0x4000_0000.. => ("GB", 1073741824.0, 2),
        0x10_0000.. => ("MB", 1048576.0, 1),
        _ => ("KB", 1024.0, 0),
    }
}

fn in_unit_of(bytes: u64, whole: u64) -> String {
    let (_, per, digits) = unit(whole);
    format!("{:.digits$}", bytes as f64 / per).replace('.', ",")
}

/// What has to happen to turn the mod folder into `m`. Files matching `keep` are only
/// written when missing, except a dispatch config: that one is renewed and keeps the
/// player's server (see `carry_server`).
pub fn plan(m: &Manifest, mods_dir: &Path, cache: &mut HashCache, trust: bool, progress: &dyn Fn(usize, usize)) -> Result<Plan, String> {
    let (mod_dir, base_dir) = (mods_dir.join(&m.folder), mods_dir.join(&m.base_folder));
    let base_by_hash: HashMap<&str, &str> = m.base.iter().map(|e| (e.sha256.as_str(), e.path.as_str())).collect();
    let mut plan = Plan::default();
    let mut base_wrong = Vec::new();
    for (i, entry) in m.files.iter().enumerate() {
        progress(i, m.files.len());
        // Older manifests still list files that are local now.
        if matches_any(LOCAL_ONLY, &entry.path) {
            continue;
        }
        if present(m, entry, &mod_dir, cache, trust) {
            plan.unchanged += 1;
            continue;
        }
        match entry.origin {
            Origin::Mod => plan.download.push(entry.clone()),
            Origin::Base => {
                let source = base_by_hash.get(entry.sha256.as_str()).map(|rel| join(&base_dir, rel));
                match source.filter(|s| cache.hash(s, trust).is_ok_and(|h| h == entry.sha256)) {
                    Some(source) => plan.copy.push((source, entry.clone())),
                    None if entry.url.is_some() => plan.download.push(entry.clone()),
                    None => base_wrong.push(base_by_hash.get(entry.sha256.as_str()).copied().unwrap_or(&entry.path)),
                }
            }
        }
    }
    if !base_wrong.is_empty() && !base_dir.is_dir() {
        return Err(format!("{} fehlt im Ordner Mods. Nötig ist {} {}.", m.base_folder, m.base_folder, m.base_label));
    }
    if !base_wrong.is_empty() {
        // Players report the message as is, so it has to name the files.
        let mut names = base_wrong.iter().take(5).copied().collect::<Vec<_>>().join(", ");
        if base_wrong.len() > 5 {
            names += &format!(" und {} weitere", base_wrong.len() - 5);
        }
        return Err(format!(
            "{} passt nicht: {} Dateien fehlen oder weichen ab ({names}). Nötig ist {} {}.",
            m.base_folder,
            base_wrong.len(),
            m.base_folder,
            m.base_label
        ));
    }
    let wanted: HashSet<String> = m.files.iter().map(|e| e.path.to_lowercase()).collect();
    plan.delete = walk(&mod_dir).into_iter().filter(|rel| !wanted.contains(&rel.to_lowercase()) && !matches_any(&m.keep, rel)).collect();
    Ok(plan)
}

/// A config kept as it was keeps its vehicles and their names, so the dispatch
/// showed vehicles of a mod version long gone.
fn is_config(rel: &str) -> bool {
    rel.to_lowercase().ends_with(".cfg")
}

/// Puts the server of the player's config at `old` into the new config at `new`.
/// Everything else in it is the release's.
fn carry_server(old: &Path, new: &Path) -> Result<(), String> {
    let read = |p: &Path| -> Option<Value> { serde_json::from_str(fs::read_to_string(p).ok()?.trim_start_matches('\u{feff}')).ok() };
    let Some(server) = read(old).map(|v| v["server_path"].clone()).filter(Value::is_string) else { return Ok(()) };
    let Some(mut config) = read(new).filter(|v| v.is_object() && v["server_path"] != server) else { return Ok(()) };
    config["server_path"] = server;
    let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    fs::write(new, text).map_err(|e| format!("Schreiben {}: {e}", new.display()))
}

/// Fetches one file into the writer. Tests hand in files from memory.
pub type Fetch<'a> = dyn FnMut(&Entry, &mut dyn Write) -> Result<(), String> + 'a;

/// Moves a file, also across drives.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    if to.exists() {
        fs::remove_file(to)?;
    }
    fs::rename(from, to).or_else(|_| fs::copy(from, to).and_then(|_| fs::remove_file(from)))
}

struct Hashing<'a, W> {
    inner: W,
    /// Told how much of the file is written, a big one would hold the bar still otherwise.
    tick: &'a dyn Fn(u64),
    ctx: ring::digest::Context,
    written: u64,
    limit: u64,
}

impl<W: Write> Write for Hashing<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written += buf.len() as u64;
        if self.written > self.limit {
            return Err(io::Error::other("Datei größer als angegeben"));
        }
        self.ctx.update(buf);
        self.inner.write_all(buf)?;
        (self.tick)(self.written);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Carries out the plan, copies first; `progress` counts them and the downloads apart. Every file is written to a temp file first and only takes
/// its place once its hash is right; whatever it replaces or deletes goes to
/// `Backups/<folder>/<old version>/` in the game folder. Only the newest such backup stays.
pub fn apply(
    m: &Manifest,
    plan: &Plan,
    game_dir: &Path,
    old_version: &str,
    cache: &mut HashCache,
    fetch: &mut Fetch,
    progress: &dyn Fn(Origin, u64, u64),
) -> Result<(), String> {
    let mod_dir = game_dir.join("Mods").join(&m.folder);
    let backups = game_dir.join("Backups").join(&m.folder);
    let label: String = old_version.chars().map(|c| if c.is_ascii_alphanumeric() || ".-_".contains(c) { c } else { '_' }).collect();
    let backup = backups.join(if label.is_empty() { "ohne Version".to_string() } else { label });
    let err = |what: &str, path: &Path, e: io::Error| format!("{what} {}: {e}", path.display());

    let mut backed_up = false;
    let mut set_aside = |rel: &str| -> Result<(), String> {
        let current = join(&mod_dir, rel);
        if !current.is_file() {
            return Ok(());
        }
        if !backed_up {
            // Only now: a run that replaces nothing must not cost the last backup.
            for entry in fs::read_dir(&backups).into_iter().flatten().flatten() {
                if entry.path() != backup && entry.path().join(BACKUP_MARK).is_file() {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
            fs::create_dir_all(&backup).map_err(|e| err("Sicherung", &backup, e))?;
            let note = format!("Vom EM4 Dispatch Hub vor dem Wechsel auf {} gesichert.\r\n", m.version);
            fs::write(backup.join(BACKUP_MARK), note).map_err(|e| err("Sicherung", &backup, e))?;
            backed_up = true;
        }
        move_file(&current, &join(&backup, rel)).map_err(|e| err("Sicherung", &current, e))
    };

    let (copy_bytes, download_bytes) = (plan.copy.iter().map(|(_, e)| e.size).sum::<u64>(), plan.download_bytes());
    let (mut copied, mut downloaded) = (0, 0);
    let steps = plan.copy.iter().map(|(s, e)| (Some(s), e)).chain(plan.download.iter().map(|e| (None, e)));
    for (source, entry) in steps {
        let target = join(&mod_dir, &entry.path);
        let temp = PathBuf::from(format!("{}{TEMP_SUFFIX}", target.display()));
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).map_err(|e| err("Ordner", dir, e))?;
        }
        let (origin, done, total) = match source {
            Some(_) => (Origin::Base, &mut copied, copy_bytes),
            None => (Origin::Mod, &mut downloaded, download_bytes),
        };
        let tick = |written| progress(origin, *done + written, total);
        let file = fs::File::create(&temp).map_err(|e| err("Schreiben", &temp, e))?;
        let mut out = Hashing { inner: io::BufWriter::new(file), tick: &tick, ctx: ring::digest::Context::new(&ring::digest::SHA256), written: 0, limit: entry.size };
        let written = match source {
            Some(source) => fs::File::open(source).and_then(|mut f| io::copy(&mut f, &mut out)).map(drop).map_err(|e| err("Kopieren", source, e)),
            None => fetch(entry, &mut out),
        }
        .and_then(|()| out.flush().map_err(|e| err("Schreiben", &temp, e)));
        let ok = written.is_ok() && out.written == entry.size && hex(out.ctx.finish().as_ref()) == entry.sha256;
        drop(out.inner);
        if !ok {
            let _ = fs::remove_file(&temp);
            return Err(written.err().unwrap_or_else(|| format!("{} kam beschädigt an, nichts ersetzt", entry.path)));
        }
        if is_config(&entry.path) && matches_any(&m.keep, &entry.path) && target.is_file() {
            // Remembered below under the release's hash, so the next check doesn't fetch
            // it again; a repair ignores the cache and renews it once more.
            carry_server(&target, &temp).inspect_err(|_| drop(fs::remove_file(&temp)))?;
        }
        set_aside(&entry.path)?;
        fs::rename(&temp, &target).map_err(|e| err("Ersetzen", &target, e))?;
        cache.remember(&target, &entry.sha256);
        *done += entry.size;
    }
    for rel in &plan.delete {
        set_aside(rel)?;
    }
    let marker = json!({ "mod_id": m.mod_id, "version": m.version, "channel": m.channel });
    write_atomic(&mod_dir.join(MARKER), marker.to_string().as_bytes()).map_err(|e| err("Schreiben", &mod_dir, e))
}

// ------------------------------------------------------------------ server

pub fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(timeout)).http_status_as_error(false).build().into()
}

/// POST with JSON, the server's error text on a 4xx or 5xx.
pub fn post_json(http: &ureq::Agent, url: &str, auth: Option<(&str, &str)>, body: &Value) -> Result<Value, String> {
    let mut req = http.post(url).header("User-Agent", "AUBLstHub").header("Accept-Encoding", "gzip");
    if let Some((name, value)) = auth {
        req = req.header(name, value);
    }
    let res = req.send_json(body).map_err(|e| format!("{url}: {e}"))?;
    let status = res.status().as_u16();
    let value: Value = serde_json::from_reader(io::BufReader::new(unpacked(res, &Loaded::default()).take(64 << 20))).unwrap_or(Value::Null);
    if status >= 400 {
        return Err(value["error"].as_str().map_or_else(|| format!("Server antwortet {status}"), str::to_string));
    }
    Ok(value)
}

#[derive(Clone, Debug, Default)]
pub struct Channel {
    pub mod_id: String,
    pub mod_name: String,
    pub name: String,
    pub public: bool,
    pub version: String,
    pub folder: String,
    pub base_folder: String,
    pub base_label: String,
    pub published_at: String,
    pub download_bytes: u64,
    /// What it loads without the AUBMP; None while the mod needs it.
    pub standalone_bytes: Option<u64>,
    /// Every published version, newest first; empty from a server before 2026-11-29.
    pub versions: Vec<String>,
    /// The last few versions with their notes, newest first; at least the current one.
    pub history: Vec<Release>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub published_at: String,
    /// The other channel the version came out in, e.g. a Testing build Stabil skipped; empty for its own.
    pub from: String,
}

/// What people read for a channel. The names themselves stay as they are: hubs out there keep
/// their pick under them, and the server announces "Stabil" on Discord.
pub fn channel_label(name: &str) -> &str {
    match name {
        "Stabil" => "Stable",
        "Test" | "Testing" => "Beta",
        other => other,
    }
}

impl Channel {
    /// How many versions came out after `installed`, if the server lists it.
    pub fn behind(&self, installed: &str) -> Option<usize> {
        self.versions.iter().position(|v| v == installed)
    }
}

/// A mod's page as the catalog describes it. Every field may be missing, the page does
/// without. Pictures are web addresses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub title: String,
    pub tagline: String,
    pub text: String,
    /// "#rrggbb", tints the window while the mod is chosen.
    pub color: String,
    pub icon: String,
    pub logo: String,
    pub banner: String,
    pub images: Vec<String>,
    pub features: Vec<Feature>,
    /// (label, address)
    pub links: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feature {
    /// A glyph of the icon font, only for what is built in.
    pub icon: &'static str,
    pub title: String,
    pub text: String,
}

impl About {
    fn parse(v: &Value) -> About {
        let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
        // A path here would make the hub read a file, or knock at a foreign network share.
        let picture = |v: &Value| Some(text(v)).filter(|url| crate::images::web(url, &server())).unwrap_or_default();
        let list = |key: &str| v[key].as_array().cloned().unwrap_or_default();
        let features = list("features").into_iter().map(|f| Feature { icon: "", title: text(&f["title"]), text: text(&f["text"]) });
        let links = list("links").into_iter().map(|l| (text(&l["label"]), text(&l["url"]))).collect::<Vec<_>>();
        About {
            title: text(&v["title"]),
            tagline: text(&v["tagline"]),
            text: text(&v["text"]),
            color: text(&v["color"]),
            icon: picture(&v["icon_url"]),
            logo: picture(&v["logo_url"]),
            banner: picture(&v["banner_url"]),
            images: list("images").iter().map(picture).filter(|url| !url.is_empty()).collect(),
            features: features.filter(|f| !f.title.is_empty()).collect(),
            // The button hands the address to Windows, which would also run a program.
            links: links.into_iter().filter(|(label, url)| !label.is_empty() && url.starts_with("https://")).collect(),
        }
    }

    /// `self` where the server says something, `other` for the rest.
    pub fn or(self, other: About) -> About {
        let text = |a: String, b: String| if a.is_empty() { b } else { a };
        About {
            title: text(self.title, other.title),
            tagline: text(self.tagline, other.tagline),
            text: text(self.text, other.text),
            color: text(self.color, other.color),
            icon: text(self.icon, other.icon),
            logo: text(self.logo, other.logo),
            banner: text(self.banner, other.banner),
            images: if self.images.is_empty() { other.images } else { self.images },
            features: if self.features.is_empty() { other.features } else { self.features },
            links: if self.links.is_empty() { other.links } else { self.links },
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub channels: Vec<Channel>,
    /// What a mod's page shows, by mod id; only for mods the server describes.
    pub about: HashMap<String, About>,
    pub unknown_codes: Vec<String>,
    pub login: LoginCheck,
    /// The token the request went out with, to drop a verdict that outlived a logout.
    pub sent_with: Option<String>,
}

/// What the server made of the login token sent along with the catalog request.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum LoginCheck {
    /// No token was sent, or an older server does not know the field.
    #[default]
    NotSent,
    Valid(String),
    Rejected,
}

pub fn parse_catalog(v: &Value) -> Catalog {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut channels = Vec::new();
    let mut about = HashMap::new();
    for m in v["mods"].as_array().into_iter().flatten() {
        if m["about"].is_object() {
            about.insert(text(&m["mod_id"]), About::parse(&m["about"]));
        }
        for c in m["channels"].as_array().into_iter().flatten() {
            let ver = &c["version"];
            let own = text(&c["name"]);
            let release = |v: &Value| Release {
                version: text(&v["version"]),
                notes: text(&v["notes"]),
                published_at: text(&v["published_at"]),
                from: Some(text(&v["channel"])).filter(|from| !from.is_empty() && *from != own).unwrap_or_default(),
            };
            let mut history: Vec<Release> = c["history"].as_array().into_iter().flatten().map(release).collect();
            // A server before 2026-11-29 only sends the current version's notes.
            if history.is_empty() {
                history.push(release(ver));
            }
            channels.push(Channel {
                mod_id: text(&m["mod_id"]),
                mod_name: text(&m["name"]),
                name: text(&c["name"]),
                public: c["public"].as_bool().unwrap_or(false),
                version: text(&ver["version"]),
                folder: text(&ver["folder"]),
                base_folder: text(&ver["base_folder"]),
                base_label: text(&ver["base_label"]),
                published_at: text(&ver["published_at"]),
                download_bytes: ver["download_bytes"].as_u64().unwrap_or(0),
                standalone_bytes: ver["standalone_bytes"].as_u64(),
                versions: c["versions"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect(),
                history,
            });
        }
    }
    channels.retain(|c| folder_name(&c.folder) && !c.version.is_empty());
    let unknown_codes = v["unknown_codes"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(str::to_string)).collect();
    let login = match &v["login_name"] {
        Value::String(name) => LoginCheck::Valid(name.clone()),
        Value::Null if v.get("login_name").is_some() => LoginCheck::Rejected,
        _ => LoginCheck::NotSent,
    };
    Catalog { channels, about, unknown_codes, login, sent_with: None }
}

/// The login token rides in the body like the codes; without one the field stays out.
fn with_login(mut body: Value, login: Option<&str>) -> Value {
    if let Some(token) = login {
        body["login"] = json!(token);
    }
    body
}

pub fn fetch_catalog(server: &str, codes: &[String], login: Option<&str>) -> Result<Catalog, String> {
    let body = with_login(json!({ "codes": codes }), login);
    let mut catalog = post_json(&agent(Duration::from_secs(15)), &format!("{server}/mods/catalog"), None, &body).map(|v| parse_catalog(&v))?;
    catalog.sent_with = login.map(str::to_string);
    Ok(catalog)
}

/// Stands beside the date of its news, and names their filter.
pub const DISPATCH: &str = "Leitstelle";

pub fn fetch_dispatch_news(server: &str) -> Result<Vec<Release>, String> {
    let url = format!("{server}/changelog");
    let mut res = agent(Duration::from_secs(15)).get(&url).header("User-Agent", "AUBLstHub").call().map_err(|e| format!("{url}: {e}"))?;
    if res.status().as_u16() != 200 {
        return Err(format!("Server antwortet {}", res.status().as_u16()));
    }
    res.body_mut().read_json().map(|v| parse_dispatch_news(&v)).map_err(|e| format!("{url}: {e}"))
}

fn parse_dispatch_news(v: &Value) -> Vec<Release> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let list = v["dispatch"].as_array().into_iter().flatten();
    list.map(|e| Release { version: text(&e["title"]), notes: text(&e["notes"]), published_at: text(&e["published_at"]), from: DISPATCH.into() }).collect()
}

/// A verdict only counts for the token it was asked about.
pub fn current_verdict(check: LoginCheck, sent_with: Option<&str>, current: Option<&str>) -> LoginCheck {
    if sent_with == current { check } else { LoginCheck::NotSent }
}

/// The phase counted in files, all others count bytes.
pub const CHECKING: &str = "Dateien prüfen";
const LOADING: &str = "Herunterladen";
const UNPACKING: &str = "Herunterladen und entpacken";

/// What came over the line, packed or not; the files on the disk are counted apart.
#[derive(Default)]
struct Loaded {
    bytes: Cell<u64>,
    packed: Cell<bool>,
}

struct Counting<'a, R>(R, &'a Loaded);

impl<R: Read> Read for Counting<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(buf)?;
        self.1.bytes.set(self.1.bytes.get() + n as u64);
        Ok(n)
    }
}

/// The body, unpacked if the server sent it with gzip.
fn unpacked(res: ureq::http::Response<ureq::Body>, loaded: &Loaded) -> Box<dyn Read + '_> {
    let packed = res.headers().get("content-encoding").is_some_and(|e| e == "gzip");
    let body = Counting(res.into_body().into_reader(), loaded);
    if packed {
        loaded.packed.set(true);
        return Box::new(flate2::read::MultiGzDecoder::new(body));
    }
    Box::new(body)
}

/// Progress of an install or repair, read by the submod's page.
#[derive(Clone, Debug, Default)]
pub struct Job {
    pub phase: String,
    pub done: u64,
    pub total: u64,
    /// Bytes over the line, only while the server packs the files.
    pub loaded: Option<u64>,
    pub result: Option<Result<String, String>>,
}

/// The server signs links for the second address, both serve the same files.
const DOWNLOADS: [&str; 2] = ["https://download.elbmp.de/", "https://dl.aublst.de/"];

/// Asks the first address, and the second for the rest of the job once that one fails.
fn fetch_http<'a>(http: &'a ureq::Agent, [first, second]: [&'a str; 2], loaded: &'a Loaded) -> impl FnMut(&Entry, &mut dyn Write) -> Result<(), String> + 'a {
    let get = |url: &str| http.get(url).config().timeout_connect(Some(Duration::from_secs(10))).build().header("User-Agent", "AUBLstHub").header("Accept-Encoding", "gzip").call();
    let mut first_works = true;
    move |entry, out| {
        let url = entry.url.as_deref().unwrap_or_default();
        let moved = url.strip_prefix(second).filter(|_| first_works).and_then(|file| {
            let res = get(&format!("{first}{file}")).ok();
            // A parked domain answers 200 as well, with a page.
            let res = res.filter(|r| r.status() == 200 && r.headers().get("content-type").is_some_and(|t| t == "application/octet-stream"));
            first_works = res.is_some();
            res
        });
        let res = match moved {
            Some(res) => res,
            None => get(url).map_err(|e| format!("{}: {e}", entry.path))?,
        };
        match res.status().as_u16() {
            200 => {}
            403 => return Err("Der Download-Link ist abgelaufen. Bitte noch einmal starten.".into()),
            s => return Err(format!("{}: Server antwortet {s}", entry.path)),
        }
        io::copy(&mut unpacked(res, loaded), out).map(drop).map_err(|e| format!("{}: {e}", entry.path))
    }
}

/// Every file of a published version, also of one that isn't the channel's newest.
pub fn fetch_manifest(http: &ureq::Agent, server: &str, codes: &[String], mod_id: &str, version: &str, login: Option<&str>) -> Result<Manifest, String> {
    let url = format!("{server}/mods/{mod_id}/versions/{version}/manifest");
    parse_manifest(&post_json(http, &url, None, &with_login(json!({ "codes": codes }), login))?)
}

fn load_manifest(http: &ureq::Agent, server: &str, codes: &[String], channel: &Channel, login: Option<&str>) -> Result<Manifest, String> {
    let manifest = fetch_manifest(http, server, codes, &channel.mod_id, &channel.version, login)?;
    if manifest.folder != channel.folder {
        return Err("Das Manifest nennt einen anderen Mod-Ordner als der Katalog".into());
    }
    Ok(manifest)
}

/// What the channel's version would download here, for the submod's page.
pub fn count_download(server: &str, codes: &[String], channel: &Channel, mods_dir: &Path, cache_file: PathBuf, login: Option<&str>) -> Result<u64, String> {
    let manifest = load_manifest(&agent(Duration::from_secs(60)), server, codes, channel, login)?;
    let mut cache = HashCache::load(cache_file);
    let size = download_size(&manifest, mods_dir, &mut cache);
    let _ = cache.save();
    Ok(size)
}

/// Tells the server that a version was installed, for its daily count.
fn report_install(server: &str, codes: &[String], channel: &Channel, old: &str, login: Option<&str>) {
    let url = format!("{server}/mods/{}/versions/{}/installed", channel.mod_id, channel.version);
    let body = json!({ "kind": if old.is_empty() { "new" } else { "update" }, "channel": channel.name, "codes": codes });
    if let Err(e) = post_json(&agent(Duration::from_secs(10)), &url, None, &with_login(body, login)) {
        crate::adapter::log_error(&format!("Installation nicht gezählt: {e}"));
    }
}

/// Install, update or repair (`trust` off) in a worker thread; `job` carries the progress.
pub fn run(server: String, codes: Vec<String>, channel: Channel, game_dir: PathBuf, cache_file: PathBuf, trust: bool, login: Option<String>, job: Arc<Mutex<Job>>) {
    let set = |phase: &str, done: u64, total: u64| {
        let mut j = job.lock().unwrap();
        (j.phase, j.done, j.total) = (phase.into(), done, total);
    };
    let result = (|| -> Result<String, String> {
        set("Dateiliste laden", 0, 0);
        let http = agent(Duration::from_secs(600));
        let manifest = load_manifest(&http, &server, &codes, &channel, login.as_deref())?;
        let mods_dir = game_dir.join("Mods");
        // Started by double-click from the mod's 4_LST, the hub's working directory would
        // keep Windows from renaming the folder.
        let _ = std::env::set_current_dir(&game_dir);
        // Still blocked, the folder is installed fresh and the old one stays where it is.
        let note = move_renamed(&mods_dir, &manifest.folder).err();
        let old = installed(&mods_dir.join(&manifest.folder)).map(|i| i.version).unwrap_or_default();
        let mut cache = HashCache::load(cache_file);
        let checked = |i: usize, n: usize| set(CHECKING, i as u64, n as u64);
        let plan = plan(&manifest, &mods_dir, &mut cache, trust, &checked);
        let _ = cache.save();
        let plan = plan?;
        let loaded = Loaded::default();
        let mut fetch = fetch_http(&http, DOWNLOADS, &loaded);
        let copying = format!("Aus {} kopieren", manifest.base_folder);
        let step = |origin, done, total| {
            let packed = origin == Origin::Mod && loaded.packed.get();
            set(if origin == Origin::Base { &copying } else if packed { UNPACKING } else { LOADING }, done, total);
            job.lock().unwrap().loaded = packed.then(|| loaded.bytes.get());
        };
        let result = apply(&manifest, &plan, &game_dir, &old, &mut cache, &mut fetch, &step);
        let _ = cache.save();
        result?;
        if old != manifest.version {
            report_install(&server, &codes, &channel, &old, login.as_deref());
        }
        let done = if plan.is_empty() && trust {
            format!("{} {} ist schon aktuell", channel.mod_name, manifest.version)
        } else if plan.is_empty() {
            format!("{} {} geprüft, alles in Ordnung", channel.mod_name, manifest.version)
        } else {
            format!(
                "{} {} installiert. Dateien: {} geladen{}, {} aus {} kopiert, {} entfernt",
                channel.mod_name,
                manifest.version,
                plan.download.len(),
                if loaded.packed.get() { format!(" ({} statt {})", size_text(loaded.bytes.get()), size_text(plan.download_bytes())) } else { String::new() },
                plan.copy.len(),
                manifest.base_folder,
                plan.delete.len()
            )
        };
        Ok(match note {
            Some(note) => format!("{done}. {note}"),
            None => done,
        })
    })();
    job.lock().unwrap().result = Some(result);
}

#[cfg(test)]
mod tests {
    /// Serves one answer to every request and counts them.
    fn host(kind: &'static str, body: impl Into<Vec<u8>>) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (address, asked) = (format!("http://{}/", listener.local_addr().unwrap()), std::sync::Arc::<std::sync::atomic::AtomicUsize>::default());
        let body = body.into();
        let count = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 2048]);
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(&body);
            }
        });
        (address, asked)
    }

    #[test]
    fn downloads_fall_back_to_the_old_address() {
        use std::sync::atomic::Ordering::SeqCst;
        let http = super::agent(std::time::Duration::from_secs(5));
        let load = |first: &str, second: &str| {
            let loaded = super::Loaded::default();
            let mut fetch = super::fetch_http(&http, [first, second], &loaded);
            let entry = super::Entry { path: "a".into(), size: 5, sha256: String::new(), origin: super::Origin::Mod, url: Some(format!("{second}ab?e=1&s=2")) };
            let mut out = Vec::new();
            (0..2).for_each(|_| fetch(&entry, &mut out).unwrap());
            String::from_utf8(out).unwrap()
        };
        let (new, new_asked) = host("application/octet-stream", "neu..");
        let (old, old_asked) = host("application/octet-stream", "alt..");
        let (parked, parked_asked) = host("text/html", "<p>");
        assert_eq!(load(&new, &old), "neu..neu..");
        assert_eq!((new_asked.load(SeqCst), old_asked.load(SeqCst)), (2, 0));
        assert_eq!(load(&parked, &old), "alt..alt..", "a page is no file");
        assert_eq!((parked_asked.load(SeqCst), old_asked.load(SeqCst)), (1, 2), "the first address is asked once");
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(load(&format!("http://{closed}/"), &old), "alt..alt..");
    }

    #[test]
    fn a_packed_file_arrives_unpacked_and_counts_what_was_sent() {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&[b'v'; 5000]).unwrap();
        let sent = gz.finish().unwrap();
        let (address, _) = host("application/octet-stream\r\nContent-Encoding: gzip", sent.clone());
        let (loaded, http) = (super::Loaded::default(), super::agent(std::time::Duration::from_secs(5)));
        let entry = super::Entry { path: "a".into(), size: 5000, sha256: String::new(), origin: super::Origin::Mod, url: Some(address.clone()) };
        let mut out = Vec::new();
        super::fetch_http(&http, [&address, "http://unused/"], &loaded)(&entry, &mut out).unwrap();
        assert_eq!(out, [b'v'; 5000]);
        assert_eq!((loaded.packed.get(), loaded.bytes.get()), (true, sent.len() as u64));
    }

    #[test]
    fn the_catalog_tells_what_became_of_the_login() {
        use super::{LoginCheck, parse_catalog};
        assert_eq!(parse_catalog(&serde_json::json!({ "mods": [], "login_name": "Hypax" })).login, LoginCheck::Valid("Hypax".into()));
        assert_eq!(parse_catalog(&serde_json::json!({ "mods": [], "login_name": null })).login, LoginCheck::Rejected);
        assert_eq!(parse_catalog(&serde_json::json!({ "mods": [] })).login, LoginCheck::NotSent);
    }

    #[test]
    fn a_verdict_for_an_old_token_is_dropped() {
        use super::{LoginCheck, current_verdict};
        assert_eq!(current_verdict(LoginCheck::Rejected, Some("A"), Some("B")), LoginCheck::NotSent);
        assert_eq!(current_verdict(LoginCheck::Rejected, Some("A"), None), LoginCheck::NotSent);
        assert_eq!(current_verdict(LoginCheck::Rejected, Some("A"), Some("A")), LoginCheck::Rejected);
    }

    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("aublst-mods-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sha(text: &str) -> String {
        sha256_reader(text.as_bytes()).unwrap()
    }

    fn put(root: &Path, rel: &str, text: &str) {
        let path = join(root, rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(root: &Path, rel: &str) -> Option<String> {
        fs::read_to_string(join(root, rel)).ok()
    }

    fn file(path: &str, text: &str, origin: &str) -> Value {
        let mut v = json!({ "path": path, "size": text.len(), "sha256": sha(text), "origin": origin });
        if origin == "mod" {
            v["url"] = json!(format!("https://dl.example/{}", sha(text)));
        }
        v
    }

    fn manifest(files: Vec<Value>) -> Value {
        json!({
            "mod_id": "SUB", "version": "2.0", "channel": "Test", "folder": "Sub",
            "base": { "folder": "AUBMP", "label": "2.1", "files": [file("Maps/karte.e4m", "karte", "base"), file("Units/rtw.e4p", "rtw alt", "base")] },
            "files": files,
            "keep": ["Save/**", "4_LST/*.cfg"],
        })
    }

    #[test]
    fn manifest_paths_stay_inside_the_mod_folder() {
        for ok in ["Save/a.sav", "Ä Ö/ß.txt", "4_LST/AUBMP.cfg", ".gitignore"] {
            assert!(safe_rel(ok), "{ok}");
        }
        for bad in ["", "/abs", "C:/x", "C:x", "../x", "a/../b", "a/./b", "a//b", "a\\b", "a/", "name.", "name ", "nul", "Con.txt", "com1", "a\u{1}b"] {
            assert!(!safe_rel(bad), "{bad:?}");
        }
        assert!(safe_rel("console.txt") && safe_rel("com10"));

        let mut bad = manifest(vec![file("../../Em4.exe", "x", "mod")]);
        assert!(parse_manifest(&bad).unwrap_err().contains("Em4.exe"));
        bad = manifest(vec![file("a.txt", "x", "mod"), file("A.TXT", "y", "mod")]);
        assert!(parse_manifest(&bad).unwrap_err().contains("Doppelter"));
        bad = manifest(vec![]);
        bad["folder"] = json!("aubmp");
        assert!(parse_manifest(&bad).is_err());
        bad = manifest(vec![file("a.txt", "x", "mod")]);
        bad["files"][0]["url"] = json!("file:///C:/x");
        assert!(parse_manifest(&bad).is_err());
    }

    #[test]
    fn glob_patterns() {
        assert!(glob("Save/**", "Save/a/b.sav"));
        assert!(glob("save/**", "Save/x"));
        assert!(!glob("Save/**", "Saves/x"));
        assert!(glob("4_LST/*.cfg", "4_LST/AUBMP.cfg"));
        assert!(!glob("4_LST/*.cfg", "4_LST/DE/AUBMP.cfg"));
        assert!(glob("**/error.log", "error.log"));
        assert!(glob("**/error.log", "4_LST/error.log"));
        assert!(glob(".git/**", ".git/x"));
        let found = {
            let dir = temp("walk");
            for rel in [
                ".git/HEAD",
                ".gitignore",
                "LST.sync",
                "4_LST/AUBLstHub.exe",
                "4_LST/AUBLstHub.old",
                "4_LST/hashcache.json",
                "4_LST/absturz-logfile.txt",
                "Models/Vehicles/X/Texture Studio Sicherung/a.png",
                "3_FMS/Client/EmergencyXFMSClient.log",
                "4_LST/AUBMP.cfg",
                "Scripts/build.py",
                "Scripts/Tools/x.py",
                "Scripts/Source/Command/a.script",
                "Scripts/Game/Command/a.script",
                "Units/a.txt",
                "Models/Vehicles/X/RTW_WAS.v3o",
                "Models/Vehicles/X/RTW_WAS.__em4debug_0564_0001.v3o",
            ] {
                put(&dir, rel, "x");
            }
            let found = walk(&dir);
            fs::remove_dir_all(&dir).unwrap();
            found
        };
        assert_eq!(found, ["4_LST/AUBMP.cfg", "Models/Vehicles/X/RTW_WAS.v3o", "Scripts/Game/Command/a.script", "Units/a.txt"]);
    }

    #[test]
    fn the_cache_trusts_size_and_time_until_repair() {
        let dir = temp("cache");
        let file = dir.join("a.txt");
        fs::write(&file, "inhalt").unwrap();
        let mut cache = HashCache::load(dir.join("cache.json"));
        assert_eq!(cache.hash(&file, true).unwrap(), sha("inhalt"));
        cache.save().unwrap();

        let mut cache = HashCache::load(dir.join("cache.json"));
        let key = file.to_string_lossy().to_lowercase();
        cache.map.get_mut(&key).unwrap().2 = "gemerkt".into();
        assert_eq!(cache.hash(&file, true).unwrap(), "gemerkt", "same size and time: no reading");
        assert_eq!(cache.hash(&file, false).unwrap(), sha("inhalt"), "repair reads every file");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn install_copies_downloads_backs_up_and_deletes() {
        const NEW_CFG: &str = r#"{"server_path":"https://game/api.php","name":"1-RTW-1"}"#;
        let game = temp("install");
        let mods = game.join("Mods");
        put(&mods.join("AUBMP"), "Maps/karte.e4m", "karte");
        put(&mods.join("AUBMP"), "Units/rtw.e4p", "rtw alt");
        // An older install: one file changed, one gone from the new version, a save and a config of the player.
        let sub = mods.join("Sub");
        put(&sub, "Units/rtw.e4p", "rtw alt");
        put(&sub, "Units/weg.txt", "alt");
        put(&sub, "Save/spiel.sav", "meins");
        put(&sub, "4_LST/AUBMP.cfg", r#"{"server_path":"https://eigen/api.php","name":"1-RTW-A"}"#);
        put(&sub, "LST.sync", "läuft");
        fs::write(sub.join(MARKER), r#"{"version":"1.0"}"#).unwrap();
        // A backup of the mod's own scripts must survive, an old one of the hub must not.
        put(&game.join("Backups").join("Sub"), "orgl_weste/x.txt", "eigene Sicherung");
        put(&game.join("Backups/Sub/0.9"), BACKUP_MARK, "x");

        let m = parse_manifest(&manifest(vec![
            file("Maps/karte.e4m", "karte", "base"),
            file("Units/rtw.e4p", "rtw neu", "mod"),
            file("Units/neu.txt", "neu", "mod"),
            file("Save/spiel.sav", "vorgabe", "mod"),
            file("4_LST/AUBMP.cfg", NEW_CFG, "mod"),
        ]))
        .unwrap();
        let mut cache = HashCache::load(game.join("cache.json"));
        let plan = plan(&m, &mods, &mut cache, true, &|_, _| {}).unwrap();
        assert_eq!(plan.copy.len(), 1);
        assert_eq!(plan.download.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["Units/rtw.e4p", "Units/neu.txt", "4_LST/AUBMP.cfg"]);
        assert_eq!(plan.delete, ["Units/weg.txt"]);
        assert_eq!(plan.unchanged, 1, "the save of the player stays");
        assert_eq!(download_size(&m, &mods, &mut cache), plan.download_bytes(), "the page names what the install loads");

        let served: HashMap<String, &str> = [("rtw neu"), ("neu"), (NEW_CFG)].into_iter().map(|t| (sha(t), t)).collect();
        let mut fetch = |e: &Entry, out: &mut dyn Write| out.write_all(served[&e.sha256].as_bytes()).map_err(|e| e.to_string());
        let steps = std::cell::RefCell::new(Vec::new());
        apply(&m, &plan, &game, "1.0", &mut cache, &mut fetch, &|origin, done, total| steps.borrow_mut().push((origin, done, total))).unwrap();
        let (steps, loaded) = (steps.into_inner(), plan.download_bytes());
        assert_eq!(steps[0], (Origin::Base, 5, 5), "copies are counted apart");
        assert_eq!(steps.last(), Some(&(Origin::Mod, loaded, loaded)));

        assert_eq!(read(&sub, "Maps/karte.e4m").as_deref(), Some("karte"));
        assert_eq!(read(&sub, "Units/rtw.e4p").as_deref(), Some("rtw neu"));
        assert_eq!(read(&sub, "Units/neu.txt").as_deref(), Some("neu"));
        assert_eq!(read(&sub, "Units/weg.txt"), None);
        assert_eq!(read(&sub, "Save/spiel.sav").as_deref(), Some("meins"));
        let cfg: Value = serde_json::from_str(&read(&sub, "4_LST/AUBMP.cfg").unwrap()).unwrap();
        assert_eq!(cfg, json!({"server_path": "https://eigen/api.php", "name": "1-RTW-1"}), "new vehicles, own server");
        assert_eq!(read(&sub, "LST.sync").as_deref(), Some("läuft"));
        let backup = game.join("Backups/Sub/1.0");
        assert_eq!(read(&backup, "Units/rtw.e4p").as_deref(), Some("rtw alt"));
        assert_eq!(read(&backup, "Units/weg.txt").as_deref(), Some("alt"));
        assert!(!game.join("Backups/Sub/0.9").exists(), "only the newest backup of the hub stays");
        assert!(game.join("Backups/Sub/orgl_weste/x.txt").is_file());
        assert_eq!(installed(&sub), Some(Installed { version: "2.0".into(), channel: "Test".into() }));

        // Right after, nothing is left to do, and the cache answers without reading.
        let again = super::plan(&m, &mods, &mut cache, true, &|_, _| {}).unwrap();
        assert!(again.is_empty(), "{again:?}");
        assert_eq!(download_size(&m, &mods, &mut cache), 0);
        apply(&m, &again, &game, "2.0", &mut cache, &mut fetch, &|_, _, _| {}).unwrap();
        assert!(backup.is_dir(), "a run that replaces nothing keeps the backup");
        fs::remove_dir_all(&game).unwrap();
    }

    #[test]
    fn sizes_read_in_the_unit_of_the_whole() {
        assert_eq!(size_text(319_488), "312 KB");
        assert_eq!(size_text(40_265_318), "38,4 MB");
        assert_eq!(size_text(1_610_612_736), "1,50 GB");
        assert_eq!(size_progress(1_048_576, 40_265_318), "1,0 von 38,4 MB");
    }

    #[test]
    fn a_broken_download_or_a_foreign_aubmp_changes_nothing() {
        let game = temp("broken");
        let mods = game.join("Mods");
        put(&mods.join("AUBMP"), "Maps/karte.e4m", "andere karte");
        let sub = mods.join("Sub");
        put(&sub, "Units/rtw.e4p", "rtw alt");

        let m = parse_manifest(&manifest(vec![file("Maps/karte.e4m", "karte", "base")])).unwrap();
        let mut cache = HashCache::load(game.join("cache.json"));
        let error = plan(&m, &mods, &mut cache, true, &|_, _| {}).unwrap_err();
        assert!(error.contains("Nötig ist AUBMP 2.1"), "{error}");
        assert!(error.contains("(Maps/karte.e4m)"), "the player must see which file is off: {error}");

        // Manifests published before logs were local still list them; a tool's own log always differs.
        let m = parse_manifest(&manifest(vec![file("3_FMS/Client/EmergencyXFMSClient.log", "alter lauf", "base")])).unwrap();
        assert!(plan(&m, &mods, &mut cache, true, &|_, _| {}).is_ok());

        let m = parse_manifest(&manifest(vec![file("Units/rtw.e4p", "rtw neu", "mod")])).unwrap();
        let plan = plan(&m, &mods, &mut cache, true, &|_, _| {}).unwrap();
        let mut fetch = |_: &Entry, out: &mut dyn Write| out.write_all(b"rtw nix").map_err(|e| e.to_string());
        let error = apply(&m, &plan, &game, "1.0", &mut cache, &mut fetch, &|_, _, _| {}).unwrap_err();
        assert!(error.contains("beschädigt"), "{error}");
        assert_eq!(read(&sub, "Units/rtw.e4p").as_deref(), Some("rtw alt"));
        assert!(walk(&sub).iter().all(|f| !f.ends_with(TEMP_SUFFIX)));
        assert_eq!(installed(&sub), None);
        fs::remove_dir_all(&game).unwrap();
    }

    #[test]
    fn without_the_aubmp_its_files_are_downloaded_if_the_server_has_them() {
        let game = temp("alone");
        let mods = game.join("Mods");
        fs::create_dir_all(&mods).unwrap();
        let mut list = vec![file("Maps/karte.e4m", "karte", "base"), file("Units/rtw.e4p", "rtw alt", "base"), file("neu.txt", "neu", "mod")];
        let mut cache = HashCache::load(game.join("cache.json"));
        let m = parse_manifest(&manifest(list.clone())).unwrap();
        let error = plan(&m, &mods, &mut cache, true, &|_, _| {}).unwrap_err();
        assert!(error.contains("AUBMP fehlt im Ordner Mods"), "{error}");

        for f in &mut list {
            f["url"] = json!("https://dl/x");
        }
        let m = parse_manifest(&manifest(list)).unwrap();
        let all = plan(&m, &mods, &mut cache, true, &|_, _| {}).unwrap();
        assert_eq!((all.download.len(), all.copy.len()), (3, 0));
        assert_eq!(download_size(&m, &mods, &mut cache), all.download_bytes());

        // One file fits, one is off: the AUBMP comes first, only the rest is loaded.
        put(&mods.join("AUBMP"), "Maps/karte.e4m", "karte");
        put(&mods.join("AUBMP"), "Units/rtw.e4p", "rtw anders");
        let mixed = plan(&m, &mods, &mut cache, true, &|_, _| {}).unwrap();
        assert_eq!(mixed.copy.iter().map(|(_, e)| e.path.as_str()).collect::<Vec<_>>(), ["Maps/karte.e4m"]);
        assert_eq!(mixed.download.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["Units/rtw.e4p", "neu.txt"]);
        fs::remove_dir_all(&game).unwrap();
    }

    #[test]
    fn the_catalog_drops_channels_with_a_bad_folder() {
        let v = json!({ "mods": [{ "mod_id": "SUB", "name": "Hypax", "channels": [
            { "name": "Stabil", "public": true, "version": { "version": "1.0", "folder": "Sub", "base_folder": "AUBMP", "download_bytes": 5 } },
            { "name": "Böse", "public": true, "version": { "version": "1.0", "folder": "../Sub" } },
        ]}], "unknown_codes": ["X"] });
        let catalog = parse_catalog(&v);
        assert_eq!(catalog.channels.len(), 1);
        assert_eq!(catalog.channels[0].download_bytes, 5);
        assert_eq!(catalog.unknown_codes, ["X"]);
    }

    #[test]
    fn a_channel_counts_the_versions_since_the_installed_one() {
        let v = json!({ "mods": [{ "mod_id": "SUB", "channels": [
            { "name": "Stabil", "version": { "version": "1.2", "folder": "Sub" }, "versions": ["1.2", "1.1", "1.0"] },
            { "name": "Alt", "version": { "version": "1.2", "folder": "Sub" } },
        ]}] });
        let catalog = parse_catalog(&v);
        let (stable, old_server) = (&catalog.channels[0], &catalog.channels[1]);
        assert_eq!(stable.behind("1.0"), Some(2));
        assert_eq!(stable.behind("1.2"), Some(0));
        // Withdrawn or from another channel: the count is unknown, the tab shows a dot.
        assert_eq!(stable.behind("0.9"), None);
        assert_eq!(old_server.behind("1.0"), None);
    }

    #[test]
    fn a_channel_keeps_the_notes_of_recent_versions() {
        let v = json!({ "mods": [{ "mod_id": "SUB", "channels": [
            { "name": "Stabil", "version": { "version": "1.1", "folder": "Sub", "notes": "neu" },
              "history": [{ "version": "1.1", "notes": "neu", "published_at": "2026-11-20 10:00:00", "channel": "Stabil" },
                          { "version": "1.0.5", "notes": "Test", "channel": "Testing" }, { "version": "1.0", "notes": "alt" }] },
            { "name": "Alt", "version": { "version": "1.1", "folder": "Sub", "notes": "neu", "published_at": "2026-11-20 10:00:00" } },
        ]}] });
        let catalog = parse_catalog(&v);
        let notes = |c: &Channel| c.history.iter().map(|r| (r.version.clone(), r.notes.clone())).collect::<Vec<_>>();
        assert_eq!(notes(&catalog.channels[0]), [("1.1".into(), "neu".into()), ("1.0.5".into(), "Test".into()), ("1.0".into(), "alt".into())]);
        let from: Vec<&str> = catalog.channels[0].history.iter().map(|r| r.from.as_str()).collect();
        assert_eq!(from, ["", "Testing", ""], "only a build from another channel is marked");
        // An older server: only the current version, taken from its version block.
        assert_eq!(catalog.channels[1].history, [Release { version: "1.1".into(), notes: "neu".into(), published_at: "2026-11-20 10:00:00".into(), from: String::new() }]);
    }

    #[test]
    fn an_installed_folder_moves_to_its_new_name() {
        let mods = temp("renamed").join("Mods");
        let config = mods.join(r"AUBMP Hypax Submod\4_LST\AUBMP.cfg");
        put(&mods, "AUBMP Hypax Submod/4_LST/AUBMP.cfg", "{}");
        put(&mods, "AUBMP Hypax Submod WIP/4_LST/AUBMP.cfg", "{}");
        assert_eq!(moved_path(&config), None, "nothing moved yet");

        // Without a marker the folder isn't the hub's: the author's copies stay.
        move_renamed(&mods, "AUBPlus WIP").unwrap();
        move_renamed(&mods, "AUBPlus").unwrap();
        assert!(!mods.join("AUBPlus").exists());

        assert_eq!(installed_in(&mods, "AUBPlus"), None);
        put(&mods, &format!("AUBMP Hypax Submod/{MARKER}"), r#"{"version":"0.1.9"}"#);
        assert_eq!(installed_in(&mods, "AUBPlus").map(|i| i.version).as_deref(), Some("0.1.9"), "the update is offered before the move");
        move_renamed(&mods, "aubplus").unwrap();
        assert_eq!(read(&mods, "aubplus/4_LST/AUBMP.cfg").as_deref(), Some("{}"));
        assert!(!mods.join("AUBMP Hypax Submod").exists());
        assert!(mods.join("AUBMP Hypax Submod WIP").is_dir());
        assert_eq!(moved_path(&config), Some(mods.join(r"AUBPlus\4_LST\AUBMP.cfg")));
        assert_eq!(moved_path(&mods.join(r"AUBMP\4_LST\AUBMP.cfg")), None);

        // Once there, the new folder is left alone.
        put(&mods, &format!("AUBMP Hypax Submod/{MARKER}"), "{}");
        move_renamed(&mods, "AUBPlus").unwrap();
        assert!(mods.join("AUBMP Hypax Submod").is_dir());
        fs::remove_dir_all(mods.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_mods_page_comes_from_the_catalog_and_may_be_missing() {
        let mods = |about: Value| {
            let mut m = json!({ "mod_id": "X", "name": "X", "channels": [{ "name": "Stabil", "version": { "version": "1.0", "folder": "X" } }] });
            if !about.is_null() {
                m["about"] = about;
            }
            parse_catalog(&json!({ "mods": [m] }))
        };
        assert!(mods(Value::Null).about.is_empty());
        assert_eq!(mods(Value::Null).channels.len(), 1);
        let about = mods(json!({
            "title": "Hafen", "features": [{ "title": "Kran" }, { "text": "ohne Titel" }], "images": ["https://x/1.jpg", 7],
            "links": [{ "label": "Forum", "url": "https://x" }, { "label": "Böse", "url": "C:\\Windows\\cmd.exe" }]
        }));
        let about = about.about["X"].clone();
        assert_eq!((about.title.as_str(), about.features.len(), about.images.len()), ("Hafen", 1, 1));
        assert_eq!(about.links, [("Forum".to_string(), "https://x".to_string())]);

        let merged = about.or(About { title: "Alt".into(), tagline: "Bleibt".into(), ..Default::default() });
        assert_eq!((merged.title.as_str(), merged.tagline.as_str()), ("Hafen", "Bleibt"));
    }

    #[test]
    fn the_latest_old_folder_moves_to_elbmp() {
        let mods = temp("elbmp").join("Mods");
        for (folder, version) in [("AUBPlus", "0.5.7"), ("AUBMP Hypax Submod", "0.1.9")] {
            put(&mods, &format!("{folder}/{MARKER}"), &format!(r#"{{"version":"{version}"}}"#));
            put(&mods, &format!("{folder}/4_LST/AUBMP.cfg"), version);
        }
        assert_eq!(installed_in(&mods, "ELBMP").map(|i| i.version).as_deref(), Some("0.5.7"));
        move_renamed(&mods, "ELBMP").unwrap();
        assert_eq!(read(&mods, "ELBMP/4_LST/AUBMP.cfg").as_deref(), Some("0.5.7"));
        assert!(!mods.join("AUBPlus").exists() && mods.join("AUBMP Hypax Submod").is_dir());
        assert_eq!(moved_path(&mods.join(r"AUBPlus\4_LST\AUBMP.cfg")), Some(mods.join(r"ELBMP\4_LST\AUBMP.cfg")));
        fs::remove_dir_all(mods.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_old_channel_stays_until_the_new_name_is_in_the_catalog() {
        let list = |folders: &[&str]| -> Vec<Channel> { folders.iter().map(|f| Channel { folder: f.to_string(), ..Default::default() }).collect() };
        let shown = |folders: &[&str]| -> Vec<String> {
            let all = list(folders);
            all.iter().filter(|c| !renamed_away(&c.folder, &all)).map(|c| c.folder.clone()).collect()
        };
        assert_eq!(shown(&["AUBMP Hypax Submod", "AUBPlus"]), ["AUBPlus"]);
        assert_eq!(shown(&["AUBMP Hypax Submod", "AUBPlus", "ELBMP"]), ["ELBMP"]);
    }

    #[test]
    fn dispatch_news_carry_their_title_and_day() {
        let list = parse_dispatch_news(&json!({ "dispatch": [{ "title": "Rufnamen", "notes": "- A", "published_at": "2026-12-28" }], "mod": [] }));
        assert_eq!(list, [Release { version: "Rufnamen".into(), notes: "- A".into(), published_at: "2026-12-28".into(), from: "Leitstelle".into() }]);
        assert!(parse_dispatch_news(&json!({})).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn an_open_file_keeps_the_folder_in_place() {
        let mods = temp("held").join("Mods");
        put(&mods, &format!("AUBMP Hypax Submod/{MARKER}"), "{}");
        put(&mods, "AUBMP Hypax Submod/Map/map.dds", "x");
        let held = fs::File::open(mods.join(r"AUBMP Hypax Submod\Map\map.dds")).unwrap();
        let err = move_renamed(&mods, "AUBPlus").unwrap_err();
        assert!(err.contains("os error 5"), "{err}");
        assert!(mods.join("AUBMP Hypax Submod").is_dir() && !mods.join("AUBPlus").exists());
        drop(held);
        fs::remove_dir_all(mods.parent().unwrap()).unwrap();
    }
}
