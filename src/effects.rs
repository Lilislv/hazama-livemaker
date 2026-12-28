//! Screen transitions in 960x540 game coordinates. The renderer consumes the resulting bitmap.
use crate::gal::Bitmap;

mod wipes;

#[derive(Clone, Debug)]
pub(crate) struct Transition {
    before: Bitmap,
    after: Bitmap,
    pub mode: u32,
    pub duration: u32,
    pub elapsed: u32,
    reverse: bool,
    params: [i32; 2],
    blurred: Option<std::sync::Arc<(Bitmap, Bitmap)>>,
}

impl Transition {
    pub fn new(
        before: Bitmap,
        after: Bitmap,
        mode: u32,
        duration: u32,
        reverse: bool,
        params: [i32; 2],
        prepared: bool,
    ) -> Self {
        let blurred = matches!(mode, 25 | 26).then(|| {
            let radius = after.width.min(after.height) / 20;
            // After a cut, the native blur starts with a black scratch surface.
            // A preceding timed transition instead supplies the outgoing image.
            let first = if prepared {
                blur(&before, radius)
            } else {
                Bitmap {
                    width: before.width,
                    height: before.height,
                    rgba: [0, 0, 0, 255].repeat(before.width * before.height),
                    opaque: true,
                    hd: None,
                }
            };
            std::sync::Arc::new((first, blur(&after, radius)))
        });
        Self {
            blurred,
            before,
            after,
            mode,
            duration: duration.max(1),
            elapsed: 0,
            reverse,
            params,
        }
    }

    // Let the compositor blend full-resolution frames in its worker bands.
    // The animation clock should never allocate a whole HD image per tick.
    pub fn fade_layers(&self) -> Option<(&Bitmap, &Bitmap, u8)> {
        if self.mode != 1 || !self.before.opaque || !self.after.opaque {
            return None;
        }
        let alpha = (u64::from(self.elapsed) * 255 + u64::from(self.duration / 2))
            / u64::from(self.duration);
        Some((&self.before, &self.after, alpha.min(255) as u8))
    }

