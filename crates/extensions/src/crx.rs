//! CRX2 / CRX3 container parsing and safe zip extraction.
//!
//! SECURITY NOTE: signatures are NOT verified. We only parse the header to find the zip payload
//! and the publisher's public key (used to derive the extension id, exactly like Chrome).
//! Files come either from the user (who chose to install them) or from the Chrome Web Store
//! over HTTPS, so the transport provides integrity; verifying RSA/ECDSA signatures would need
//! a crypto stack we do not want in this crate.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// Hard cap on the total unpacked size of one extension.
pub const MAX_UNPACKED_BYTES: u64 = 200 * 1024 * 1024;
/// Hard cap on the number of entries in one archive.
pub const MAX_ENTRIES: usize = 50_000;

#[derive(Debug)]
pub struct Crx<'a> {
    /// DER SubjectPublicKeyInfo of the publisher key, when known.
    pub public_key: Option<Vec<u8>>,
    pub zip: &'a [u8],
}

fn u32_le(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "truncated CRX header".to_string())
}

/// Parses a CRX2/CRX3 file (or a bare zip) and returns the zip payload and public key.
pub fn parse(bytes: &[u8]) -> Result<Crx<'_>, String> {
    if bytes.starts_with(b"PK\x03\x04") {
        return Ok(Crx { public_key: None, zip: bytes });
    }
    if !bytes.starts_with(b"Cr24") {
        return Err("not a CRX file (missing \"Cr24\" magic)".into());
    }
    let version = u32_le(bytes, 4)?;
    match version {
        2 => {
            let key_len = u32_le(bytes, 8)? as usize;
            let sig_len = u32_le(bytes, 12)? as usize;
            let key_start = 16usize;
            let key_end = key_start.checked_add(key_len).ok_or("bad CRX2 header")?;
            let zip_start = key_end.checked_add(sig_len).ok_or("bad CRX2 header")?;
            if zip_start > bytes.len() || key_len == 0 {
                return Err("truncated CRX2 file".into());
            }
            Ok(Crx {
                public_key: Some(bytes[key_start..key_end].to_vec()),
                zip: &bytes[zip_start..],
            })
        }
        3 => {
            let header_len = u32_le(bytes, 8)? as usize;
            let header_start = 12usize;
            let zip_start = header_start.checked_add(header_len).ok_or("bad CRX3 header")?;
            if zip_start > bytes.len() {
                return Err("truncated CRX3 file".into());
            }
            let header = &bytes[header_start..zip_start];
            Ok(Crx { public_key: crx3_public_key(header), zip: &bytes[zip_start..] })
        }
        v => Err(format!("unsupported CRX version {v}")),
    }
}

// --- minimal protobuf reader for the CRX3 header -------------------------------------------
//
// message CrxFileHeader {
//   repeated AsymmetricKeyProof sha256_with_rsa = 2;
//   repeated AsymmetricKeyProof sha256_with_ecdsa = 3;
//   optional bytes signed_header_data = 10000;   // serialized SignedData
// }
// message AsymmetricKeyProof { optional bytes public_key = 1; optional bytes signature = 2; }
// message SignedData { optional bytes crx_id = 1; }   // first 16 bytes of SHA-256(public_key)

fn read_varint(b: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v: u64 = 0;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*pos)?;
        *pos += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Iterates (field_number, length-delimited payload) pairs; skips other wire types.
fn proto_fields(b: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < b.len() {
        let tag = read_varint(b, &mut pos)?;
        let field = tag >> 3;
        match tag & 7 {
            0 => {
                read_varint(b, &mut pos)?;
            }
            1 => pos = pos.checked_add(8)?,
            2 => {
                let len = read_varint(b, &mut pos)? as usize;
                let end = pos.checked_add(len)?;
                out.push((field, b.get(pos..end)?));
                pos = end;
            }
            5 => pos = pos.checked_add(4)?,
            _ => return None,
        }
        if pos > b.len() {
            return None;
        }
    }
    Some(out)
}

fn crx3_public_key(header: &[u8]) -> Option<Vec<u8>> {
    let fields = proto_fields(header)?;
    let mut keys: Vec<&[u8]> = Vec::new();
    let mut crx_id: Option<&[u8]> = None;
    for (num, payload) in &fields {
        match num {
            2 | 3 => {
                if let Some(proof) = proto_fields(payload) {
                    if let Some((_, k)) = proof.iter().find(|(n, _)| *n == 1) {
                        if !k.is_empty() {
                            keys.push(k);
                        }
                    }
                }
            }
            10000 => {
                if let Some(signed) = proto_fields(payload) {
                    crx_id = signed.iter().find(|(n, _)| *n == 1).map(|(_, v)| *v);
                }
            }
            _ => {}
        }
    }
    // The publisher key is the one whose hash matches crx_id (the Web Store also adds its own
    // key to every CRX3, which must not be used for the id).
    if let Some(id) = crx_id {
        if let Some(k) = keys.iter().find(|k| Sha256::digest(k).get(..id.len()) == Some(id)) {
            return Some(k.to_vec());
        }
    }
    keys.first().map(|k| k.to_vec())
}

/// Top-level names that are skipped when unpacking. Chrome refuses to load an unpacked
/// extension containing "_metadata" (reserved name); the others are packaging junk.
pub fn is_skipped_top_level(name: &str) -> bool {
    matches!(name, "_metadata" | "__MACOSX" | ".git")
}

/// Extracts `zip` into `dest` (which must exist), rejecting absolute paths, `..` traversal,
/// symlinks, too many entries and more than `max_total` bytes in total.
pub fn extract_zip(zip: &[u8], dest: &Path, max_total: u64) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip))
        .map_err(|e| format!("invalid zip archive: {e}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err("archive has too many files".into());
    }
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| format!("corrupt zip entry: {e}"))?;
        let raw_name = file.name().to_string();
        // Check both separators: a "..\\" segment is traversal on Windows.
        if raw_name.starts_with('/')
            || raw_name.starts_with('\\')
            || raw_name.contains(':')
            || raw_name.split(['/', '\\']).any(|seg| seg == "..")
        {
            return Err(format!("unsafe path in archive: {raw_name}"));
        }
        let rel = file
            .enclosed_name()
            .ok_or_else(|| format!("unsafe path in archive: {raw_name}"))?;
        if rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            return Err(format!("unsafe path in archive: {raw_name}"));
        }
        let Some(first) = rel.components().next() else { continue };
        if is_skipped_top_level(&first.as_os_str().to_string_lossy()) {
            continue;
        }
        if file.is_symlink() {
            continue;
        }
        let out_path = dest.join(&rel);
        if file.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| format!("cannot create folder: {e}"))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create folder: {e}"))?;
        }
        let remaining = max_total.saturating_sub(total);
        let mut out = std::fs::File::create(&out_path)
            .map_err(|e| format!("cannot write {}: {e}", rel.display()))?;
        // Never trust the header's declared size: count the bytes actually inflated.
        let written = std::io::copy(&mut (&mut file).take(remaining + 1), &mut out)
            .map_err(|e| format!("cannot extract {}: {e}", rel.display()))?;
        total += written;
        if total > max_total {
            return Err(format!(
                "extension is larger than the {} MB limit",
                max_total / (1024 * 1024)
            ));
        }
    }
    Ok(())
}
