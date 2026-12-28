//! LiveCinema image timelines used by the navigator and opening scenes.
use crate::gal::{Animation, Bitmap};
use crate::read::{count, invalid, string, take, u32_le};
use std::collections::HashMap;
use std::io;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(crate) struct Cinema {
    pub size: (i32, i32),
    pub background: Option<i32>,
    duration: u32,
    elapsed: u32,
    started: bool,
    first_frame: u32,
    looping: bool,
    clips: Vec<Clip>,
    cues: Vec<Cue>,
}

#[derive(Clone, Debug)]
struct Clip {
    name: String,
    start: u32,
    end: u32,
    priority: i32,
    linked: bool,
    curves: [u8; 5],
    flip: (bool, bool),
    clip_curves: [u8; 2],
    content: ClipContent,
    pivot: (f64, f64),
    from: Transform,
    to: Transform,
}

#[derive(Clone, Debug)]
enum ClipContent {
    Missing,
    Bitmap(Arc<Animation>),
    Rectangle {
        from: Rectangle,
        to: Rectangle,
    },
    Text {
        text: String,
        font: String,
        height: i32,
        style: i32,
        color: [u8; 3],
    },
}

#[derive(Clone, Debug)]
struct Rectangle {
    width: f64,
    height: f64,
    color: [u8; 3],
    border_width: i32,
    border_color: [u8; 3],
}

#[derive(Clone, Debug)]
struct Transform {
    clip: [i32; 4],
    x: f64,
    y: f64,
    angle: f64,
    alpha: f64,
    scale_x: f64,
    scale_y: f64,
}

#[derive(Clone, Debug)]
struct Cue {
    start: u32,
    track: u32,
    path: String,
    volume: i32,
}

pub struct Sprite<'a> {
    pub content: SpriteContent<'a>,
    pub clip: Option<[i32; 4]>,
    pub flip: (bool, bool),
    pub x: f64,
    pub y: f64,
    pub pivot: (f64, f64),
    pub angle: f64,
    pub alpha: u8,
    pub scale: (f64, f64),
}

pub enum SpriteContent<'a> {
    Bitmap(&'a Bitmap),
    Text {
        text: &'a str,
        font: &'a str,
        height: i32,
        style: i32,
        color: [u8; 3],
    },
    Rectangle {
        width: i32,
        height: i32,
        color: [u8; 3],
        border_width: i32,
        border_color: [u8; 3],
    },
}

// These indices refer to the full file order, including audio records.
// Resolve after parsing: a predecessor can occur later in the file.
struct Segment {
    previous: Option<usize>,
    start: u32,
    duration: u32,
    clip: Option<usize>,
}

fn link_segments(segments: &[Segment], clips: &mut [Clip], cues: &mut [Cue]) -> io::Result<u32> {
    let mut ends = vec![None; segments.len()];
    let mut pending = vec![false; segments.len()];
    let mut chain = Vec::new();
    let mut total = 0;
    for root in 0..segments.len() {
        let mut cursor = Some(root);
        while let Some(i) = cursor {
            let item = segments
                .get(i)
                .ok_or_else(|| invalid("invalid LiveCinema predecessor"))?;
            if ends[i].is_some() {
                break;
            }
            if std::mem::replace(&mut pending[i], true) {
                return Err(invalid("cyclic LiveCinema sequence"));
            }
            chain.push(i);
            cursor = item.previous;
        }
        while let Some(i) = chain.pop() {
            let entry = &segments[i];
            let start = entry.previous.and_then(|p| ends[p]).unwrap_or(entry.start);
            let end = start
                .checked_add(entry.duration)
                .ok_or_else(|| invalid("LiveCinema time overflow"))?;
            ends[i] = Some(end);
            total = total.max(end);
            if let Some(ix) = entry.clip {
                clips[ix].start = start;
                clips[ix].end = end;
                if let Some(prev) = entry.previous.and_then(|p| segments[p].clip) {
                    clips[prev].linked = true;
                    clips[ix].from = clips[prev].to.clone();
                    if let ClipContent::Rectangle { to, .. } = &clips[prev].content {
                        let previous = to.clone();
                        if let ClipContent::Rectangle { from, .. } = &mut clips[ix].content {
                            *from = previous;
                        }
                    }
                }
            }
        }
    }
    for (cue, segment) in cues.iter_mut().zip(
        segments
            .iter()
            .enumerate()
            .filter(|(_, r)| r.clip.is_none()),
    ) {
        let (index, entry) = segment;
        cue.start = ends[index].unwrap() - entry.duration;
    }
    Ok(total)
}

