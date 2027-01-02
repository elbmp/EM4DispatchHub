//! The page for the mod author. It checks the mod folder, works out the delta against the
//! local AUBMP, uploads only the files the server lacks and publishes the version or leaves
//! it as a draft. Players never see it: the side bar lists it only for operators.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, Align, Layout, Margin, Rect, RichText, Stroke, Ui, vec2};
use serde_json::{Value, json};

use crate::mods::{self, Entry, HashCache, Origin};
use crate::theme::icon;
use crate::{adapter, cred, read_setting, theme, with_icon, write_setting};

/// Players' saves and the dispatch config with their own server_path stay theirs.
const KEEP: &[&str] = &["Save/**", "4_LST/*.cfg"];
const CRED_TARGET: &str = "AUBLst Hub/Betreiberschluessel";
/// The Elbstadt developer switch ORGL_DEV; on, players would see debug commands.
const DEV_FLAG_FILE: &str = "Scripts/Game/Command/FOXBFEINIT.script";

#[derive(Debug, Default)]
pub struct Delta {
    pub base: Vec<Entry>,
    pub files: Vec<Entry>,
    pub changed: usize,
    pub added: usize,
    pub removed: usize,
    pub same: usize,
    /// One path per hash the server has to get.
    pub upload: Vec<(String, u64, String)>,
    /// Files uploaded from somewhere else than the mod folder, by their path in the mod.
    pub sources: HashMap<String, PathBuf>,
}

impl Delta {
    /// The files to upload; `standalone` adds the AUBMP's, so players can do without it.
    fn uploads(&self, standalone: bool) -> Vec<(String, u64, String)> {
        let mut list = self.upload.clone();
        if standalone {
            let mut seen: std::collections::HashSet<&str> = self.upload.iter().map(|u| u.2.as_str()).collect();
            let base = self.files.iter().filter(|f| f.origin == Origin::Base && seen.insert(&f.sha256));
            list.extend(base.map(|f| (f.path.clone(), f.size, f.sha256.clone())));
        }
        list
    }
}

/// Uploaded even when the AUBMP has the same bytes: some AUBMP downloads come without
/// these mod-root files, and a missing base file blocks the whole install.
const ALWAYS_UPLOAD: &[&str] = &["e4mod.*"];
/// Tool leftovers in the author's copy. Unlike LOCAL_ONLY they are not spared on players'
/// disks, so the next update removes the ones older versions shipped. No "* - Kopie*":
/// Bahn6.e4p uses "_gradientlight - Kopie.tga".
/// EM4 reads only the folders below Scripts, files directly in it belong to the author's tools.
const NOT_SHIPPED: &[&str] = &["**/Texture Studio Sicherung/**", "**/*.bak", "**/__pycache__/**", "Scripts/*", "**/.hubdontupload"];
/// Keeps the folder it lies in, and all below, out of the published mod. In the mod's root it
/// does nothing, or the whole mod would be gone.
const SKIP_MARK: &str = "/.hubdontupload";

/// A file counts as "base" when the AUBMP holds the same bytes anywhere, so a moved
/// file isn't uploaded again.
pub fn delta(mod_dir: &Path, base_dir: &Path, cache: &mut HashCache, progress: &dyn Fn(usize, usize)) -> std::io::Result<Delta> {
    let all = mods::walk(mod_dir);
    let skipped: Vec<String> = all.iter().filter_map(|rel| rel.strip_suffix(SKIP_MARK)).map(|dir| format!("{dir}/")).collect();
    let shipped = |rel: &&String| !NOT_SHIPPED.iter().any(|p| mods::glob(p, rel)) && !skipped.iter().any(|dir| rel.starts_with(dir));
    let mod_files: Vec<String> = all.iter().filter(shipped).cloned().collect();
    let base_files = mods::walk(base_dir);
    let total = mod_files.len() + base_files.len();
    let mut hashed = 0;
    let mut list = |root: &Path, files: &[String], origin: Origin| -> std::io::Result<Vec<Entry>> {
        files
            .iter()
            .map(|rel| {
                progress(hashed, total);
                hashed += 1;
                let path = rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part));
                let size = fs::metadata(&path)?.len();
                Ok(Entry { path: rel.clone(), size, sha256: cache.hash(&path, true)?, origin, url: None })
            })
            .collect()
    };
    let base = list(base_dir, &base_files, Origin::Base)?;
    let mut files = list(mod_dir, &mod_files, Origin::Mod)?;
    let base_hashes: std::collections::HashSet<&str> = base.iter().map(|e| e.sha256.as_str()).collect();
    let base_paths: HashMap<String, &str> = base.iter().map(|e| (e.path.to_lowercase(), e.sha256.as_str())).collect();
    let mut d = Delta::default();
    let mut queued = std::collections::HashSet::new();
    for f in &mut files {
        match base_paths.get(&f.path.to_lowercase()) {
            Some(&sha) if sha == f.sha256 => d.same += 1,
            Some(_) => d.changed += 1,
            None => d.added += 1,
        }
        if base_hashes.contains(f.sha256.as_str()) && !ALWAYS_UPLOAD.iter().any(|p| mods::glob(p, &f.path)) {
            f.origin = Origin::Base;
        } else if queued.insert(f.sha256.clone()) {
            d.upload.push((f.path.clone(), f.size, f.sha256.clone()));
        }
    }
    let in_mod: std::collections::HashSet<String> = files.iter().map(|f| f.path.to_lowercase()).collect();
    d.removed = base.iter().filter(|b| !in_mod.contains(&b.path.to_lowercase())).count();
    (d.base, d.files) = (base, files);
    Ok(d)
}

/// (changed, new, gone) from one version's files to the next.
fn compare(old: &[Entry], new: &[Entry]) -> [usize; 3] {
    let by_path = |files: &[Entry]| files.iter().map(|f| (f.path.to_lowercase(), f.sha256.clone())).collect::<HashMap<_, _>>();
    let (old, new) = (by_path(old), by_path(new));
    let kept = new.iter().filter_map(|(path, sha)| old.get(path).map(|was| was != sha)).collect::<Vec<_>>();
    [kept.iter().filter(|changed| **changed).count(), new.len() - kept.len(), old.len() - kept.len()]
}

/// Where players install: the working copy "X WIP" ships as "X".
fn default_target(folder: &str) -> String {
    folder.strip_suffix(" WIP").unwrap_or(folder).to_string()
}

fn without_wip(name: &str) -> String {
    name.split_whitespace().filter(|w| !w.eq_ignore_ascii_case("wip")).collect::<Vec<_>>().join(" ")
}

/// The `name` attribute of e4mod.info and where it sits in the text.
fn info_name(text: &str) -> Option<(usize, &str)> {
    let start = text.find("<mod name=\"")? + "<mod name=\"".len();
    Some((start, &text[start..start + text[start..].find('"')?]))
}

/// The mod name in e4mod.info.
fn mod_info_name(mod_dir: &Path) -> Option<String> {
    let text = crate::gamecfg::decode(&fs::read(mod_dir.join("e4mod.info")).ok()?).ok()?;
    info_name(&text).map(|(_, name)| name.to_string())
}

/// The name as players get it: without "WIP", and a number in it is the published one.
fn release_name(name: &str, version: &str) -> String {
    let name = without_wip(name);
    match name_version(&name) {
        Some(old) if !version.is_empty() => {
            let at = old.as_ptr() as usize - name.as_ptr() as usize;
            format!("{}{version}{}", &name[..at], &name[at + old.len()..])
        }
        _ => name,
    }
}

