//! Gale single-layer stills and GaleX 200 frame sequences loaded from the archive.
use crate::read::{cp932, invalid, take, u32_le};
use flate2::read::ZlibDecoder;
use quick_xml::{Reader, events::Event};
use std::collections::HashMap;
use std::io::{self, Read};

#[derive(Clone, Debug)]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub opaque: bool,
    /// Sharper companion from the HD pack, drawn instead of `rgba` when the frame is composed
    /// above 960x540. Scripts never see it.
    pub hd: Option<std::sync::Arc<Bitmap>>,
}

/// The novel system can put a VCL colour literal ($BBGGRR) in an image
/// source. It covers the logical screen, regardless of the previous image.
pub(crate) fn solid_source(path: &str, (width, height): (u32, u32)) -> Option<Bitmap> {
    let hex = path.strip_prefix('$')?;
    if hex.len() != 6 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let [r, g, b, _] = u32::from_str_radix(hex, 16).ok()?.to_le_bytes();
    let (width, height) = (width as usize, height as usize);
    Some(Bitmap {
        width,
        height,
        rgba: [r, g, b, 255].repeat(width * height),
        opaque: true,
        hd: None,
    })
}

/// Decode an archive image and attach its HD companion when the HD pack is open.
pub fn decode_named(path: &str, input: &[u8]) -> io::Result<Bitmap> {
    let mut bitmap = decode(input)?;
    crate::hdpak::attach(path, None, &mut bitmap);
    Ok(bitmap)
}

/// End times are cumulative 60 Hz ticks, local to the containing Cinema segment.
#[derive(Clone, Debug)]
pub(crate) struct Animation {
    frames: Vec<(u32, Bitmap)>,
}

impl Animation {
    pub(crate) fn still(image: Bitmap) -> Self {
        Self {
            frames: vec![(1, image)],
        }
    }

    pub(crate) fn period(&self) -> u32 {
        self.frames.last().unwrap().0
    }

    #[cfg(test)]
    pub(crate) fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub(crate) fn frame(&self, tick: u32) -> &Bitmap {
        let local = tick % self.period();
        let index = self.frames.partition_point(|(end, _)| *end <= local);
        &self.frames[index].1
    }
}

pub(crate) fn decode_animation_named(path: &str, input: &[u8]) -> io::Result<Animation> {
    let mut animation = decode_frames(input, true)?;
    for (index, (_, frame)) in animation.frames.iter_mut().enumerate() {
        crate::hdpak::attach(path, (index != 0).then_some(index), frame);
    }
    Ok(animation)
}

pub fn decode(input: &[u8]) -> io::Result<Bitmap> {
    Ok(decode_frames(input, false)?.frames.swap_remove(0).1)
}

#[derive(Default)]
struct FrameInfo {
    frame: HashMap<Vec<u8>, i32>,
    layer: HashMap<Vec<u8>, i32>,
    layers: usize,
    palette: Vec<[u8; 3]>,
}

