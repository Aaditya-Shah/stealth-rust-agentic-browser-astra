use super::*;
use std::fs;
use std::io::Write;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn write(path: &Path, content: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn png(tag: &str) -> Vec<u8> {
    let mut v = PNG.to_vec();
    v.extend_from_slice(tag.as_bytes());
    v
}

/// A small MV3 extension folder with a content script and a background worker.
fn make_ext(dir: &Path, name: &str, version: &str) {
    let manifest = format!(
        r#"{{
  "manifest_version": 3,
  "name": "{name}",
  "version": "{version}",
  "description": "A test extension",
  "permissions": ["storage", "tabs"],
  "host_permissions": ["https://*/*"],
  "background": {{ "service_worker": "bg.js" }},
  "content_scripts": [{{ "matches": ["<all_urls>"], "js": ["cs.js"] }}],
  "icons": {{ "16": "icons/16.png", "128": "icons/128.png" }}
}}"#
    );
    write(&dir.join("manifest.json"), manifest.as_bytes());
    write(&dir.join("bg.js"), b"// bg");
    write(&dir.join("cs.js"), b"// cs");
    write(&dir.join("icons/16.png"), &png("small"));
    write(&dir.join("icons/128.png"), &png("large"));
}

fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }
    buf.into_inner()
}

fn simple_zip(name: &str) -> Vec<u8> {
    let manifest = format!(
        r#"{{"manifest_version":3,"name":"{name}","version":"1.2.3",
            "content_scripts":[{{"matches":["<all_urls>"],"js":["cs.js"]}}]}}"#
    );
    zip_bytes(&[
        ("manifest.json", manifest.as_bytes()),
        ("cs.js", b"1"),
        ("lib/util.js", b"2"),
        ("_metadata/verified_contents.json", b"[]"),
    ])
}

fn crx2(pubkey: &[u8], zip: &[u8]) -> Vec<u8> {
    let sig = b"fake-signature";
    let mut v = b"Cr24".to_vec();
    v.extend_from_slice(&2u32.to_le_bytes());
    v.extend_from_slice(&(pubkey.len() as u32).to_le_bytes());
    v.extend_from_slice(&(sig.len() as u32).to_le_bytes());
    v.extend_from_slice(pubkey);
    v.extend_from_slice(sig);
    v.extend_from_slice(zip);
    v
}