/// e4mod.info with the release name, in the file's own encoding.
fn release_info(bytes: &[u8], version: &str) -> Option<Vec<u8>> {
    let text = crate::gamecfg::decode(bytes).ok()?;
    let (start, name) = info_name(&text)?;
    let text = format!("{}{}{}", &text[..start], release_name(name, version), &text[start + name.len()..]);
    Some(match bytes {
        [0xFF, 0xFE, ..] => [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect(),
        [0xEF, 0xBB, 0xBF, ..] => [0xEF, 0xBB, 0xBF].into_iter().chain(text.bytes()).collect(),
        _ => text.into_bytes(),
    })
}

/// Where the developer switch says "true" in a script, a comment doesn't count. Bytes, the
/// scripts are not UTF-8 throughout.
fn dev_switch(script: &[u8]) -> Option<std::ops::Range<usize>> {
    let mut start = 0;
    for line in script.split_inclusive(|b| *b == b'\n') {
        let code = &line[..line.windows(2).position(|w| w == b"//").unwrap_or(line.len())];
        let squeezed: Vec<u8> = code.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
        if squeezed.windows(13).any(|w| w == b"ORGL_DEV=true") {
            let name = code.windows(8).position(|w| w == b"ORGL_DEV")?;
            let at = start + name + code[name..].windows(4).position(|w| w == b"true")?;
            return Some(at..at + 4);
        }
        start += line.len();
    }
    None
}

fn without_dev_switch(script: &[u8]) -> Option<Vec<u8>> {
    let at = dev_switch(script)?;
    Some([&script[..at.start], b"false", &script[at.end..]].concat())
}

/// What players get differs from the working copy in a few files. They go up from copies
/// named `copy` plus a number; the author's folder stays as it is.
fn ship_release(d: &mut Delta, mod_dir: &Path, copy: &Path, version: &str, cache: &mut HashCache) -> std::io::Result<()> {
    let changes: [(&str, &dyn Fn(&[u8]) -> Option<Vec<u8>>); 2] = [("e4mod.info", &|b| release_info(b, version)), (DEV_FLAG_FILE, &without_dev_switch)];
    for (i, (path, change)) in changes.into_iter().enumerate() {
        let Some(file) = d.files.iter().find(|f| f.path.eq_ignore_ascii_case(path)).map(|f| f.path.clone()) else { continue };
        let bytes = fs::read(file.split('/').fold(mod_dir.to_path_buf(), |p, part| p.join(part)))?;
        if let Some(changed) = change(&bytes).filter(|changed| *changed != bytes) {
            ship_copy(d, &file, &changed, &PathBuf::from(format!("{} {i}", copy.display())), cache)?;
        }
    }
    Ok(())
}

/// Ships `path` with `bytes` instead of what lies in the mod folder.
fn ship_copy(d: &mut Delta, path: &str, bytes: &[u8], copy: &Path, cache: &mut HashCache) -> std::io::Result<()> {
    let Some(f) = d.files.iter_mut().find(|f| f.path == path) else { return Ok(()) };
    fs::write(copy, bytes)?;
    let old = std::mem::replace(&mut f.sha256, cache.hash(copy, false)?);
    (f.size, f.origin) = (bytes.len() as u64, Origin::Mod);
    let (size, sha) = (f.size, f.sha256.clone());
    // The upload list holds one path per hash: another file with the old bytes takes the entry over.
    let twin = d.files.iter().find(|o| o.sha256 == old && o.origin == Origin::Mod).map(|o| o.path.clone());
    if let Some(entry) = d.upload.iter_mut().find(|u| u.0 == path) {
        entry.0 = twin.unwrap_or_default();
    }
    d.upload.retain(|u| !u.0.is_empty());
    d.upload.push((path.to_string(), size, sha));
    d.sources.insert(path.to_string(), copy.to_path_buf());
    Ok(())
}

/// The version players read in the name, "Elbstadt V0.4.1" gives "0.4.1".
fn name_version(name: &str) -> Option<&str> {
    name.split_whitespace().find_map(|w| w.strip_prefix(['V', 'v']).filter(|v| v.starts_with(|c: char| c.is_ascii_digit())))
}

fn dev_flag_on(mod_dir: &Path) -> bool {
    let path = DEV_FLAG_FILE.split('/').fold(mod_dir.to_path_buf(), |p, part| p.join(part));
    fs::read(path).is_ok_and(|b| dev_switch(&b).is_some())
}

/// The same dispatch centre under Elbstadt's own address.
const ELBSTADT_HOST: &str = "lst.elbmp.de";

/// The dispatch configs in 4_LST whose server_path names neither `host` nor its second address, by file name.
fn foreign_configs(mod_dir: &Path, host: &str) -> (usize, Vec<String>) {
    let ours = |server: &str| server.eq_ignore_ascii_case(host) || (host_of(mods::SERVER) == host && server.eq_ignore_ascii_case(ELBSTADT_HOST));
    let mut configs: Vec<(String, String)> = fs::read_dir(mod_dir.join("4_LST"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.to_lowercase().ends_with(".cfg"))
        .map(|name| {
            let text = fs::read(mod_dir.join("4_LST").join(&name)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            let server = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok().and_then(|v| v["server_path"].as_str().map(str::to_string));
            (name, server.unwrap_or_default())
        })
        .collect();
    configs.sort();
    let foreign = configs.iter().filter(|(_, server)| !ours(host_of(server))).map(|(name, _)| name.clone()).collect();
    (configs.len(), foreign)
}

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', ':']).next().unwrap_or_default()
}

/// The Zentrale's Downloads tab on the server the hub publishes to.
fn zentrale_url(server: &str) -> String {
    let root = server.split_once("/backend/").map_or_else(
        || server.split_once("://").map_or_else(|| server.to_string(), |(scheme, rest)| format!("{scheme}://{}", rest.split('/').next().unwrap_or_default())),
        |(root, _)| root.to_string(),
    );
    format!("{root}/admin/#downloads")
}

pub fn manifest_json(d: &Delta, folder: &str, base_folder: &str, base_label: &str) -> Value {
    let entry = |e: &Entry, origin: bool| {
        let mut v = json!({ "path": e.path, "size": e.size, "sha256": e.sha256 });
        if origin {
            v["origin"] = json!(if e.origin == Origin::Base { "base" } else { "mod" });
        }
        v
    };
    json!({
        "folder": folder,
        "base": { "folder": base_folder, "label": base_label, "files": d.base.iter().map(|e| entry(e, false)).collect::<Vec<_>>() },
        "files": d.files.iter().map(|e| entry(e, true)).collect::<Vec<_>>(),
        "keep": KEEP,
    })
}

/// A published version as the Zentrale lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub mod_id: String,
    pub channel: String,
    pub version: String,
    pub at: String,
}

/// The published versions of every channel in the Zentrale's `admin_mod_releases`, newest first.
pub fn published(releases: &Value) -> Vec<Published> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut list: Vec<Published> = releases["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|c| {
            c["versions"].as_array().into_iter().flatten().filter(|v| v["status"] == "published").map(|v| Published {
                mod_id: text(&c["mod_id"]),
                channel: text(&c["name"]),
                version: text(&v["version"]),
                at: text(&v["published_at"]),
            })
        })
        .collect();
    list.sort_by(|a, b| b.at.cmp(&a.at));
    list
}

