//! Read the supported LiveMaker 3 project header and startup globals.
use crate::read::{byte, bytes, count, invalid, string, take, u32_le};
use crate::value::Value;
use std::collections::HashMap;
use std::io;

pub(crate) struct Project {
    pub width: u32,
    pub height: u32,
    pub entry: String,
    pub exit: String,
    pub globals: HashMap<String, Value>,
}

impl Project {
    pub fn parse(mut input: &[u8]) -> io::Result<Self> {
        let version = u32_le(&mut input)?;
        if version != 117 {
            return Err(invalid(format!("unsupported LPB version {version}")));
        }
        let title = string(&mut input)?;
        let width = u32_le(&mut input)?;
        let height = u32_le(&mut input)?;
        if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
            return Err(invalid("invalid LiveMaker project frame size"));
        }
        take(&mut input, 8)?;
        let entry = string(&mut input)?;
        let exit = string(&mut input)?;
        string(&mut input)?; // editor project path
        take(&mut input, 6)?;
        string(&mut input)?; // audio extensions
        take(&mut input, 3)?;
        string(&mut input)?; // insert disc prompt
        string(&mut input)?; // exit prompt
        let mut globals = HashMap::new();
        for _ in 0..count(&mut input, 6)? {
            let kind = byte(&mut input)?;
            let name = string(&mut input)?;
            let value = match kind {
                0 | 4 => Value::Text(string(&mut input)?),
                1 => Value::Integer(i32::from_le_bytes(bytes(&mut input)?)),
                2 => Value::Extended(bytes(&mut input)?),
                3 => Value::Flag(byte(&mut input)?),
                _ => return Err(invalid(format!("unknown LPB setting type {kind}"))),
            };
            globals.insert(name, value);
        }
        globals.insert("@Title".into(), Value::Text(title));
        Ok(Self {
            width,
            height,
            entry,
            exit,
            globals,
        })
    }
}