fn decode_frames(mut input: &[u8], animated: bool) -> io::Result<Animation> {
    if input.starts_with(b"Gale105")
        || input.starts_with(b"Gale106")
        || input.starts_with(b"Gale107")
    {
        return decode_legacy(input).map(Animation::still);
    }
    if take(&mut input, 8)? != b"GaleX200" {
        return Err(invalid("expected a GaleX 200 image"));
    }
    let size = u32_le(&mut input)? as usize;
    let xml = cp932(&inflate(take(&mut input, size)?, 1024 * 1024)?)?;
    let mut reader = Reader::from_str(&xml);
    let mut root = HashMap::new();
    let mut frames = Vec::new();
    loop {
        match reader.read_event().map_err(|e| invalid(e.to_string()))? {
            Event::Start(tag) | Event::Empty(tag) => {
                let properties = match tag.name().as_ref() {
                    b"Frames" => &mut root,
                    b"Frame" => {
                        if !animated && !frames.is_empty() {
                            break;
                        }
                        frames.push(FrameInfo::default());
                        &mut frames.last_mut().unwrap().frame
                    }
                    b"Layer" if !frames.is_empty() => {
                        let frame = frames.last_mut().unwrap();
                        frame.layers += 1;
                        if frame.layers > 1 {
                            continue;
                        }
                        &mut frame.layer
                    }
                    b"RGB" if !frames.is_empty() => {
                        let palette = &mut frames.last_mut().unwrap().palette;
                        if !palette.is_empty() {
                            continue;
                        }
                        let rgb = reader
                            .read_text(tag.name())
                            .map_err(|e| invalid(e.to_string()))?;
                        if rgb.is_ascii() && rgb.len() <= 256 * 6 && rgb.len() % 6 == 0 {
                            for offset in (0..rgb.len()).step_by(6) {
                                let color = u32::from_str_radix(&rgb[offset..offset + 6], 16)
                                    .map_err(|_| invalid("invalid GaleX palette color"))?;
                                let [_, r, g, b] = color.to_be_bytes();
                                palette.push([r, g, b]);
                            }
                        }
                        continue;
                    }
                    _ => continue,
                };
                for attr in tag.attributes().with_checks(false) {
                    let attr = attr.map_err(|e| invalid(e.to_string()))?;
                    if let Ok(number) = std::str::from_utf8(&attr.value)
                        .unwrap_or("")
                        .parse::<i32>()
                    {
                        properties.insert(attr.key.as_ref().to_vec(), number);
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let field = |key: &[u8]| root.get(key).copied().unwrap_or(0);
    let width = field(b"Width");
    let height = field(b"Height");
    let depth = field(b"Bpp");
    if !(1..=8192).contains(&width)
        || !(1..=8192).contains(&height)
        || (width as u64) * (height as u64) > 33_554_432
    {
        return Err(invalid("invalid GaleX dimensions"));
    }
    let compression = field(b"CompType");
    if frames.is_empty()
        || !matches!(depth, 1 | 8 | 24)
        || field(b"Randomized") != 0
        || width as u64 * height as u64 * frames.len() as u64 > 67_108_864
    {
        return Err(invalid("unsupported GaleX layout"));
    }
    let (width, height) = (width as usize, height as usize);
    let blocks = (
        field(b"BlockWidth").max(0) as usize,
        field(b"BlockHeight").max(0) as usize,
    );
    let mut decoded = Vec::with_capacity(frames.len());
    let mut end = 0u32;
    let count = frames.len();
    for (index, info) in frames.into_iter().enumerate() {
        let FrameInfo {
            frame,
            layer,
            layers,
            palette,
        } = info;
        let layer_field = |key: &[u8], default| layer.get(key).copied().unwrap_or(default);
        if layers == 0
            || (count > 1 && layers != 1)
            || depth == 1 && palette.len() != 2
            || depth == 8 && compression != 2 && palette.is_empty()
            || layer_field(b"Left", 0) != 0
            || layer_field(b"Top", 0) != 0
        {
            return Err(invalid("unsupported GaleX frame layout"));
        }
        let delay = frame.get(b"Delay".as_slice()).copied().unwrap_or_default();
        let ticks = (f64::from(delay) * 60.0 / 1000.0).round_ties_even() as u32;
        end = end
            .checked_add(ticks.max(1))
            .ok_or_else(|| invalid("GaleX duration overflow"))?;
        let image = decode_pixels(
            input,
            Layout {
                width,
                height,
                blocks,
                compression,
                depth,
                palette,
                alpha: layer_field(b"AlphaOn", 0) != 0,
                opacity: layer_field(b"Alpha", 255).clamp(0, 255) as u16,
                key: layer_field(b"TransColor", -1),
                // JPEG stores opacity in the independent alpha plane. Its editor
                // frame key is stale and must not punch holes in matching RGB pixels.
                frame_key: if field(b"CompType") == 2 {
                    -1
                } else {
                    frame.get(b"TransColor".as_slice()).copied().unwrap_or(-1)
                },
                visible: layer_field(b"Visible", 1) != 0,
            },
        )?;
        decoded.push((end, image));
        // A GaleX layer always stores two length-prefixed planes. Even
        // without an alpha channel its zero-sized block must be consumed.
        if index + 1 < count {
            for _ in 0..2 {
                let size = u32_le(&mut input)? as usize;
                take(&mut input, size)?;
            }
        }
    }
    Ok(Animation { frames: decoded })
}

fn decode_legacy(mut input: &[u8]) -> io::Result<Bitmap> {
    let locked_field = take(&mut input, 7)? == b"Gale107";
    let size = u32_le(&mut input)? as usize;
    let header = take(&mut input, size)?;
    if header.len() < 40 {
        return Err(invalid("short Gale header"));
    }
    let field = |offset| u32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
    let (width, height) = (field(4), field(8));
    let depth = field(12) as i32;
    if !(1..=8192).contains(&width)
        || !(1..=8192).contains(&height)
        || !matches!(depth, 8 | 24)
        || field(16) < 1
        || header[21] != 0
    {
        return Err(invalid("unsupported Gale still layout"));
    }
    let name = u32_le(&mut input)? as usize;
    take(&mut input, name)?;
    take(&mut input, 13)?;
    if u32_le(&mut input)? < 1
        || u32_le(&mut input)? != width
        || u32_le(&mut input)? != height
        || u32_le(&mut input)? != depth as u32
    {
        return Err(invalid("unsupported Gale frame layout"));
    }
    let mut palette = Vec::new();
    if depth == 8 {
        let raw_palette = take(&mut input, 256 * 4)?;
        palette.reserve(256);
        for chunk in raw_palette.chunks_exact(4) {
            palette.push([chunk[2], chunk[1], chunk[0]]);
        }
    }
    if u32_le(&mut input)? != 0 || u32_le(&mut input)? != 0 {
        return Err(invalid("unsupported Gale layer offset"));
    }
    let visible = take(&mut input, 1)?[0] != 0;
    let key = u32_le(&mut input)? as i32;
    let opacity = (u32_le(&mut input)? as i32).clamp(0, 255) as u16;
    let alpha = take(&mut input, 1)?[0] != 0;
    let size = u32_le(&mut input)? as usize;
    take(&mut input, size)?;
    if locked_field {
        take(&mut input, 1)?;
    }
    decode_pixels(
        input,
        Layout {
            width: width as usize,
            height: height as usize,
            blocks: (
                field(28).min(width) as usize,
                field(32).min(height) as usize,
            ),
            compression: i32::from(header[22]),
            depth,
            palette,
            alpha,
            opacity,
            key,
            frame_key: -1,
            visible,
        },
    )
}

struct Layout {
    width: usize,
    height: usize,
    blocks: (usize, usize),
    compression: i32,
    depth: i32,
    palette: Vec<[u8; 3]>,
    alpha: bool,
    opacity: u16,
    key: i32,
    frame_key: i32,
    visible: bool,
}

fn decode_pixels(mut input: &[u8], layout: Layout) -> io::Result<Bitmap> {
    let Layout {
        width,
        height,
        blocks,
        compression,
        depth,
        palette,
        alpha,
        opacity,
        key,
        frame_key,
        visible,
    } = layout;
    let color_size = u32_le(&mut input)? as usize;
    let color_data = take(&mut input, color_size)?;
    let mut pixel_size = if depth == 24 { 3 } else { 1 };
    let mut effective_depth = depth;
    let (color, bgr, stride) = if depth == 1 {
        if blocks != (0, 0) {
            return Err(invalid("unsupported GaleX monochrome layout"));
        }
        let stride = width.div_ceil(8).next_multiple_of(4);
        let size = stride * height;
        let color = match compression {
            0 => inflate(color_data, size)?,
            1 => color_data.to_vec(),
            _ => return Err(invalid("unsupported GaleX monochrome compression")),
        };
        if color.len() != size {
            return Err(invalid("incorrect GaleX monochrome row data size"));
        }
        (color, false, stride)
    } else if compression == 2 {
        let mut jpeg = jpeg_decoder::Decoder::new(color_data);
        jpeg.read_info().map_err(|e| invalid(e.to_string()))?;
        let info = jpeg
            .info()
            .ok_or_else(|| invalid("GaleX JPEG metadata is missing"))?;
        if usize::from(info.width) != width || usize::from(info.height) != height {
            return Err(invalid("GaleX JPEG does not match image metadata"));
        }
        match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => {
                effective_depth = 24;
                pixel_size = 3;
                (
                    jpeg.decode().map_err(|e| invalid(e.to_string()))?,
                    false,
                    width * 3,
                )
            }
            jpeg_decoder::PixelFormat::L8 => {
                let gray = jpeg.decode().map_err(|e| invalid(e.to_string()))?;
                let mut rgb = Vec::with_capacity(gray.len() * 3);
                for lum in gray {
                    rgb.extend([lum, lum, lum]);
                }
                effective_depth = 24;
                pixel_size = 3;
                (rgb, false, width * 3)
            }
            _ => return Err(invalid("GaleX JPEG does not match image metadata")),
        }
    } else {
        let stride = (width * pixel_size).next_multiple_of(4);
        let data = match compression {
            0 => inflate(color_data, width * height * 8 + stride * height)?,
            1 => color_data.to_vec(),
            _ => return Err(invalid(format!("unknown GaleX compression {compression}"))),
        };
        (
            unpack(&data, width, height, pixel_size, blocks)?,
            true,
            stride,
        )
    };
    let alpha_stride = width.next_multiple_of(4);
    let alpha = if alpha {
        let size = u32_le(&mut input)? as usize;
        let raw = take(&mut input, size)?;
        let data = match compression {
            1 => raw.to_vec(),
            _ => inflate(raw, width * height * 8 + alpha_stride * height)?,
        };
        Some(unpack(&data, width, height, 1, blocks)?)
    } else {
        None
    };
    let mut opaque = true;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let i = y * stride + x * pixel_size;
            let (r, g, b) = if effective_depth == 1 {
                let pixel = color[y * stride + x / 8] & (0x80 >> (x % 8));
                let [r, g, b] = palette[usize::from(pixel != 0)];
                (r, g, b)
            } else if effective_depth == 8 {
                let &[r, g, b] = palette
                    .get(usize::from(color[i]))
                    .ok_or_else(|| invalid("GaleX pixel index outside its palette"))?;
                (r, g, b)
            } else if bgr {
                (color[i + 2], color[i + 1], color[i])
            } else {
                (color[i], color[i + 1], color[i + 2])
            };
            let mask = if !visible
                || i32::from_le_bytes([r, g, b, 0]) == key
                || i32::from_be_bytes([0, r, g, b]) == frame_key
            {
                0
            } else {
                alpha.as_ref().map_or(255, |a| a[y * alpha_stride + x])
            };
            let a = ((u16::from(mask) * opacity + 127) / 255) as u8;
            opaque &= a == 255;
            rgba.extend([r, g, b, a]);
        }
    }
    Ok(Bitmap {
        width,
        height,
        rgba,
        opaque,
        hd: None,
    })
}

fn inflate(data: &[u8], limit: usize) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    ZlibDecoder::new(data)
        .take((limit + 1) as u64)
        .read_to_end(&mut output)?;
    if output.len() > limit {
        return Err(invalid("GaleX field exceeds decoded size limit"));
    }
    Ok(output)
}

fn unpack(
    mut data: &[u8],
    width: usize,
    height: usize,
    bpp: usize,
    blocks: (usize, usize),
) -> io::Result<Vec<u8>> {
    let stride = (width * bpp).next_multiple_of(4);
    let (bw, bh) = blocks;
    if bw == 0 || bh == 0 {
        if data.len() != stride * height {
            return Err(invalid("incorrect GaleX row data size"));
        }
        return Ok(data.to_vec());
    }
    let columns = width.div_ceil(bw);
    let rows = height.div_ceil(bh);
    let refs = take(&mut data, columns * rows * 8)?;
    let mut result = vec![0; stride * height];
    for (index, reference) in refs.chunks_exact(8).enumerate() {
        let frame = i32::from_le_bytes(reference[..4].try_into().unwrap());
        let block = u32::from_le_bytes(reference[4..].try_into().unwrap()) as usize;
        let x = index % columns * bw;
        let y = index / columns * bh;
        let run = bw.min(width - x) * bpp;
        let lines = bh.min(height - y);
        for row in 0..lines {
            let dest = (y + row) * stride + x * bpp;
            match frame {
                -1 => result[dest..dest + run].copy_from_slice(take(&mut data, run)?),
                -2 if block < index => {
                    let sx = block % columns * bw;
                    let sy = block / columns * bh;
                    if sx + run / bpp > width || sy + lines > height {
                        return Err(invalid("GaleX block reference size mismatch"));
                    }
                    let from = (sy + row) * stride + sx * bpp;
                    result.copy_within(from..from + run, dest);
                }
                _ => return Err(invalid("unsupported GaleX block reference")),
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zlib(bytes: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn push_block(out: &mut Vec<u8>, bytes: &[u8]) {
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(bytes);
    }

    #[test]
    fn galex_animation_uses_per_frame_alpha_and_rounded_delays() {
        let xml = br#"<Frames Width="1" Height="1" Bpp="24" CompType="1"><Frame Delay="75"><Layers><Layer/></Layers></Frame><Frame Delay="0"><Layers><Layer AlphaOn="1"/></Layers></Frame></Frames>"#;
        let mut data = b"GaleX200".to_vec();
        push_block(&mut data, &zlib(xml));
        push_block(&mut data, &[1, 2, 3, 0]);
        push_block(&mut data, &[]);
        push_block(&mut data, &[4, 5, 6, 0]);
        push_block(&mut data, &[128, 0, 0, 0]);
        let animation = decode_animation_named("test.gal", &data).unwrap();
        assert_eq!(animation.period(), 5);
        assert_eq!(animation.frame(3).rgba, [3, 2, 1, 255]);
        assert_eq!(animation.frame(4).rgba, [6, 5, 4, 128]);
        assert_eq!(animation.frame(5).rgba, animation.frame(0).rgba);
        assert_eq!(decode(&data).unwrap().rgba, animation.frame(0).rgba);
        data.pop();
        assert!(decode_animation_named("test.gal", &data).is_err());
    }

    #[test]
    fn galex_frame_color_key_preserves_layer_alpha_and_rgb_order() {
        let xml = br#"<Frames Width="2" Height="1" Bpp="24" CompType="1"><Frame TransColor="14287365"><Layers><Layer AlphaOn="1"/></Layers></Frame></Frames>"#;
        let mut data = b"GaleX200".to_vec();
        push_block(&mut data, &zlib(xml));
        push_block(&mut data, &[5, 2, 218, 218, 2, 5, 0, 0]);
        push_block(&mut data, &[255, 128, 0, 0]);
        assert_eq!(decode(&data).unwrap().rgba, [218, 2, 5, 0, 5, 2, 218, 128]);
    }

    #[test]
    fn galex_uncompressed_comp_type_1_keeps_raw_color_and_alpha() {
        let xml = br#"<Frames Width="1" Height="1" Bpp="24" CompType="1" BlockWidth="0" BlockHeight="0"><Frame><Layers><Layer AlphaOn="1"/></Layers></Frame><Frame><Layers><Layer/></Layers></Frame></Frames>"#;
        let mut data = b"GaleX200".to_vec();
        push_block(&mut data, &zlib(xml));
        // Raw BGR row padded to 4 bytes (stride = 4): B=10, G=20, R=30, pad=0
        push_block(&mut data, &[10, 20, 30, 0]);
        // Raw uncompressed alpha row padded to 4 bytes: A=128
        push_block(&mut data, &[128, 0, 0, 0]);

        let bmp = decode(&data).unwrap();
        assert_eq!((bmp.width, bmp.height), (1, 1));
        assert_eq!(bmp.rgba, [30, 20, 10, 128]);
        assert!(!bmp.opaque);
    }

    #[test]
    fn legacy_gale105_indexed_8bit_decodes_first_frame_with_palette() {
        let mut data = b"Gale105".to_vec();
        let mut header = vec![0u8; 40];
        header[4..8].copy_from_slice(&2u32.to_le_bytes()); // width
        header[8..12].copy_from_slice(&1u32.to_le_bytes()); // height
        header[12..16].copy_from_slice(&8u32.to_le_bytes()); // bpp = 8
        header[16..20].copy_from_slice(&2u32.to_le_bytes()); // multi-frame (2 frames)
        header[22] = 1; // CompType = 1 (raw uncompressed)
        push_block(&mut data, &header);

        push_block(&mut data, b"f0"); // frame name
        data.extend_from_slice(&[0u8; 13]);
        data.extend_from_slice(&1u32.to_le_bytes()); // layer count
        data.extend_from_slice(&2u32.to_le_bytes()); // width
        data.extend_from_slice(&1u32.to_le_bytes()); // height
        data.extend_from_slice(&8u32.to_le_bytes()); // bpp

        // 256-entry BGRA RGBQUAD palette: entry 0 = (1, 2, 3), entry 1 = (100, 150, 200)
        let mut palette = vec![0u8; 256 * 4];
        palette[0..4].copy_from_slice(&[3, 2, 1, 0]);
        palette[4..8].copy_from_slice(&[200, 150, 100, 0]);
        data.extend_from_slice(&palette);

        data.extend_from_slice(&0u32.to_le_bytes()); // left
        data.extend_from_slice(&0u32.to_le_bytes()); // top
        data.push(1); // visible
        data.extend_from_slice(&(-1i32 as u32).to_le_bytes()); // trans color
        data.extend_from_slice(&255u32.to_le_bytes()); // opacity
        data.push(0); // alpha off
        push_block(&mut data, b"L0"); // layer name (no locked byte in Gale105)
        push_block(&mut data, &[1, 0, 0, 0]); // stride-4 indexed pixel row

        let bmp = decode(&data).unwrap();
        assert_eq!((bmp.width, bmp.height), (2, 1));
        assert_eq!(bmp.rgba, [100, 150, 200, 255, 1, 2, 3, 255]);
        assert!(bmp.opaque);
    }
}