/// Every version of the mod on the server, drafts and withdrawn ones too, as (version, status).
fn mod_versions(releases: &Value, mod_id: &str) -> Vec<(String, String)> {
    releases["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["mod_id"] == mod_id)
        .flat_map(|c| c["versions"].as_array().into_iter().flatten())
        .map(|v| (v["version"].as_str().unwrap_or_default().to_string(), v["status"].as_str().unwrap_or_default().to_string()))
        .collect()
}

/// The mod's channels on the server, public ones first, as (name, public).
fn server_channels(releases: &Value, mod_id: &str) -> Vec<(String, bool)> {
    let mut list: Vec<(String, bool)> = releases["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["mod_id"] == mod_id)
        .map(|c| (c["name"].as_str().unwrap_or_default().to_string(), c["public"] == true))
        .collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list
}

/// One more than the highest version by number, not the newest: the server takes a
/// version number only once per mod, whichever channel it went to.
pub fn next_version<'a>(versions: impl Iterator<Item = &'a str>) -> Option<String> {
    let parse = |v: &str| v.trim().split('.').map(|p| p.parse::<u64>().ok()).collect::<Option<Vec<u64>>>();
    let mut top = versions.filter_map(parse).max()?;
    *top.last_mut()? += 1;
    Some(top.iter().map(u64::to_string).collect::<Vec<_>>().join("."))
}

/// The version the mod's own name announces, as long as it is free; otherwise the next number.
fn suggested_version(named: Option<&str>, all: &[(String, String)]) -> String {
    let free = |v: &&str| !all.iter().any(|(taken, status)| taken == v && status != "draft");
    named.filter(free).map(str::to_string).or_else(|| next_version(all.iter().map(|(v, _)| v.as_str()))).unwrap_or_default()
}

// ------------------------------------------------------------------ upload

/// Who publishes: an operator signed in with Discord, or the operator key as a fallback.
#[derive(Clone, Debug, PartialEq)]
enum Auth {
    Login(String),
    Key(String),
}

impl Auth {
    fn header(&self) -> (&'static str, &str) {
        match self {
            Auth::Login(token) => ("X-Hub-Login", token),
            Auth::Key(key) => ("X-Operator-Key", key),
        }
    }
}

#[derive(Default)]
struct Status {
    text: String,
    done: u64,
    total: u64,
    result: Option<Result<String, String>>,
}

struct Release {
    server: String,
    auth: Auth,
    mod_id: String,
    mod_name: String,
    channel: String,
    version: String,
    notes: String,
    manifest: Value,
    mod_dir: PathBuf,
    sources: HashMap<String, PathBuf>,
    draft: bool,
}

fn put_chunk(http: &ureq::Agent, url: &str, auth: &Auth, bytes: &[u8]) -> Result<(), String> {
    let (name, value) = auth.header();
    let mut res = http
        .put(url)
        .header("User-Agent", "AUBLstHub")
        .header(name, value)
        .header("Content-Type", "application/octet-stream")
        .send(bytes)
        .map_err(|e| format!("{url}: {e}"))?;
    if res.status().as_u16() >= 400 {
        let v: Value = res.body_mut().read_json().unwrap_or(Value::Null);
        return Err(v["error"].as_str().map_or_else(|| format!("Server antwortet {}", res.status()), str::to_string));
    }
    Ok(())
}

/// Hash list, missing files in chunks (an aborted upload goes on where it stopped),
/// then the version as a draft, and only then published unless it stays a draft.
fn upload(r: &Release, files: &[(String, u64, String)], status: &Mutex<Status>) -> Result<String, String> {
    let set = |text: String, done: u64, total: u64| {
        let mut s = status.lock().unwrap();
        (s.text, s.done, s.total) = (text, done, total);
    };
    let http = mods::agent(Duration::from_secs(900));
    let auth = Some(r.auth.header());
    set("Frage den Server, was ihm fehlt".into(), 0, 0);
    let list: Vec<Value> = files.iter().map(|(_, size, sha)| json!({ "sha256": sha, "size": size })).collect();
    let start = mods::post_json(&http, &format!("{}/uploads", r.server), auth, &json!({ "files": list }))?;
    let chunk = start["chunk_size"].as_u64().filter(|c| *c > 0).ok_or("Server nennt keine Stückgröße")?;
    let by_hash: HashMap<&str, &str> = files.iter().map(|(path, _, sha)| (sha.as_str(), path.as_str())).collect();
    let missing = start["missing"].as_array().cloned().unwrap_or_default();
    let total: u64 = missing.iter().filter_map(|m| m["size"].as_u64()).sum();
    let mut done = 0;
    for (i, m) in missing.iter().enumerate() {
        let (sha, size) = (m["sha256"].as_str().unwrap_or_default(), m["size"].as_u64().unwrap_or(0));
        let rel = by_hash.get(sha).ok_or("Server fragt nach einer unbekannten Datei")?;
        let path = r.sources.get(*rel).cloned().unwrap_or_else(|| rel.split('/').fold(r.mod_dir.clone(), |p, part| p.join(part)));
        let received: Vec<u64> = m["received"].as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
        let mut file = fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for index in 0..size.div_ceil(chunk) {
            let len = chunk.min(size - index * chunk);
            if !received.contains(&index) {
                set(format!("Lade {rel} hoch ({} von {})", i + 1, missing.len()), done, total);
                let mut buf = vec![0; len as usize];
                file.seek(SeekFrom::Start(index * chunk)).and_then(|_| file.read_exact(&mut buf)).map_err(|e| format!("{rel}: {e}"))?;
                put_chunk(&http, &format!("{}/uploads/{sha}/{index}", r.server), &r.auth, &buf)?;
            }
            done += len;
        }
        mods::post_json(&http, &format!("{}/uploads/{sha}/complete", r.server), auth, &json!({}))?;
    }
    set("Lege die Version an".into(), total, total);
    let body = json!({ "channel": r.channel, "version": r.version, "notes": r.notes, "manifest": r.manifest });
    mods::post_json(&http, &format!("{}/mods/{}/versions", r.server, r.mod_id), auth, &body)?;
    let count = if missing.len() == 1 { "1 Datei".to_string() } else { format!("{} Dateien", missing.len()) };
    if r.draft {
        return Ok(format!("{} {} liegt als Entwurf in {}. {count} hochgeladen. Freigeben geht in der Zentrale.", r.mod_name, r.version, mods::channel_label(&r.channel)));
    }
    let published = mods::post_json(&http, &format!("{}/mods/{}/versions/{}/publish", r.server, r.mod_id, r.version), auth, &json!({}))?;
    let mut done = format!("{} {} ist in {} veröffentlicht. {count} hochgeladen.", r.mod_name, r.version, mods::channel_label(&r.channel));
    // The server posts the changelog to Discord; the version is out even when that fails.
    if let Some(e) = published["discord_error"].as_str() {
        adapter::log_error(&format!("Discord-Meldung zu {} {} fehlgeschlagen: {e}", r.mod_id, r.version));
        done += &format!(" Discord-Meldung fehlgeschlagen: {e}. Erneut senden geht in der Zentrale unter Downloads.");
    }
    Ok(done)
}

// ------------------------------------------------------------------ page

/// What a worker thread hands back: None while it runs.
type Slot<T> = Arc<Mutex<Option<Result<T, String>>>>;

/// The server let us in: as whom, and the Zentrale's releases.
struct Access {
    auth: Auth,
    releases: Value,
}

/// The state of the mod folder, read again before every upload.
#[derive(Default)]
struct Checks {
    game_running: bool,
    configs: usize,
    foreign_configs: Vec<String>,
    /// In e4mod.info.
    name: Option<String>,
    dev_flag: bool,
    /// The base folder exists and holds files; an empty base would upload the whole mod.
    base_ok: bool,
}

/// One line of the check list; the upload waits until all are fine.
struct Check {
    ok: bool,
    title: String,
    detail: String,
}

pub struct Page {
    /// Started with --publish: shown without rights too, that is where the operator key goes in.
    pub forced: bool,
    /// The login the server was asked about last.
    asked: Option<Option<String>>,
    answer: Slot<Access>,
    access: Option<Result<Access, String>>,
    key: Option<String>,
    key_input: String,
    game_dir: String,
    folders: Vec<String>,
    folder: String,
    /// The folder name in the manifest, so players never get the working copy's name.
    target: String,
    base_folder: String,
    base_label: String,
    mod_id: String,
    channel: String,
    version: String,
    /// What the hub filled into the version field; the author's own text stays.
    suggested: String,
    notes: String,
    preview: bool,
    draft: bool,
    /// Uploads the AUBMP's files too, see `Delta::uploads`.
    standalone: bool,
    confirm: bool,
    checks: Checks,
    comparing: Slot<Delta>,
    counting: Arc<Mutex<(usize, usize)>>,
    delta: Option<Result<Delta, String>>,
    /// The mod and version published last, with its files once the server sent them.
    last: Option<(String, String, Slot<Vec<Entry>>)>,
    /// What changed since then, counted once per comparison.
    since: Option<[usize; 3]>,
    /// The upload starts once the folder is compared again.
    queued: bool,
    busy: bool,
    status: Arc<Mutex<Status>>,
    result: Option<Result<String, String>>,
}

impl Page {
    pub fn new(forced: bool) -> Self {
        let folder = read_setting("PublishFolder", "ELBMP WIP");
        Page {
            forced,
            asked: None,
            answer: Arc::default(),
            access: None,
            key: cred::load(CRED_TARGET),
            key_input: String::new(),
            game_dir: String::new(),
            folders: Vec::new(),
            target: read_setting("PublishTarget", &default_target(&folder)),
            folder,
            base_folder: read_setting("PublishBase", "AUBMP"),
            base_label: read_setting("PublishBaseLabel", ""),
            mod_id: read_setting("PublishModId", "ELBMP"),
            channel: read_setting("PublishChannel", "Testing"),
            version: String::new(),
            suggested: String::new(),
            notes: String::new(),
            preview: false,
            draft: false,
            standalone: read_setting("PublishStandalone", "") == "1",
            confirm: false,
            checks: Checks::default(),
            comparing: Arc::default(),
            counting: Arc::default(),
            delta: None,
            last: None,
            since: None,
            queued: false,
            busy: false,
            status: Arc::default(),
            result: None,
        }
    }

    // ------------------------------------------------------------- rights

    pub fn operator(&self) -> bool {
        matches!(self.access, Some(Ok(_)))
    }

    /// An upload is running or about to.
    pub fn busy(&self) -> bool {
        self.busy || self.queued
    }

    /// Asks again at the next `poll`, unless the server already said yes.
    pub fn retry(&mut self) {
        if !self.operator() {
            self.asked = None;
        }
    }

    /// Only operators get the version list, so the answer also says who may publish.
    fn ask(&mut self, login: Option<&str>) {
        self.asked = Some(login.map(str::to_string));
        self.access = None;
        self.answer = Arc::default();
        let ways: Vec<Auth> = login.map(|t| Auth::Login(t.into())).into_iter().chain(self.key.clone().map(Auth::Key)).collect();
        if ways.is_empty() {
            return;
        }
        let slot = self.answer.clone();
        std::thread::spawn(move || {
            // shortcut: the adapter API has no version list, so this asks the Zentrale's
            // action on api.php beside it; give the API its own route once a second client needs one.
            let url = format!("{}?action=admin_mod_releases", mods::server().replace("adapter.php/v1", "api.php"));
            let http = mods::agent(Duration::from_secs(15));
            let mut answer = Err(String::new());
            for auth in ways {
                answer = mods::post_json(&http, &url, Some(auth.header()), &json!({})).map(|releases| Access { auth: auth.clone(), releases });
                if answer.is_ok() {
                    break;
                }
            }
            *slot.lock().unwrap() = Some(answer);
        });
    }

    fn releases(&self) -> &Value {
        match &self.access {
            Some(Ok(access)) => &access.releases,
            _ => &Value::Null,
        }
    }

    // ------------------------------------------------------------- work

    /// Takes what the threads finished, on every page. Returns the end of an upload.
    pub fn poll(&mut self, login: Option<&str>, game_running: bool) -> Option<Result<String, String>> {
        self.checks.game_running = game_running;
        if self.asked.as_ref().is_none_or(|asked| asked.as_deref() != login) && !self.busy() {
            self.ask(login);
        }
        let answer = self.answer.lock().unwrap().take();
        if answer.is_some() {
            self.access = answer;
            self.suggest();
        }
        let delta = self.comparing.lock().unwrap().take();
        if delta.is_some() {
            (self.delta, self.since) = (delta, None);
            if std::mem::take(&mut self.queued) && self.blocked().is_none() {
                self.upload();
            }
        }
        let result = if self.busy { self.status.lock().unwrap().result.take() } else { None }?;
        self.busy = false;
        self.result = Some(result.clone());
        Some(result)
    }

    /// The page is shown again: folders and files may have changed meanwhile.
    pub fn open(&mut self, game_dir: &str) {
        if self.busy() {
            return;
        }
        self.game_dir = game_dir.to_string();
        self.folders = fs::read_dir(self.mods_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        self.folders.sort();
        self.refresh();
    }

    fn mods_dir(&self) -> PathBuf {
        Path::new(&self.game_dir).join("Mods")
    }

    /// Reads the folder's state again and starts the comparison with the base.
    fn refresh(&mut self) {
        let (mod_dir, base_dir) = (self.mods_dir().join(&self.folder), self.mods_dir().join(&self.base_folder));
        let (configs, foreign_configs) = foreign_configs(&mod_dir, host_of(&mods::server()));
        let base_ok = fs::read_dir(&base_dir).is_ok_and(|mut d| d.next().is_some());
        let game_running = self.checks.game_running;
        self.checks = Checks { game_running, configs, foreign_configs, name: mod_info_name(&mod_dir), dev_flag: dev_flag_on(&mod_dir), base_ok };
        self.suggest();
        self.delta = None;
        // Fresh slots: a run for the folder picked before writes into one nobody reads any more.
        (self.comparing, self.counting) = (Arc::default(), Arc::default());
        if self.folder == self.base_folder || !base_ok {
            self.queued = false;
            return;
        }
        let (slot, counting, version) = (self.comparing.clone(), self.counting.clone(), self.version.trim().to_string());
        std::thread::spawn(move || {
            let mut cache = HashCache::load(adapter::beside_exe("hashcache.json"));
            static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let run = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let copy = std::env::temp_dir().join(format!("AUBLst Publish {} {run}", std::process::id()));
            let result = delta(&mod_dir, &base_dir, &mut cache, &|i, n| *counting.lock().unwrap() = (i, n))
                .and_then(|mut d| ship_release(&mut d, &mod_dir, &copy, &version, &mut cache).map(|()| d))
                .map_err(|e| e.to_string());
            let _ = cache.save();
            *slot.lock().unwrap() = Some(result);
        });
    }

    /// The version published last and what changed since, None until the server sent its files.
    fn since_last(&mut self) -> Option<(String, [usize; 3])> {
        let id = self.mod_id.trim();
        let newest = published(self.releases()).into_iter().find(|p| p.mod_id == id)?;
        if self.last.as_ref().is_none_or(|(mod_id, version, _)| (mod_id, version) != (&newest.mod_id, &newest.version)) {
            let slot = Slot::default();
            (self.last, self.since) = (Some((newest.mod_id.clone(), newest.version.clone(), slot.clone())), None);
            let login = self.asked.clone().flatten();
            std::thread::spawn(move || {
                let codes: Vec<String> = read_setting(crate::REG_MOD_CODES, "").lines().map(str::to_string).filter(|c| !c.is_empty()).collect();
                let files = mods::fetch_manifest(&mods::agent(Duration::from_secs(60)), &mods::server(), &codes, &newest.mod_id, &newest.version, login.as_deref());
                if let Err(e) = &files {
                    adapter::log_error(&format!("Vergleich mit {} {}: {e}", newest.mod_id, newest.version));
                }
                *slot.lock().unwrap() = Some(files.map(|m| m.files));
            });
            return None;
        }
        let (_, version, slot) = self.last.as_ref()?;
        if self.since.is_none() {
            let files = slot.lock().unwrap();
            let (Some(Ok(old)), Some(Ok(d))) = (files.as_ref(), &self.delta) else { return None };
            self.since = Some(compare(old, &d.files));
        }
        Some((version.clone(), self.since?))
    }

    fn mod_name(&self) -> String {
        let id = self.mod_id.trim();
        self.releases()["mod_names"][id].as_str().unwrap_or(id).to_string()
    }

    /// Fills in the version until the author types one, and a channel that exists.
    fn suggest(&mut self) {
        if !self.operator() {
            return;
        }
        let id = self.mod_id.trim();
        let all = mod_versions(self.releases(), id);
        let channels = self.channels();
        if self.version == self.suggested {
            let named = self.checks.name.as_deref().and_then(name_version);
            self.suggested = suggested_version(named, &all);
            self.version = self.suggested.clone();
        }
        if !channels.iter().any(|(name, _)| *name == self.channel) {
            // A private channel when the saved one is gone, so a mix-up doesn't go out to everyone.
            self.channel = channels.iter().find(|(_, public)| !public).unwrap_or(&channels[0]).0.clone();
        }
    }

    fn public(&self) -> bool {
        self.channels().iter().any(|(name, public)| *name == self.channel && *public)
    }

    /// A mod the server doesn't know yet gets one of the usual two, private until the
    /// Zentrale opens it.
    fn channels(&self) -> Vec<(String, bool)> {
        let channels = server_channels(self.releases(), self.mod_id.trim());
        if channels.is_empty() { vec![("Stabil".into(), false), ("Testing".into(), false)] } else { channels }
    }

    fn check_list(&self) -> Vec<Check> {
        let c = &self.checks;
        let mut list = Vec::new();
        let mut check = |ok: bool, title: String, detail: String| list.push(Check { ok, title, detail });
        check(!c.game_running, if c.game_running { "Emergency 4 läuft noch, bitte schließen" } else { "Emergency 4 ist geschlossen" }.into(), String::new());
        match &c.name {
            None => check(false, format!("In {} fehlt e4mod.info oder sie lässt sich nicht lesen", self.folder), String::new()),
            Some(file) => {
                let release = release_name(file, self.version.trim());
                if release.to_lowercase().contains("wip") {
                    check(false, format!("Name im Spiel enthält noch WIP: {release}"), "Der Companion nimmt nur ein freistehendes WIP heraus, bitte e4mod.info anpassen.".into());
                } else {
                    let detail = if *file == release { String::new() } else { format!("In deinem Ordner bleibt {file}.") };
                    check(true, format!("Name im Spiel: {release}"), detail);
                }
            }
        }
        if c.configs > 0 {
            let server = mods::server();
            let host = host_of(&server);
            let foreign = c.foreign_configs.iter().map(|n| format!("4_LST/{n}")).collect::<Vec<_>>().join(", ");
            let ok = foreign.is_empty();
            check(ok, if ok { "Leitstellen-Config zeigt auf die Leitstelle".into() } else { format!("Leitstellen-Config zeigt nicht auf {host} oder {ELBSTADT_HOST}") }, foreign);
        }
        if c.dev_flag {
            check(true, "Entwickler-Schalter geht beim Hochladen aus".into(), "In deinem Ordner bleibt ORGL_DEV = true.".into());
        }
        let target = self.target.trim();
        if !mods::folder_name(target) || target.eq_ignore_ascii_case(&self.base_folder) {
            check(false, "Zielordner ist kein gültiger Ordnername oder die Basis selbst".into(), String::new());
        }
        if self.folder == self.base_folder {
            check(false, "Mod-Ordner und Basis sind derselbe Ordner".into(), String::new());
        } else if !c.base_ok {
            check(false, format!("Die Basis {} fehlt oder ist leer", self.base_folder), String::new());
        }
        if self.base_label.trim().is_empty() || self.mod_id.trim().is_empty() {
            check(false, "AUBMP-Version oder Mod-ID fehlt".into(), "Steht unter Weitere Einstellungen.".into());
        }
        list
    }

    /// The server takes a version number once per mod; only a draft may be replaced.
    fn taken(&self) -> Option<String> {
        let versions = mod_versions(self.releases(), self.mod_id.trim());
        let mut same = versions.into_iter().filter(|(v, _)| v == self.version.trim()).map(|(_, status)| status).collect::<Vec<_>>();
        same.sort_by_key(|status| status == "draft");
        same.into_iter().next()
    }

    /// Why nothing can go out right now.
    fn blocked(&self) -> Option<String> {
        if !self.operator() {
            return Some("Dafür fehlen die Betreiberrechte".into());
        }
        if let Some(check) = self.check_list().into_iter().find(|c| !c.ok) {
            return Some(check.title);
        }
        match &self.delta {
            None => return Some("Der Vergleich mit der Basis läuft noch".into()),
            Some(Err(e)) => return Some(e.clone()),
            Some(Ok(_)) => {}
        }
        if self.version.trim().is_empty() || self.channel.trim().is_empty() {
            return Some("Version oder Kanal fehlt".into());
        }
        self.taken().filter(|status| status != "draft").map(|_| format!("Version {} gibt es schon", self.version.trim()))
    }

    /// Compares once more before anything goes out: the page may have been open for hours.
    fn start(&mut self) {
        self.result = None;
        self.queued = true;
        self.refresh();
    }

    fn upload(&mut self) {
        let (Some(Ok(access)), Some(Ok(d))) = (&self.access, &self.delta) else { return };
        let release = Release {
            server: mods::server(),
            auth: access.auth.clone(),
            mod_id: self.mod_id.trim().into(),
            mod_name: self.mod_name(),
            channel: self.channel.trim().into(),
            version: self.version.trim().into(),
            notes: self.notes.trim().into(),
            manifest: manifest_json(d, self.target.trim(), &self.base_folder, self.base_label.trim()),
            mod_dir: self.mods_dir().join(&self.folder),
            sources: d.sources.clone(),
            draft: self.draft,
        };
        let files = d.uploads(self.standalone);
        for (name, value) in [
            ("PublishFolder", &self.folder),
            ("PublishTarget", &self.target),
            ("PublishBase", &self.base_folder),
            ("PublishBaseLabel", &self.base_label),
            ("PublishModId", &self.mod_id),
            ("PublishChannel", &self.channel),
        ] {
            write_setting(name, value);
        }
        write_setting("PublishStandalone", if self.standalone { "1" } else { "" });
        self.busy = true;
        self.status = Arc::default();
        let status = self.status.clone();
        std::thread::spawn(move || {
            let result = upload(&release, &files, &status);
            status.lock().unwrap().result = Some(result);
        });
    }

    fn next(&mut self) {
        self.result = None;
        self.notes.clear();
        self.draft = false;
        self.version = self.suggested.clone();
        self.asked = None;
        self.refresh();
    }

    // ------------------------------------------------------------- drawing

    pub fn show(&mut self, ui: &mut Ui, images: &mut crate::Images, area: Rect) {
        const STRIP: f32 = 68.0;
        let at = |rect: Rect| egui::UiBuilder::new().max_rect(rect);
        if !self.operator() {
            ui.scope_builder(at(area.with_max_x(area.left() + area.width().min(520.0))), |ui| crate::card(ui, "Betreiberrechte", |ui| self.no_rights(ui)));
            return;
        }
        let (left, right) = crate::columns(area.with_max_y(area.bottom() - STRIP - 14.0), 0.44);
        let idle = !self.busy();
        ui.scope_builder(at(left), |ui| {
            egui::ScrollArea::vertical().id_salt("publish_left").show(ui, |ui| {
                crate::card(ui, "Mod", |ui| _ = ui.add_enabled_ui(idle, |ui| self.what(ui)));
                crate::panel(ui, |ui| _ = ui.add_enabled_ui(idle, |ui| self.check_card(ui)));
            });
        });
        ui.scope_builder(at(right), |ui| {
            egui::ScrollArea::vertical().id_salt("publish_right").show(ui, |ui| {
                crate::card(ui, "Version", |ui| _ = ui.add_enabled_ui(idle, |ui| self.version_card(ui)));
                // The notes take what is left of the window, but never less than a few lines.
                crate::panel(ui, |ui| _ = ui.add_enabled_ui(idle, |ui| self.notes_card(ui, images, right.bottom())));
            });
        });
        ui.scope_builder(at(area.with_min_y(area.bottom() - STRIP)), |ui| self.strip(ui));
        self.confirm_dialog(ui.ctx());
    }

    fn no_rights(&mut self, ui: &mut Ui) {
        let waiting = self.access.is_none() && matches!(self.asked, Some(Some(_))) || self.access.is_none() && self.key.is_some();
        let text = match &self.access {
            _ if waiting => "Frage den Server nach deinen Rechten.".to_string(),
            Some(Err(e)) => e.clone(),
            _ => "Veröffentlichen darf, wer mit einem Betreiberkonto bei Discord angemeldet ist. Anmelden geht auf der Seite Zugänge.".into(),
        };
        ui.add(egui::Label::new(RichText::new(text).color(if matches!(self.access, Some(Err(_))) { theme::BAD_TEXT } else { theme::TEXT })).wrap());
        if waiting {
            return;
        }
        small(ui, "Ist Discord nicht erreichbar, geht es auch mit dem Betreiberschlüssel.");
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.key_input).password(true).hint_text("Betreiberschlüssel").margin(Margin::symmetric(10, 8));
            ui.add(field.desired_width((ui.available_width() - 120.0).max(100.0)));
            if ui.add_enabled(!self.key_input.trim().is_empty(), egui::Button::new("Speichern").min_size(vec2(100.0, 34.0))).clicked() {
                let key = std::mem::take(&mut self.key_input).trim().to_string();
                match cred::store(CRED_TARGET, &key) {
                    Ok(()) => {
                        self.key = Some(key);
                        self.asked = None;
                    }
                    Err(e) => self.access = Some(Err(e)),
                }
            }
        });
        if self.key.is_some() && ui.button("Gespeicherten Schlüssel vergessen").clicked() {
            cred::forget(CRED_TARGET);
            self.key = None;
            self.asked = None;
        }
    }

    fn what(&mut self, ui: &mut Ui) {
        let before = (self.folder.clone(), self.base_folder.clone());
        let mod_id = self.mod_id.clone();
        let folders = |ui: &mut Ui, id: &str, width: f32, value: &mut String, all: &[String]| {
            egui::ComboBox::from_id_salt(id).width(width).selected_text(value.as_str()).show_ui(ui, |ui| {
                for f in all {
                    ui.selectable_value(value, f.clone(), f);
                }
            }).response.on_hover_cursor(egui::CursorIcon::PointingHand);
        };
        folders(ui, "folder", ui.available_width(), &mut self.folder, &self.folders);
        small(ui, &format!("Bei Spielern Mods\\{}, braucht {} {}", self.target.trim(), self.base_folder, self.base_label.trim()));
        egui::CollapsingHeader::new(RichText::new("Weitere Einstellungen").size(12.5).color(theme::dim())).show(ui, |ui| {
            egui::Grid::new("more").num_columns(2).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
                let width = (ui.available_width() - 110.0).max(80.0);
                let mut field = |label: &str, value: &mut String, hint: &str| {
                    ui.label(RichText::new(label).size(12.5));
                    ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(width));
                    ui.end_row();
                };
                field("Zielordner", &mut self.target, "Ordner unter Mods");
                field("AUBMP-Version", &mut self.base_label, "z. B. 1.1");
                field("Mod-ID", &mut self.mod_id, "wie in der Config");
                ui.label(RichText::new("Basis").size(12.5));
                folders(ui, "base", width, &mut self.base_folder, &self.folders);
                ui.end_row();
            });
            ui.checkbox(&mut self.standalone, format!("Dateien aus {} mit hochladen", self.base_folder)).on_hover_cursor(egui::CursorIcon::PointingHand);
            small(ui, &format!("Damit geht die Mod auch ohne {}, sobald du es in der Verwaltung erlaubst. Der Server behält die Dateien, nur beim ersten Mal dauert es lange.", self.base_folder));
        }).header_response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if self.mod_id != mod_id {
            self.suggest();
        }
        if self.folder != before.0 {
            self.target = default_target(&self.folder);
        }
        if (&self.folder, &self.base_folder) != (&before.0, &before.1) {
            self.refresh();
        }
    }

    fn check_card(&mut self, ui: &mut Ui) {
        let list = self.check_list();
        let open = list.iter().filter(|c| !c.ok).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Prüfung").size(14.5).family(theme::semibold()).color(theme::STRONG));
            ui.add_space(4.0);
            let (text, color) = if open == 0 { ("Alles in Ordnung".into(), theme::GOOD_TEXT) } else { (format!("{open} offen"), theme::BAD_TEXT) };
            let at = ui.cursor().left_center();
            let mark = crate::pill(ui.painter(), at, egui::Align2::LEFT_CENTER, &text, color);
            ui.advance_cursor_after_rect(mark);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if crate::window::button(ui, icon::REFRESH, "Erneut prüfen").clicked() {
                    self.refresh();
                }
            });
        });
        ui.spacing_mut().interact_size.y = 18.0;
        for check in &list {
            ui.horizontal_top(|ui| {
                let (glyph, color) = if check.ok { (icon::GOOD, theme::GOOD_TEXT) } else { (icon::WARN, theme::BAD_TEXT) };
                ui.label(RichText::new(glyph).size(15.0).color(color));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(egui::Label::new(RichText::new(&check.title).size(13.0).color(if check.ok { theme::TEXT } else { theme::BAD_TEXT })).wrap());
                    if !check.detail.is_empty() {
                        small(ui, &check.detail);
                    }
                });
            });
        }
        ui.separator();
        let since = self.since_last();
        match &self.delta {
            Some(Ok(d)) => {
                let numbers = [(d.changed, "geändert"), (d.added, "neu"), (d.removed, "entfallen")];
                ui.columns(3, |cols| {
                    for (i, (ui, (count, label))) in cols.iter_mut().zip(numbers).enumerate() {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(count.to_string()).size(18.0).family(theme::semibold()).color(theme::STRONG));
                            if let Some((_, counts)) = &since {
                                small(ui, &format!("({})", counts[i]));
                            }
                        });
                        small(ui, label);
                    }
                });
                let last = since.map(|(version, _)| format!(", in Klammern gegenüber {version}")).unwrap_or_default();
                small(ui, &format!("Dateien gegenüber {}{last}", self.base_folder));
            }
            Some(Err(e)) => {
                ui.add(egui::Label::new(RichText::new(e).color(theme::BAD_TEXT)).wrap());
            }
            None if Arc::strong_count(&self.comparing) > 1 => {
                let (i, n) = *self.counting.lock().unwrap();
                let numbers = if n > 0 { format!("{i} von {n}") } else { String::new() };
                theme::progress(ui, ui.available_width(), (n > 0).then(|| i as f32 / n as f32), &format!("Vergleiche mit {}", self.base_folder), &numbers);
            }
            None => small(ui, "Kein Vergleich möglich."),
        }
    }

    fn version_card(&mut self, ui: &mut Ui) {
        let id = self.mod_id.trim().to_string();
        let options: Vec<(String, String)> = self.channels().into_iter().map(|(name, public)| {
            let label = mods::channel_label(&name);
            let label = if public { label.to_string() } else { with_icon(icon::LOCK, label) };
            (name, label)
        }).collect();
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.version).hint_text("0.4.2").font(egui::FontId::proportional(18.0)).margin(Margin::symmetric(10, 6));
            ui.add(field.desired_width(86.0)).on_hover_text("Versionsnummer");
            segments(ui, &mut self.channel, &options);
        });
        let who = if self.public() { "Öffentlich, jeder Companion bietet die Version an." } else { "Privat, nur für Tester mit Code oder Rolle." };
        small(ui, who);
        let date = |at: &str| at.get(..10).map(|d| format!("{}.{}.", &d[8..10], &d[5..7])).unwrap_or_default();
        let last: Vec<String> =
            published(self.releases()).iter().filter(|p| p.mod_id == id).take(3).map(|p| format!("{} {} ({})", p.version, mods::channel_label(&p.channel), date(&p.at))).collect();
        small(ui, &if last.is_empty() { "Noch keine Version veröffentlicht.".to_string() } else { format!("Zuletzt: {}", last.join(", ")) });
        let version = self.version.trim();
        let note = |ui: &mut Ui, text: String, color| ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
        match self.taken().as_deref() {
            Some("draft") => {
                note(ui, format!("Ein Entwurf {version} liegt schon auf dem Server. Hochladen ersetzt ihn."), theme::WARN_TEXT);
            }
            Some(_) => {
                note(ui, format!("Version {version} gibt es schon."), theme::BAD_TEXT);
            }
            None => {}
        }
    }

    fn notes_card(&mut self, ui: &mut Ui, images: &mut crate::Images, bottom: f32) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Änderungen").size(14.5).family(theme::semibold()).color(theme::STRONG));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                segments(ui, &mut self.preview, &[(true, "Vorschau".to_string()), (false, "Schreiben".to_string())]);
            });
        });
        let hint = "# Abschnitt, - Punkt, **fett**, ![Text](https://Bildadresse)";
        let height = (bottom - ui.cursor().top() - 44.0).max(150.0);
        egui::Frame::new().fill(theme::field()).stroke(Stroke::new(1.0, theme::border())).corner_radius(6).inner_margin(10).show(ui, |ui| {
            let height = height - 22.0;
            egui::ScrollArea::vertical().id_salt(("notes", self.preview)).max_height(height).auto_shrink(false).show(ui, |ui| {
                if self.preview {
                    crate::notes_view(ui, images, &self.notes);
                } else {
                    let field = egui::TextEdit::multiline(&mut self.notes).hint_text("Was ist neu? Spieler lesen das im Companion und auf Discord.");
                    ui.add(field.frame(egui::Frame::NONE).desired_width(f32::INFINITY).min_size(vec2(0.0, height)));
                }
            });
        });
        small(ui, hint);
    }

    /// What happens next, always in the same place: the button, its progress, its result.
    fn strip(&mut self, ui: &mut Ui) {
        egui::Frame::new().fill(theme::card()).stroke(Stroke::new(1.0, theme::border())).corner_radius(8).inner_margin(Margin::symmetric(16, 0)).show(ui, |ui| {
            ui.set_height(66.0);
            if self.busy() {
                let s = self.status.lock().unwrap();
                let (text, done, total, numbers) = if self.busy {
                    (s.text.clone(), s.done, s.total, mods::size_progress(s.done, s.total))
                } else {
                    let (i, n) = *self.counting.lock().unwrap();
                    ("Prüfe den Ordner noch einmal".to_string(), i as u64, n as u64, format!("{i} von {n}"))
                };
                ui.add_space(17.0);
                let numbers = if total > 0 { numbers } else { String::new() };
                theme::progress(ui, ui.available_width(), (total > 0).then(|| done as f32 / total as f32), &text, &numbers);
                return;
            }
            let done = matches!(self.result, Some(Ok(_)));
            let blocked = self.blocked();
            let (glyph, color, title, detail) = match (&self.result, &blocked) {
                (Some(Ok(text)), _) => (icon::GOOD, theme::GOOD_TEXT, text.clone(), String::new()),
                (Some(Err(e)), _) => (icon::BAD, theme::BAD_TEXT, e.clone(), "Ein neuer Versuch macht dort weiter, wo es aufgehört hat.".into()),
                (None, Some(why)) => (icon::WARN, theme::WARN_TEXT, why.clone(), String::new()),
                (None, None) => (icon::PACKAGE, theme::bright(), format!("{} {} in {}", self.mod_name(), self.version.trim(), mods::channel_label(&self.channel)), self.size()),
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if done {
                    if ui.add(egui::Button::new("Nächste Version").min_size(vec2(0.0, 36.0))).clicked() {
                        self.next();
                    }
                    if ui.add(egui::Button::new(with_icon(icon::OPEN, "Zentrale")).min_size(vec2(0.0, 36.0))).clicked() {
                        crate::shell_open(&zentrale_url(&mods::server()));
                    }
                } else {
                    let label = if self.draft { "Entwurf hochladen" } else { "Veröffentlichen" };
                    let go = egui::Button::new(RichText::new(with_icon(icon::UPLOAD, label)).size(14.5).color(theme::ON_PRIMARY)).fill(theme::PRIMARY);
                    if ui.add_enabled(blocked.is_none(), go.corner_radius(6).min_size(vec2(180.0, 40.0))).on_disabled_hover_text(blocked.unwrap_or_default()).clicked() {
                        if self.draft {
                            self.start();
                        } else {
                            self.confirm = true;
                        }
                    }
                    ui.checkbox(&mut self.draft, "Nur als Entwurf").on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Niemand sieht ihn. Freigeben, ändern oder löschen geht in der Zentrale.");
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new(glyph).size(20.0).color(color));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.spacing_mut().interact_size.y = 16.0;
                        ui.add_space(if detail.is_empty() { 23.0 } else { 14.0 });
                        let strong = self.result.is_none() && color == theme::bright();
                        let title_text = RichText::new(&title).size(13.5).family(theme::semibold()).color(if strong { theme::STRONG } else { color });
                        ui.add(egui::Label::new(title_text).truncate()).on_hover_text(&title);
                        if !detail.is_empty() {
                            ui.add(egui::Label::new(RichText::new(&detail).size(11.5).color(theme::dim())).truncate());
                        }
                    });
                });
            });
        });
    }

    fn size(&self) -> String {
        match &self.delta {
            Some(Ok(d)) => {
                let files = d.uploads(self.standalone);
                format!("{} {}Dateien, höchstens {}", files.len(), if self.standalone { "" } else { "eigene " }, mods::size_text(files.iter().map(|f| f.1).sum()))
            }
            _ => String::new(),
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm {
            return;
        }
        let (mut yes, mut no) = (false, false);
        let frame = egui::Frame::new().fill(theme::card()).stroke(Stroke::new(1.0, theme::border())).corner_radius(8).inner_margin(20);
        let modal = egui::Modal::new(egui::Id::unique("publish_ask")).frame(frame).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            let title = format!("{} {} veröffentlichen?", self.mod_name(), self.version.trim());
            ui.label(RichText::new(title).size(17.0).family(theme::semibold()).color(theme::STRONG));
            let who = if self.public() { "ist öffentlich, jeder Companion bietet die Version sofort an" } else { "ist privat, Tester mit Code oder Rolle bekommen sie sofort" };
            ui.add(egui::Label::new(RichText::new(format!("Der Kanal {} {who}.", mods::channel_label(&self.channel))).size(13.5)).wrap());
            small(ui, &self.size());
            if self.notes.trim().is_empty() {
                ui.label(RichText::new("Die Änderungen sind noch leer.").size(13.0).color(theme::WARN_TEXT));
            }
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = RichText::new("Veröffentlichen").size(14.0).color(theme::ON_PRIMARY);
                yes = ui.add(egui::Button::new(label).fill(theme::PRIMARY).min_size(vec2(170.0, 34.0))).clicked();
                no = ui.add(egui::Button::new("Abbrechen").min_size(vec2(100.0, 34.0))).clicked();
            });
        });
        if yes || no || modal.should_close() {
            self.confirm = false;
        }
        if yes {
            self.start();
        }
    }
}