fn varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn pb_bytes(field: u64, data: &[u8], out: &mut Vec<u8>) {
    varint((field << 3) | 2, out);
    varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

fn key_proof(key: &[u8]) -> Vec<u8> {
    let mut p = Vec::new();
    pb_bytes(1, key, &mut p);
    pb_bytes(2, b"sig", &mut p);
    p
}

/// CRX3 whose header holds a store key first, then the publisher key, plus signed data
/// naming the publisher key's crx_id.
fn crx3(store_key: &[u8], publisher_key: Option<&[u8]>, zip: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut header = Vec::new();
    // An unrelated varint field, to exercise skipping.
    varint(7 << 3, &mut header);
    varint(300, &mut header);
    pb_bytes(2, &key_proof(store_key), &mut header);
    if let Some(pk) = publisher_key {
        pb_bytes(2, &key_proof(pk), &mut header);
        let mut signed = Vec::new();
        pb_bytes(1, &Sha256::digest(pk)[..16], &mut signed);
        pb_bytes(10000, &signed, &mut header);
    }
    let mut v = b"Cr24".to_vec();
    v.extend_from_slice(&3u32.to_le_bytes());
    v.extend_from_slice(&(header.len() as u32).to_le_bytes());
    v.extend_from_slice(&header);
    v.extend_from_slice(zip);
    v
}

fn subdirs(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

// --- ids -----------------------------------------------------------------------------------

#[test]
fn id_algorithm_matches_chrome() {
    // SHA-256("") = e3b0c44298fc1c149afbf4c8996fb924..., hex digits mapped 0-f -> a-p.
    assert_eq!(id::id_from_bytes(b""), "odlameecjipmbmbejkplpemijjgpljce");
    let id = extension_id_from_public_key(b"some key");
    assert!(is_valid_extension_id(&id));
    assert!(!is_valid_extension_id("abc"));
    assert!(!is_valid_extension_id("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"));
}

#[test]
fn manifest_key_determines_id() {
    use base64::Engine as _;
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("withkey");
    make_ext(&src, "Keyed", "1.0");
    let key = b"\x30\x82fake-der-public-key";
    let b64 = base64::engine::general_purpose::STANDARD.encode(key);
    let text = fs::read_to_string(src.join("manifest.json")).unwrap();
    fs::write(src.join("manifest.json"), text.replacen('{', &format!("{{\"key\": \"{b64}\","), 1)).unwrap();

    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    let info = mgr.install_unpacked(&src).unwrap();
    assert_eq!(info.id, id::id_from_bytes(key));
}

// --- unpacked installs -----------------------------------------------------------------------

#[test]
fn install_unpacked_reads_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("ext");
    make_ext(&src, "Hello", "1.0.1");
    write(&src.join("_metadata/computed_hashes.json"), b"{}");
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    let info = mgr.install_unpacked(&src).unwrap();

    assert_eq!(info.id, id::id_from_path(&src));
    assert!(is_valid_extension_id(&info.id));
    assert_eq!(info.name, "Hello");
    assert_eq!(info.version, "1.0.1");
    assert_eq!(info.description, "A test extension");
    assert_eq!(info.manifest_version, 3);
    assert_eq!(info.permissions, vec!["storage", "tabs", "https://*/*"]);
    assert!(info.enabled);
    assert_eq!(info.source, "unpacked");
    // Largest PNG wins.
    use base64::Engine as _;
    let expected = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png("large")));
    assert_eq!(info.icon.as_deref(), Some(expected.as_str()));
    // tabs is limited -> partial.
    assert_eq!(info.compatibility.level, "partial");

    let stored = mgr.extension_dir(&info.id).unwrap();
    assert!(stored.join("manifest.json").is_file());
    assert!(stored.join("icons/128.png").is_file());
    assert!(!stored.join("_metadata").exists(), "_metadata must be skipped");
    assert_eq!(mgr.list().len(), 1);
    assert_eq!(mgr.get(&info.id).unwrap(), info);

    let json = serde_json::to_value(&info).unwrap();
    assert!(json.get("manifestVersion").is_some());
}

#[test]
fn localized_names_and_lenient_json() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("loc");
    write(
        &src.join("manifest.json"),
        "\u{feff}{\n // comment with \"quotes\" and a { brace\n \"manifest_version\": 2,\n \
         \"name\": \"__MSG_appName__\", /* block */\n \"description\": \"Says __MSG_GREETING__!\",\n \
         \"version\": \"2.0\",\n \"default_locale\": \"de\",\n \"permissions\": [\"storage\", \
         \"http://example.com/*\", {\"fileSystem\": [\"write\"]},],\n \
         \"content_scripts\": [{\"matches\": [\"<all_urls>\"], \"js\": [\"a.js\"]}],\n \
         \"url\": \"http://not-a-comment.example\",\n}"
            .as_bytes(),
    );
    write(
        &src.join("_locales/de/messages.json"),
        br#"{"appname": {"message": "Hallo Welt"}, "greeting": {"message": "Guten Tag", "description": "x"}}"#,
    );
    write(&src.join("_locales/en/messages.json"), br#"{"appName": {"message": "Hello"}}"#);
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    let info = mgr.install_unpacked(&src).unwrap();
    assert_eq!(info.name, "Hallo Welt");
    assert_eq!(info.description, "Says Guten Tag!");
    assert_eq!(info.manifest_version, 2);
    assert_eq!(info.permissions, vec!["storage", "http://example.com/*"]);
    assert_eq!(info.icon, None);
    assert_eq!(info.compatibility.level, "partial", "MV2 is flagged");
}

