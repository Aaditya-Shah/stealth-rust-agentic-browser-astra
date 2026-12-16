//! Chrome extension ids: 32 characters in a..p, derived from SHA-256.

use base64::Engine as _;
use sha2::{Digest, Sha256};
use std::path::Path;

/// Chrome's algorithm: SHA-256 of `data`, first 16 bytes as hex, each hex digit 0-f mapped to a-p.
pub fn id_from_bytes(data: &[u8]) -> String {
    let hash = Sha256::digest(data);
    let mut out = String::with_capacity(32);
    for b in hash.iter().take(16) {
        out.push((b'a' + (b >> 4)) as char);
        out.push((b'a' + (b & 0x0f)) as char);
    }
    out
}

/// Id from a manifest "key" (base64 of the DER SubjectPublicKeyInfo). Whitespace is ignored.
pub fn id_from_key_b64(key: &str) -> Option<String> {
    let cleaned: String = key.chars().filter(|c| !c.is_whitespace()).collect();
    let der = base64::engine::general_purpose::STANDARD.decode(cleaned.as_bytes()).ok()?;
    if der.is_empty() {
        return None;
    }
    Some(id_from_bytes(&der))
}

/// Id for an unpacked extension without a key: hash of its absolute path (as Chrome does).
/// On Windows Chrome hashes the UTF-16 path bytes; we do the same so ids match more often.
pub fn id_from_path(path: &Path) -> String {
    let abs = std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy();
    #[cfg(windows)]
    {
        // canonicalize() adds a \\?\ prefix that Chrome's MakeAbsoluteFilePath does not.
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        let bytes: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        id_from_bytes(&bytes)
    }
    #[cfg(not(windows))]
    {
        id_from_bytes(s.as_bytes())
    }
}

/// True for a well-formed extension id (32 chars, a..p).
pub fn is_valid_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}
