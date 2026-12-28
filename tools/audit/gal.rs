pub fn audit_gal(mut input: &[u8]) -> io::Result<(usize, usize)> {
    if input.starts_with(b"GaleX200") {
        take(&mut input, 8)?;
        let size = u32_le(&mut input)? as usize;
        let xml = cp932(&inflate(take(&mut input, size)?, 1024 * 1024)?)?;
        let mut rd = Reader::from_str(&xml);
        let (mut frames, mut layers) = (0, 0);
        loop {
            match rd.read_event().map_err(|e| invalid(e.to_string()))? {
                Event::Start(t) | Event::Empty(t) if t.name().as_ref() == b"Frame" => frames += 1,
                Event::Start(t) | Event::Empty(t)
                    if t.name().as_ref() == b"Layer" && frames == 1 =>
                {
                    layers += 1
                }
                Event::Eof => return Ok((frames, layers)),
                _ => {}
            }
        }
    }
    take(&mut input, 7)?;
    let size = u32_le(&mut input)? as usize;
    let header = take(&mut input, size)?;
    let frames = u32::from_le_bytes(header[16..20].try_into().unwrap());
    let name = u32_le(&mut input)? as usize;
    take(&mut input, name + 13)?;
    Ok((frames as usize, u32_le(&mut input)? as usize))
}
