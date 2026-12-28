//! The global Status103 table of a LiveMaker save: progress and settings shared by all slots.
//! The original `save.dat` is only read. The port writes the same layout to its own file.
use crate::read::{byte, bytes, count, invalid, string, take, u32_le};
use crate::value::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::Path;

/// Keep one complete previous generation per file. Only called for files owned
/// by the port. Both renames stay on the same volume as the destination.
pub(crate) fn replace_port_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::fs;
    let dir = path
        .parent()
        .ok_or_else(|| invalid("missing save directory"))?;
    let name = path
        .file_name()
        .ok_or_else(|| invalid("missing save file name"))?;
    fs::create_dir_all(dir)?;
    let temporary = path.with_added_extension("tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    if path.try_exists()? {
        let backups = dir.join("backups");
        fs::create_dir_all(&backups)?;
        let previous = backups.join(name);
        let staging = previous.with_added_extension("tmp");
        fs::copy(path, &staging)?;
        fs::rename(staging, previous)?;
    }
    fs::rename(temporary, path)
}

/// Status103 stores parallel arrays of TextIns instruction indices and page ordinals.
/// Keep the trailing engine bookmark opaque when rewriting this table.
#[derive(Clone, Default)]
pub(crate) struct ReadMarks {
    pages: BTreeMap<String, BTreeSet<(u32, u32)>>,
    bookmark: Vec<u8>,
}

impl ReadMarks {
    pub fn parse(mut input: &[u8]) -> io::Result<Self> {
        if input.is_empty() {
            return Ok(Self::default());
        }
        let mut pages = BTreeMap::new();
        for _ in 0..count(&mut input, 8)? {
            let page = crate::archive::normalize(&string(&mut input)?);
            let n = count(&mut input, 8)?;
            let instructions = (0..n)
                .map(|_| u32_le(&mut input))
                .collect::<io::Result<Vec<_>>>()?;
            let ordinals = (0..n)
                .map(|_| u32_le(&mut input))
                .collect::<io::Result<Vec<_>>>()?;
            pages
                .entry(page)
                .or_insert_with(BTreeSet::new)
                .extend(instructions.into_iter().zip(ordinals));
        }
        Ok(Self {
            pages,
            bookmark: input.to_vec(),
        })
    }

    pub fn contains(&self, page: &str, instruction: u32, ordinal: u32) -> bool {
        self.pages
            .get(&crate::archive::normalize(page))
            .is_some_and(|s| s.contains(&(instruction, ordinal)))
    }

    pub fn insert(&mut self, page: &str, instruction: u32, ordinal: u32) {
        self.pages
            .entry(crate::archive::normalize(page))
            .or_default()
            .insert((instruction, ordinal));
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = (self.pages.len() as u32).to_le_bytes().to_vec();
        for (page, marks) in &self.pages {
            put_string(&mut out, page);
            out.extend((marks.len() as u32).to_le_bytes());
            for (index, _) in marks {
                out.extend(index.to_le_bytes());
            }
            for (_, ordinal) in marks {
                out.extend(ordinal.to_le_bytes());
            }
        }
        out.extend(&self.bookmark);
        out
    }
}

const MAGIC: &[u8; 9] = b"Status103";
/// Scope and bounds bytes the original writes after every status variable.
const VARIABLE_TAIL: [u8; 7] = [1, 0, 0xff, 0xff, 0xff, 0xff, 0];

pub(crate) struct Status {
    pub variables: Vec<(String, Value)>,
    /// Opaque data after the variables (read-text marks). Kept so a rewrite loses nothing.
    pub tail: Vec<u8>,
}

