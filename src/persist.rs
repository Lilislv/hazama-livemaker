//! Little-endian binary codec for the port's own save files (never the original `save.dat`).
use crate::read::invalid;
use crate::value::Value;
use std::io;

#[derive(Default)]
pub(crate) struct Writer {
    pub bytes: Vec<u8>,
}

impl Writer {
    pub fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }
    pub fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }
    pub fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    pub fn i32(&mut self, value: i32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    pub fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    pub fn f64(&mut self, value: f64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    pub fn len(&mut self, value: usize) {
        self.u32(u32::try_from(value).expect("saved collection fits in u32"));
    }
    pub fn str(&mut self, value: &str) {
        self.len(value.len());
        self.bytes.extend_from_slice(value.as_bytes());
    }
    pub fn value(&mut self, value: &Value) {
        match value {
            Value::Integer(n) => {
                self.u8(0);
                self.i32(*n);
            }
            Value::Flag(n) => {
                self.u8(1);
                self.u8(*n);
            }
            Value::Text(text) => {
                self.u8(2);
                self.str(text);
            }
            Value::Extended(bytes) => {
                self.u8(3);
                self.bytes.extend_from_slice(bytes);
            }
            Value::Real(n) => {
                self.u8(4);
                self.f64(*n);
            }
            Value::Lines(lines) => {
                self.u8(5);
                self.len(lines.len());
                for line in lines {
                    self.str(line);
                }
            }
            Value::Array(values) => {
                self.u8(6);
                self.len(values.len());
                for value in values.iter() {
                    self.value(value);
                }
            }
        }
    }
}

pub(crate) struct Reader<'a> {
    pub input: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(input: &'a [u8]) -> Self {
        Self { input }
    }
    fn take(&mut self, count: usize) -> io::Result<&'a [u8]> {
        let (first, rest) = self
            .input
            .split_at_checked(count)
            .ok_or_else(|| invalid("truncated save data"))?;
        self.input = rest;
        Ok(first)
    }
    pub fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    pub fn bool(&mut self) -> io::Result<bool> {
        Ok(self.u8()? != 0)
    }
    pub fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn i32(&mut self) -> io::Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    pub fn f64(&mut self) -> io::Result<f64> {
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    /// A collection length, bounded by the bytes left so corrupt files fail fast.
    pub fn len(&mut self) -> io::Result<usize> {
        let len = self.u32()? as usize;
        if len > self.input.len() {
            return Err(invalid("saved collection is longer than the file"));
        }
        Ok(len)
    }
    pub fn str(&mut self) -> io::Result<String> {
        let len = self.len()?;
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| invalid("invalid saved text"))
    }
    pub fn value(&mut self) -> io::Result<Value> {
        Ok(match self.u8()? {
            0 => Value::Integer(self.i32()?),
            1 => Value::Flag(self.u8()?),
            2 => Value::Text(self.str()?),
            3 => Value::Extended(self.take(10)?.try_into().unwrap()),
            4 => Value::Real(self.f64()?),
            5 => {
                let len = self.len()?;
                Value::Lines((0..len).map(|_| self.str()).collect::<io::Result<_>>()?)
            }
            6 => {
                let len = self.len()?;
                Value::Array(
                    (0..len)
                        .map(|_| self.value())
                        .collect::<io::Result<Vec<_>>>()?
                        .into(),
                )
            }
            tag => return Err(invalid(format!("unknown saved value tag {tag}"))),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip() {
        let value = Value::Array(
            vec![
                Value::Integer(-5),
                Value::Flag(1),
                Value::Text("四月".into()),
                Value::Extended([1; 10]),
                Value::Real(0.5),
                Value::Lines(vec!["a".into(), String::new()]),
            ]
            .into(),
        );
        let mut writer = Writer::default();
        writer.value(&value);
        writer.str("end");
        let mut reader = Reader::new(&writer.bytes);
        assert_eq!(reader.value().unwrap(), value);
        assert_eq!(reader.str().unwrap(), "end");
        assert!(reader.input.is_empty());
    }
}