#[test]
fn unknown_message_is_left_as_is() {
    assert_eq!(manifest::localize("__MSG_nope__ x", None), "__MSG_nope__ x");
    assert_eq!(manifest::localize("plain", None), "plain");
    assert_eq!(manifest::localize("a __MSG_broken", None), "a __MSG_broken");
}

#[test]
fn rejects_bad_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    let empty = tmp.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    assert!(mgr.install_unpacked(&empty).unwrap_err().contains("manifest.json"));
    let noname = tmp.path().join("noname");
    write(&noname.join("manifest.json"), br#"{"manifest_version":3,"version":"1"}"#);
    assert!(mgr.install_unpacked(&noname).unwrap_err().contains("name"));
    let broken = tmp.path().join("broken");
    write(&broken.join("manifest.json"), b"{ not json");
    assert!(mgr.install_unpacked(&broken).is_err());
    assert!(mgr.install_unpacked(&tmp.path().join("missing")).is_err());

    // Installing from inside the store is refused.
    let src = tmp.path().join("ok");
    make_ext(&src, "Ok", "1");
    let info = mgr.install_unpacked(&src).unwrap();
    let stored = mgr.extension_dir(&info.id).unwrap();
    assert!(mgr.install_unpacked(&stored).is_err());
    assert_eq!(mgr.list().len(), 1);
    // No staging leftovers.
    let tmpdir = tmp.path().join("profile/extensions/tmp");
    assert!(!tmpdir.exists() || subdirs(&tmpdir).is_empty());
}

#[test]
fn reinstall_updates_and_keeps_enabled_state() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("ext");
    make_ext(&src, "Upd", "1.0");
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    let a = mgr.install_unpacked(&src).unwrap();
    mgr.set_enabled(&a.id, false).unwrap();
    write(&src.join("new.js"), b"new");
    make_ext(&src, "Upd", "2.0");
    let g = mgr.generation();
    let b = mgr.install_unpacked(&src).unwrap();
    assert_eq!(a.id, b.id);
    assert_eq!(b.version, "2.0");
    assert!(!b.enabled);
    assert!(mgr.generation() > g);
    assert_eq!(mgr.list().len(), 1);
    assert!(mgr.extension_dir(&a.id).unwrap().join("new.js").is_file());
}

// --- enable / remove / active dir / restart tracking -------------------------------------------

#[test]
fn active_dir_contains_exactly_enabled_extensions() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    assert_eq!(mgr.active_dir(), None, "no extensions");

    let mut ids = Vec::new();
    for n in ["a", "b", "c"] {
        let src = tmp.path().join(n);
        make_ext(&src, n, "1");
        ids.push(mgr.install_unpacked(&src).unwrap().id);
    }
    let active = mgr.active_dir().unwrap();
    assert!(active.is_absolute());
    let mut all = ids.clone();
    all.sort();
    assert_eq!(subdirs(&active), all);
    for id in &ids {
        assert!(active.join(id).join("manifest.json").is_file());
    }

    mgr.set_enabled(&ids[1], false).unwrap();
    // A stray file would break wry's loader; it must be cleaned out.
    fs::write(active.join("stray.txt"), b"x").unwrap();
    let active = mgr.active_dir().unwrap();
    let mut want = vec![ids[0].clone(), ids[2].clone()];
    want.sort();
    assert_eq!(subdirs(&active), want);

    mgr.remove(&ids[0]).unwrap();
    assert!(mgr.extension_dir(&ids[0]).is_none());
    assert!(!tmp.path().join("profile/extensions/store").join(&ids[0]).exists());
    assert_eq!(subdirs(&mgr.active_dir().unwrap()), vec![ids[2].clone()]);
    assert!(mgr.remove(&ids[0]).is_err());
    assert!(mgr.set_enabled("nope", true).is_err());

    // Master switch.
    let mut cfg = mgr.config().clone();
    cfg.enabled = false;
    mgr.set_config(cfg.clone()).unwrap();
    assert_eq!(mgr.active_dir(), None);
    cfg.enabled = true;
    mgr.set_config(cfg).unwrap();
    assert!(mgr.active_dir().is_some());

    mgr.set_enabled(&ids[2], false).unwrap();
    assert_eq!(mgr.active_dir(), None, "nothing enabled");
}