    // White and black shift each channel by the same amount, with saturation.
    // Flash starts on the destination. A blurred wipe switches surfaces at
    // peak brightness, so text on the new surface cannot leak into the old one.
    fn screen_tone(&self, out: &mut Bitmap) {
        let phase =
            |steps: u64| (u64::from(self.elapsed) * steps / u64::from(self.duration)) as u32;
        let (source, soft, weight, offset) = if let Some(pair) = &self.blurred {
            let k = phase(639);
            match k {
                0..=255 => (&self.before, Some(&pair.0), k, 0),
                256..=319 => (&pair.0, None, 0, 4 * (k - 256)),
                320..=383 => (&pair.1, None, 0, 4 * (383 - k)),
                _ => (&self.after, Some(&pair.1), 639 - k, 0),
            }
        } else if self.mode == 14 {
            (&self.after, None, 0, 255 - phase(255))
        } else {
            let k = if matches!(self.mode, 20 | 21) {
                phase(767).saturating_sub(128).min(511)
            } else {
                phase(511)
            };
            (
                if k < 256 { &self.before } else { &self.after },
                None,
                0,
                k.min(511 - k),
            )
        };
        let dark = matches!(self.mode, 13 | 21 | 26);
        let tint = |v: u8| {
            if dark {
                v.saturating_sub(offset as u8)
            } else {
                v.saturating_add(offset as u8)
            }
        };
        let w = out.width.min(source.width);
        for y in 0..out.height.min(source.height) {
            let src = y * source.width * 4;
            let dst = y * out.width * 4;
            let from = &source.rgba[src..src + w * 4];
            let to = &mut out.rgba[dst..dst + w * 4];
            if let Some(soft) = soft {
                let detail = &soft.rgba[src..src + w * 4];
                for ((d, &a), &b) in to.iter_mut().zip(from).zip(detail) {
                    *d = ((u32::from(a) * (256 - weight) + u32::from(b) * weight) >> 8) as u8;
                }
            } else {
                for (d, a) in to.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
                    for c in 0..3 {
                        d[c] = tint(a[c]);
                    }
                }
            }
        }
    }

    pub fn sample(&self) -> Bitmap {
        let p = (self.elapsed as f64 / self.duration as f64).clamp(0.0, 1.0);
        if p == 0.0 && self.mode != 14 {
            return self.before.clone();
        }
        if p == 1.0 {
            return self.after.clone();
        }
        let (w, h) = (self.after.width, self.after.height);
        let mut out = Bitmap {
            width: w,
            height: h,
            rgba: vec![255; w * h * 4],
            opaque: true,
            hd: None,
        };
        // Full-screen fades have no spatial component. Sample each byte directly
        // and avoid a polar-coordinate calculation for every pixel of every frame.
        if matches!(self.mode, 1 | 19) && (self.before.width, self.before.height) == (w, h) {
            let p = if self.mode == 19 {
                (2.0 * p - 0.5).clamp(0.0, 1.0)
            } else {
                p
            };
            for ((dst, a), b) in out
                .rgba
                .chunks_exact_mut(4)
                .zip(self.before.rgba.chunks_exact(4))
                .zip(self.after.rgba.chunks_exact(4))
            {
                for c in 0..3 {
                    dst[c] = lerp(a[c], b[c], p);
                }
            }
            return out;
        }
        if matches!(self.mode, 12..=14 | 20 | 21 | 25 | 26) {
            self.screen_tone(&mut out);
            return out;
        }
        if (self.before.width, self.before.height) == (w, h)
            && w > 0
            && h > 0
            && self.render_wipe(p, &mut out)
        {
            return out;
        }
        let triangle = 1.0 - (2.0 * p - 1.0).abs();
        let span = if self.params[0] > 0 {
            self.params[0].clamp(2, 256) as usize
        } else {
            32
        };
        for y in 0..h {
            for x in 0..w {
                let xx = if self.reverse { w - 1 - x } else { x };
                let yy = if self.reverse { h - 1 - y } else { y };
                let nx = xx as f64 / w as f64;
                let ny = yy as f64 / h as f64;
                let dx = nx - 0.5;
                let dy = ny - 0.5;
                let radius = (dx * dx + dy * dy).sqrt();
                let angle = || (dy.atan2(dx) / std::f64::consts::TAU + 1.25).fract();
                let mut a = at(&self.before, x as f64, y as f64);
                let mut b = at(&self.after, x as f64, y as f64);
                let mix = match self.mode {
                    1 => p,
                    6 => {
                        let shift = p * w as f64;
                        let sx = xx as f64 + shift;
                        if sx < w as f64 {
                            a = at(
                                &self.before,
                                if self.reverse {
                                    w as f64 - 1.0 - sx
                                } else {
                                    sx
                                },
                                y as f64,
                            );
                            0.0
                        } else {
                            b = at(
                                &self.after,
                                if self.reverse {
                                    2.0 * w as f64 - 1.0 - sx
                                } else {
                                    sx - w as f64
                                },
                                y as f64,
                            );
                            1.0
                        }
                    }
                    7 => {
                        let sy = yy as f64 + p * h as f64;
                        if sy < h as f64 {
                            a = at(
                                &self.before,
                                x as f64,
                                if self.reverse {
                                    h as f64 - 1.0 - sy
                                } else {
                                    sy
                                },
                            );
                            0.0
                        } else {
                            b = at(
                                &self.after,
                                x as f64,
                                if self.reverse {
                                    2.0 * h as f64 - 1.0 - sy
                                } else {
                                    sy - h as f64
                                },
                            );
                            1.0
                        }
                    }
                    8 => f64::from(
                        ((xx % span) as f64 + (yy % span) as f64) / (2.0 * span as f64) < p,
                    ),
                    18 | 36 => f64::from(radius < std::f64::consts::FRAC_1_SQRT_2 * p),
                    22 | 23 => {
                        let sa = if self.mode == 22 {
                            (1.0 - p).max(0.001)
                        } else {
                            1.0 + 3.0 * p
                        };
                        let sb = if self.mode == 23 { p.max(0.001) } else { 1.0 };
                        a = scaled(&self.before, x, y, sa);
                        b = scaled(&self.after, x, y, sb);
                        p
                    }
                    27 | 28 => {
                        let shift = ((if self.mode == 27 { ny } else { nx })
                            * std::f64::consts::TAU
                            + p * 6.0)
                            .sin()
                            * triangle
                            * 80.0;
                        let (sx, sy) = if self.mode == 27 {
                            (x as f64 + shift, y as f64)
                        } else {
                            (x as f64, y as f64 + shift)
                        };
                        a = at(&self.before, sx, sy);
                        b = at(&self.after, sx, sy);
                        p
                    }
                    31 | 34 => f64::from(angle() < p),
                    35 => f64::from((angle() * 2.0).fract() < p),
                    37 => f64::from(((angle() + radius * 4.0).fract() + radius) / 1.71 < p),
                    _ => p,
                };
                let index = (y * w + x) * 4;
                for c in 0..3 {
                    out.rgba[index + c] = lerp(a[c], b[c], mix);
                }
            }
        }
        out
    }
}