impl Cinema {
    pub(crate) fn transformed_image(bitmap: Bitmap, angle: f64, pivot: (f64, f64)) -> Self {
        let size = (bitmap.width as i32, bitmap.height as i32);
        let transform = Transform {
            clip: [0; 4],
            x: pivot.0,
            y: pivot.1,
            angle,
            alpha: 255.0,
            scale_x: 1.0,
            scale_y: 1.0,
        };
        Self {
            size,
            background: None,
            duration: 1,
            elapsed: 0,
            started: true,
            first_frame: 0,
            looping: false,
            clips: vec![Clip {
                name: String::new(),
                start: 0,
                end: 1,
                priority: 0,
                linked: false,
                curves: [0; 5],
                flip: (false, false),
                clip_curves: [0; 2],
                content: ClipContent::Bitmap(Arc::new(Animation::still(bitmap))),
                pivot,
                from: transform.clone(),
                to: transform,
            }],
            cues: Vec::new(),
        }
    }
    /// Preserve the millisecond remainder and cue-start state, including across loops.
    pub(crate) fn playback(&self) -> (u32, u32, bool, bool) {
        (self.first_frame, self.elapsed, self.started, self.looping)
    }

    pub(crate) fn restore_playback(
        &mut self,
        first_frame: u32,
        elapsed: u32,
        started: bool,
        looping: bool,
    ) {
        self.first_frame = first_frame.min(self.duration);
        self.elapsed = elapsed;
        self.started = started;
        self.looping = looping;
    }

