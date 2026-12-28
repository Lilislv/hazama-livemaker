//! Grayscale Japanese dialogue masks. Keep device handles on the creating
//! thread and cache only owned, tightly packed coverage bytes across bands.
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock, RwLock},
};
use windows_sys::Win32::Graphics::Gdi::*;

pub(super) struct Mask {
    pub left: i32,
    pub ascent: i32,
    pub width: usize,
    pub height: usize,
    pub fill: Vec<u8>,
    pub edge: Vec<u8>,
}

#[derive(Default)]
struct Masks {
    data: HashMap<(char, i32, usize), Arc<Mask>>,
    bytes: usize,
}

pub(super) fn glyph(ch: char, size: i32, border: usize) -> Option<Arc<Mask>> {
    static CACHE: OnceLock<RwLock<Masks>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = (ch, size, border);
    if let Some(hit) = cache.read().ok()?.data.get(&key) {
        return Some(Arc::clone(hit));
    }
    let mask = Arc::new(rasterize(ch, size, border)?);
    let bytes = mask.fill.len() + mask.edge.len();
    let mut store = cache.write().ok()?;
    if store.bytes + bytes > 16 * 1024 * 1024 || store.data.len() >= 8192 {
        store.data.clear();
        store.bytes = 0;
    }
    if let Some(hit) = store.data.get(&key) {
        return Some(Arc::clone(hit));
    }
    store.bytes += bytes;
    store.data.insert(key, mask.clone());
    Some(mask)
}

// GGO_GRAY8_BITMAP has 65 coverage levels. White-on-black samples of
// the native control show jumps at 8, 24 and 40, with a slope of 3.
fn coverage(v: u8) -> u8 {
    match v {
        0 => 0,
        1..=63 => 3 * v + 14 + ((v + 8) / 16).min(3) * 16,
        _ => 255,
    }
}

fn rasterize(ch: char, size: i32, border: usize) -> Option<Mask> {
    if ch.len_utf16() != 1 || !(1..=512).contains(&size) || border > 8 {
        return None;
    }
    let one = FIXED { value: 1, fract: 0 };
    let matrix = MAT2 {
        eM11: one,
        eM22: one,
        ..Default::default()
    };
    let mut metrics = GLYPHMETRICS::default();
    // SAFETY: this memory DC is private. Both calls use the same selected
    // face and identity matrix. The query sizes the buffer before any write.
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let font = CreateFontW(
            size,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            SHIFTJIS_CHARSET.into(),
            0,
            0,
            ANTIALIASED_QUALITY.into(),
            0,
            windows_sys::core::w!("MS UI Gothic"),
        );
        if font.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, font);
        let result = if old.is_null() {
            None
        } else {
            let mut read = |len, ptr| {
                GetGlyphOutlineW(
                    dc,
                    ch as u32,
                    GGO_GRAY8_BITMAP,
                    &mut metrics,
                    len,
                    ptr,
                    &matrix,
                )
            };
            let len = read(0, std::ptr::null_mut());
            let result = if len > 1024 * 1024 {
                None
            } else {
                let mut buf = vec![0u8; len as usize];
                if len == 0 || read(len, buf.as_mut_ptr().cast()) == len {
                    Some(buf)
                } else {
                    None
                }
            };
            SelectObject(dc, old);
            result
        };
        DeleteObject(font);
        DeleteDC(dc);
        let pixels = result?;
        let width = metrics.gmBlackBoxX as usize;
        let height = metrics.gmBlackBoxY as usize;
        let pitch = width.next_multiple_of(4);
        if pitch.checked_mul(height)? != pixels.len() || (width == 0 && height != 0) {
            return None;
        }
        let stride = width + 2 * border;
        let rows = height + 2 * border;
        let mut fill = vec![0; stride * rows];
        let mut edge = if border > 0 {
            vec![0; fill.len()]
        } else {
            Vec::new()
        };
        for y in 0..height {
            for x in 0..width {
                let a = coverage(pixels[y * pitch + x]);
                if a == 0 {
                    continue;
                }
                fill[(y + border) * stride + x + border] = a;
                if border > 0 {
                    // Expand once at rasterization time. Repeated blending
                    // at overlaps would make translucent outlines opaque.
                    for row in y..=y + 2 * border {
                        let start = row * stride + x;
                        for sample in &mut edge[start..=start + 2 * border] {
                            *sample = (*sample).max(a);
                        }
                    }
                }
            }
        }
        Some(Mask {
            left: metrics.gmptGlyphOrigin.x - border as i32,
            ascent: metrics.gmptGlyphOrigin.y + border as i32,
            width: stride,
            height: rows,
            fill,
            edge,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_matches_the_native_antialiasing_steps() {
        assert_eq!(
            [0, 1, 7, 8, 23, 24, 39, 40, 63, 64].map(coverage),
            [0, 17, 35, 54, 99, 118, 163, 182, 251, 255]
        );
        assert!((1..=64).all(|n| coverage(n) > coverage(n - 1)));
    }

    #[test]
    fn cached_outline_extends_the_same_glyph_in_sd_and_hd() {
        for (size, pad) in [(30, 1), (60, 2), (80, 3)] {
            let bare = glyph('A', size, 0).unwrap();
            let mask = glyph('A', size, pad).unwrap();
            assert!(Arc::ptr_eq(&mask, &glyph('A', size, pad).unwrap()));
            assert!(!bare.fill.is_empty() && bare.edge.is_empty());
            assert_eq!(mask.left, bare.left - pad as i32);
            assert_eq!(mask.ascent, bare.ascent + pad as i32);
            assert_eq!(mask.width, bare.width + 2 * pad);
            assert_eq!(mask.height, bare.height + 2 * pad);
            assert_eq!(mask.fill.len(), mask.edge.len());
            for y in 0..bare.height {
                let i = (y + pad) * mask.width + pad;
                let row = &bare.fill[y * bare.width..][..bare.width];
                assert_eq!(&mask.fill[i..][..bare.width], row);
            }
            assert!(mask.edge.iter().zip(&mask.fill).all(|(e, f)| e >= f));
            assert!(
                mask.edge
                    .iter()
                    .zip(&mask.fill)
                    .any(|(&e, &f)| e > 0 && f == 0)
            );
        }
        assert!(glyph('🌕', 30, 0).is_none());
    }
}
