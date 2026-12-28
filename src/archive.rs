//! Read-only LiveMaker 3 VFF archive, standalone or appended to an executable.
use crate::read::{bytes, cp932, invalid, u32_le};
use flate2::read::ZlibDecoder;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const MAX_ENTRIES: usize = 1_000_000;
const MAX_NAME: usize = 4096;
const MAX_ENTRY: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub stored_size: u64,
    offset: u64,
    encoding: u8,
}

pub struct Archive<R> {
    reader: R,
    base: u64,
    version: u32,
    entries: Vec<Entry>,
    names: HashMap<String, usize>,
}

impl Archive<BufReader<File>> {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::read_index(BufReader::new(File::open(path)?))
    }
}

impl<R: Read + Seek> Archive<R> {
    pub fn read_index(mut reader: R) -> io::Result<Self> {
        let size = reader.seek(SeekFrom::End(0))?;
        reader.rewind()?;
        let (base, end) = match &bytes::<2>(&mut reader)? {
            b"MZ" if size >= 6 => {
                reader.seek(SeekFrom::End(-6))?;
                let base = u64::from(u32_le(&mut reader)?);
                if &bytes::<2>(&mut reader)? != b"lv" || base >= size - 6 {
                    return Err(invalid("missing or invalid LiveMaker EXE trailer"));
                }
                (base, size - 6)
            }
            b"vf" => (0, size),
            _ => return Err(invalid("unrecognized LiveMaker archive signature")),
        };
        reader.seek(SeekFrom::Start(base))?;
        if &bytes::<2>(&mut reader)? != b"vf" {
            return Err(invalid("LiveMaker trailer does not point to a VFF archive"));
        }
        let version = u32_le(&mut reader)?;
        if !(100..=102).contains(&version) {
            return Err(invalid(format!("unsupported VFF version {version}")));
        }
        let count = u32_le(&mut reader)? as usize;
        if count > MAX_ENTRIES || count as u64 > (end - base) / 18 {
            return Err(invalid("invalid VFF directory size"));
        }
        let mut names = Vec::with_capacity(count);
        let mut name_words = DirectoryWords(0);
        for _ in 0..count {
            let length = u32_le(&mut reader)? as usize;
            if length == 0 || length > MAX_NAME {
                return Err(invalid("invalid VFF path length"));
            }
            let mut encoded = vec![0; length];
            reader.read_exact(&mut encoded)?;
            for value in &mut encoded {
                *value ^= name_words.next() as u8;
            }
            let name = normalize(&cp932(&encoded)?);
            if name.contains('\0') {
                return Err(invalid("VFF path contains a null byte"));
            }
            names.push(name);
        }
        let mut low_words = DirectoryWords(0);
        let mut high_words = DirectoryWords(0);
        let mut offsets = Vec::with_capacity(count + 1);
        for _ in 0..=count {
            let low = u32_le(&mut reader)? ^ low_words.next();
            let high = if version >= 101 {
                (u32_le(&mut reader)? ^ high_words.next()) >> 31
            } else {
                // Version 100 stores a zero high word in the same directory layout.
                u32_le(&mut reader)?;
                0
            };
            offsets.push((u64::from(high) << 32) | u64::from(low));
        }
        let mut encodings = vec![0; count];
        reader.read_exact(&mut encodings)?;
        reader.seek(SeekFrom::Current(count as i64 * 9))?;
        let metadata_end = reader.stream_position()? - base;
        let archive_size = end - base;
        if offsets[0] < metadata_end || offsets[count] > archive_size {
            return Err(invalid("VFF entry offsets extend outside the data region"));
        }
        let mut lookup = HashMap::with_capacity(count);
        let mut entries = Vec::with_capacity(count);
        for (index, name) in names.into_iter().enumerate() {
            let offset = offsets[index];
            let stored_size = offsets[index + 1]
                .checked_sub(offset)
                .ok_or_else(|| invalid("VFF offsets are not ordered"))?;
            lookup.insert(name.to_ascii_lowercase(), index);
            entries.push(Entry {
                name,
                stored_size,
                offset,
                encoding: encodings[index],
            });
        }
        Ok(Self {
            reader,
            base,
            version,
            entries,
            names: lookup,
        })
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        let key = normalize(name);
        let lookup_key = key.to_ascii_lowercase();
        let entry = self
            .names
            .get(&lookup_key)
            .map(|index| &self.entries[*index])
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{key} is not in the archive"),
                )
            })?;
        let size = u32::try_from(entry.stored_size)
            .map_err(|_| invalid("VFF entry is too large"))? as usize;
        if size > MAX_ENTRY {
            return Err(invalid("VFF entry exceeds the decoding budget"));
        }
        self.reader
            .seek(SeekFrom::Start(self.base + entry.offset))?;
        let mut stored = vec![0; size];
        self.reader.read_exact(&mut stored)?;
        let mut decoded = match entry.encoding {
            0 | 1 => stored,
            2 | 3 => unshuffle(&stored)?,
            code => return Err(invalid(format!("unsupported VFF entry encoding {code}"))),
        };
        if matches!(entry.encoding, 0 | 3) {
            let mut decompressed = Vec::new();
            ZlibDecoder::new(decoded.as_slice())
                .take(MAX_ENTRY as u64 + 1)
                .read_to_end(&mut decompressed)?;
            if decompressed.len() > MAX_ENTRY {
                return Err(invalid("expanded VFF entry exceeds the decoding budget"));
            }
            decoded = decompressed;
        }
        Ok(decoded)
    }
}