    // Also used by the standalone archive survey with a still-image decoder.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn parse(
        bytes: &[u8],
        path: &str,
        looping: bool,
        mut decode: impl FnMut(&str) -> io::Result<Bitmap>,
    ) -> io::Result<Self> {
        Self::parse_animated(bytes, path, looping, |name| {
            decode(name).map(Animation::still)
        })
    }

    pub(crate) fn parse_animated(
        mut bytes: &[u8],
        path: &str,
        looping: bool,
        mut decode: impl FnMut(&str) -> io::Result<Animation>,
    ) -> io::Result<Self> {
        let motion = bytes.starts_with(b"LiveMotion");
        let version = match take(&mut bytes, 13)? {
            b"LiveCinema108" => 108,
            // LiveMotion uses the same stage and keyframes, but is loaded as
            // an image. The 111 bitmap record already has double angles.
            b"LiveMotion111" => 111,
            b"LiveCinema112" => 112,
            b"LiveCinema113" | b"LiveMotion113" => 113,
            _ => return Err(invalid("unsupported LiveCinema version")),
        };
        let width = u32_le(&mut bytes)?;
        let height = u32_le(&mut bytes)?;
        if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
            return Err(invalid("invalid LiveCinema stage dimensions"));
        }
        let color = u32_le(&mut bytes)? as i32;
        let background = (!motion && color >= 0).then_some(color);
        take(&mut bytes, 13)?;
        let num_records = count(&mut bytes, 15)?;
        let mut images = HashMap::<String, Option<Arc<Animation>>>::new();
        let mut clips = Vec::new();
        let mut cues = Vec::new();
        let mut segments = Vec::with_capacity(num_records);
        for _ in 0..num_records {
            let kind = *bytes
                .first()
                .ok_or_else(|| invalid("missing LiveCinema record"))?;
            let body_size = match (version, kind) {
                (108, 0) => 111,
                (108, 2) => 100,
                (108, _) => return Err(invalid("unsupported legacy LiveCinema record")),
                (_, 0 | 1) => 135,
                (_, 2) => 116,
                (_, 4) => 0,
                _ => return Err(invalid(format!("unsupported LiveCinema record {kind}"))),
            };
            // The common 28 bytes end with flags, even on unnamed tracks.
            // Only 113 adds a length-prefixed name (including on audio cues).
            let header = take(&mut bytes, 28)?;
            let clip_name = if version == 113 {
                string(&mut bytes)?
            } else {
                String::new()
            };
            let header_field =
                |offset| i32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
            let start = header_field(13).max(0) as u32;
            let previous = match header_field(1) {
                -1 => None,
                n => Some(
                    usize::try_from(n).map_err(|_| invalid("negative LiveCinema predecessor"))?,
                ),
            };
            segments.push(Segment {
                previous,
                start,
                duration: header_field(5).max(0) as u32,
                clip: (kind != 4).then_some(clips.len()),
            });
            let priority = header_field(21);
            let track = header_field(9).max(0) as u32;

            if kind == 4 {
                let resource = resolve(path, &string(&mut bytes)?)?;
                let properties = take(&mut bytes, 18)?;
                let volume = i32::from_le_bytes(properties[4..8].try_into().unwrap());
                cues.push(Cue {
                    start,
                    track,
                    path: resource,
                    volume,
                });
                continue;
            }
            let record = take(&mut bytes, body_size)?;
            let field = |offset| i32::from_le_bytes(record[offset..offset + 4].try_into().unwrap());
            let viewport = |offset: usize| std::array::from_fn(|i| field(offset + i * 4));
            let alpha_pos = if version == 108 { 51 } else { 59 };
            let alpha = |offset| match field(offset) {
                0 => 255.0,
                value => f64::from(value.clamp(0, 255)),
            };
            if kind == 2 {
                let rectangle = |size_offset, color_offset, pen_offset, pen_color_offset| {
                    let [r, g, b, _] = field(color_offset).to_le_bytes();
                    let [pr, pg, pb, _] = field(pen_color_offset).to_le_bytes();
                    Rectangle {
                        width: f64::from(field(size_offset)),
                        height: f64::from(field(size_offset + 4)),
                        color: [r, g, b],
                        border_width: field(pen_offset).max(0),
                        border_color: [pr, pg, pb],
                    }
                };
                let keyframe = |offset, alpha_offset| Transform {
                    clip: viewport(if offset == 0 { 66 } else { 82 }),
                    x: f64::from(field(offset)),
                    y: f64::from(field(offset + 4)),
                    angle: 0.0,
                    alpha: alpha(alpha_offset),
                    scale_x: 1.0,
                    scale_y: 1.0,
                };
                clips.push(Clip {
                    name: clip_name,
                    start,
                    end: 0,
                    priority,
                    linked: false,
                    curves: [record[16], record[17], 0, 0, 0],
                    flip: (false, false),
                    clip_curves: [record[98], record[99]],
                    content: ClipContent::Rectangle {
                        from: rectangle(26, 42, 50, 58),
                        to: rectangle(34, 46, 54, 62),
                    },
                    pivot: (0.0, 0.0),
                    from: keyframe(0, 18),
                    to: keyframe(8, 22),
                });
                continue;
            }
            let content = if kind == 1 {
                let text = string(&mut bytes)?;
                take(&mut bytes, 1)?; // transparent text background
                let font = string(&mut bytes)?;
                let typography = take(&mut bytes, 14)?;
                ClipContent::Text {
                    text,
                    font,
                    height: i32::from_le_bytes(typography[..4].try_into().unwrap()),
                    style: i32::from(typography[8]),
                    color: typography[9..12].try_into().unwrap(),
                }
            } else {
                let resource = resolve(path, &string(&mut bytes)?)?;
                // Some shipped timelines reference removed artwork. Keep the
                // replacement on its track, so the previous frame does not
                // stick, and keep the other tracks and sound cues running.
                let bitmap = if let Some(bitmap) = images.get(&resource) {
                    bitmap.clone()
                } else {
                    let bitmap = match decode(&resource) {
                        Ok(image) => Some(Arc::new(image)),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                            use std::io::Write;
                            let _ = writeln!(io::stderr(), "LiveCinema {path}: missing {resource}");
                            None
                        }
                        Err(error) => return Err(error),
                    };
                    images.insert(resource, bitmap.clone());
                    bitmap
                };
                if let Some(animation) = &bitmap
                    && header_field(5) <= 0
                {
                    segments.last_mut().unwrap().duration = animation.period();
                }
                bitmap.map_or(ClipContent::Missing, ClipContent::Bitmap)
            };
            let real = |offset| f64::from_le_bytes(record[offset..offset + 8].try_into().unwrap());
            let keyframe = |end: bool| {
                let angle = if version == 108 {
                    f64::from(field(if end { 30 } else { 26 }))
                } else {
                    real(if end { 34 } else { 26 })
                };
                let position = if end { 16 } else { 8 };
                let alpha_offset = alpha_pos + if end { 4 } else { 0 };
                let scale_x = real(alpha_pos - if end { 9 } else { 17 });
                let scale_y = real(alpha_pos + if end { 51 } else { 43 });
                if !(angle.is_finite() && scale_x.is_finite() && scale_y.is_finite()) {
                    return Err(invalid("invalid LiveCinema transform"));
                }
                Ok(Transform {
                    clip: viewport(alpha_pos + if end { 25 } else { 9 }),
                    x: f64::from(field(position)),
                    y: f64::from(field(position + 4)),
                    angle,
                    alpha: alpha(alpha_offset),
                    scale_x,
                    scale_y,
                })
            };
            clips.push(Clip {
                name: clip_name,
                start,
                end: 0,
                priority,
                linked: false,
                flip: (header[25] != 0, header[26] != 0),
                clip_curves: [record[alpha_pos + 41], record[alpha_pos + 42]],
                curves: [
                    record[24],
                    record[25],
                    record[alpha_pos + 8],
                    record[alpha_pos - 1],
                    record[alpha_pos + 59],
                ],
                content,
                pivot: (f64::from(field(0)), f64::from(field(4))),
                from: keyframe(false)?,
                to: keyframe(true)?,
            });
        }
        let duration = link_segments(&segments, &mut clips, &mut cues)?;
        // Stable sort preserves file order when two segments share a priority.
        clips.sort_by_key(|clip| clip.priority);
        cues.sort_by_key(|cue| cue.start);
        Ok(Self {
            size: (width as i32, height as i32),
            background,
            duration,
            elapsed: 0,
            started: false,
            first_frame: 0,
            looping,
            clips,
            cues,
        })
    }

    pub fn millis(&self) -> u32 {
        (u64::from(self.duration.saturating_sub(self.first_frame)) * 1000)
            .div_ceil(60)
            .min(u32::MAX.into()) as u32
    }

    pub fn start_at(&mut self, frame: u32) {
        self.first_frame = frame.min(self.duration.saturating_sub(1));
    }

    pub fn set_frame(&mut self, frame: u32) {
        self.first_frame = frame.min(self.duration);
        self.elapsed = 0;
    }

    pub fn duration(&self) -> u32 {
        self.duration
    }

    pub fn frame(&self) -> u32 {
        let frame = self.elapsed_frames();
        if self.looping && self.duration != 0 {
            (frame % u64::from(self.duration)) as u32
        } else {
            frame.min(u64::from(self.duration.saturating_sub(1))) as u32
        }
    }

    fn sample_frame(&self) -> u32 {
        let frame = self.elapsed_frames();
        if self.looping && self.duration != 0 {
            (frame % u64::from(self.duration)) as u32
        } else {
            frame.min(u64::from(self.duration)) as u32
        }
    }

    pub fn finished(&self) -> bool {
        !self.looping && self.elapsed_frames() >= u64::from(self.duration)
    }

    pub fn restart(&mut self) {
        self.elapsed = 0;
        self.started = false;
    }

    pub fn set_part_bitmap(&mut self, part: &str, bitmap: Bitmap) -> bool {
        let bitmap = Arc::new(Animation::still(bitmap));
        let mut matched = false;
        for clip in &mut self.clips {
            if (part.is_empty() || clip.name == part)
                && matches!(clip.content, ClipContent::Bitmap(_) | ClipContent::Missing)
            {
                clip.content = ClipContent::Bitmap(Arc::clone(&bitmap));
                matched = true;
            }
        }
        matched
    }

    pub fn set_part_text(&mut self, part: &str, new_text: String) -> bool {
        let mut matched = false;
        for clip in &mut self.clips {
            if (part.is_empty() || clip.name == part)
                && let ClipContent::Text { text, .. } = &mut clip.content
            {
                *text = new_text.clone();
                matched = true;
            }
        }
        matched
    }

    pub fn finish(&mut self) {
        if !self.looping {
            self.first_frame = self.duration;
            self.elapsed = 0;
        }
    }

    fn elapsed_frames(&self) -> u64 {
        u64::from(self.first_frame) + u64::from(self.elapsed) * 60 / 1000
    }

    pub fn tick(&mut self, elapsed: u32, mut cue: impl FnMut(u32, &str, i32)) -> bool {
        let previous_step = self.elapsed_frames();
        let old = self.sample_frame();
        let initial = !std::mem::replace(&mut self.started, true);
        self.elapsed = self.elapsed.saturating_add(elapsed);
        let advance = self.elapsed_frames() - previous_step;
        let frame = self.sample_frame();
        let mut emit = |first, last| {
            let from = self.cues.partition_point(|sound| sound.start < first);
            for sound in self.cues[from..]
                .iter()
                .take_while(|sound| sound.start <= last)
            {
                cue(sound.track, &sound.path, sound.volume);
            }
        };
        if initial {
            emit(old, old);
        }
        if self.looping
            && self.duration != 0
            && u64::from(old) + advance >= u64::from(self.duration)
        {
            // After a long pause, replay only the most recent cycle of audio cues.
            let last = if advance >= u64::from(self.duration) {
                frame
            } else {
                old
            };
            emit(last + 1, self.duration);
            emit(0, frame);
            return true;
        }
        if frame > old {
            emit(old + 1, frame);
        }
        frame != old
    }

    pub fn sprites(&self) -> impl Iterator<Item = Sprite<'_>> {
        let frame = self.frame();
        self.clips.iter().filter_map(move |clip| {
            if !(clip.start..clip.end).contains(&frame) {
                return None;
            }
            let index = frame - clip.start;
            // A linked segment shares its endpoint with its successor.
            let count = u64::from(clip.end - clip.start) + u64::from(clip.linked);
            let interpolate = |from: f64, to: f64, curve: u8, integer: bool| {
                if index == 0 {
                    return from;
                }
                if u64::from(index) == count - 1 {
                    return to;
                }
                let n = count as f64;
                let k = f64::from(index);
                let delta = to - from;
                let (origin, step) = match curve {
                    0 if integer => return from + (k * delta / (n - 1.0)).trunc(),
                    0 => return from + k * delta / n,
                    1 => (
                        to,
                        -delta * ((n - 1.0 - k) * std::f64::consts::FRAC_PI_2 / n).sin(),
                    ),
                    _ => (from, delta * (k * std::f64::consts::FRAC_PI_2 / n).sin()),
                };
                origin
                    + if integer {
                        step.round_ties_even()
                    } else {
                        step
                    }
            };
            let between = |a, b| interpolate(a, b, 0, true);
            let real = |a, b, c| interpolate(a, b, c, false);
            let x = interpolate(clip.from.x, clip.to.x, clip.curves[0], true);
            let y = interpolate(clip.from.y, clip.to.y, clip.curves[1], true);
            let viewport: [i32; 4] = std::array::from_fn(|k| {
                interpolate(
                    f64::from(clip.from.clip[k]),
                    f64::from(clip.to.clip[k]),
                    clip.clip_curves[k % 2],
                    true,
                ) as i32
            });
            let content = match &clip.content {
                ClipContent::Missing => return None,
                ClipContent::Bitmap(image) => SpriteContent::Bitmap(image.frame(index)),
                ClipContent::Text {
                    text,
                    font,
                    height,
                    style,
                    color,
                } => SpriteContent::Text {
                    text,
                    font,
                    // Kept as stored: the user confirmed the New!! badge over the ura-route
                    // button looks the same in the original (Codex's points conversion and
                    // bottom anchor moved it off the button).
                    height: *height,
                    style: *style,
                    color: *color,
                },
                ClipContent::Rectangle { from, to } => SpriteContent::Rectangle {
                    // Native rectangles interpolate inclusive near and far edges independently.
                    width: (interpolate(
                        clip.from.x + from.width - 1.0,
                        clip.to.x + to.width - 1.0,
                        clip.curves[0],
                        true,
                    ) - x
                        + 1.0) as i32,
                    height: (interpolate(
                        clip.from.y + from.height - 1.0,
                        clip.to.y + to.height - 1.0,
                        clip.curves[1],
                        true,
                    ) - y
                        + 1.0) as i32,
                    color: std::array::from_fn(|i| {
                        between(f64::from(from.color[i]), f64::from(to.color[i])).round() as u8
                    }),
                    border_width: between(f64::from(from.border_width), f64::from(to.border_width))
                        .round() as i32,
                    border_color: std::array::from_fn(|i| {
                        between(
                            f64::from(from.border_color[i]),
                            f64::from(to.border_color[i]),
                        )
                        .round() as u8
                    }),
                },
            };
            Some(Sprite {
                content,
                pivot: clip.pivot,
                x,
                y,
                clip: (viewport[2] > 0 && viewport[3] > 0).then_some(viewport),
                flip: clip.flip,
                angle: real(clip.from.angle, clip.to.angle, clip.curves[2]),
                alpha: between(clip.from.alpha, clip.to.alpha).round() as u8,
                scale: (
                    real(clip.from.scale_x, clip.to.scale_x, clip.curves[3]),
                    real(clip.from.scale_y, clip.to.scale_y, clip.curves[4]),
                ),
            })
        })
    }
}