#[test]
fn active_dir_refreshes_updated_extension() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("ext");
    make_ext(&src, "R", "1");
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    let id = mgr.install_unpacked(&src).unwrap().id;
    let active = mgr.active_dir().unwrap();
    make_ext(&src, "R", "2");
    mgr.install_unpacked(&src).unwrap();
    let active2 = mgr.active_dir().unwrap();
    assert_eq!(active, active2);
    let text = fs::read_to_string(active2.join(&id).join("manifest.json")).unwrap();
    assert!(text.contains("\"version\": \"2\""));
}

#[test]
fn state_persists_and_restart_tracking() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("profile");
    let src = tmp.path().join("ext");
    make_ext(&src, "P", "1");
    let id;
    {
        let mut mgr = ExtensionManager::open(&profile);
        assert!(!mgr.has_pending_changes());
        id = mgr.install_unpacked(&src).unwrap().id;
        assert!(mgr.has_pending_changes());
        assert_eq!(mgr.needs_restart(), engine_supports_chrome_extensions().0);
        mgr.mark_loaded();
        assert!(!mgr.has_pending_changes());
        assert!(!mgr.needs_restart());
        mgr.set_enabled(&id, false).unwrap();
        assert!(mgr.has_pending_changes());
        mgr.set_enabled(&id, false).unwrap(); // no-op: no extra bump
        let mut cfg = mgr.config().clone();
        cfg.allow_webstore_install = false;
        mgr.set_config(cfg).unwrap();
    }
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(profile.join("extensions/extensions.json")).unwrap()).unwrap();
    assert_eq!(raw["config"]["allowWebstoreInstall"], false);
    assert_eq!(raw["extensions"][0]["source"], "unpacked");
    assert!(raw["extensions"][0]["installedAt"].as_u64().unwrap() > 0);

    let mgr = ExtensionManager::open(&profile);
    assert!(!mgr.config().allow_webstore_install);
    let list = mgr.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, id);
    assert!(!list[0].enabled);
    assert!(!mgr.has_pending_changes(), "fresh start = loaded");
}

#[test]
fn reconcile_drops_missing_and_adopts_orphans() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("profile");
    let src = tmp.path().join("ext");
    make_ext(&src, "Gone", "1");
    let id = {
        let mut mgr = ExtensionManager::open(&profile);
        mgr.install_unpacked(&src).unwrap().id
    };
    fs::remove_dir_all(profile.join("extensions/store").join(&id)).unwrap();
    let orphan = id::id_from_bytes(b"orphan");
    make_ext(&profile.join("extensions/store").join(&orphan), "Orphan", "1");
    let mgr = ExtensionManager::open(&profile);
    let list = mgr.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, orphan);
    assert_eq!(list[0].name, "Orphan");
}

#[test]
fn corrupt_state_file_is_tolerated() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("profile");
    write(&profile.join("extensions/extensions.json"), b"{garbage");
    let mgr = ExtensionManager::open(&profile);
    assert!(mgr.list().is_empty());
    assert_eq!(mgr.config(), &ExtensionConfig::default());
}

// --- watch dirs ------------------------------------------------------------------------------

