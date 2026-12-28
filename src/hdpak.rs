//! Optional HD image pack (`hd.pak`, built by the upscale pipeline). GALs are still decoded from
//! the original archive for everything scripts can observe (sizes, frames, transparency); the pack
//! only supplies a sharper companion bitmap that the renderer uses when it draws above 960×540.
//!
//! Format (little endian): `LMHDPAK1`, u64 index offset, u64 index size, data, UTF-8 JSON index
//! `{"version":1,"scale":"8/3","entries":{key:{"off","len","fmt","w","h"}}}` where `key` is the
//! archive path with `/` separators; frames of multi-frame GALs are `key#f0`, `key#f1`, …
use crate::archive::normalize;
use crate::gal::Bitmap;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

struct Entry {
    offset: u64,
    length: usize,
}

struct Pack {
    file: File,
    entries: HashMap<String, Entry>,
    /// Decoded images with the tick they were last used, evicted least recently used first.
    cache: HashMap<String, (Arc<Bitmap>, u64)>,
    cached_bytes: usize,
    tick: u64,
}

/// Decoded HD images kept in memory (a full-screen 2560x1440 image is 14 MB).
const CACHE_LIMIT: usize = 384 * 1024 * 1024;

static PACK: OnceLock<Mutex<Pack>> = OnceLock::new();

/// Open the pack once for the process. Returns the number of entries.
pub fn open(path: &Path) -> io::Result<usize> {
    let mut file = File::open(path)?;
    let mut header = [0; 24];
    file.read_exact(&mut header)?;
    if &header[..8] != b"LMHDPAK1" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not an LMHDPAK1 file",
        ));
    }
    let offset = u64::from_le_bytes(header[8..16].try_into().unwrap());
    let size = u64::from_le_bytes(header[16..24].try_into().unwrap());
    file.seek(SeekFrom::Start(offset))?;
    let mut index = vec![0; usize::try_from(size).map_err(io::Error::other)?];
    file.read_exact(&mut index)?;
    let entries = parse_index(&index)?;
    let count = entries.len();
    PACK.set(Mutex::new(Pack {
        file,
        entries,
        cache: HashMap::new(),
        cached_bytes: 0,
        tick: 0,
    }))
    .map_err(|_| io::Error::other("the HD pack is already open"))?;
    Ok(count)
}

pub fn is_open() -> bool {
    PACK.get().is_some()
}

fn parse_index(bytes: &[u8]) -> io::Result<HashMap<String, Entry>> {
    let json: serde_json::Value = serde_json::from_slice(bytes).map_err(io::Error::other)?;
    let entries = json
        .get("entries")
        .and_then(|e| e.as_object())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "index without entries"))?;
    let mut map = HashMap::with_capacity(entries.len());
    for (key, value) in entries {
        if value.get("fmt").and_then(|f| f.as_str()) != Some("webp") {
            continue;
        }
        let (Some(offset), Some(length)) = (
            value.get("off").and_then(|v| v.as_u64()),
            value.get("len").and_then(|v| v.as_u64()),
        ) else {
            continue;
        };
        map.insert(
            key_of(key),
            Entry {
                offset,
                length: length as usize,
            },
        );
    }
    Ok(map)
}

fn key_of(path: &str) -> String {
    normalize(path).to_lowercase()
}

/// Decoded HD companion for an archive image (`frame` for multi-frame GALs).
pub fn lookup(path: &str, frame: Option<usize>) -> Option<Arc<Bitmap>> {
    let pack = PACK.get()?;
    let mut pack = pack.lock().ok()?;
    let base = key_of(path);
    let candidates = match frame {
        Some(frame) => vec![format!("{base}#f{frame}")],
        None => vec![base.clone(), format!("{base}#f0")],
    };
    let key = candidates
        .into_iter()
        .find(|k| pack.entries.contains_key(k))?;
    pack.tick += 1;
    let tick = pack.tick;
    if let Some((bitmap, used)) = pack.cache.get_mut(&key) {
        *used = tick;
        return Some(bitmap.clone());
    }
    let entry = &pack.entries[&key];
    let (offset, length) = (entry.offset, entry.length);
    let mut bytes = vec![0; length];
    pack.file.seek(SeekFrom::Start(offset)).ok()?;
    pack.file.read_exact(&mut bytes).ok()?;
    let bitmap = Arc::new(decode_webp(&bytes).ok()?);
    let size = bitmap.rgba.len();
    while pack.cached_bytes + size > CACHE_LIMIT && !pack.cache.is_empty() {
        let oldest = pack
            .cache
            .iter()
            .min_by_key(|(_, (_, used))| *used)
            .map(|(key, _)| key.clone())
            .expect("non-empty cache");
        if let Some((evicted, _)) = pack.cache.remove(&oldest) {
            pack.cached_bytes -= evicted.rgba.len();
        }
    }
    pack.cached_bytes += size;
    pack.cache.insert(key, (bitmap.clone(), tick));
    Some(bitmap)
}

