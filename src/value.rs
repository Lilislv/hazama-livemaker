#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Integer(i32),
    Flag(u8),
    Text(String),
    Extended([u8; 10]),
    Real(f64),
    Lines(Vec<String>),
    Array(std::sync::Arc<[Value]>),
}

impl Value {
    pub fn real(&self) -> Option<f64> {
        if let Self::Real(value) = self {
            return Some(*value);
        }
        let Self::Extended(bytes) = self else {
            return self.number().ok().map(f64::from);
        };
        let fraction = u64::from_le_bytes(bytes[..8].try_into().ok()?);
        let bits = u16::from_le_bytes(bytes[8..].try_into().ok()?);
        if fraction == 0 {
            return Some(0.0);
        }
        let exponent = i32::from(bits & 0x7fff) - 16383;
        let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
        let value = sign * (fraction as f64 / (1u64 << 63) as f64) * 2.0_f64.powi(exponent);
        value.is_finite().then_some(value)
    }
    pub fn number(&self) -> Result<i32, String> {
        match self {
            Self::Integer(value) => Ok(*value),
            Self::Flag(value) => Ok(i32::from(*value)),
            Self::Text(value) => {
                let value = value.trim();
                Ok(if let Some(hex) = value.strip_prefix('$') {
                    u32::from_str_radix(hex, 16).unwrap_or(0) as i32
                } else {
                    value.parse().unwrap_or(0)
                })
            }
            Self::Real(value) => Ok(value.trunc() as i32),
            Self::Extended(_) => self
                .real()
                .map(|v| v.trunc() as i32)
                .ok_or("invalid extended value".into()),
            // LiveParser permits a dimensioned numeric variable in scalar expressions.
            // Its scalar value is element zero (the quick-menu auto-speed scripts use both).
            Self::Array(values) => values.first().map_or(Ok(0), Self::number),
            _ => Err("numeric conversion is not implemented for this value".into()),
        }
    }

    pub fn as_text(&self) -> Result<&str, String> {
        match self {
            Self::Text(value) => Ok(value),
            _ => Err("expected a string value".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Value;

    #[test]
    fn delphi_database_color_and_signed_hex_convert_to_integers() {
        assert_eq!(Value::Text("$FF80FF".into()).number().unwrap(), 0xff80ff);
        assert_eq!(Value::Text(" $FFFFFFFF ".into()).number().unwrap(), -1);
        assert_eq!(Value::Text(" -17 ".into()).number().unwrap(), -17);
        assert_eq!(Value::Text("unknown".into()).number().unwrap(), 0);
    }
}
