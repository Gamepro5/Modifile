//! A profile's own picture: chosen by its author, carried inside a `.mfpack`.
//!
//! Stored as the bytes given, beside the profile, and only ever one of the
//! formats every window can draw. The type is sniffed from the bytes, so a
//! file renamed on its way through a chat client still works and a file that
//! merely claims to be an image is refused.

use std::path::Path;

use crate::error::{Context, Error, Result};
use crate::paths::Paths;
use crate::profile::ProfileId;

/// Larger than any sensible icon; small enough that a pack stays a pack.
pub const MAX_ICON_BYTES: usize = 4 * 1024 * 1024;

/// The image type of these bytes, if they are one Modifile accepts.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// The file extension to store an icon under inside a `.mfpack`.
pub fn extension(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => "png",
    }
}

/// Check bytes are an icon Modifile will keep.
pub fn validate(bytes: &[u8]) -> Result<&'static str> {
    if bytes.len() > MAX_ICON_BYTES {
        return Err(Error::other(format!(
            "that image is {} — an icon must be under {}",
            crate::format_bytes(bytes.len() as u64),
            crate::format_bytes(MAX_ICON_BYTES as u64)
        )));
    }
    sniff(bytes).ok_or_else(|| Error::other("an icon must be a PNG, JPEG or WebP image"))
}

/// Give a profile an icon, from bytes.
pub fn set(paths: &Paths, id: &ProfileId, bytes: &[u8]) -> Result<()> {
    validate(bytes)?;
    crate::paths::write_atomic(&paths.profile_icon(id), bytes)
}

/// Give a profile an icon, from an image file.
pub fn set_from_file(paths: &Paths, id: &ProfileId, file: &Path) -> Result<()> {
    let bytes = std::fs::read(file).ctx(format!("reading {}", file.display()))?;
    set(paths, id, &bytes)
}

/// Take a profile's icon away.
pub fn clear(paths: &Paths, id: &ProfileId) {
    std::fs::remove_file(paths.profile_icon(id)).ok();
}

/// A profile's icon and its type, when it has a valid one.
pub fn read(paths: &Paths, id: &ProfileId) -> Option<(Vec<u8>, &'static str)> {
    let bytes = std::fs::read(paths.profile_icon(id)).ok()?;
    let mime = validate(&bytes).ok()?;
    Some((bytes, mime))
}

/// A profile's icon as a `data:` URL, for a window to draw without a file
/// server.
pub fn data_url(paths: &Paths, id: &ProfileId) -> Option<String> {
    let (bytes, mime) = read(paths, id)?;
    Some(format!("data:{mime};base64,{}", crate::share::base64_encode(&bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_images_are_icons() {
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0];
        assert_eq!(sniff(&png), Some("image/png"));
        assert_eq!(sniff(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff(b"<svg xmlns=..."), None, "svg can carry script; refused");
        assert!(validate(&vec![0u8; MAX_ICON_BYTES + 1]).is_err());
    }
}
