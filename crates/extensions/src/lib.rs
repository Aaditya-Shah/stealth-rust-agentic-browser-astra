//! aster-extensions: installs and manages Chrome extensions (unpacked folders and .crx files)
//! and tells the app which folder to hand to the web engine.
//! PUBLIC API CONTRACT — the app crate codes against these signatures. You may add items,
//! but do not rename/remove anything listed here or change these signatures.
//!
//! On-disk layout (all under `data_dir/extensions/`):
//! - `extensions.json`   – config, change generation and per-extension state
//! - `store/<id>/`       – unpacked extension files (the source of truth)
//! - `active/<id>/`      – exactly the enabled extensions, for the engine (rebuilt by `active_dir`)
//! - `active-state.json` – which revision of each extension `active/` holds
//! - `tmp/`              – staging area for installs (wiped on open)

mod compat;
mod crx;
mod id;
mod manifest;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Compatibility {
    /// "full" | "partial" | "unsupported"
    pub level: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub manifest_version: u32,
    pub permissions: Vec<String>,
    /// data: URL of the best icon, if any
    pub icon: Option<String>,
    pub compatibility: Compatibility,
    /// "unpacked" | "crx" | "webstore"
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ExtensionConfig {
    /// Master switch.
    pub enabled: bool,
    /// Folders scanned at startup for unpacked extensions the user dropped in by hand.
    pub watch_dirs: Vec<String>,
    pub allow_webstore_install: bool,
}
impl Default for ExtensionConfig {
    fn default() -> Self { ExtensionConfig { enabled: true, watch_dirs: vec![], allow_webstore_install: true } }
}

/// Whether the platform's web engine can run Chrome extensions at all, with a short note
/// for the UI. WebView2 (Windows) can; WebKitGTK (Linux) cannot.
pub fn engine_supports_chrome_extensions() -> (bool, &'static str) {
    if cfg!(windows) {
        (
            true,
            "Chrome extensions run in Microsoft Edge WebView2. Content scripts, background workers, \
             storage, messaging and declarativeNetRequest work; toolbar popups, context menus and \
             some browser APIs are not available. Changes apply after a restart.",
        )
    } else {
        (
            false,
            "This platform's web engine (WebKitGTK) cannot run Chrome extensions. You can still \
             install and manage them here; they run when Aster is used on Windows.",
        )
    }
}

/// Chrome extension id (32 chars a..p) for a DER-encoded public key, as Chrome computes it.
pub fn extension_id_from_public_key(der: &[u8]) -> String {
    id::id_from_bytes(der)
}

/// True if `s` is a well-formed Chrome extension id.
pub fn is_valid_extension_id(s: &str) -> bool {
    id::is_valid_id(s)
}

// ----------------------------------------------------------------------------------------------
// Persistent state

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    id: String,
    enabled: bool,
    /// "unpacked" | "crx" | "webstore"
    source: String,
    /// Unix seconds.
    installed_at: u64,
    /// Original folder for unpacked installs.
    source_path: Option<String>,
    /// Generation at which these files were written (used to refresh active/ copies).
    revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct StateFile {
    config: ExtensionConfig,
    /// Bumped on every change that affects what the engine loads.
    generation: u64,
    extensions: Vec<Record>,
    /// Ids from watch folders the user removed; not auto-installed again.
    dismissed: Vec<String>,
}

pub struct ExtensionManager {
    root: PathBuf,
    config: ExtensionConfig,
    records: Vec<Record>,
    generation: u64,
    loaded_generation: u64,
    dismissed: Vec<String>,
}

static STAGE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// Removes a file, symlink or directory tree at `p` (never follows symlinks).
fn remove_any(p: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(p),
        Ok(_) => std::fs::remove_file(p).or_else(|e| {
            // Windows directory symlinks/junctions must be removed with remove_dir.
            std::fs::remove_dir(p).map_err(|_| e)
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Recursively copies `src` into `dst` (created). Skips symlinks and, at the top level, the
/// names Chrome refuses in unpacked extensions. Fails when the total exceeds `max_total`.
fn copy_tree(src: &Path, dst: &Path, max_total: u64) -> Result<(), String> {
    fn walk(src: &Path, dst: &Path, top: bool, total: &mut u64, max: u64) -> Result<(), String> {
        std::fs::create_dir_all(dst).map_err(|e| format!("cannot create {}: {e}", dst.display()))?;
        let rd = std::fs::read_dir(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?;
        for entry in rd {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            if top && crx::is_skipped_top_level(&name.to_string_lossy()) {
                continue;
            }
            let ft = entry.file_type().map_err(|e| e.to_string())?;
            let from = entry.path();
            let to = dst.join(&name);
            if ft.is_symlink() {
                continue;
            } else if ft.is_dir() {
                walk(&from, &to, false, total, max)?;
            } else if ft.is_file() {
                *total += entry.metadata().map(|m| m.len()).unwrap_or(0);
                if *total > max {
                    return Err(format!("extension is larger than the {} MB limit", max / (1024 * 1024)));
                }
                std::fs::copy(&from, &to).map_err(|e| format!("cannot copy {}: {e}", from.display()))?;
            }
        }
        Ok(())
    }
    let mut total = 0;
    walk(src, dst, true, &mut total, max_total)
}

impl ExtensionManager {
    /// `data_dir` is the profile folder; the manager keeps its files under data_dir/extensions.
    pub fn open(data_dir: &Path) -> Self {
        let root_rel = data_dir.join("extensions");
        let root = std::path::absolute(&root_rel).unwrap_or(root_rel);
        let _ = std::fs::create_dir_all(root.join("store"));
        // Leftovers of interrupted installs.
        let _ = std::fs::remove_dir_all(root.join("tmp"));

        let state: StateFile = std::fs::read(root.join("extensions.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();

        let mut mgr = ExtensionManager {
            root,
            config: state.config,
            records: state.extensions,
            generation: state.generation,
            loaded_generation: 0,
            dismissed: state.dismissed,
        };
        mgr.reconcile();
        mgr.scan_watch_dirs();
        // Whatever is on disk now is what the engine is about to load.
        mgr.loaded_generation = mgr.generation;
        mgr
    }
    pub fn config(&self) -> &ExtensionConfig { &self.config }
    pub fn set_config(&mut self, c: ExtensionConfig) -> Result<(), String> {
        let master_changed = c.enabled != self.config.enabled;
        let watch_changed = c.watch_dirs != self.config.watch_dirs;
        self.config = c;
        if master_changed {
            self.generation += 1;
        }
        self.save()?;
        if watch_changed {
            self.scan_watch_dirs();
        }
        Ok(())
    }
    pub fn list(&self) -> Vec<ExtensionInfo> {
        self.records.iter().map(|r| self.info_for(r)).collect()
    }
    /// Copies an unpacked extension folder (containing manifest.json) into the store.
    pub fn install_unpacked(&mut self, src: &Path) -> Result<ExtensionInfo, String> {
        self.install_unpacked_inner(src, false)
    }
    /// Unpacks a CRX2/CRX3 file into the store.
    pub fn install_crx(&mut self, crx: &Path) -> Result<ExtensionInfo, String> {
        let meta = std::fs::metadata(crx).map_err(|e| format!("cannot open {}: {e}", crx.display()))?;
        if meta.len() > crx::MAX_UNPACKED_BYTES {
            return Err("file is too large".into());
        }
        let bytes = std::fs::read(crx).map_err(|e| format!("cannot read {}: {e}", crx.display()))?;
        self.install_crx_bytes(&bytes, "crx")
    }
    /// Installs from raw CRX bytes (e.g. downloaded from the Chrome Web Store).
    pub fn install_crx_bytes(&mut self, bytes: &[u8], source: &str) -> Result<ExtensionInfo, String> {
        let source = match source {
            "webstore" | "unpacked" | "crx" => source,
            _ => "crx",
        };
        let parsed = crx::parse(bytes)?;
        let stage = self.new_stage_dir()?;
        let result = (|| {
            crx::extract_zip(parsed.zip, &stage, crx::MAX_UNPACKED_BYTES)?;
            let m = manifest::read_manifest(&stage)?;
            manifest::validate(&m)?;
            let manifest_key = m.get("key").and_then(|k| k.as_str());
            let id = if let Some(pk) = &parsed.public_key {
                // Store the publisher key in the manifest so the engine assigns the same id as
                // Chrome / the Web Store (unpacked extensions are otherwise keyed by path).
                if manifest_key.is_none() {
                    use base64::Engine as _;
                    let b64 = base64::engine::general_purpose::STANDARD.encode(pk);
                    let path = stage.join("manifest.json");
                    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                    if let Some(new_text) = manifest::insert_key(&text, &b64) {
                        if manifest::parse_json_lenient(&new_text).is_ok() {
                            std::fs::write(&path, new_text).map_err(|e| e.to_string())?;
                        }
                    }
                }
                id::id_from_bytes(pk)
            } else if let Some(k) = manifest_key.and_then(id::id_from_key_b64) {
                k
            } else {
                // CRX3 without a readable key, or a bare zip: stable id from the file bytes.
                id::id_from_bytes(bytes)
            };
            self.commit_stage(&stage, id, source, None)
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&stage);
        }
        result
    }
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let r = self
            .records
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| format!("unknown extension {id}"))?;
        if r.enabled != enabled {
            r.enabled = enabled;
            self.generation += 1;
            self.save()?;
        }
        Ok(())
    }
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let idx = self
            .records
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| format!("unknown extension {id}"))?;
        let rec = self.records.remove(idx);
        if rec.source_path.is_some() && !self.dismissed.contains(&rec.id) {
            // Don't silently reinstall it from a watch folder on the next start.
            self.dismissed.push(rec.id.clone());
        }
        self.generation += 1;
        let store = self.root.join("store").join(id);
        if let Err(e) = remove_any(&store) {
            // Rename it away so a later install of the same id isn't blocked.
            let trash = self.root.join("tmp").join(format!("removed-{id}-{}", now_nanos()));
            let _ = std::fs::create_dir_all(self.root.join("tmp"));
            if std::fs::rename(&store, &trash).is_err() {
                self.save()?;
                return Err(format!("removed, but could not delete its files: {e}"));
            }
        }
        // active/<id> is left alone: the running engine may hold it open. active_dir() drops it.
        self.save()
    }
    /// Folder whose immediate subfolders are exactly the ENABLED extensions, ready to hand to
    /// the engine (WebView2 loads every subfolder). None when disabled or empty.
    pub fn active_dir(&self) -> Option<PathBuf> {
        if !self.config.enabled {
            return None;
        }
        let enabled: Vec<&Record> = self
            .records
            .iter()
            .filter(|r| r.enabled && self.root.join("store").join(&r.id).join("manifest.json").is_file())
            .collect();
        if enabled.is_empty() {
            return None;
        }
        // Clean up fallback folders from earlier runs (best effort).
        if let Ok(rd) = std::fs::read_dir(&self.root) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with("active-") && e.path().is_dir() {
                    let _ = remove_any(&e.path());
                }
            }
        }
        let active = self.root.join("active");
        match self.sync_active(&active, &enabled) {
            Ok(()) => Some(active),
            Err(_) => {
                // Something in active/ is locked (e.g. by a running engine on Windows):
                // build a fresh folder instead.
                let fresh = self.root.join(format!("active-{}", now_nanos()));
                let _ = std::fs::remove_file(self.root.join("active-state.json"));
                match self.sync_active(&fresh, &enabled) {
                    Ok(()) => Some(fresh),
                    Err(_) => None,
                }
            }
        }
    }
    /// Chrome Web Store CRX download URL for an extension id.
    pub fn webstore_crx_url(id: &str) -> String {
        format!(
            "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=131.0&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
        )
    }
    /// Extracts a 32-char extension id from a Web Store URL or returns the id if already one.
    pub fn parse_webstore_id(input: &str) -> Option<String> {
        let lower = input.trim().to_ascii_lowercase();
        if id::is_valid_id(&lower) {
            return Some(lower);
        }
        let rest = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))
            .unwrap_or(&lower);
        let end = rest.find(['?', '#']).unwrap_or(rest.len());
        let rest = &rest[..end];
        let (host, path) = rest.split_once('/')?;
        let host = host.strip_prefix("www.").unwrap_or(host);
        let path_ok = match host {
            "chromewebstore.google.com" => path.starts_with("detail/"),
            "chrome.google.com" => path.starts_with("webstore/detail/"),
            _ => false,
        };
        if !path_ok {
            return None;
        }
        path.split('/').find(|seg| id::is_valid_id(seg)).map(str::to_string)
    }
    /// True if something changed since the engine last loaded extensions (restart needed).
    /// Always false when the engine can't run extensions (nothing to restart for).
    pub fn needs_restart(&self) -> bool {
        engine_supports_chrome_extensions().0 && self.has_pending_changes()
    }
    pub fn mark_loaded(&mut self) {
        self.loaded_generation = self.generation;
    }

    // ------------------------------------------------------------------------------------------
    // Added API

    /// True if the set of extensions the engine should load changed since `mark_loaded`
    /// (or since `open`), regardless of whether the engine supports extensions.
    pub fn has_pending_changes(&self) -> bool {
        self.generation != self.loaded_generation
    }

    /// Change counter, bumped on every install / update / remove / enable / disable and on
    /// master-switch changes. Persisted in extensions.json.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Info for one installed extension.
    pub fn get(&self, id: &str) -> Option<ExtensionInfo> {
        self.records.iter().find(|r| r.id == id).map(|r| self.info_for(r))
    }

    /// Folder holding the installed files of `id` (in the store), if installed.
    pub fn extension_dir(&self, id: &str) -> Option<PathBuf> {
        self.records.iter().find(|r| r.id == id).map(|_| self.root.join("store").join(id))
    }

    /// Scans `config.watch_dirs` and installs/updates unpacked extensions found there (a watch
    /// dir may itself be an extension, or contain extension subfolders). An extension is
    /// (re)installed when it is new or its manifest version string changed. Extensions the
    /// user removed are skipped until installed again by hand. Called by `open` and when
    /// `set_config` changes the watch list. Returns the results of the installs it attempted.
    pub fn scan_watch_dirs(&mut self) -> Vec<Result<ExtensionInfo, String>> {
        let mut found: Vec<PathBuf> = Vec::new();
        for d in self.config.watch_dirs.clone() {
            let dir = PathBuf::from(&d);
            if dir.join("manifest.json").is_file() {
                found.push(dir);
            } else if let Ok(rd) = std::fs::read_dir(&dir) {
                let mut subs: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.join("manifest.json").is_file())
                    .collect();
                subs.sort();
                found.extend(subs);
            }
        }
        let mut results = Vec::new();
        for src in found {
            let m = match manifest::read_manifest(&src) {
                Ok(m) => m,
                Err(e) => {
                    results.push(Err(format!("{}: {e}", src.display())));
                    continue;
                }
            };
            let id = Self::unpacked_id(&src, &m);
            if self.dismissed.contains(&id) {
                continue;
            }
            let src_version = manifest::str_field(&m, "version");
            let installed_version = self
                .records
                .iter()
                .find(|r| r.id == id)
                .and_then(|_| manifest::read_manifest(&self.root.join("store").join(&id)).ok())
                .map(|im| manifest::str_field(&im, "version"));
            if installed_version.as_deref() == Some(src_version.as_str()) {
                continue;
            }
            results.push(self.install_unpacked_inner(&src, true));
        }
        results
    }

    // ------------------------------------------------------------------------------------------
    // Internals

    fn unpacked_id(src: &Path, m: &serde_json::Value) -> String {
        m.get("key")
            .and_then(|k| k.as_str())
            .and_then(id::id_from_key_b64)
            .unwrap_or_else(|| id::id_from_path(src))
    }

    fn install_unpacked_inner(&mut self, src: &Path, from_watch: bool) -> Result<ExtensionInfo, String> {
        if !src.is_dir() {
            return Err(format!("{} is not a folder", src.display()));
        }
        let m = manifest::read_manifest(src)?;
        manifest::validate(&m)?;
        let abs_src = std::fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
        if let Ok(root) = std::fs::canonicalize(&self.root) {
            if abs_src.starts_with(&root) {
                return Err("this folder is already managed by Aster".into());
            }
        }
        let id = Self::unpacked_id(src, &m);
        let stage = self.new_stage_dir()?;
        let mut src_str = abs_src.to_string_lossy().into_owned();
        if let Some(s) = src_str.strip_prefix(r"\\?\") {
            src_str = s.to_string();
        }
        let result = copy_tree(src, &stage, crx::MAX_UNPACKED_BYTES)
            .and_then(|()| self.commit_stage(&stage, id.clone(), "unpacked", Some(src_str)));
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&stage);
        } else if !from_watch && self.dismissed.contains(&id) {
            self.dismissed.retain(|d| d != &id);
            let _ = self.save();
        }
        result
    }

    fn new_stage_dir(&self) -> Result<PathBuf, String> {
        let n = STAGE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = self
            .root
            .join("tmp")
            .join(format!("stage-{}-{}-{n}", std::process::id(), now_nanos()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create staging folder: {e}"))?;
        Ok(dir)
    }

    /// Moves a validated staging folder to store/<id> and records it.
    fn commit_stage(
        &mut self,
        stage: &Path,
        id: String,
        source: &str,
        source_path: Option<String>,
    ) -> Result<ExtensionInfo, String> {
        let m = manifest::read_manifest(stage)?;
        manifest::validate(&m)?;
        let store = self.root.join("store");
        std::fs::create_dir_all(&store).map_err(|e| format!("cannot create store: {e}"))?;
        let dest = store.join(&id);
        if std::fs::symlink_metadata(&dest).is_ok() {
            let old = self.root.join("tmp").join(format!("old-{id}-{}", now_nanos()));
            std::fs::rename(&dest, &old)
                .or_else(|_| remove_any(&dest))
                .map_err(|e| format!("cannot replace the installed version: {e}"))?;
            let _ = remove_any(&old);
        }
        std::fs::rename(stage, &dest).map_err(|e| format!("cannot install: {e}"))?;
        self.generation += 1;
        let revision = self.generation;
        match self.records.iter_mut().find(|r| r.id == id) {
            Some(r) => {
                // Update: keep the user's enabled choice.
                r.source = source.to_string();
                r.installed_at = now_secs();
                r.revision = revision;
                if source_path.is_some() {
                    r.source_path = source_path;
                }
            }
            None => self.records.push(Record {
                id: id.clone(),
                enabled: true,
                source: source.to_string(),
                installed_at: now_secs(),
                source_path,
                revision,
            }),
        }
        self.save()?;
        self.get(&id).ok_or_else(|| "install failed".to_string())
    }

    /// Drops records whose files are gone and adopts store folders without a record.
    fn reconcile(&mut self) {
        let store = self.root.join("store");
        let before = self.records.len();
        self.records
            .retain(|r| id::is_valid_id(&r.id) && store.join(&r.id).join("manifest.json").is_file());
        let mut seen = std::collections::HashSet::new();
        self.records.retain(|r| seen.insert(r.id.clone()));
        let mut changed = self.records.len() != before;
        if let Ok(rd) = std::fs::read_dir(&store) {
            let mut extra: Vec<String> = rd
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| id::is_valid_id(n) && !self.records.iter().any(|r| &r.id == n))
                .filter(|n| store.join(n).join("manifest.json").is_file())
                .collect();
            extra.sort();
            for id in extra {
                self.records.push(Record {
                    id,
                    enabled: true,
                    source: "unpacked".into(),
                    installed_at: now_secs(),
                    source_path: None,
                    revision: self.generation + 1,
                });
                changed = true;
            }
        }
        if changed {
            self.generation += 1;
            let _ = self.save();
        }
    }

    fn info_for(&self, r: &Record) -> ExtensionInfo {
        let dir = self.root.join("store").join(&r.id);
        match manifest::read_manifest(&dir) {
            Ok(m) => {
                let (name, description) = manifest::localized_name_description(&dir, &m);
                ExtensionInfo {
                    id: r.id.clone(),
                    name,
                    version: manifest::str_field(&m, "version"),
                    description,
                    enabled: r.enabled,
                    manifest_version: manifest::manifest_version(&m),
                    permissions: manifest::permissions(&m),
                    icon: manifest::icon_data_url(&dir, &m),
                    compatibility: compat::analyze(&m),
                    source: r.source.clone(),
                }
            }
            Err(e) => ExtensionInfo {
                id: r.id.clone(),
                name: r.id.clone(),
                version: String::new(),
                description: String::new(),
                enabled: r.enabled,
                manifest_version: 0,
                permissions: vec![],
                icon: None,
                compatibility: Compatibility { level: "unsupported".into(), notes: vec![e] },
                source: r.source.clone(),
            },
        }
    }

    fn save(&self) -> Result<(), String> {
        let state = StateFile {
            config: self.config.clone(),
            generation: self.generation,
            extensions: self.records.clone(),
            dismissed: self.dismissed.clone(),
        };
        let json = serde_json::to_vec_pretty(&state).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&self.root)
            .map_err(|e| format!("cannot create {}: {e}", self.root.display()))?;
        let tmp = self.root.join("extensions.json.tmp");
        std::fs::write(&tmp, json).map_err(|e| format!("cannot save extensions.json: {e}"))?;
        std::fs::rename(&tmp, self.root.join("extensions.json"))
            .map_err(|e| format!("cannot save extensions.json: {e}"))
    }

    /// Makes `active`'s immediate children exactly the enabled extensions. Entries already up
    /// to date (same revision) are kept, so the engine doesn't see changed files needlessly
    /// (WebView2 drops an installed extension whose files change, then re-adds it).
    fn sync_active(&self, active: &Path, enabled: &[&Record]) -> std::io::Result<()> {
        std::fs::create_dir_all(active)?;
        let is_main = active.file_name().is_some_and(|n| n == "active");
        let state_path = self.root.join("active-state.json");
        let mut stamps: HashMap<String, u64> = if is_main {
            std::fs::read(&state_path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        } else {
            HashMap::new()
        };
        let wanted: HashMap<&str, u64> = enabled.iter().map(|r| (r.id.as_str(), r.revision)).collect();

        // Remove everything that isn't an up-to-date wanted extension (stray files too: wry
        // calls AddBrowserExtension on every entry and fails on a non-folder).
        for entry in std::fs::read_dir(active)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let keep = wanted.get(name.as_str()).is_some_and(|rev| stamps.get(&name) == Some(rev))
                && entry.path().join("manifest.json").is_file();
            if !keep {
                remove_any(&entry.path())?;
                stamps.remove(&name);
            }
        }
        for r in enabled {
            let dest = active.join(&r.id);
            if stamps.get(&r.id) == Some(&r.revision) && dest.join("manifest.json").is_file() {
                continue;
            }
            let src = self.root.join("store").join(&r.id);
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&src, &dest)?;
            }
            #[cfg(not(unix))]
            {
                copy_tree(&src, &dest, crx::MAX_UNPACKED_BYTES).map_err(std::io::Error::other)?;
            }
            stamps.insert(r.id.clone(), r.revision);
        }
        stamps.retain(|k, _| wanted.contains_key(k.as_str()));
        if is_main {
            if let Ok(json) = serde_json::to_vec(&stamps) {
                let _ = std::fs::write(&state_path, json);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