fn decode_webp(bytes: &[u8]) -> io::Result<Bitmap> {
    let mut decoder =
        image_webp::WebPDecoder::new(io::Cursor::new(bytes)).map_err(io::Error::other)?;
    let (width, height) = decoder.dimensions();
    let (width, height) = (width as usize, height as usize);
    let alpha = decoder.has_alpha();
    let mut buffer = vec![0; width * height * if alpha { 4 } else { 3 }];
    decoder.read_image(&mut buffer).map_err(io::Error::other)?;
    let rgba = if alpha {
        buffer
    } else {
        let mut rgba = Vec::with_capacity(width * height * 4);
        for pixel in buffer.chunks_exact(3) {
            rgba.extend_from_slice(pixel);
            rgba.push(255);
        }
        rgba
    };
    let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
    Ok(Bitmap {
        width,
        height,
        rgba,
        opaque,
        hd: None,
    })
}

/// Attach the HD companion of `path` to a bitmap decoded from the archive. The base bitmap's
/// transparency (layer alpha or colour key) is carried over so the HD image never shows pixels
/// the original hides.
pub fn attach(path: &str, frame: Option<usize>, bitmap: &mut Bitmap) {
    let Some(hd) = lookup(path, frame) else {
        return;
    };
    if hd.width < bitmap.width || hd.height < bitmap.height {
        return;
    }
    if bitmap.opaque {
        bitmap.hd = Some(hd);
        return;
    }
    let mut masked = (*hd).clone();
    for y in 0..masked.height {
        let sy = ((y as f32 + 0.5) * bitmap.height as f32 / masked.height as f32 - 0.5)
            .clamp(0.0, (bitmap.height - 1) as f32);
        let (y0, fy) = (sy.floor() as usize, sy.fract());
        let y1 = (y0 + 1).min(bitmap.height - 1);
        for x in 0..masked.width {
            let sx = ((x as f32 + 0.5) * bitmap.width as f32 / masked.width as f32 - 0.5)
                .clamp(0.0, (bitmap.width - 1) as f32);
            let (x0, fx) = (sx.floor() as usize, sx.fract());
            let x1 = (x0 + 1).min(bitmap.width - 1);
            let a = |x: usize, y: usize| f32::from(bitmap.rgba[(y * bitmap.width + x) * 4 + 3]);
            let base = (a(x0, y0) * (1.0 - fx) + a(x1, y0) * fx) * (1.0 - fy)
                + (a(x0, y1) * (1.0 - fx) + a(x1, y1) * fx) * fy;
            let index = (y * masked.width + x) * 4 + 3;
            masked.rgba[index] = masked.rgba[index].min(base.round() as u8);
        }
    }
    masked.opaque = false;
    bitmap.hd = Some(Arc::new(masked));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_separators_and_case() {
        assert_eq!(
            key_of(r"グラフィック\システム\A.gal"),
            key_of("グラフィック/システム/a.gal")
        );
    }

    #[test]
    fn index_keeps_webp_entries() {
        let index = br#"{"version":1,"entries":{"a/b.gal":{"off":24,"len":5,"fmt":"webp","w":2,"h":2},"a/b.gal#text":{"off":29,"len":3,"fmt":"json"}}}"#;
        let map = parse_index(index).unwrap();
        assert_eq!(map.len(), 1);
        assert_eq!(map["a/b.gal"].offset, 24);
    }
}
