//! Wipes in logical screen coordinates. Evaluate axis mappings once per line
//! or column and copy complete pixels, including the last partial strip.
use super::{Bitmap, Transition, noise};

// Normalized activation times measured on a uniform two-color test. The
// native dither repeats at 64 logical pixels on both axes.
const DITHER: &[u8; 4096] = include_bytes!("../dither-phase.bin");

impl Transition {
    pub(super) fn render_wipe(&self, p: f64, out: &mut Bitmap) -> bool {
        let (w, h) = (out.width, out.height);
        let a = &self.before.rgba;
        let b = &self.after.rgba;
        let span = self.params[0].max(1) as usize;
        match self.mode {
            2..=5 | 16 | 17 | 32 | 33 => self.strips(p, out),
            9 | 10 => self.grid(p, out),
            11 | 38 => {
                let t = (256.0 * p) as usize;
                let side = span.max(10);
                for y in 0..h {
                    // BLOCKRANDOM uses its own ordering on every run.
                    let mut x = 0;
                    while x < w {
                        let (n, show) = if self.mode == 11 {
                            (1, (DITHER[(y % 64) * 64 + x % 64] as usize) < t)
                        } else {
                            (side.min(w - x), noise(x / side, y / side) < p)
                        };
                        let range = (y * w + x) * 4..(y * w + x + n) * 4;
                        let source = if show { b } else { a };
                        out.rgba[range.clone()].copy_from_slice(&source[range]);
                        x += n;
                    }
                }
            }
            15 | 30 => self.rescale(p, out),
            24 => self.ripple(p, out),
            29 => self.fragments(p, out),
            _ => return false,
        }
        true
    }

    fn strips(&self, p: f64, out: &mut Bitmap) {
        let (w, h) = (out.width, out.height);
        let horizontal = self.mode.is_multiple_of(2);
        let len = if horizontal { w } else { h };
        let span = if self.params[0] <= 0 {
            16
        } else {
            self.params[0] as usize
        }
        .min(len);
        let extent = (1.0 - (2.0 * p - 1.0).abs()) * len as f64;
        let edge = extent as usize;
        let flip = |i: usize| if self.reverse { len - 1 - i } else { i };
        let map: Vec<_> = (0..len)
            .map(|pos| {
                let i = flip(pos);
                let (after, source) = match self.mode {
                    2 | 3 => (i % span < (p * span as f64) as usize, i),
                    4 | 5 => {
                        // Each successive strip starts one interval later, with
                        // a short fringe of partially opened strips at the edge.
                        let interval = self.params[1].max(0) as usize;
                        let steps = len.div_ceil(span);
                        let reveal = if steps == 1 || interval == 0 {
                            (p * span as f64) as usize
                        } else {
                            let elapsed = p * (steps as f64 * interval as f64 + span as f64);
                            (elapsed - (i / span * interval) as f64).max(0.0) as usize
                        };
                        (i % span < reveal, i)
                    }
                    // SUDARE extends the exposed edge. RUBBER stretches a band
                    // behind that edge. Neither introduces a black border.
                    16 | 17 => (p >= 0.5, i.max(edge.min(len - 1))),
                    _ => {
                        let k = if i < edge {
                            let slope = (1.0 - extent / len as f64) * 0.5;
                            (extent - (extent - i as f64) * slope).floor() as usize
                        } else {
                            i
                        };
                        (p >= 0.5, k.min(len - 1))
                    }
                };
                (
                    if after {
                        &self.after.rgba
                    } else {
                        &self.before.rgba
                    },
                    flip(source),
                )
            })
            .collect();
        if horizontal {
            for (y, row) in out.rgba.chunks_exact_mut(w * 4).enumerate() {
                for (d, &(src, sx)) in row.chunks_exact_mut(4).zip(&map) {
                    let j = (y * w + sx) * 4;
                    d.copy_from_slice(&src[j..j + 4]);
                }
            }
        } else {
            for (row, (src, sy)) in out.rgba.chunks_exact_mut(w * 4).zip(map) {
                row.copy_from_slice(&src[sy * w * 4..(sy + 1) * w * 4]);
            }
        }
    }

    fn grid(&self, p: f64, out: &mut Bitmap) {
        let (w, h) = (out.width, out.height);
        let size = self.params[0].max(1) as usize;
        let count = if self.mode == 9 { w } else { h }.div_ceil(size);
        let delay = f64::from(self.params[1].max(0));
        let duration = f64::from(self.duration);
        let delay = delay.min(duration / (count + 1) as f64);
        let active = (duration - delay * count.saturating_sub(1) as f64).max(1.0);
        out.rgba.copy_from_slice(&self.before.rgba);
        for id in 0..count {
            let order = if self.reverse { count - 1 - id } else { id };
            let k = ((p * duration - order as f64 * delay) / active).clamp(0.0, 1.0);
            let side = (size as f64 * k).round() as usize;
            if side == 0 {
                continue;
            }
            let inset = (size - side) / 2;
            let (left, top) = if self.mode == 9 {
                (id * size + inset, inset)
            } else {
                (inset, id * size + inset)
            };
            let (dx, dy) = if self.mode == 9 { (w, size) } else { (size, h) };
            for y in (top..h).step_by(dy) {
                for x in (left..w).step_by(dx) {
                    for yy in y..(y + side).min(h) {
                        let range = (yy * w + x) * 4..(yy * w + (x + side).min(w)) * 4;
                        blend(
                            &mut out.rgba[range.clone()],
                            &self.before.rgba[range.clone()],
                            &self.after.rgba[range],
                            k,
                        );
                    }
                }
            }
        }
    }