fn small(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(11.5).color(theme::dim())).wrap());
}

/// Choices side by side, one of them on.
fn segments<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, options: &[(T, String)]) {
    egui::Frame::new().fill(theme::field()).stroke(Stroke::new(1.0, theme::border())).corner_radius(7).inner_margin(3).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (option, label) in options {
            let on = value == option;
            let text = RichText::new(label).size(12.5).color(if on { theme::STRONG } else { theme::dim() });
            let button = egui::Button::new(text).fill(if on { theme::button() } else { egui::Color32::TRANSPARENT }).stroke(Stroke::NONE).corner_radius(5);
            let button = ui.add(button);
            button.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, label));
            if button.clicked() {
                *value = option.clone();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_version_follows_the_highest_published_one() {
        let releases = json!({ "channels": [
            { "mod_id": "Sub", "name": "Test", "versions": [
                { "version": "0.1.10", "status": "published", "published_at": "2026-11-28 20:00:00" },
                { "version": "0.2.0", "status": "draft", "published_at": null },
            ]},
            { "mod_id": "Sub", "name": "Stabil", "versions": [
                { "version": "0.1.9", "status": "published", "published_at": "2026-11-29 01:00:00" },
            ]},
            { "mod_id": "Other", "name": "Test", "versions": [
                { "version": "3.0", "status": "published", "published_at": "2026-11-27 00:00:00" },
            ]},
        ]});
        let list = published(&releases);
        let sub: Vec<&str> = list.iter().filter(|p| p.mod_id == "Sub").map(|p| p.version.as_str()).collect();
        assert_eq!(sub, ["0.1.9", "0.1.10"], "newest first, drafts left out");
        assert_eq!(list[0].channel, "Stabil");
        assert_eq!(next_version(sub.into_iter()).as_deref(), Some("0.1.11"), "by number, not by date or text");
        assert_eq!(next_version(["1.0-beta", "0.4"].into_iter()).as_deref(), Some("0.5"));
        assert_eq!(next_version(std::iter::empty()), None);
    }

    #[test]
    fn the_suggestion_follows_the_name_until_that_version_is_out() {
        let all: Vec<(String, String)> = [("0.5.7", "published"), ("0.5.8", "draft")].map(|(v, s)| (v.into(), s.into())).into();
        assert_eq!(suggested_version(Some("0.5.8"), &all), "0.5.8", "a draft can be replaced");
        assert_eq!(suggested_version(Some("0.6"), &all), "0.6");
        assert_eq!(suggested_version(Some("0.5.7"), &all), "0.5.9", "the working copy still carries the last release");
        assert_eq!(suggested_version(None, &[]), "");
    }

    #[test]
    fn a_new_mod_gets_the_usual_channels_and_starts_private() {
        let mut page = Page::new(false);
        page.access = Some(Ok(Access { auth: Auth::Login("x".into()), releases: json!({ "channels": [
            { "mod_id": "Sub", "name": "Stabil", "public": true, "versions": [] },
        ]}) }));
        (page.mod_id, page.channel) = ("Neu".into(), "Weg".into());
        page.suggest();
        assert!(!page.public());
        let labels: Vec<_> = page.channels().iter().map(|(name, _)| mods::channel_label(name).to_string()).collect();
        assert_eq!(labels, ["Stable", "Beta"]);
        page.mod_id = "Sub".into();
        page.channel = "Testing".into();
        page.suggest();
        assert_eq!(page.channel, "Stabil", "the only channel the mod has");
        assert!(page.public());
    }

    #[test]
    fn nothing_goes_out_before_every_check_is_fine() {
        let releases = json!({ "channels": [{ "mod_id": "Sub", "name": "Stabil", "public": true, "versions": [
            { "version": "1.0", "status": "published" }, { "version": "1.1", "status": "draft" },
        ]}]});
        let mut page = Page::new(false);
        page.checks = Checks { name: Some("Sub V1.1 WIP".into()), base_ok: true, ..Default::default() };
        (page.folder, page.target, page.base_folder, page.base_label) = ("Sub WIP".into(), "Sub".into(), "AUBMP".into(), "1.1".into());
        (page.mod_id, page.channel, page.version, page.delta) = ("Sub".into(), "Stabil".into(), "1.1".into(), Some(Ok(Delta::default())));
        assert!(page.blocked().is_some(), "no rights");
        page.access = Some(Ok(Access { auth: Auth::Login("x".into()), releases }));
        assert_eq!(page.blocked(), None);
        assert!(page.public());

        page.version = "1.0".into();
        assert_eq!(page.blocked().as_deref(), Some("Version 1.0 gibt es schon"));
        page.version = "1.1".into();
        page.checks.game_running = true;
        assert!(page.blocked().is_some_and(|w| w.contains("Emergency 4")));
        page.checks.game_running = false;
        page.checks.dev_flag = true;
        assert_eq!(page.blocked(), None, "the hub turns it off");
        page.target = "AUBMP".into();
        assert!(page.blocked().is_some(), "would overwrite the base");
        page.target = "Sub".into();
        page.delta = None;
        assert!(page.blocked().is_some(), "still comparing");
    }

    #[test]
    fn the_working_copy_ships_under_its_release_folder() {
        assert_eq!(default_target("AUBMP Hypax Submod WIP"), "AUBMP Hypax Submod");
        assert_eq!(default_target("AUBMP Hypax Submod"), "AUBMP Hypax Submod");
        assert_eq!(default_target("WIP Tools"), "WIP Tools", "only the suffix");

        let root = std::env::temp_dir().join(format!("aublst-wip-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let info = |name: &str| {
            let text = format!("<e4mod>\n    <mod name=\"{name}\" author=\"hypax\" major=\"1\"/>\n</e4mod>");
            let bytes: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
            fs::write(root.join("e4mod.info"), bytes).unwrap();
        };
        info("Elbstadt V0.4.1 WIP");
        assert_eq!(mod_info_name(&root).as_deref(), Some("Elbstadt V0.4.1 WIP"));
        assert_eq!(release_name("Elbstadt V0.4.1 WIP", "0.5.0"), "Elbstadt V0.5.0");
        assert_eq!(release_name("Elbstadt V0.4.1 WIP", ""), "Elbstadt V0.4.1", "no number typed yet");
        assert_eq!(release_name("Wache Vier wip", "0.5.0"), "Wache Vier", "no number in the name, none put in");
        assert_eq!(name_version("Elbstadt V0.4.1"), Some("0.4.1"));
        assert_eq!(name_version("Wache Vier"), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn players_get_e4mod_info_without_wip_and_the_folder_stays() {
        let root = std::env::temp_dir().join(format!("aublst-strip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for dir in ["Base", "Sub"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let utf16 = |text: &str| -> Vec<u8> { [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect() };
        let original = utf16("<e4mod>\n    <mod name=\"Elbstadt V0.4.1 WIP\" author=\"hypax\"/>\n</e4mod>");
        fs::write(root.join("Sub/e4mod.info"), &original).unwrap();
        fs::write(root.join("Sub/a.txt"), "a").unwrap();
        fs::write(root.join("Base/b.txt"), "aus der Basis").unwrap();
        for copy in ["Sub/b.txt", "Sub/c.txt"] {
            fs::write(root.join(copy), "aus der Basis").unwrap();
        }
        let script = b"// ORGL_DEV = true\r\nconst bool ORGL_DEV = true; // \xfc\r\nif (ORGL_DEV)\r\n";
        fs::create_dir_all(root.join("Sub/Scripts/Game/Command")).unwrap();
        fs::write(root.join("Sub").join(DEV_FLAG_FILE), script).unwrap();
        fs::create_dir_all(root.join("Sub/old")).unwrap();
        fs::write(root.join("Sub/old/e4mod.info"), &original).unwrap();

        let mut cache = HashCache::load(root.join("cache.json"));
        let mut d = delta(&root.join("Sub"), &root.join("Base"), &mut cache, &|_, _| {}).unwrap();
        let before = d.upload.iter().find(|u| u.0 == "e4mod.info").unwrap().2.clone();
        let copy = root.join("release.info");
        ship_release(&mut d, &root.join("Sub"), &copy, "0.5.0", &mut cache).unwrap();
        let copy = root.join("release.info 0");

        assert_eq!(fs::read(root.join("Sub/e4mod.info")).unwrap(), original, "the author's file is untouched");
        let shipped = fs::read(&copy).unwrap();
        assert_eq!(shipped, utf16("<e4mod>\n    <mod name=\"Elbstadt V0.5.0\" author=\"hypax\"/>\n</e4mod>"));
        let up: Vec<_> = d.upload.iter().filter(|u| u.0 == "e4mod.info").collect();
        assert_eq!(up.len(), 1);
        assert_ne!(up[0].2, before);
        assert_eq!(up[0].1, shipped.len() as u64);
        assert_eq!(d.sources.get("e4mod.info"), Some(&copy));
        assert!(d.upload.contains(&("old/e4mod.info".to_string(), original.len() as u64, before.clone())), "a file with the old bytes still goes up");
        let entry = d.files.iter().find(|f| f.path == "e4mod.info").unwrap();
        assert_eq!((entry.sha256.as_str(), entry.size), (up[0].2.as_str(), up[0].1), "the manifest names the shipped bytes");

        assert_eq!(fs::read(root.join("Sub").join(DEV_FLAG_FILE)).unwrap(), script, "the switch stays on for the author");
        let shipped = fs::read(&d.sources[DEV_FLAG_FILE]).unwrap();
        assert_eq!(shipped, b"// ORGL_DEV = true\r\nconst bool ORGL_DEV = false; // \xfc\r\nif (ORGL_DEV)\r\n");
        assert_eq!(d.files.iter().find(|f| f.path == DEV_FLAG_FILE).unwrap().size, shipped.len() as u64);
        assert!(d.upload.iter().any(|u| u.1 == script.len() as u64 + 1), "the changed script goes up");
        assert!(!d.upload.iter().any(|u| u.1 == script.len() as u64), "the one with the switch on doesn't");

        let paths = |standalone| d.uploads(standalone).into_iter().map(|u| u.0).collect::<Vec<_>>();
        assert!(!paths(false).contains(&"b.txt".to_string()));
        assert_eq!(paths(true).len(), paths(false).len() + 1, "one path per hash, also for the base");

        assert_eq!(release_info(b"<mod name=\"wip Test\"/>", "1.0").as_deref(), Some(&b"<mod name=\"Test\"/>"[..]));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_checks_find_the_dev_switch_and_foreign_servers() {
        let root = std::env::temp_dir().join(format!("aublst-checks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let put = |rel: &str, text: &str| {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        assert!(!dev_flag_on(&root), "no file, no switch");
        put(DEV_FLAG_FILE, "// const bool ORGL_DEV = true;\nconst bool ORGL_DEV = false;\n");
        assert!(!dev_flag_on(&root), "a comment doesn't count");
        put(DEV_FLAG_FILE, "const bool  ORGL_DEV =true; // dev\n");
        assert!(dev_flag_on(&root));

        assert_eq!(foreign_configs(&root, "game.aublst.de"), (0, vec![]));
        put("4_LST/AUBMP.cfg", "\u{feff}{\"server_path\":\"https://game.aublst.de/backend/api.php\"}");
        put("4_LST/notes.txt", "x");
        assert_eq!(foreign_configs(&root, "game.aublst.de"), (1, vec![]));
        put("4_LST/AUBMP.cfg", "{\"server_path\":\"https://lst.elbmp.de/backend/api.php\"}");
        assert_eq!(foreign_configs(&root, "localhost"), (1, vec!["AUBMP.cfg".to_string()]));
        assert_eq!(foreign_configs(&root, "game.aublst.de"), (1, vec![]));
        put("4_LST/Lokal.cfg", "{\"server_path\":\"http://localhost:8080/backend/api.php\"}");
        assert_eq!(foreign_configs(&root, "game.aublst.de"), (2, vec!["Lokal.cfg".to_string()]));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn channels_and_links_come_from_the_server() {
        let releases = json!({ "channels": [
            { "mod_id": "AUBPlus", "name": "Testing", "public": false },
            { "mod_id": "AUBPlus", "name": "Stabil", "public": true },
            { "mod_id": "Other", "name": "Alpha", "public": true },
        ]});
        assert_eq!(server_channels(&releases, "AUBPlus"), [("Stabil".to_string(), true), ("Testing".to_string(), false)]);
        assert!(server_channels(&Value::Null, "AUBPlus").is_empty());
        let releases = json!({ "channels": [
            { "mod_id": "AUBPlus", "versions": [{ "version": "0.4.1", "status": "published" }, { "version": "0.4.3", "status": "withdrawn" }] },
            { "mod_id": "AUBPlus", "versions": [{ "version": "0.4.4", "status": "draft" }] },
            { "mod_id": "Other", "versions": [{ "version": "9.0", "status": "published" }] },
        ]});
        let all = mod_versions(&releases, "AUBPlus");
        assert_eq!(all.len(), 3);
        assert_eq!(next_version(all.iter().map(|(v, _)| v.as_str())).as_deref(), Some("0.4.5"), "a draft or withdrawn number is taken too");
        assert_eq!(zentrale_url("https://game.aublst.de/backend/adapter.php/v1"), "https://game.aublst.de/admin/#downloads");
        assert_eq!(zentrale_url("http://localhost:8080/x/v1"), "http://localhost:8080/admin/#downloads");
        assert_eq!(host_of("http://localhost:8080/backend"), "localhost");
        assert_eq!(Auth::Login("t".into()).header(), ("X-Hub-Login", "t"));
        assert_eq!(Auth::Key("k".into()).header(), ("X-Operator-Key", "k"));
    }

    #[test]
    fn compares_with_the_version_before() {
        let files = |list: &[(&str, &str)]| list.iter().map(|(p, s)| Entry { path: (*p).into(), size: 1, sha256: (*s).into(), origin: Origin::Mod, url: None }).collect::<Vec<_>>();
        let old = files(&[("Units/rtw.e4p", "1"), ("Maps/a.e4m", "2"), ("weg.txt", "3")]);
        let new = files(&[("units/RTW.e4p", "1"), ("Maps/a.e4m", "9"), ("neu.txt", "4"), ("neu2.txt", "4")]);
        assert_eq!(compare(&old, &new), [1, 2, 1], "Windows paths ignore case");
    }

    #[test]
    fn delta_uploads_only_what_aubmp_lacks() {
        let root = std::env::temp_dir().join(format!("aublst-publish-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let put = |rel: &str, text: &str| {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        put("AUBMP/Maps/karte.e4m", "karte");
        put("AUBMP/Units/rtw.e4p", "rtw");
        put("AUBMP/Units/alt.txt", "alt");
        put("Sub/Maps/karte.e4m", "karte");
        put("Sub/Units/rtw.e4p", "rtw neu");
        put("Sub/Units/kopie.e4p", "rtw");
        put("Sub/Units/neu.txt", "neu");
        put("Sub/Units/neu2.txt", "neu");
        put("Sub/.git/HEAD", "ref");
        put("Sub/LST.sync", "läuft");
        put("AUBMP/e4mod.key", "key");
        put("Sub/e4mod.key", "key");
        put("Sub/Models/RTW/Texture Studio Sicherung/Aufbau 1796.png", "alt");
        put("Sub/Models/Misc/streuer.bak", "alt");
        put("Sub/Scripts/__pycache__/build.cpython-312.pyc", "pyc");
        put("Sub/Textures/_gradient - Kopie.tga", "licht");
        put("Sub/Scripts/logo.png", "logo");
        put("Sub/Models/RTW/Entwürfe/.hubdontupload", "");
        put("Sub/Models/RTW/Entwürfe/alt/skin.png", "entwurf");
        put("Sub/.hubdontupload", "");

        let mut cache = HashCache::load(root.join("cache.json"));
        let d = delta(&root.join("Sub"), &root.join("AUBMP"), &mut cache, &|_, _| {}).unwrap();
        assert_eq!((d.same, d.changed, d.added, d.removed), (2, 1, 4, 1));
        assert_eq!(d.files.len(), 7, "no .git, no LST.sync, no tool leftovers, no marked folder, but the Kopie a prototype uses");
        let mut uploads: Vec<&str> = d.upload.iter().map(|u| u.0.as_str()).collect();
        uploads.sort();
        assert_eq!(
            uploads,
            ["Textures/_gradient - Kopie.tga", "Units/neu.txt", "Units/rtw.e4p", "e4mod.key"],
            "moved AUBMP files and duplicates go up once or not at all, e4mod files always"
        );

        let m = mods::parse_manifest(&{
            let mut v = manifest_json(&d, "Sub Release", "AUBMP", "2.1");
            // The server adds the links before a hub sees the manifest.
            for f in v["files"].as_array_mut().unwrap() {
                if f["origin"] == "mod" {
                    f["url"] = json!("https://dl.example/x");
                }
            }
            v
        })
        .unwrap();
        assert_eq!(m.files.iter().filter(|f| f.origin == Origin::Base).count(), 2);
        assert_eq!(m.folder, "Sub Release", "players install where the manifest says, not where it was built");
        assert_eq!(m.keep, KEEP);
        fs::remove_dir_all(&root).unwrap();
    }
}
