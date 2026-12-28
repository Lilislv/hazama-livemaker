//! Sample-clock duration for the game's Vorbis sounds (no external process needed).
pub(crate) fn duration_ms(bytes: &[u8]) -> Option<u32> {
    let mut offset = 0;
    let mut rate = None;
    let mut serial = None;
    let mut samples = 0;
    while offset < bytes.len() {
        let header = bytes.get(offset..offset + 27)?;
        if &header[..4] != b"OggS" || header[4] != 0 {
            return None;
        }
        let stream = u32::from_le_bytes(header[14..18].try_into().ok()?);
        let segments = bytes.get(offset + 27..offset + 27 + usize::from(header[26]))?;
        let size: usize = segments.iter().map(|&n| usize::from(n)).sum();
        let start = offset + 27 + segments.len();
        let body = bytes.get(start..start + size)?;
        if body.starts_with(b"\x01vorbis") && body.len() >= 16 {
            if serial.is_some() && serial != Some(stream) {
                return None; // Chained streams need separate sample clocks.
            }
            serial = Some(stream);
            rate = Some(u32::from_le_bytes(body[12..16].try_into().ok()?));
        }
        let granule = u64::from_le_bytes(header[6..14].try_into().ok()?);
        if serial == Some(stream) && granule != u64::MAX {
            samples = samples.max(granule);
        }
        offset = start + size;
    }
    let rate = rate.filter(|&n| n != 0)?;
    u32::try_from(samples.checked_mul(1000)?.div_ceil(u64::from(rate))).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(body: &[u8], samples: u64) -> Vec<u8> {
        let mut bytes = vec![0; 28];
        bytes[..4].copy_from_slice(b"OggS");
        bytes[6..14].copy_from_slice(&samples.to_le_bytes());
        bytes[26] = 1;
        bytes[27] = body.len() as u8;
        bytes.extend(body);
        bytes
    }

    #[test]
    fn vorbis_sample_clock_and_truncation() {
        let mut identification = b"\x01vorbis\0\0\0\0\x02".to_vec();
        identification.extend(44_100u32.to_le_bytes());
        let mut bytes = page(&identification, 0);
        bytes.extend(page(&[0], 88_201));
        assert_eq!(duration_ms(&bytes), Some(2001));
        bytes.pop();
        assert_eq!(duration_ms(&bytes), None);
        assert_eq!(duration_ms(b"not ogg"), None);
    }
}
