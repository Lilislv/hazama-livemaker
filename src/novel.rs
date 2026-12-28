//! Static Japanese text decoding. Runtime conditions and events remain symbolic.
use crate::read::{byte, bytes, count, cp932, invalid, string, take, u32_le};
use std::io;

#[derive(Debug, PartialEq)]
pub enum Token {
    Character(char),
    StyledCharacter {
        character: char,
        color: i32,
        link: i32,
        style: i32,
    },
    Break(u8),
    Event(String),
    Variable(String),
    StyledVariable {
        name: String,
        color: i32,
        link: i32,
        style: i32,
    },
    HistoryVariable(String),
    Image(String),
}

#[derive(Debug)]
pub struct NovelText {
    pub version: u32,
    pub tokens: Vec<Token>,
    /// Original record metadata, including layout records that emit no visible token.
    pub records: Vec<WordRecord>,
    pub conditions: Vec<String>,
}

#[derive(Debug)]
pub struct WordRecord {
    pub tag: u8,
    pub condition: i32,
    pub speed: Option<i32>,
    pub token: Option<usize>,
}

impl NovelText {
    pub fn timings(&self) -> Vec<i32> {
        let mut timings = vec![50; self.tokens.len()];
        for r in &self.records {
            if let (Some(i), Some(speed)) = (r.token, r.speed) {
                timings[i] = speed;
            }
        }
        timings
    }
    pub fn parse(mut input: &[u8]) -> io::Result<Self> {
        if take(&mut input, 6)? != b"TpWord" {
            return Err(invalid("missing TpWord signature"));
        }
        let version: u32 = std::str::from_utf8(take(&mut input, 3)?)
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|version| *version == 105)
            .ok_or_else(|| invalid("unsupported TpWord version; expected 105"))?;

        let mut decorators = Vec::new();
        for _ in 0..count(&mut input, 38)? {
            u32_le(&mut input)?; // decorator use count
            let color = i32::from_le_bytes(bytes(&mut input)?);
            take(&mut input, 8)?;
            let style = i32::from(u16::from_le_bytes(bytes(&mut input)?));
            take(&mut input, 4)?;
            decorators.push((color, style));
            string(&mut input)?;
            string(&mut input)?;
            take(&mut input, 8)?;
        }
        let mut conditions = Vec::new();
        for _ in 0..count(&mut input, 8)? {
            take(&mut input, 4)?;
            conditions.push(string(&mut input)?);
        }
        for _ in 0..count(&mut input, 12)? {
            take(&mut input, 4)?;
            string(&mut input)?;
            string(&mut input)?;
        }

        let num_tokens = count(&mut input, 5)?;
        let mut tokens = Vec::with_capacity(num_tokens);
        let mut records = Vec::with_capacity(num_tokens);
        for _ in 0..num_tokens {
            let tag = byte(&mut input)?;
            let condition = i32::from_le_bytes(bytes(&mut input)?);
            let mut record = WordRecord {
                tag,
                condition,
                speed: None,
                token: Some(tokens.len()),
            };
            let token = match tag {
                1 => {
                    let link = i32::from_le_bytes(bytes(&mut input)?);
                    record.speed = Some(i32::from_le_bytes(bytes(&mut input)?));
                    let [low, high] = bytes::<2>(&mut input)?;
                    let pair = [high, low];
                    let glyph = cp932(if high == 0 { &pair[1..] } else { &pair })?;
                    let decorator = i32::from_le_bytes(bytes(&mut input)?);
                    let mut characters = glyph.chars();
                    let value = characters
                        .next()
                        .ok_or_else(|| invalid("empty TpWord glyph"))?;
                    if characters.next().is_some() {
                        return Err(invalid("TpWord glyph contains multiple characters"));
                    }
                    let decoration = usize::try_from(decorator)
                        .ok()
                        .and_then(|i| decorators.get(i))
                        .copied();
                    if decoration.is_some() || link >= 0 {
                        let (color, style) = decoration.unwrap_or((-1, -1));
                        Token::StyledCharacter {
                            character: value,
                            color,
                            link,
                            style,
                        }
                    } else {
                        Token::Character(value)
                    }
                }
                2 => {
                    take(&mut input, 10)?;
                    record.token = None;
                    records.push(record);
                    continue;
                }
                3 => Token::Break(byte(&mut input)?),
                4 | 5 => {
                    record.token = None;
                    records.push(record);
                    continue;
                } // text indentation
                6 => Token::Event(string(&mut input)?),
                7 | 10 => {
                    // Variable runs store decoration before link and speed, unlike
                    // literal character records (which put decoration after the glyph).
                    let decorator = i32::from_le_bytes(bytes(&mut input)?);
                    let link = i32::from_le_bytes(bytes(&mut input)?);
                    record.speed = Some(i32::from_le_bytes(bytes(&mut input)?));
                    let variable = string(&mut input)?;
                    if tag == 7 {
                        if let Some(&(color, style)) = usize::try_from(decorator)
                            .ok()
                            .and_then(|i| decorators.get(i))
                        {
                            Token::StyledVariable {
                                name: variable,
                                color,
                                link,
                                style,
                            }
                        } else {
                            Token::Variable(variable)
                        }
                    } else {
                        Token::HistoryVariable(variable)
                    }
                }
                9 => {
                    take(&mut input, 8)?;
                    let asset = string(&mut input)?;
                    byte(&mut input)?;
                    string(&mut input)?;
                    take(&mut input, 16)?;
                    string(&mut input)?;
                    Token::Image(asset)
                }
                _ => return Err(invalid(format!("unknown TpWord glyph {tag:#04x}"))),
            };
            records.push(record);
            tokens.push(token);
        }
        if !input.is_empty() {
            return Err(invalid("trailing bytes in TpWord text block"));
        }
        Ok(Self {
            version,
            tokens,
            records,
            conditions,
        })
    }

    pub fn literal_text(&self) -> String {
        self.tokens
            .iter()
            .filter_map(|token| match token {
                Token::Character(value)
                | Token::StyledCharacter {
                    character: value, ..
                } => Some(*value),
                Token::Break(_) => Some('\n'),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variable_runs_keep_their_decoration_in_variable_field_order() {
        let mut data = b"TpWord105".to_vec();
        data.extend(1u32.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        data.extend(0xff80ffi32.to_le_bytes());
        data.extend([0; 8]);
        data.extend(1u16.to_le_bytes());
        data.extend([0; 4]);
        data.extend([0; 16]); // two empty strings and trailing fixed fields
        data.extend([0; 8]); // links and history variables
        data.extend(1u32.to_le_bytes());
        data.push(7);
        data.extend((-1i32).to_le_bytes()); // condition
        data.extend(0i32.to_le_bytes()); // decoration
        data.extend((-1i32).to_le_bytes()); // link
        data.extend(0i32.to_le_bytes()); // speed
        data.extend(5u32.to_le_bytes());
        data.extend(b"value");
        assert_eq!(
            NovelText::parse(&data).unwrap().tokens,
            vec![Token::StyledVariable {
                name: "value".into(),
                color: 0xff80ff,
                link: -1,
                style: 1
            }]
        );
    }
}