#[test]
fn watch_dirs_install_update_and_respect_removal() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("profile");
    let watch = tmp.path().join("watch");
    make_ext(&watch.join("one"), "One", "1");
    make_ext(&watch.join("two"), "Two", "1");
    write(&watch.join("not-an-ext/readme.txt"), b"hi");

    let mut mgr = ExtensionManager::open(&profile);
    let mut cfg = mgr.config().clone();
    cfg.watch_dirs = vec![watch.to_string_lossy().into_owned()];
    mgr.set_config(cfg).unwrap();
    let mut names: Vec<String> = mgr.list().into_iter().map(|e| e.name).collect();
    names.sort();
    assert_eq!(names, vec!["One", "Two"]);
    // Same versions: nothing to do.
    assert!(mgr.scan_watch_dirs().is_empty());

    let one = mgr.list().into_iter().find(|e| e.name == "One").unwrap().id;
    mgr.remove(&one).unwrap();
    make_ext(&watch.join("two"), "Two", "2");
    drop(mgr);

    let mut mgr = ExtensionManager::open(&profile);
    let list = mgr.list();
    assert_eq!(list.len(), 1, "removed extension is not re-added");
    assert_eq!(list[0].version, "2", "changed version is picked up");
    // Installing it by hand clears the dismissal.
    mgr.install_unpacked(&watch.join("one")).unwrap();
    drop(mgr);
    assert_eq!(ExtensionManager::open(&profile).list().len(), 2);
}

// --- CRX -------------------------------------------------------------------------------------

#[test]
fn install_crx2() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    let pubkey = b"\x30\x82crx2-public-key-der";
    let file = tmp.path().join("x.crx");
    fs::write(&file, crx2(pubkey, &simple_zip("Crx Two"))).unwrap();
    let info = mgr.install_crx(&file).unwrap();
    assert_eq!(info.id, id::id_from_bytes(pubkey));
    assert_eq!(info.name, "Crx Two");
    assert_eq!(info.source, "crx");
    assert_eq!(info.compatibility.level, "full");
    let dir = mgr.extension_dir(&info.id).unwrap();
    assert!(dir.join("lib/util.js").is_file());
    assert!(!dir.join("_metadata").exists());
    // The key was written into the manifest so WebView2 assigns the same id.
    let m = manifest::read_manifest(&dir).unwrap();
    let key = m["key"].as_str().unwrap();
    assert_eq!(id::id_from_key_b64(key).unwrap(), info.id);
}

#[test]
fn install_crx3_picks_publisher_key() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    let store_key = b"webstore-key";
    let publisher = b"publisher-key";
    let bytes = crx3(store_key, Some(publisher), &simple_zip("Crx Three"));
    let info = mgr.install_crx_bytes(&bytes, "webstore").unwrap();
    assert_eq!(info.id, id::id_from_bytes(publisher));
    assert_eq!(info.source, "webstore");
    assert_eq!(info.version, "1.2.3");
    // Same file again: update in place.
    let again = mgr.install_crx_bytes(&bytes, "weird-source").unwrap();
    assert_eq!(again.id, info.id);
    assert_eq!(again.source, "crx");
    assert_eq!(mgr.list().len(), 1);
}

#[test]
fn install_crx3_without_signed_data_and_without_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    // Only one key, no signed data: that key is used.
    let bytes = crx3(b"only-key", None, &simple_zip("K"));
    assert_eq!(mgr.install_crx_bytes(&bytes, "crx").unwrap().id, id::id_from_bytes(b"only-key"));

    // Empty header: id falls back to the hash of the file bytes.
    let zip = simple_zip("NoKey");
    let mut raw = b"Cr24".to_vec();
    raw.extend_from_slice(&3u32.to_le_bytes());
    raw.extend_from_slice(&0u32.to_le_bytes());
    raw.extend_from_slice(&zip);
    let info = mgr.install_crx_bytes(&raw, "crx").unwrap();
    assert_eq!(info.id, id::id_from_bytes(&raw));

    // A bare zip works too.
    let info = mgr.install_crx_bytes(&simple_zip("Zip"), "crx").unwrap();
    assert_eq!(info.name, "Zip");
}

