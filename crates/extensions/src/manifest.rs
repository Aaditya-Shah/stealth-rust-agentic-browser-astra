//! manifest.json reading: lenient JSON, __MSG_*__ localisation, permissions, icons.

use base64::Engine as _;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ICON_BYTES: u64 = 1024 * 1024;

/// Chrome's manifest parser accepts comments and trailing commas (and a UTF-8 BOM); so do we.
pub fn parse_json_lenient(text: &str) -> Result<Value, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let cleaned = strip_comments_and_trailing_commas(text);
    serde_json::from_str(&cleaned).map_err(|e| format!("invalid JSON: {e}"))
}

fn strip_comments_and_trailing_commas(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut in_str = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push(c);
                i += 1;
            }
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i += 2;
                while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
                out.push(' ');
            }
            '}' | ']' => {
                // Drop a trailing comma before the closing bracket.
                let trimmed_len = out.trim_end().len();
                if out[..trimmed_len].ends_with(',') {
                    out.truncate(trimmed_len - 1);
                }
                out.push(c);
                i += 1;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Reads and parses `dir/manifest.json`.
pub fn read_manifest(dir: &Path) -> Result<Value, String> {
    let path = dir.join("manifest.json");
    let meta = std::fs::metadata(&path).map_err(|_| "manifest.json not found".to_string())?;
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err("manifest.json is too large".into());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read manifest.json: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    let v = parse_json_lenient(&text).map_err(|e| format!("manifest.json: {e}"))?;
    if !v.is_object() {
        return Err("manifest.json is not a JSON object".into());
    }
    Ok(v)
}

/// Checks the fields every extension needs.
pub fn validate(m: &Value) -> Result<(), String> {
    match m.get("name").and_then(Value::as_str) {
        Some(n) if !n.trim().is_empty() => {}
        _ => return Err("manifest.json has no \"name\"".into()),
    }
    if m.get("version").and_then(Value::as_str).is_none() {
        return Err("manifest.json has no \"version\"".into());
    }
    Ok(())
}

pub fn manifest_version(m: &Value) -> u32 {
    m.get("manifest_version").and_then(Value::as_u64).unwrap_or(0) as u32
}

pub fn str_field(m: &Value, key: &str) -> String {
    m.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Turns a manifest-relative path into a safe path inside `dir` (no "..", no absolute paths).
pub fn safe_join(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.trim_start_matches(['/', '\\']);
    if rel.is_empty() {
        return None;
    }
    let p = Path::new(rel);
    let mut out = dir.to_path_buf();
    for comp in p.components() {
        match comp {
            Component::Normal(c) => out.push(c),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

/// Loads the message catalogue for localisation: default_locale, then en, en_US, then any.
fn load_messages(dir: &Path, m: &Value) -> Option<serde_json::Map<String, Value>> {
    let locales = dir.join("_locales");
    if !locales.is_dir() {
        return None;
    }
    let mut candidates: Vec<String> = Vec::new();
    if let Some(d) = m.get("default_locale").and_then(Value::as_str) {
        candidates.push(d.to_string());
    }
    candidates.push("en".into());
    candidates.push("en_US".into());
    if let Ok(rd) = std::fs::read_dir(&locales) {
        let mut others: Vec<String> =
            rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        others.sort();
        candidates.extend(others);
    }
    for loc in candidates {
        let Some(path) = safe_join(&locales, &format!("{loc}/messages.json")) else { continue };
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if let Ok(Value::Object(map)) = parse_json_lenient(&String::from_utf8_lossy(&bytes)) {
            return Some(map);
        }
    }
    None
}

/// Replaces every `__MSG_key__` in `s` (keys are case-insensitive, as in Chrome).
pub fn localize(s: &str, messages: Option<&serde_json::Map<String, Value>>) -> String {
    if !s.contains("__MSG_") {
        return s.to_string();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("__MSG_") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 6..];
        if let Some(end) = after.find("__") {
            let key = &after[..end];
            let msg = messages.and_then(|map| {
                map.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .and_then(|(_, v)| v.get("message"))
                    .and_then(Value::as_str)
            });
            match msg {
                Some(text) => out.push_str(text),
                None => out.push_str(&rest[start..start + 6 + end + 2]),
            }
            rest = &after[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

/// Localised (name, description).
pub fn localized_name_description(dir: &Path, m: &Value) -> (String, String) {
    let name = str_field(m, "name");
    let desc = str_field(m, "description");
    if !name.contains("__MSG_") && !desc.contains("__MSG_") {
        return (name, desc);
    }
    let msgs = load_messages(dir, m);
    (localize(&name, msgs.as_ref()), localize(&desc, msgs.as_ref()))
}

/// permissions + host_permissions (MV3), strings only, de-duplicated, in order.
pub fn permissions(m: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in ["permissions", "host_permissions"] {
        if let Some(arr) = m.get(key).and_then(Value::as_array) {
            for p in arr.iter().filter_map(Value::as_str) {
                if !out.iter().any(|x| x == p) {
                    out.push(p.to_string());
                }
            }
        }
    }
    out
}

fn icon_candidates(v: Option<&Value>, out: &mut Vec<(u32, String)>) {
    match v {
        Some(Value::String(s)) => out.push((0, s.clone())),
        Some(Value::Object(map)) => {
            for (k, val) in map {
                if let Some(s) = val.as_str() {
                    out.push((k.trim().parse().unwrap_or(0), s.to_string()));
                }
            }
        }
        _ => {}
    }
}

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// data: URL of the largest PNG icon ("icons", falling back to the action's default_icon).
pub fn icon_data_url(dir: &Path, m: &Value) -> Option<String> {
    let mut cands: Vec<(u32, String)> = Vec::new();
    icon_candidates(m.get("icons"), &mut cands);
    if cands.is_empty() {
        for action in ["action", "browser_action", "page_action"] {
            icon_candidates(m.get(action).and_then(|a| a.get("default_icon")), &mut cands);
        }
    }
    cands.sort_by_key(|c| std::cmp::Reverse(c.0));
    for (_, rel) in cands {
        let Some(path) = safe_join(dir, &rel) else { continue };
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if !meta.is_file() || meta.len() > MAX_ICON_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if bytes.starts_with(PNG_MAGIC) {
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            return Some(format!("data:image/png;base64,{b64}"));
        }
    }
    None
}

/// Inserts `"key": "<b64>"` right after the opening brace of manifest.json text, keeping the
/// rest of the file (formatting, comments) untouched. Returns None if there is no opening brace.
pub fn insert_key(text: &str, key_b64: &str) -> Option<String> {
    let pos = text.find('{')?;
    let mut out = String::with_capacity(text.len() + key_b64.len() + 16);
    out.push_str(&text[..=pos]);
    out.push_str("\n  \"key\": \"");
    out.push_str(key_b64);
    out.push_str("\",");
    // An empty object `{}` would leave a trailing comma; our parser and Chrome's accept it,
    // but avoid it anyway.
    let rest = &text[pos + 1..];
    if rest.trim_start().starts_with('}') {
        out.pop();
    }
    out.push_str(rest);
    Some(out)
}