pub(crate) fn parse(mut input: &[u8]) -> io::Result<Status> {
    if take(&mut input, 9)? != MAGIC {
        return Err(invalid("unsupported LiveMaker status version"));
    }
    let mut variables = Vec::new();
    for _ in 0..count(&mut input, 20)? {
        let kind = byte(&mut input)?;
        let name = string(&mut input)?;
        let rank = count(&mut input, 4)?;
        if rank > 8 {
            return Err(invalid("too many dimensions in a saved variable"));
        }
        let shape: Vec<usize> = (0..rank)
            .map(|_| u32_le(&mut input).map(|n| n as usize))
            .collect::<io::Result<_>>()?;
        let capacity = shape
            .iter()
            .try_fold(1usize, |a, &b| a.checked_mul(b).filter(|&n| n <= 1_000_000));
        let size = count(&mut input, 1)?;
        if capacity != Some(size) || size > 1_000_000 || shape.iter().any(|&n| n > 1_000_000) {
            return Err(invalid("invalid saved variable dimensions"));
        }
        let data: Vec<_> = (0..size)
            .map(|_| match kind {
                0 | 4 => string(&mut input).map(Value::Text),
                1 => Ok(Value::Integer(i32::from_le_bytes(bytes(&mut input)?))),
                2 => Ok(Value::Extended(bytes(&mut input)?)),
                3 => Ok(Value::Flag(byte(&mut input)?)),
                _ => Err(invalid(format!("unknown saved variable type {kind}"))),
            })
            .collect::<io::Result<_>>()?;
        let value = reshape(&shape, &mut data.into_iter());
        take(&mut input, 7)?; // Variable flags and bounds.
        variables.push((name, value));
    }
    Ok(Status {
        variables,
        tail: input.to_vec(),
    })
}

fn reshape(shape: &[usize], data: &mut impl Iterator<Item = Value>) -> Value {
    match shape.split_first() {
        Some((&len, tail)) => Value::Array((0..len).map(|_| reshape(tail, data)).collect()),
        None => data.next().expect("validated dimensions"),
    }
}

/// Write variables in the original Status103 layout, followed by `tail`.
pub(crate) fn encode<'a>(
    variables: impl IntoIterator<Item = (&'a str, &'a Value)>,
    tail: &[u8],
) -> Vec<u8> {
    let mut entries = Vec::new();
    for (name, value) in variables {
        let mut shape = Vec::new();
        let mut scalars = Vec::new();
        flatten(value, 0, &mut shape, &mut scalars);
        let kind = match scalars.first() {
            Some(Value::Integer(_)) | None => 1,
            Some(Value::Extended(_) | Value::Real(_)) => 2,
            Some(Value::Flag(_)) => 3,
            Some(_) => 4,
        };
        entries.push((name, kind, shape, scalars));
    }
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (name, kind, shape, scalars) in entries {
        out.push(kind);
        put_string(&mut out, name);
        out.extend_from_slice(&(shape.len() as u32).to_le_bytes());
        for len in &shape {
            out.extend_from_slice(&(*len as u32).to_le_bytes());
        }
        out.extend_from_slice(&(scalars.len() as u32).to_le_bytes());
        for scalar in scalars {
            match kind {
                1 => out.extend_from_slice(&scalar.number().unwrap_or(0).to_le_bytes()),
                2 => out.extend_from_slice(&extended(scalar)),
                3 => out.push(u8::from(scalar.number().unwrap_or(0) != 0)),
                _ => put_string(&mut out, &text(scalar)),
            }
        }
        out.extend_from_slice(&VARIABLE_TAIL);
    }
    out.extend_from_slice(tail);
    out
}

/// Arrays must be rectangular; the first element at each depth gives that dimension.
fn flatten(value: &Value, depth: usize, shape: &mut Vec<usize>, out: &mut Vec<Value>) {
    match value {
        Value::Array(values) => {
            if shape.len() == depth {
                shape.push(values.len());
            }
            for value in values.iter() {
                flatten(value, depth + 1, shape, out);
            }
        }
        Value::Lines(lines) => {
            if shape.len() == depth {
                shape.push(lines.len());
            }
            out.extend(lines.iter().cloned().map(Value::Text));
        }
        scalar => out.push(scalar.clone()),
    }
}