fn resolve(owner: &str, resource: &str) -> io::Result<String> {
    let mut components: Vec<_> = owner.split(['/', '\\']).collect();
    components.pop();
    for component in resource.split(['/', '\\']) {
        match component {
            "" | "." => {}
            ".." => {
                components
                    .pop()
                    .ok_or_else(|| invalid("LiveCinema path escapes the archive"))?;
            }
            value => components.push(value),
        }
    }
    Ok(components.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires HAZAMA_EXE pointing to the Shigatsu Youka archive"]
    fn all_game_timelines_decode_and_sample() -> io::Result<()> {
        let mut archive =
            crate::archive::Archive::open(std::env::var_os("HAZAMA_EXE").expect("HAZAMA_EXE"))?;
        let timelines: Vec<_> = archive
            .entries()
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                matches!(
                    entry
                        .name
                        .rsplit('.')
                        .next()
                        .unwrap()
                        .to_ascii_lowercase()
                        .as_str(),
                    "lcm" | "lmt"
                )
            })
            .map(|(id, entry)| (id, entry.name.clone()))
            .collect();
        assert_eq!(timelines.len(), 750);
        let mut failures = Vec::new();
        for (id, name) in timelines {
            let bytes = archive.read(&name)?;
            let mut missing = 0;
            let mut animated = 0;
            let result = Cinema::parse_animated(&bytes, &name, false, |asset| {
                let raw = archive
                    .read(asset)
                    .or_else(|e| {
                        if e.kind() == io::ErrorKind::NotFound
                            && let Some((dir, file)) = asset.rsplit_once('/')
                        {
                            archive.read(&format!("{dir}/_{file}"))
                        } else {
                            Err(e)
                        }
                    })
                    .inspect_err(|e| missing += usize::from(e.kind() == io::ErrorKind::NotFound))?;
                let image = crate::gal::decode_animation_named(asset, &raw)
                    .map_err(|e| invalid(format!("{asset}: {e}")))?;
                animated += usize::from(image.frame_count() > 1);
                Ok(image)
            });
            let mut cinema = match result {
                Ok(c) => c,
                Err(e) => {
                    failures.push((name, e));
                    continue;
                }
            };
            let mut sprites = 0;
            for frame in 0..cinema.duration() {
                cinema.set_frame(frame);
                for sprite in cinema.sprites() {
                    assert!(
                        sprite.angle.is_finite()
                            && sprite.scale.0.is_finite()
                            && sprite.scale.1.is_finite()
                    );
                    sprites += 1;
                }
            }
            println!(
                "R{id:04}\t{}\t{}\t{sprites}\t{animated}\t{missing}",
                cinema.duration(),
                cinema.clips.len() + cinema.cues.len()
            );
        }
        assert!(failures.is_empty(), "{failures:?}");
        Ok(())
    }

    #[test]
    fn stage_background_mirror_and_animated_clip_use_their_own_fields() {
        for (header, color, expected) in [
            (b"LiveCinema113", -1i32, None),
            (b"LiveCinema113", 0, Some(0)),
            (b"LiveCinema113", 0xabcdef, Some(0xabcdef)),
            (b"LiveMotion113", 0, None),
        ] {
            let mut data = header.to_vec();
            data.extend(32i32.to_le_bytes());
            data.extend(16i32.to_le_bytes());
            data.extend(color.to_le_bytes());
            data.extend([0; 13]);
            data.extend(1u32.to_le_bytes());
            let mut record = [0; 167];
            record[1..5].copy_from_slice(&(-1i32).to_le_bytes());
            record[5..9].copy_from_slice(&3i32.to_le_bytes());
            record[25] = 1;
            record[27] = 1; // surface selection, independent of flip Y
            for (i, v) in [-2i32, 3, 10, 4, 8, 1, 4, 0].into_iter().enumerate() {
                let offset = 32 + 68 + i * 4;
                record[offset..offset + 4].copy_from_slice(&v.to_le_bytes());
            }
            data.extend(record);
            data.extend(5u32.to_le_bytes());
            data.extend(b"a.gal");
            let mut movie = Cinema::parse(&data, "test.lcm", false, |_| {
                Ok(Bitmap {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                    opaque: true,
                    hd: None,
                })
            })
            .unwrap();
            assert_eq!(movie.background, expected);
            let sprite = movie.sprites().next().unwrap();
            assert_eq!(sprite.flip, (true, false));
            assert_eq!(sprite.clip, Some([-2, 3, 10, 4]));
            movie.set_frame(1);
            assert_eq!(movie.sprites().next().unwrap().clip, Some([3, 2, 7, 2]));
            movie.set_frame(2);
            assert_eq!(movie.sprites().next().unwrap().clip, None);
        }
    }

    #[test]
    fn missing_artwork_replaces_its_keyframe_without_losing_sound_or_other_tracks() {
        for header in [b"LiveCinema112", b"LiveCinema113"] {
            let mut data = header.to_vec();
            data.extend(32u32.to_le_bytes());
            data.extend(32u32.to_le_bytes());
            data.extend([0; 17]);
            data.extend(4u32.to_le_bytes());
            for (track, start, path) in [
                (1u32, 0u32, "a.gal"),
                (1, 2, "absent.gal"),
                (2, 0, "b.gal"),
                (3, 2, "ok.ogg"),
            ] {
                let sound = path.ends_with(".ogg");
                let mut clip = [0; 28];
                clip[1..5].copy_from_slice(&(-1i32).to_le_bytes());
                clip[0] = if sound { 4 } else { 0 };
                clip[5..9].copy_from_slice(&(if path == "a.gal" { 2u32 } else { 6 }).to_le_bytes());
                clip[9..13].copy_from_slice(&track.to_le_bytes());
                clip[13..17].copy_from_slice(&start.to_le_bytes());
                clip[24..28].copy_from_slice(&0x10000u32.to_le_bytes());
                data.extend(clip);
                if header == b"LiveCinema113" {
                    data.extend(3u32.to_le_bytes());
                    data.extend(b"cue");
                }
                if !sound {
                    data.extend([0; 135]);
                }
                data.extend((path.len() as u32).to_le_bytes());
                data.extend(path.as_bytes());
                if sound {
                    let mut props = [0; 18];
                    props[4..8].copy_from_slice(&75i32.to_le_bytes());
                    data.extend(props);
                }
            }
            let mut cinema = Cinema::parse(&data, "dir/intro.lcm", false, |path| {
                if path == "dir/absent.gal" {
                    return Err(io::ErrorKind::NotFound.into());
                }
                Ok(Bitmap {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                    opaque: true,
                    hd: None,
                })
            })
            .unwrap();
            assert_eq!(cinema.sprites().count(), 2);
            let mut cues = Vec::new();
            cinema.tick(34, |track, path, volume| {
                cues.push((track, path.to_string(), volume))
            });
            assert_eq!(cues, vec![(3, "dir/ok.ogg".to_string(), 75)]);
            assert_eq!(cinema.sprites().count(), 1);
            assert_eq!(cinema.duration(), 8);
            assert!(
                Cinema::parse(&data, "dir/intro.lcm", false, |_| Err(
                    io::ErrorKind::InvalidData.into()
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn a_short_segment_expires_while_its_container_keeps_running() {
        let mut cinema = Cinema {
            size: (1, 1),
            background: None,
            duration: 120,
            elapsed: 0,
            started: false,
            first_frame: 0,
            looping: false,
            clips: vec![Clip {
                name: String::new(),
                start: 0,
                end: 30,
                priority: 1,
                linked: false,
                curves: [0; 5],
                flip: (false, false),
                clip_curves: [0; 2],
                content: ClipContent::Bitmap(Arc::new(Animation::still(Bitmap {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                    opaque: true,
                    hd: None,
                }))),
                pivot: (0.0, 0.0),
                from: Transform {
                    clip: [0; 4],
                    x: 0.0,
                    y: 0.0,
                    angle: 0.0,
                    alpha: 255.0,
                    scale_x: 1.0,
                    scale_y: 1.0,
                },
                to: Transform {
                    clip: [0; 4],
                    x: 10.0,
                    y: 20.0,
                    angle: 0.0,
                    alpha: 100.0,
                    scale_x: 2.0,
                    scale_y: 1.0,
                },
            }],
            cues: Vec::new(),
        };
        cinema.start_at(29);
        let sprite = cinema.sprites().next().unwrap();
        assert_eq!((sprite.x, sprite.y, sprite.alpha), (10.0, 20.0, 100));
        assert_eq!(sprite.scale, (2.0, 1.0));
        cinema.start_at(30);
        assert!(cinema.sprites().next().is_none());
        cinema.finish();
        assert!(cinema.sprites().next().is_none());
    }

    #[test]
    fn exact_loop_steps_deliver_cues_in_order_without_repeating_frame_zero() {
        let mut cinema = Cinema {
            size: (1, 1),
            background: None,
            duration: 3,
            elapsed: 0,
            started: false,
            first_frame: 0,
            looping: true,
            clips: Vec::new(),
            cues: (0..3)
                .map(|frame| Cue {
                    start: frame,
                    track: frame,
                    path: String::new(),
                    volume: 1000,
                })
                .collect(),
        };
        let mut heard = Vec::new();
        let mut play = |track, _: &str, _| heard.push(track);
        cinema.tick(0, &mut play);
        cinema.tick(0, &mut play);
        assert!(cinema.tick(50, &mut play));
        assert!(cinema.tick(67, &mut play));
        assert_eq!(heard, [0, 1, 2, 0, 2, 0, 1]);
    }

    #[test]
    fn reads_rectangle_flags_in_112_and_names_in_113() {
        for (header, offset) in [
            (b"LiveCinema112", 0),
            (b"LiveCinema113", 4),
            (b"LiveMotion113", 4),
        ] {
            let mut data = header.to_vec();
            data.extend(32u32.to_le_bytes());
            data.extend(32u32.to_le_bytes());
            data.extend([0; 17]);
            data.extend(1u32.to_le_bytes());
            let mut clip = vec![0; 144 + offset];
            clip[0] = 2;
            clip[1..5].copy_from_slice(&(-1i32).to_le_bytes());
            for (field, value) in [
                (5, 4i32),
                (24 + offset, if offset == 0 { 0x100 } else { 4 }),
                (32 + offset, -8),
                (46 + offset, 1),
                (54 + offset, 24),
                (58 + offset, 8),
                (62 + offset, 32),
                (66 + offset, 16),
                (70 + offset, 0x400000),
                (74 + offset, 0x800000),
            ] {
                clip[field..field + 4].copy_from_slice(&value.to_le_bytes());
            }
            data.extend(&clip[..28 + offset]);
            if offset != 0 {
                data.extend(b"wipe");
            }
            data.extend(&clip[28 + offset..]);
            let mut cinema = Cinema::parse(&data, "test.lcm", false, |_| {
                panic!("a rectangle does not use a bitmap")
            })
            .unwrap();
            assert!(cinema.tick(34, |_, _, _| {}));
            let sprite = cinema.sprites().next().unwrap();
            assert_eq!(sprite.y, -3.0);
            assert_eq!(sprite.alpha, 170);
            assert!(matches!(
                sprite.content,
                SpriteContent::Rectangle {
                    width: 29,
                    height: 13,
                    color: [0, 0, 106],
                    ..
                }
            ));
        }
    }

    #[test]
    fn linked_bitmap_starts_at_previous_end_and_inherits_its_opacity() {
        for (header, record_size, alpha_offset) in
            [(b"LiveCinema112", 163, 87), (b"LiveCinema113", 167, 91)]
        {
            let mut data = header.to_vec();
            data.extend(1u32.to_le_bytes());
            data.extend(1u32.to_le_bytes());
            data.extend([0; 17]);
            data.extend(2u32.to_le_bytes());
            for initial in [true, false] {
                let mut clip = vec![0; record_size];
                clip[1..5].copy_from_slice(&(if initial { -1i32 } else { 0 }).to_le_bytes());
                clip[5..9].copy_from_slice(&30u32.to_le_bytes());
                if initial {
                    clip[alpha_offset..alpha_offset + 4].copy_from_slice(&100u32.to_le_bytes());
                }
                clip[alpha_offset + 4..alpha_offset + 8].copy_from_slice(&100u32.to_le_bytes());
                for field in [
                    alpha_offset - 17,
                    alpha_offset - 9,
                    alpha_offset + 43,
                    alpha_offset + 51,
                ] {
                    clip[field..field + 8].copy_from_slice(&1f64.to_le_bytes());
                }
                data.extend(clip);
                data.extend(8u32.to_le_bytes());
                data.extend(b"clip.gal");
            }
            let mut cinema = Cinema::parse(&data, "test.lcm", true, |_| {
                Ok(Bitmap {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                    opaque: true,
                    hd: None,
                })
            })
            .unwrap();
            assert_eq!(cinema.duration(), 60);
            for elapsed in [0, 17, 233, 250, 500] {
                cinema.tick(elapsed, |_, _, _| {});
                let sprites: Vec<_> = cinema.sprites().collect();
                assert_eq!(sprites.len(), 1);
                assert_eq!(sprites[0].alpha, 100);
            }
        }
    }

    #[test]
    fn reads_opacity_keyframes_and_samples_from_the_script_index() {
        for (header, record_size, alpha_offset) in
            [(b"LiveCinema112", 163, 87), (b"LiveCinema113", 167, 91)]
        {
            let mut data = header.to_vec();
            data.extend(1u32.to_le_bytes());
            data.extend(1u32.to_le_bytes());
            data.extend([0; 17]);
            data.extend(1u32.to_le_bytes());
            let mut clip = vec![0; record_size];
            clip[1..5].copy_from_slice(&(-1i32).to_le_bytes());
            clip[5..9].copy_from_slice(&3u32.to_le_bytes());
            clip[alpha_offset + 4..alpha_offset + 8].copy_from_slice(&150u32.to_le_bytes());
            for (field, zoom) in [
                (alpha_offset - 17, 2.0f64),
                (alpha_offset - 9, 1.0),
                (alpha_offset + 43, 1.0),
                (alpha_offset + 51, 3.0),
            ] {
                clip[field..field + 8].copy_from_slice(&zoom.to_le_bytes());
            }
            data.extend(clip);
            data.extend(8u32.to_le_bytes());
            data.extend(b"clip.gal");

            let mut cinema = Cinema::parse(&data, "test.lcm", false, |_| {
                Ok(Bitmap {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                    opaque: true,
                    hd: None,
                })
            })
            .unwrap();
            let alpha = |cinema: &Cinema| cinema.sprites().next().unwrap().alpha;
            assert_eq!(alpha(&cinema), 255);
            assert_eq!(cinema.sprites().next().unwrap().scale, (2.0, 1.0));
            cinema.start_at(2);
            assert_eq!(alpha(&cinema), 150);
            assert_eq!(cinema.millis(), 17);
            assert!(cinema.tick(cinema.millis(), |_, _, _| {}));
            assert_eq!(alpha(&cinema), 150);
            assert_eq!(cinema.sprites().next().unwrap().scale, (1.0, 3.0));
            cinema.elapsed = 0;
            cinema.looping = true;
            cinema.tick(17, |_, _, _| {});
            assert_eq!(alpha(&cinema), 255);
        }
    }

    #[test]
    fn one_shot_cinema_tracks_frame_duration_and_finish() {
        let mut cinema = Cinema {
            size: (16, 16),
            background: None,
            duration: 10,
            elapsed: 0,
            started: false,
            first_frame: 0,
            looping: false,
            clips: Vec::new(),
            cues: Vec::new(),
        };
        assert_eq!(cinema.duration(), 10);
        assert_eq!(cinema.frame(), 0);
        assert!(!cinema.finished());
        cinema.set_frame(4);
        assert_eq!(cinema.frame(), 4);
        assert!(!cinema.finished());
        cinema.finish();
        assert_eq!(cinema.frame(), 9);
        assert!(cinema.finished());

        cinema.looping = true;
        cinema.set_frame(3);
        cinema.finish();
        assert_eq!(cinema.frame(), 3);
        assert!(!cinema.finished());
    }

    #[test]
    fn parses_text_clip_record_kind_1_in_both_formats() {
        for (header, offset) in [(b"LiveCinema112", 0), (b"LiveCinema113", 4)] {
            let mut data = header.to_vec();
            data.extend(64u32.to_le_bytes());
            data.extend(32u32.to_le_bytes());
            data.extend([0; 17]);
            data.extend(1u32.to_le_bytes()); // 1 record

            let mut head = vec![0u8; 28];
            head[1..5].copy_from_slice(&(-1i32).to_le_bytes());
            head[0] = 1; // record kind 1 (text clip)
            head[5..9].copy_from_slice(&12u32.to_le_bytes()); // duration = 12 frames
            head[13..17].copy_from_slice(&3u32.to_le_bytes()); // start = frame 3
            data.extend_from_slice(&head);
            if offset != 0 {
                data.extend(4u32.to_le_bytes());
                data.extend_from_slice(b"txt0");
            }
            data.extend(vec![0u8; 135]);
            // Pascal text, 1-byte style flag, Pascal font name, 14-byte typography tail
            data.extend(5u32.to_le_bytes());
            data.extend_from_slice(b"hello");
            data.push(1);
            data.extend(4u32.to_le_bytes());
            data.extend_from_slice(b"font");
            data.extend_from_slice(&[0u8; 14]);

            let cinema = Cinema::parse(&data, "caption.lcm", false, |_| {
                panic!("text clips do not load bitmaps")
            })
            .unwrap();
            assert_eq!(cinema.duration(), 15);
            assert_eq!(cinema.frame(), 0);
        }
    }
}