pub fn normalize(path: &str) -> String {
    let mut normalized = String::with_capacity(path.len());
    let mut prev_slash = false;
    for ch in path.chars() {
        if ch == '\\' || ch == '/' {
            if !prev_slash {
                normalized.push('/');
                prev_slash = true;
            }
        } else {
            normalized.push(ch);
            prev_slash = false;
        }
    }
    normalized
}

struct DirectoryWords(u32);

impl DirectoryWords {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(5).wrapping_add(0x75d6_ee39);
        self.0
    }
}

struct ShuffleWords([u32; 5]);

impl ShuffleWords {
    fn new(mut seed: u32) -> Self {
        if seed == 0 {
            seed = u32::MAX;
        }
        let mut state = [0; 5];
        for word in &mut state {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *word = seed;
        }
        let mut result = Self(state);
        for _ in 0..19 {
            result.next();
        }
        result
    }

    fn next(&mut self) -> u32 {
        let [a, b, c, d, carry] = self.0.map(u64::from);
        let word = a * 0x13fb + b * 0x06f0 + c * 0x05d4 + d * 0x7dd4_ffc7 + carry;
        self.0 = [
            word as u32,
            a as u32,
            b as u32,
            c as u32,
            (word >> 32) as u32,
        ];
        word as u32
    }
}

fn unshuffle(mut encoded: &[u8]) -> io::Result<Vec<u8>> {
    if encoded.len() < 8 {
        return Ok(encoded.to_vec());
    }
    let stride = u32_le(&mut encoded)? as usize;
    let seed = u32_le(&mut encoded)? ^ 0xf8ea;
    if stride == 0 || stride > i32::MAX as usize {
        return Err(invalid("invalid VFF shuffle stride"));
    }
    let count = encoded.len().div_ceil(stride);
    if count <= 1 {
        return Ok(encoded.to_vec());
    }
    if count > MAX_ENTRIES {
        return Err(invalid("VFF shuffle index exceeds the decoding budget"));
    }
    let mut source_by_destination = vec![0; count];
    let mut available: Vec<usize> = (0..=count).map(|i| i & i.wrapping_neg()).collect();
    let mut random = ShuffleWords::new(seed);
    for source in 0..count {
        let remaining = count - source;
        let rank = if remaining == 1 {
            0
        } else {
            ((u64::from(random.next()) * (remaining as u64 - 1)) >> 32) as usize
        };
        let destination = remove_rank(&mut available, rank);
        source_by_destination[destination] = source;
    }
    let mut decoded = Vec::with_capacity(encoded.len());
    for source in source_by_destination {
        let offset = source * stride;
        decoded.extend_from_slice(&encoded[offset..encoded.len().min(offset + stride)]);
    }
    Ok(decoded)
}

// Each Fenwick node counts the available slots in its covered range.
fn remove_rank(tree: &mut [usize], mut rank: usize) -> usize {
    let count = tree.len() - 1;
    let mut bit = 1 << count.ilog2();
    let mut index = 0;
    while bit != 0 {
        let next = index + bit;
        if next <= count && tree[next] <= rank {
            rank -= tree[next];
            index = next;
        }
        bit >>= 1;
    }
    let mut node = index + 1;
    while node <= count {
        tree[node] -= 1;
        node += node & node.wrapping_neg();
    }
    index
}

#[cfg(test)]
mod tests {
    use super::{Archive, normalize};
    use std::io::Cursor;

    #[test]
    fn normalize_collapses_repeated_slashes_and_backslashes() {
        assert_eq!(
            normalize(r"グラフィック\\背景\\中央公園素材\中央公園前ワード用.gal"),
            "グラフィック/背景/中央公園素材/中央公園前ワード用.gal"
        );
        assert_eq!(normalize("a///b\\\\/c"), "a/b/c");
    }

    #[test]
    fn lookup_matches_ascii_case_insensitively() {
        let entry_name = b"rrr91/0.gal";
        let payload = b"ok";
        let mut vff = b"vf".to_vec();
        vff.extend_from_slice(&100u32.to_le_bytes());
        vff.extend_from_slice(&1u32.to_le_bytes());
        let mut dw = 0u32;
        let mut next = || {
            dw = dw.wrapping_mul(5).wrapping_add(0x75d6_ee39);
            dw
        };
        vff.extend_from_slice(&(entry_name.len() as u32).to_le_bytes());
        for &b in entry_name {
            vff.push(b ^ (next() as u8));
        }
        let meta_end = (2 + 4 + 4 + 4 + entry_name.len() + 16 + 1 + 9) as u32;
        let mut lw = 0u32;
        let mut next_low = || {
            lw = lw.wrapping_mul(5).wrapping_add(0x75d6_ee39);
            lw
        };
        vff.extend_from_slice(&(meta_end ^ next_low()).to_le_bytes());
        vff.extend_from_slice(&0u32.to_le_bytes());
        vff.extend_from_slice(&((meta_end + payload.len() as u32) ^ next_low()).to_le_bytes());
        vff.extend_from_slice(&0u32.to_le_bytes());
        vff.push(1);
        vff.extend_from_slice(&[0u8; 9]);
        vff.extend_from_slice(payload);

        let mut archive = Archive::read_index(Cursor::new(vff)).unwrap();
        assert_eq!(archive.read(r"RRR91\0.GAL").unwrap(), b"ok");
        assert_eq!(archive.read("rrr91/0.gal").unwrap(), b"ok");
    }
}
