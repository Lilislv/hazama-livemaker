//! Read-only decoding of LiveMaker 202 VM snapshots. No original file is ever written.
use crate::{
    read::{byte, bytes, invalid, string, take, u32_le},
    value::Value,
};
use std::{
    collections::{BTreeMap, HashMap},
    io,
};
#[path = "original_save_schema.rs"]
mod schema;
type Fields = BTreeMap<u16, Value>;
#[derive(Default)]
pub(crate) struct Frame {
    pub page: String,
    pub index: u32,
    pub sender: String,
    pub parameters: Vec<Value>,
    pub state: Vec<u8>,
    pub active: bool,
}
pub(crate) struct TextState {
    pub page: String,
    pub index: u32,
    pub ordinal: u32,
    pub bytes: Vec<u8>,
}
pub(crate) struct Object {
    pub kind: u8,
    pub fields: BTreeMap<usize, Value>,
    pub frame: u32,
    pub text: Option<TextState>,
}
pub(crate) struct Snapshot {
    pub page: String,
    pub index: u32,
    pub frame: Frame,
    pub returns: Vec<Frame>,
    pub variables: HashMap<String, Value>,
    pub objects: Vec<Object>,
}
struct Decoder<'a, F> {
    input: &'a [u8],
    load: F,
    objects: Vec<Object>,
    depth: usize,
}
impl<F: FnMut(&str) -> io::Result<Vec<u8>>> Decoder<'_, F> {
    fn count(&mut self) -> io::Result<usize> {
        let n = u32_le(&mut self.input)? as usize;
        if n > self.input.len() || n > 1_000_000 {
            return Err(invalid("original save count exceeds payload"));
        }
        Ok(n)
    }
    fn strings(&mut self) -> io::Result<Vec<String>> {
        (0..self.count()?)
            .map(|_| string(&mut self.input))
            .collect()
    }
    fn fields(&mut self, spec: &[(u16, u8)], out: &mut Fields) -> io::Result<()> {
        for &(key, width) in spec {
            let value = match width {
                0 => Value::Text(string(&mut self.input)?),
                1 => Value::Integer(i32::from(byte(&mut self.input)?)),
                4 => Value::Integer(i32::from_le_bytes(bytes(&mut self.input)?)),
                10 => Value::Extended(bytes(&mut self.input)?),
                _ => {
                    take(&mut self.input, width as usize)?;
                    continue;
                }
            };
            out.insert(key, value);
        }
        Ok(())
    }
    fn words(&mut self) -> io::Result<Vec<(String, u32)>> {
        let mut sources = Vec::new();
        for _ in 0..self.count()? {
            let page = string(&mut self.input)?;
            let index = u32_le(&mut self.input)?;
            take(&mut self.input, 12)?;
            string(&mut self.input)?;
            sources.push((page, index));
        }
        take(&mut self.input, 4)?;
        Ok(sources)
    }
    fn layout(&mut self) -> io::Result<()> {
        for _ in 0..self.count()? {
            string(&mut self.input)?;
            take(&mut self.input, 16)?;
        }
        string(&mut self.input)?;
        take(&mut self.input, 16)?;
        string(&mut self.input)?;
        take(&mut self.input, 36)?;
        for _ in 0..self.count()? {
            self.words()?;
        }
        string(&mut self.input)?;
        take(&mut self.input, 8)?;
        Ok(())
    }
    fn typed(&mut self, kind: u8) -> io::Result<Value> {
        let rank = self.count()?;
        if rank > 8 {
            return Err(invalid("original variable rank"));
        }
        let shape = (0..rank)
            .map(|_| u32_le(&mut self.input).map(|n| n as usize))
            .collect::<io::Result<Vec<_>>>()?;
        if kind == 0 {
            let name = string(&mut self.input)?;
            string(&mut self.input)?;
            take(&mut self.input, 5)?;
            return Ok(Value::Text(name));
        }
        let n = self.count()?;
        let capacity = shape.iter().try_fold(1usize, |a, &b| a.checked_mul(b));
        if capacity != Some(n) {
            return Err(invalid("original variable dimensions"));
        }
        let values = (0..n)
            .map(|_| match kind {
                1 => Ok(Value::Integer(i32::from_le_bytes(bytes(&mut self.input)?))),
                2 => Ok(Value::Extended(bytes(&mut self.input)?)),
                3 => Ok(Value::Flag(byte(&mut self.input)?)),
                4 => string(&mut self.input).map(Value::Text),
                _ => Err(invalid("original variable type")),
            })
            .collect::<io::Result<Vec<_>>>()?;
        fn reshape(shape: &[usize], v: &mut impl Iterator<Item = Value>) -> Value {
            match shape.split_first() {
                Some((&n, tail)) => Value::Array((0..n).map(|_| reshape(tail, v)).collect()),
                None => v.next().expect("validated shape"),
            }
        }
        Ok(reshape(&shape, &mut values.into_iter()))
    }
    fn frame(&mut self) -> io::Result<Frame> {
        let page = string(&mut self.input)?;
        let index = u32_le(&mut self.input)?;
        byte(&mut self.input)?;
        let active = byte(&mut self.input)? != 0;
        u32_le(&mut self.input)?;
        let parameters = self.strings()?.into_iter().map(Value::Text).collect();
        let sender = string(&mut self.input)?;
        let n = self.count()?;
        let state = take(&mut self.input, n)?.to_vec();
        let kind = byte(&mut self.input)?;
        if kind != 0 {
            self.typed(kind)?;
        }
        Ok(Frame {
            page,
            index,
            sender,
            parameters,
            state,
            active,
        })
    }
    fn object(&mut self, kind: u8, parent: &str) -> io::Result<()> {
        self.depth += 1;
        if self.depth > 128 || self.objects.len() > 10000 {
            return Err(invalid("original scene nesting"));
        }
        let mut raw = Fields::new();
        self.fields(schema::OBJECT, &mut raw)?;
        let name = text(&raw, 8).to_owned();
        if name.is_empty() {
            return Err(invalid("original component name"));
        }
        let order = self.objects.len();
        self.objects.push(Object {
            kind,
            fields: BTreeMap::new(),
            frame: 0,
            text: None,
        });
        if ![15, 17, 26].contains(&kind) {
            self.fields(schema::CONTROL, &mut raw)?;
            for _ in 0..self.count()? {
                let ty = byte(&mut self.input)?;
                self.object(ty, &name)?;
            }
        }
        let mut playback = None;
        let mut font = Fields::new();
        match kind {
            0 => {}
            2 => self.fields(schema::BOX, &mut raw)?,
            4 => self.fields(schema::CINEMA, &mut raw)?,
            8 => {
                self.fields(schema::IMAGE, &mut raw)?;
                self.fields(&[(344, 4), (348, 4), (352, 4), (356, 1)], &mut raw)?;
                if self.count()? != 0 {
                    return Err(invalid("saved image expressions are not supported"));
                }
                self.fields(schema::IMAGES, &mut raw)?;
            }
            9 => self.fields(schema::CAPTION, &mut raw)?,
            13 => {
                self.fields(&[(0, 4), (17, 4), (19, 4), (16, 0)], &mut font)?;
                take(
                    &mut self.input,
                    4 * 5 + 1 + 4 * 5 + 1 + 8 + 4 + 1 + 4 * 3 + 1,
                )?;
                let n = self.count()?;
                for _ in 0..n {
                    string(&mut self.input)?;
                }
                take(
                    &mut self.input,
                    n.checked_mul(16)
                        .ok_or_else(|| invalid("saved text count"))?,
                )?;
                let sources = self.words()?;
                self.fields(schema::MESSAGE, &mut raw)?;
                let n = self.count()?;
                let bytes = take(&mut self.input, n)?.to_vec();
                if let Some((page, index)) = sources.into_iter().next()
                    && !bytes.is_empty()
                {
                    playback = Some(TextState {
                        page,
                        index,
                        ordinal: number(&raw, 200).max(0) as u32,
                        bytes,
                    });
                }
            }
            15 => self.fields(schema::TIMER, &mut raw)?,
            17 => self.fields(schema::SOUND, &mut raw)?,
            21 => self.fields(schema::SLIDER, &mut raw)?,
            26 => self.fields(
                &[
                    (40, 0),
                    (48, 4),
                    (24, 10),
                    (36, 4),
                    (49, 4),
                    (56, 10),
                    (52, 4),
                    (66, 1),
                ],
                &mut raw,
            )?,
            _ => {
                return Err(invalid(format!(
                    "unsupported original component type {kind}"
                )));
            }
        }
        if kind == 4 && !text(&raw, 200).is_empty() {
            let data = (self.load)(text(&raw, 200))?;
            if !data.starts_with(b"LiveCinema11") || data.len() < 42 {
                return Err(invalid("saved cinema resource header"));
            }
            let records = u32::from_le_bytes(data[38..42].try_into().unwrap()) as usize;
            if records > 10000 {
                return Err(invalid("saved cinema record count"));
            }
            for _ in 0..records {
                if self.count()? != 0 {
                    return Err(invalid("saved cinema local values are not supported"));
                }
            }
        }
        let mut fields = BTreeMap::new();
        for &(offset, property) in schema::properties(kind) {
            if let Some(value) = raw.get(&offset) {
                fields.insert(property, value.clone());
            }
        }
        let parent = match parent {
            "\u{1}BASE0" => "",
            "\u{1}BASE1" => "\u{1}",
            p => p,
        };
        fields.insert(2, Value::Text(parent.into()));
        let frame = match kind {
            4 => number(&raw, 4102),
            8 => number(&raw, 348),
            _ => 0,
        }
        .max(0) as u32;
        match kind {
            8 => {
                fields.insert(45, Value::Integer(frame as i32));
                fields.insert(30, Value::Integer(number(&raw, 372)));
                for (key, prop) in [(216, 168), (320, 169), (330, 170)] {
                    if let Some(v) = raw.get(&key) {
                        fields.insert(prop, v.clone());
                    }
                }
                fields.remove(&32);
            }
            9 => {
                fields.insert(51, Value::Text(text(&raw, 4108).into()));
                for (key, prop) in [(232, 168), (256, 169), (266, 170)] {
                    if let Some(v) = raw.get(&key) {
                        fields.insert(prop, v.clone());
                    }
                }
                fields.remove(&32);
            }
            13 => {
                fields.insert(51, Value::Text(String::new()));
                for (k, v) in font {
                    if k != 0 {
                        fields.insert(k as usize, v);
                    }
                }
            }
            17 => {
                fields.insert(30, Value::Integer(number(&raw, 36)));
                fields.insert(
                    crate::scene::SOUND_POSITION,
                    Value::Integer(number(&raw, 4105)),
                );
            }
            _ => {}
        }
        self.objects[order] = Object {
            kind,
            fields,
            frame,
            text: playback,
        };
        self.depth -= 1;
        Ok(())
    }
}
fn text(raw: &Fields, key: u16) -> &str {
    raw.get(&key).and_then(|v| v.as_text().ok()).unwrap_or("")
}
fn number(raw: &Fields, key: u16) -> i32 {
    raw.get(&key).and_then(|v| v.number().ok()).unwrap_or(0)
}
pub(crate) fn parse(
    bytes: &[u8],
    slot: i32,
    load: impl FnMut(&str) -> io::Result<Vec<u8>>,
) -> io::Result<Snapshot> {
    let mut d = Decoder {
        input: bytes,
        load,
        objects: Vec::new(),
        depth: 0,
    };
    if u32_le(&mut d.input)? != 202 {
        return Err(invalid("unsupported original save version"));
    }
    let id = string(&mut d.input)?;
    if id != slot.to_string() && !(slot == 50 && id == "\u{30b7}\u{30b9}\u{30c6}\u{30e0}\u{7528}") {
        return Err(invalid("original slot identifier mismatch"));
    }
    let page = string(&mut d.input)?;
    let index = u32_le(&mut d.input)?;
    let width = u32_le(&mut d.input)?;
    let height = u32_le(&mut d.input)?;
    if width != 960 || height != 540 {
        return Err(invalid("original save screen size"));
    }
    u32_le(&mut d.input)?;
    d.object(0, "")?;
    d.object(0, "")?;
    for _ in 0..d.count()? {
        let ty = byte(&mut d.input)?;
        d.object(ty, "")?;
    }
    for _ in 0..d.count()? {
        let handler = string(&mut d.input)?;
        let owner = string(&mut d.input)?;
        let prop = usize::from(byte(&mut d.input)?) + 1;
        u32_le(&mut d.input)?;
        d.strings()?;
        if let Some(obj) = d
            .objects
            .iter_mut()
            .find(|o| o.fields.get(&1).and_then(|v| v.as_text().ok()) == Some(&owner))
        {
            obj.fields.insert(prop, Value::Text(handler));
        }
    }
    string(&mut d.input)?;
    for _ in 0..d.count()? {
        string(&mut d.input)?;
        take(&mut d.input, 24)?;
        d.layout()?;
        take(&mut d.input, 8)?;
    }
    let current_page = string(&mut d.input)?;
    let current_index = u32_le(&mut d.input)?;
    byte(&mut d.input)?;
    let active = byte(&mut d.input)? != 0;
    u32_le(&mut d.input)?;
    let sender = string(&mut d.input)?;
    let parameters = d.strings()?.into_iter().map(Value::Text).collect();
    d.frame()?;
    let mut returns = Vec::new();
    for _ in 0..d.count()? {
        returns.push(d.frame()?);
    }
    u32_le(&mut d.input)?;
    if active {
        if take(&mut d.input, 7)? != b"live100" {
            return Err(invalid("unsupported suspended original command"));
        }
        take(&mut d.input, 9)?;
    }
    let mut variables = HashMap::new();
    for _ in 0..d.count()? {
        let kind = byte(&mut d.input)?;
        let name = string(&mut d.input)?;
        let value = d.typed(kind)?;
        take(&mut d.input, 7)?;
        variables.insert(name, value);
    }
    u32_le(&mut d.input)?;
    string(&mut d.input)?;
    string(&mut d.input)?;
    u32_le(&mut d.input)?;
    string(&mut d.input)?;
    if d.count()? != 0 {
        return Err(invalid("original memory streams are not supported"));
    }
    if u32_le(&mut d.input)? != 100
        || d.count()? != 0
        || !string(&mut d.input)?.is_empty()
        || !d.input.is_empty()
    {
        return Err(invalid("unsupported original database trailer"));
    }
    Ok(Snapshot {
        page,
        index,
        frame: Frame {
            page: current_page,
            index: current_index,
            sender,
            parameters,
            state: Vec::new(),
            active,
        },
        returns,
        variables,
        objects: d.objects,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supplied_snapshots_decode_and_reject_truncation() -> io::Result<()> {
        let source = std::path::Path::new("D:/ns2/orig-copy/save-at-copy.dat");
        if !source.is_file() {
            return Ok(());
        }
        let game = std::fs::read_dir("D:/ns2/orig-copy/game")?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "exe"))
            .max_by_key(|p| p.metadata().map(|m| m.len()).unwrap_or(0))
            .ok_or_else(|| invalid("game archive missing"))?;
        let mut game = crate::archive::Archive::open(game)?;
        let mut archive = crate::archive::Archive::open(source)?;
        for slot in [1, 2, 3, 4, 50, 150] {
            let bytes = archive.read(&format!("GAMESAVEDATA{slot}"))?;
            let parsed = parse(&bytes, slot, |path| game.read(path))?;
            assert!(!parsed.variables.is_empty());
            for len in [0, 4, 29, bytes.len() / 2, bytes.len() - 1] {
                assert!(
                    parse(&bytes[..len], slot, |path| game.read(path)).is_err(),
                    "slot {slot} truncated at {len}"
                );
            }
            let mut trailing = bytes;
            trailing.push(0);
            assert!(parse(&trailing, slot, |path| game.read(path)).is_err());
        }
        Ok(())
    }
}