fn noise(x: usize, y: usize) -> f64 {
    let n = (x as u32).wrapping_mul(0x9e3779b9) ^ (y as u32).wrapping_mul(0x85ebca6b);
    f64::from(n.wrapping_mul(0xc2b2ae35).rotate_left(13)) / u32::MAX as f64
}
fn lerp(a: u8, b: u8, p: f64) -> u8 {
    (a as f64 * (1.0 - p) + b as f64 * p)
        .round()
        .clamp(0.0, 255.0) as u8
}
fn at(image: &Bitmap, x: f64, y: f64) -> [u8; 3] {
    if x < 0.0 || y < 0.0 || x >= image.width as f64 || y >= image.height as f64 {
        return [0; 3];
    }
    let i = (y as usize * image.width + x as usize) * 4;
    image.rgba[i..i + 3].try_into().unwrap()
}
fn scaled(image: &Bitmap, x: usize, y: usize, s: f64) -> [u8; 3] {
    at(
        image,
        (x as f64 - image.width as f64 / 2.0) / s + image.width as f64 / 2.0,
        (y as f64 - image.height as f64 / 2.0) / s + image.height as f64 / 2.0,
    )
}
fn blur(image: &Bitmap, r: usize) -> Bitmap {
    let mut out = image.clone();
    out.hd = None;
    if r == 0 {
        return out;
    }
    let (w, h) = (image.width, image.height);
    let mut temp = image.rgba.clone();
    box_pass(&image.rgba, &mut temp, w, h, r, false);
    box_pass(&temp, &mut out.rgba, w, h, r, true);
    out
}
fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, vertical: bool) {
    let (lines, len) = if vertical { (w, h) } else { (h, w) };
    for line in 0..lines {
        let index = |p: usize| {
            if vertical {
                (p * w + line) * 4
            } else {
                (line * w + p) * 4
            }
        };
        let mut prefix = vec![[0u32; 3]; len + 1];
        for p in 0..len {
            for c in 0..3 {
                prefix[p + 1][c] = prefix[p][c] + u32::from(src[index(p) + c]);
            }
        }
        for p in 0..len {
            let a = p.saturating_sub(r);
            let b = (p + r + 1).min(len);
            for c in 0..3 {
                dst[index(p) + c] = ((prefix[b][c] - prefix[a][c]) / (b - a) as u32) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_frame_fades_match_reference_channel_rounding() {
        let image = |t: u8| Bitmap {
            width: 256,
            height: 1,
            rgba: (0..=255u8).flat_map(|x| [x ^ t, 255 - x, t, 255]).collect(),
            opaque: true,
            hd: None,
        };
        for mode in [1, 12, 13, 14] {
            let mut t = Transition::new(image(0), image(255), mode, 100, false, [0; 2], true);
            for step in [1, 25, 48, 50, 51, 75, 99] {
                t.elapsed = step;
                let p = step as f64 / 100.0;

                for (i, &channel) in t.sample().rgba.iter().enumerate() {
                    let a = t.before.rgba[i];
                    let b = t.after.rgba[i];
                    let expected = if i % 4 == 3 {
                        255
                    } else if mode == 1 {
                        lerp(a, b, p)
                    } else if mode == 14 {
                        b.saturating_add((255 - step * 255 / 100) as u8)
                    } else {
                        let amount = step * 511 / 100;
                        let base = if amount < 256 { a } else { b };
                        let bias = amount.min(511 - amount) as u8;
                        if mode == 12 {
                            base.saturating_add(bias)
                        } else {
                            base.saturating_sub(bias)
                        }
                    };
                    assert_eq!(channel, expected);
                }
            }
        }
    }
    #[test]
    fn blurred_wipe_keeps_surfaces_separate() {
        let image = |color| Bitmap {
            width: 80,
            height: 40,
            rgba: [color, 0, 0, 255].repeat(3200),
            opaque: true,
            hd: None,
        };
        let mut t = Transition::new(image(0), image(180), 25, 639, false, [0; 2], true);
        for (elapsed, red) in [
            (200, 0),
            (256, 0),
            (300, 176),
            (320, 255),
            (383, 180),
            (420, 180),
        ] {
            t.elapsed = elapsed;
            assert_eq!(t.sample().rgba[0], red);
        }
    }

    #[test]
    fn every_registered_wipe_has_exact_endpoints_and_valid_pixels() {
        let image = |color| Bitmap {
            width: 8,
            height: 6,
            rgba: [color, 20, 80, 255].repeat(48),
            opaque: true,
            hd: None,
        };
        for mode in 1..=38 {
            for reverse in [false, true] {
                let mut t =
                    Transition::new(image(50), image(200), mode, 100, reverse, [0; 2], true);
                if mode == 14 {
                    assert!(t.sample().rgba.iter().all(|&x| x == 255));
                } else {
                    assert_eq!(t.sample().rgba, image(50).rgba);
                }
                t.elapsed = 45;
                assert_eq!(t.sample().rgba.len(), 8 * 6 * 4);
                t.elapsed = 100;
                assert_eq!(t.sample().rgba, image(200).rgba);
            }
        }
    }
}