fn text(value: Value) -> String {
    match value {
        Value::Text(text) => text,
        Value::Real(n) => n.to_string(),
        other => other.number().unwrap_or(0).to_string(),
    }
}

fn extended(value: Value) -> [u8; 10] {
    if let Value::Extended(bytes) = value {
        return bytes;
    }
    let real = value.real().unwrap_or(0.0);
    let mut bytes = [0; 10];
    if real == 0.0 || !real.is_finite() {
        return bytes;
    }
    let sign = if real < 0.0 { 0x8000u16 } else { 0 };
    let magnitude = real.abs();
    let exponent = magnitude.log2().floor() as i32;
    let mantissa = (magnitude / 2f64.powi(exponent) * (1u64 << 63) as f64) as u64;
    bytes[..8].copy_from_slice(&mantissa.to_le_bytes());
    bytes[8..].copy_from_slice(&(((exponent + 16383) as u16) | sign).to_le_bytes());
    bytes
}

fn put_string(out: &mut Vec<u8>, text: &str) {
    let encoded = encoding_rs::SHIFT_JIS.encode(text).0;
    out.extend_from_slice(&(encoded.len() as u32).to_le_bytes());
    out.extend_from_slice(&encoded);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_saves_keeps_the_previous_generation_and_survives_backup_failure() {
        let dir = std::env::temp_dir().join(format!(
            "hazama-backup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("slot1.dat");
        let backup = dir.join("backups/slot1.dat");
        replace_port_file(&path, b"first").unwrap();
        assert!(!backup.exists());
        replace_port_file(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), b"first");
        replace_port_file(&path, b"third").unwrap();
        assert_eq!(std::fs::read(&backup).unwrap(), b"second");
        std::fs::create_dir(backup.with_added_extension("tmp")).unwrap();
        assert!(replace_port_file(&path, b"failed").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"third");
        assert_eq!(std::fs::read(&backup).unwrap(), b"second");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn read_marks_round_trip_parallel_arrays_and_preserve_bookmark() {
        let mut original = 1u32.to_le_bytes().to_vec();
        put_string(&mut original, "000001DB.lsb");
        original.extend(3u32.to_le_bytes());
        for n in [11u32, 15, 15, 0, 1, 2] {
            original.extend(n.to_le_bytes());
        }
        original.extend(b"bookmark");
        let mut marks = ReadMarks::parse(&original).unwrap();
        assert!(marks.contains("000001DB.lsb", 15, 1));
        assert!(!marks.contains("000001DB.lsb", 15, 0));
        marks.insert("000001DB.lsb", 15, 0);
        let encoded = marks.encode();
        assert!(encoded.ends_with(b"bookmark"));
        let restored = ReadMarks::parse(&encoded).unwrap();
        for i in 0..=2 {
            assert!(restored.contains("000001DB.lsb", 15, i));
        }
        assert!(ReadMarks::parse(&original[..original.len() - 12]).is_err());
    }
    use std::collections::HashMap;

    #[test]
    fn status_round_trips_scalars_arrays_and_tail() {
        let flags = Value::Array(vec![Value::Flag(1), Value::Flag(0), Value::Flag(1)].into());
        let grid = Value::Array(
            vec![
                Value::Array(vec![Value::Integer(1), Value::Integer(2)].into()),
                Value::Array(vec![Value::Integer(3), Value::Integer(4)].into()),
            ]
            .into(),
        );
        let real = Value::Real(1.5);
        let text = Value::Text("新村".into());
        let bytes = encode(
            [
                ("ロック", &flags),
                ("表", &grid),
                ("実数", &real),
                ("名前", &text),
            ],
            b"marks",
        );
        let status = parse(&bytes).unwrap();
        assert_eq!(status.tail, b"marks");
        let map: HashMap<_, _> = status.variables.into_iter().collect();
        assert_eq!(map["ロック"], flags);
        assert_eq!(map["表"], grid);
        assert_eq!(map["名前"], text);
        assert_eq!(map["実数"].real(), Some(1.5));
    }
}