    fn rescale(&self, p: f64, out: &mut Bitmap) {
        let (w, h) = (out.width, out.height);
        let zoom = self.mode == 30;
        let dist = (p * 2.0 - 1.0).abs();
        let lut = |len: usize, center: i32| {
            let center = center.clamp(0, len as i32) as f64;
            let count = if zoom {
                (len as f64 * dist).round().max(1.0)
            } else {
                ((dist * 0.225 + 0.025) * len as f64).round().max(1.0)
            };
            (0..len)
                .map(|i| {
                    let cell = ((i as f64 + 0.5) * count / len as f64).floor();
                    let src = if zoom {
                        (len as f64 - count) * center / len as f64 + cell
                    } else {
                        (cell + 0.5) * len as f64 / count
                    };
                    (src as usize).min(len - 1)
                })
                .collect::<Vec<_>>()
        };
        let xs = lut(w, self.params[0]);
        let ys = lut(h, self.params[1]);
        let mix = if zoom {
            f64::from(p >= 0.5)
        } else if p < 0.5 {
            (p - 0.25).max(0.0)
        } else {
            (p * 2.0 - 0.5).min(1.0)
        };
        let weight = (mix * 256.0) as u32;
        for (row, sy) in out.rgba.chunks_exact_mut(w * 4).zip(ys) {
            for (dst, sx) in row.chunks_exact_mut(4).zip(&xs) {
                let j = (sy * w + sx) * 4;
                for (c, v) in dst[..3].iter_mut().enumerate() {
                    *v = ((u32::from(self.before.rgba[j + c]) * (256 - weight)
                        + u32::from(self.after.rgba[j + c]) * weight)
                        >> 8) as u8;
                }
            }
        }
    }

    fn ripple(&self, p: f64, out: &mut Bitmap) {
        let (w, h) = (out.width, out.height);
        let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
        let radius = p * (cx.hypot(cy) + 200.0) - 100.0;
        let amplitude = f64::from(self.params[0].clamp(1, 100));
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f64 - cx, y as f64 - cy);
                let r = (dx * dx + dy * dy).sqrt();
                let delta = r - radius;
                let image = if delta < 0.0 {
                    &self.after
                } else {
                    &self.before
                };
                let offset = if delta.abs() < 100.0 && r > 0.0 {
                    (delta * std::f64::consts::PI / 50.0).sin()
                        * amplitude
                        * (1.0 - delta.abs() / 100.0)
                        / r
                } else {
                    0.0
                };
                let sx = ((x as f64 + dx * offset).round() as usize).min(w - 1);
                let sy = ((y as f64 + dy * offset).round() as usize).min(h - 1);
                let j = (sy * w + sx) * 4;
                let i = (y * w + x) * 4;
                out.rgba[i..i + 4].copy_from_slice(&image.rgba[j..j + 4]);
            }
        }
    }

    fn fragments(&self, p: f64, out: &mut Bitmap) {
        let (w, h) = (out.width, out.height);
        out.rgba.copy_from_slice(&self.after.rgba);
        let side = self.params[0].max(16) as usize;
        for y in (0..h).step_by(side) {
            for x in (0..w).step_by(side) {
                let k = noise(x / side, y / side);
                let cx = x as f64 + (noise(y + 1, x + 1) - 0.5) * p * w as f64 * 0.6;
                let cy = y as f64 + h as f64 * (1.8 * p * p - k * p * 0.75);
                let (dx, dy) = (cx.round() as i64, cy.round() as i64);
                if dx >= w as i64 || dy >= h as i64 {
                    continue;
                }
                let skip = (-dx).max(0) as usize;
                let dst = dx.max(0) as usize;
                let count = side.min(w - x).saturating_sub(skip).min(w - dst);
                if count == 0 {
                    continue;
                }
                for line in (-dy).max(0) as usize..side.min(h - y).min((h as i64 - dy) as usize) {
                    let to = ((dy + line as i64) as usize * w + dst) * 4;
                    let from = ((y + line) * w + x + skip) * 4;
                    out.rgba[to..to + 4 * count]
                        .copy_from_slice(&self.before.rgba[from..from + 4 * count]);
                }
            }
        }
    }
}

fn blend(dst: &mut [u8], a: &[u8], b: &[u8], p: f64) {
    if p >= 1.0 {
        dst.copy_from_slice(b);
        return;
    }
    let weight = (p * 256.0) as u32;
    for ((d, &a), &b) in dst.iter_mut().zip(a).zip(b) {
        *d = ((u32::from(a) * (256 - weight) + u32::from(b) * weight) >> 8) as u8;
    }
}