#[test]
fn crx_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    assert!(mgr.install_crx_bytes(b"hello world", "crx").unwrap_err().contains("Cr24"));
    assert!(mgr.install_crx_bytes(b"Cr24\x02\x00", "crx").is_err());
    let mut v4 = b"Cr24".to_vec();
    v4.extend_from_slice(&4u32.to_le_bytes());
    v4.extend_from_slice(&[0; 8]);
    assert!(mgr.install_crx_bytes(&v4, "crx").unwrap_err().contains("version 4"));
    let mut huge_header = b"Cr24".to_vec();
    huge_header.extend_from_slice(&3u32.to_le_bytes());
    huge_header.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(mgr.install_crx_bytes(&huge_header, "crx").is_err());
    let mut crx2_bad = b"Cr24".to_vec();
    crx2_bad.extend_from_slice(&2u32.to_le_bytes());
    crx2_bad.extend_from_slice(&u32::MAX.to_le_bytes());
    crx2_bad.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(mgr.install_crx_bytes(&crx2_bad, "crx").is_err());
    // Zip without manifest.
    let no_manifest = crx2(b"k", &zip_bytes(&[("a.js", b"1")]));
    assert!(mgr.install_crx_bytes(&no_manifest, "crx").unwrap_err().contains("manifest"));
    // Garbage zip.
    assert!(mgr.install_crx_bytes(&crx2(b"k", b"not a zip"), "crx").is_err());
    assert!(mgr.install_crx(&tmp.path().join("missing.crx")).is_err());
    assert!(mgr.list().is_empty());
    let tmpdir = tmp.path().join("profile/extensions/tmp");
    assert!(!tmpdir.exists() || subdirs(&tmpdir).is_empty(), "staging cleaned up");
}

#[test]
fn zip_path_traversal_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let mut mgr = ExtensionManager::open(&tmp.path().join("profile"));
    let manifest = br#"{"manifest_version":3,"name":"Evil","version":"1","content_scripts":[{"matches":["<all_urls>"],"js":["a.js"]}]}"#;
    for evil in ["../evil.js", "sub/../../evil.js", "/abs/evil.js", "C:/evil.js", "..\\evil.js"] {
        let zip = zip_bytes(&[("manifest.json", manifest), (evil, b"pwned")]);
        let res = mgr.install_crx_bytes(&crx2(b"k", &zip), "crx");
        assert!(res.is_err(), "{evil} must be rejected");
    }
    assert!(!tmp.path().join("evil.js").exists());
    assert!(!tmp.path().join("profile/evil.js").exists());
    assert!(!tmp.path().join("profile/extensions/evil.js").exists());
    assert!(mgr.list().is_empty());
}

#[test]
fn zip_size_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let big = vec![b'a'; 64 * 1024];
    let zip = zip_bytes(&[("manifest.json", b"{}"), ("big.bin", &big)]);
    let dest = tmp.path().join("out");
    fs::create_dir_all(&dest).unwrap();
    let err = crx::extract_zip(&zip, &dest, 10 * 1024).unwrap_err();
    assert!(err.contains("limit"));
    let ok = tmp.path().join("ok");
    fs::create_dir_all(&ok).unwrap();
    crx::extract_zip(&zip, &ok, 1024 * 1024).unwrap();
    assert_eq!(fs::read(ok.join("big.bin")).unwrap().len(), big.len());
}

// --- compatibility ----------------------------------------------------------------------------

fn compat_of(json: &str) -> Compatibility {
    compat::analyze(&serde_json::from_str(json).unwrap())
}

