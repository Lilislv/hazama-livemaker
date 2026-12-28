use encoding_rs::SHIFT_JIS;
use std::io::{self, ErrorKind, Read};

pub fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, reason.into())
}

pub fn bytes<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut result = [0; N];
    input.read_exact(&mut result)?;
    Ok(result)
}

pub fn byte(input: &mut impl Read) -> io::Result<u8> {
    Ok(bytes::<1>(input)?[0])
}

pub fn u32_le(input: &mut impl Read) -> io::Result<u32> {
    Ok(u32::from_le_bytes(bytes(input)?))
}

pub fn cp932(bytes: &[u8]) -> io::Result<String> {
    SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|decoded| decoded.into_owned())
        .ok_or_else(|| invalid("invalid Windows-31J text"))
}

pub fn take<'a>(input: &mut &'a [u8], count: usize) -> io::Result<&'a [u8]> {
    let (first, rest) = input
        .split_at_checked(count)
        .ok_or_else(|| invalid("truncated binary field"))?;
    *input = rest;
    Ok(first)
}

pub fn string(input: &mut &[u8]) -> io::Result<String> {
    let length = u32_le(input)? as usize;
    cp932(take(input, length)?)
}

pub fn count(input: &mut &[u8], minimum_size: usize) -> io::Result<usize> {
    let length = u32_le(input)? as usize;
    if length > input.len() / minimum_size {
        return Err(invalid("count exceeds the size of the remaining data"));
    }
    Ok(length)
}