#[test]
fn compatibility_levels() {
    let full = compat_of(
        r#"{"manifest_version":3,"name":"Blocker","version":"1","permissions":["storage","declarativeNetRequest"],
            "declarative_net_request":{"rule_resources":[{"id":"r","enabled":true,"path":"rules.json"}]},
            "background":{"service_worker":"sw.js"}}"#,
    );
    assert_eq!(full.level, "full");
    assert!(full.notes[0].contains("request-blocking rules"));

    let popup_only = compat_of(
        r#"{"manifest_version":3,"name":"Popup","version":"1","action":{"default_popup":"p.html"},"permissions":["storage"]}"#,
    );
    assert_eq!(popup_only.level, "unsupported");
    assert!(popup_only.notes.iter().any(|n| n.contains("toolbar popup")));

    let partial = compat_of(
        r#"{"manifest_version":3,"name":"Mixed","version":"1","permissions":["contextMenus","notifications","storage"],
            "content_scripts":[{"matches":["<all_urls>"],"js":["c.js"]}],"options_page":"o.html","commands":{}}"#,
    );
    assert_eq!(partial.level, "partial");
    assert!(partial.notes.iter().any(|n| n.contains("Right-click")));
    assert!(partial.notes.iter().any(|n| n.contains("notifications")));
    assert!(partial.notes.iter().any(|n| n.contains("options page")));
    // Most severe findings come right after the summary line.
    assert!(partial.notes[1].contains("Right-click") || partial.notes[1].contains("notifications"));

    let mv2 = compat_of(
        r#"{"manifest_version":2,"name":"Old","version":"1","background":{"scripts":["b.js"],"persistent":true},
            "permissions":["webRequest","webRequestBlocking","<all_urls>"]}"#,
    );
    assert_eq!(mv2.level, "partial");
    assert!(mv2.notes.iter().any(|n| n.contains("Manifest V2")));

    let theme = compat_of(r#"{"manifest_version":3,"name":"T","version":"1","theme":{"colors":{}}}"#);
    assert_eq!(theme.level, "unsupported");
    let mv1 = compat_of(
        r#"{"manifest_version":1,"name":"T","version":"1","content_scripts":[{"matches":["<all_urls>"],"js":["c.js"]}]}"#,
    );
    assert_eq!(mv1.level, "unsupported");
    let devtools = compat_of(
        r#"{"manifest_version":3,"name":"D","version":"1","devtools_page":"d.html","background":{"service_worker":"s.js"}}"#,
    );
    assert_eq!(devtools.level, "partial");
    assert!(devtools.notes.iter().any(|n| n.contains("DevTools")));
}

#[test]
fn engine_support_flag() {
    let (ok, note) = engine_supports_chrome_extensions();
    assert_eq!(ok, cfg!(windows));
    assert!(!note.is_empty());
}

// --- Web Store -------------------------------------------------------------------------------

#[test]
fn webstore_helpers() {
    let id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
    assert_eq!(
        ExtensionManager::webstore_crx_url(id),
        format!("https://clients2.google.com/service/update2/crx?response=redirect&prodversion=131.0&acceptformat=crx2,crx3&x=id%3D{id}%26uc")
    );
    let ok = [
        id.to_string(),
        format!("  {}  ", id.to_uppercase()),
        format!("https://chromewebstore.google.com/detail/ublock-origin/{id}"),
        format!("https://chromewebstore.google.com/detail/ublock-origin/{id}?hl=en&pli=1"),
        format!("chromewebstore.google.com/detail/{id}"),
        format!("https://chrome.google.com/webstore/detail/ublock-origin/{id}"),
        format!("http://chrome.google.com/webstore/detail/{id}/reviews#top"),
        format!("https://www.chromewebstore.google.com/detail/x/{id}"),
    ];
    for input in ok {
        assert_eq!(ExtensionManager::parse_webstore_id(&input).as_deref(), Some(id), "{input}");
    }
    let bad = [
        "".to_string(),
        "hello".to_string(),
        "cjpalhdlnbpafiamejdnhcphjbkeiagz".to_string(),
        format!("https://evil.example/detail/x/{id}"),
        format!("https://chromewebstore.google.com.evil.example/detail/x/{id}"),
        format!("https://chrome.google.com/other/{id}"),
        "https://chromewebstore.google.com/detail/ublock-origin".to_string(),
    ];
    for input in bad {
        assert_eq!(ExtensionManager::parse_webstore_id(&input), None, "{input}");
    }
}
