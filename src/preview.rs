use ab_glyph::{Font, FontArc, FontVec, PxScale, ScaleFont, point};
use hazama_livemaker::gal::Bitmap;
use hazama_livemaker::scene::{CinemaSprite, CinemaSpriteContent, Kind, Layer, Rect, Scene};
use hazama_livemaker::text_layout::{control_glyphs, wrap_lines};
use std::error::Error;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
#[path = "dialogue_gdi.rs"]
mod dialogue_gdi;

pub fn save(scene: &Scene, path: &Path) -> Result<(), Box<dyn Error>> {
    let (width, height) = scene.size();
    let pixels = compose(scene, None, true)?;
    save_rgb(width, height, &pixels, path)
}

pub fn save_rgb(width: u32, height: u32, pixels: &[u8], path: &Path) -> Result<(), Box<dyn Error>> {
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    writer.finish()?;
    Ok(())
}

pub fn compose(
    scene: &Scene,
    video: Option<&Bitmap>,
    debug: bool,
) -> Result<Vec<u8>, Box<dyn Error>> {
    let (width, height) = scene.size();
    let mut pixels = vec![0; width as usize * height as usize * 3];
    let fallback = if !debug && scene.caption_font().is_none() {
        Some(preview_font()?)
    } else {
        None
    };
    let font = if debug {
        None
    } else {
        scene.caption_font().or(fallback.as_ref())
    };
    render(scene, video, font, debug, None, &mut pixels);
    Ok(pixels)
}

pub fn render(
    scene: &Scene,
    video: Option<&Bitmap>,
    font: Option<&FontArc>,
    debug: bool,
    reveal: Option<(&str, &str, usize, f32)>,
    pixels: &mut [u8],
) {
    render_scaled(scene, video, font, debug, reveal, 1.0, pixels);
}

/// Output size for a scale: the scene stays in game units, pixels are `scale` times denser.
pub fn scaled_size(scene: &Scene, scale: f32) -> (u32, u32) {
    let (width, height) = scene.size();
    (
        (width as f32 * scale).round() as u32,
        (height as f32 * scale).round() as u32,
    )
}

#[cfg(windows)]
pub fn fade_frame(scene: &Scene, scale: f32) -> Result<Bitmap, String> {
    let (width, height) = scaled_size(scene, scale);
    let (width, height) = (width as usize, height as usize);
    let mut rgb = vec![0; width * height * 3];
    render_scaled(
        scene,
        None,
        scene.caption_font(),
        false,
        None,
        scale,
        &mut rgb,
    );
    let mut rgba = vec![255; width * height * 4];
    for (out, pixel) in rgba.chunks_exact_mut(4).zip(rgb.chunks_exact(3)) {
        out[..3].copy_from_slice(pixel);
    }
    Ok(Bitmap {
        width,
        height,
        rgba,
        opaque: true,
        hd: None,
    })
}

thread_local! {
    /// Output pixels per game unit while a frame is rendered, and the output surface size.
    static SCALE: std::cell::Cell<(f32, i32, i32)> = const { std::cell::Cell::new((1.0, 0, 0)) };
    /// Output rows `[start, end)` this thread draws; its pixel slice starts at row `start`.
    static BAND: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, i32::MAX)) };
}

/// Offset of output row `y` in this thread's pixel slice.
fn row(y: i32) -> usize {
    (y - BAND.get().0) as usize
}

fn scale() -> f32 {
    SCALE.get().0
}

/// A game-unit rectangle in output pixels, clamped to the surface.
fn scaled(rect: Rect) -> Rect {
    let (s, width, height) = SCALE.get();
    if s == 1.0 {
        return rect;
    }
    let (band_top, band_bottom) = BAND.get();
    let (top_limit, bottom_limit) = (band_top.max(0), band_bottom.min(height));
    let left = ((rect.x as f32 * s).round() as i32).clamp(0, width);
    let top = ((rect.y as f32 * s).round() as i32).clamp(top_limit, bottom_limit);
    let right = (((rect.x + rect.width) as f32 * s).round() as i32).clamp(0, width);
    let bottom =
        (((rect.y + rect.height) as f32 * s).round() as i32).clamp(top_limit, bottom_limit);
    Rect {
        x: left,
        y: top,
        width: (right - left).max(0),
        height: (bottom - top).max(0),
    }
}

/// Render the scene at `scale` output pixels per game unit (1.0 = 960x540). Layout, wrapping and
/// hit areas stay in game units; images use their HD companions when present, text is rasterized
/// at the larger size.
pub fn render_scaled(
    scene: &Scene,
    video: Option<&Bitmap>,
    font: Option<&FontArc>,
    debug: bool,
    reveal: Option<(&str, &str, usize, f32)>,
    scale: f32,
    pixels: &mut [u8],
) {
    render_scaled_impl(scene, video, font, debug, reveal, scale, pixels, None, None);
}

/// Render the scene at `scale` into `rgb` and convert directly to Windows 32-bit `0x00RRGGBB`
/// pixels in parallel inside each band while cache-hot, optionally applying the 440 ms cross-fade.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub fn render_scaled_bgra(
    scene: &Scene,
    video: Option<&Bitmap>,
    font: Option<&FontArc>,
    reveal: Option<(&str, &str, usize, f32)>,
    scale: f32,
    rgb: &mut [u8],
    bgra: &mut [u32],
    fade: Option<(&[u32], u32)>,
) {
    render_scaled_impl(
        scene,
        video,
        font,
        false,
        reveal,
        scale,
        rgb,
        Some(bgra),
        fade,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_scaled_impl(
    scene: &Scene,
    video: Option<&Bitmap>,
    font: Option<&FontArc>,
    debug: bool,
    reveal: Option<(&str, &str, usize, f32)>,
    scale: f32,
    pixels: &mut [u8],
    mut bgra: Option<&mut [u32]>,
    fade: Option<(&[u32], u32)>,
) {
    let (out_width, out_height) = scaled_size(scene, scale);
    let width_usize = out_width as usize;
    let stride = width_usize * 3;
    let mut layers = scene.layers();
    // The VM has already reached PAUSE and created its cursor at the end of
    // the whole line. Don't expose that position while the host is typing.
    if let Some((name, text, count, _)) = reveal
        && count < text.chars().count()
        && layers.iter().any(|l| l.name == name && l.text == text)
    {
        layers.retain(|l| {
            !matches!(
                l.name,
                "メッセージカーソル"
                    | "メッセージカーソル改"
                    | "カーソル矩形"
                    | "カーソル矩形伸びる"
            )
        });
    }
    // LiveMaker holds the outgoing frame and fades it over the incoming
    // scene. Freezing both ends also freezes any playing movies for the
    // duration of the fade. Keep their original z-order under the old frame.
    if layers.iter().any(|l| l.movie_playing)
        && let Some(fade) = layers
            .last_mut()
            .filter(|l| l.name == "\u{1}screen-transition")
        && let Some((before, _, _, _)) = fade.outgoing.take()
    {
        fade.bitmap = Some(before);
        fade.alpha = 255 - fade.alpha;
    }
    // Fully opaque captures can otherwise replace the entire scene.
    if !debug
        && layers.last().is_some_and(|l| {
            l.name == "\u{1}screen-transition"
                && (l.alpha == 255 || l.outgoing.is_some_and(|(b, _, _, a)| b.opaque && a == 255))
                && l.bitmap.is_some_and(|b| b.opaque)
                && l.clip.x == 0
                && l.clip.y == 0
                && (l.clip.width as u32, l.clip.height as u32) == scene.size()
        })
    {
        layers.drain(..layers.len() - 1);
    }
    let movie_layer = layers.iter().rposition(|layer| layer.movie_playing);
    // VM screen captures for transitions and saves don't receive the host
    // video parameter. Reuse its last presented frame while it is still live.
    let captured = movie_layer.and_then(|i| scene.movie_frame(layers[i].source));
    let video = video.or(captured.as_deref());
    if scale != 1.0 {
        prewarm_downscaled(&layers, movie_layer, video, scale);
    }
    let pool = band_pool();
    let threads = pool.total_threads();
    if scale == 1.0 || debug || threads < 2 || out_height < 64 {
        SCALE.set((scale, out_width as i32, out_height as i32));
        BAND.set((0, i32::MAX));
        render_band(
            scene,
            &layers,
            movie_layer,
            video,
            font,
            debug,
            reveal,
            stride,
            pixels,
        );
        if let Some(out) = bgra.as_deref_mut() {
            rgb_to_bgra(pixels, out, fade, 0);
        }
        return;
    }
    let rows = (out_height as usize).div_ceil(threads);
    let rgb_chunk = rows * stride;
    let bgra_chunk = rows * width_usize;
    let band_count = pixels.len().div_ceil(rgb_chunk).min(threads);
    let rgb_base = pixels.as_mut_ptr() as usize;
    let rgb_len = pixels.len();
    let bgra_info = bgra.map(|b| (b.as_mut_ptr() as usize, b.len()));
    pool.run(band_count, |index| {
        let rgb_start = index * rgb_chunk;
        if rgb_start >= rgb_len {
            return;
        }
        let rgb_end = (rgb_start + rgb_chunk).min(rgb_len);
        let start = (index * rows) as i32;
        let end = start + ((rgb_end - rgb_start) / stride) as i32;
        // Safety: each band index owns a strictly disjoint slice of `pixels` and `bgra`.
        let band = unsafe {
            std::slice::from_raw_parts_mut(
                (rgb_base as *mut u8).add(rgb_start),
                rgb_end - rgb_start,
            )
        };
        SCALE.set((scale, out_width as i32, out_height as i32));
        BAND.set((start, end));
        render_band(
            scene,
            &layers,
            movie_layer,
            video,
            font,
            debug,
            reveal,
            stride,
            band,
        );
        BAND.set((0, i32::MAX));
        if let Some((bgra_base, bgra_len)) = bgra_info {
            let px_start = index * bgra_chunk;
            let px_end = (px_start + bgra_chunk).min(bgra_len);
            let out_band = unsafe {
                std::slice::from_raw_parts_mut(
                    (bgra_base as *mut u32).add(px_start),
                    px_end - px_start,
                )
            };
            rgb_to_bgra(band, out_band, fade, px_start);
        }
    });
}

fn rgb_to_bgra(rgb: &[u8], out: &mut [u32], fade: Option<(&[u32], u32)>, pixel_offset: usize) {
    if let Some((previous, elapsed)) = fade {
        if elapsed < 220 {
            let opacity = 220 - elapsed;
            let len = out.len();
            for (dst, &prev) in out
                .iter_mut()
                .zip(&previous[pixel_offset..pixel_offset + len])
            {
                let [_, r, g, b] = prev.to_be_bytes();
                *dst = ((u32::from(r) * opacity / 220) << 16)
                    | ((u32::from(g) * opacity / 220) << 8)
                    | (u32::from(b) * opacity / 220);
            }
        } else {
            let opacity = elapsed - 220;
            for (dst, src) in out.iter_mut().zip(rgb.chunks_exact(3)) {
                *dst = ((u32::from(src[0]) * opacity / 220) << 16)
                    | ((u32::from(src[1]) * opacity / 220) << 8)
                    | (u32::from(src[2]) * opacity / 220);
            }
        }
    } else {
        for (dst, src) in out.iter_mut().zip(rgb.chunks_exact(3)) {
            *dst = (u32::from(src[0]) << 16) | (u32::from(src[1]) << 8) | u32::from(src[2]);
        }
    }
}

fn prewarm_downscaled(
    layers: &[Layer<'_>],
    movie_layer: Option<usize>,
    video: Option<&Bitmap>,
    s: f32,
) {
    let warm = |bounds: Rect, image: &Bitmap| {
        if image.width == 0 || image.height == 0 || bounds.width <= 0 || bounds.height <= 0 {
            return;
        }
        let width = bounds.width as f32 * s;
        let height = bounds.height as f32 * s;
        if let Some(original) = &image.hd {
            let out_width = width.round().max(1.0) as usize;
            let out_height = height.round().max(1.0) as usize;
            if original.width > out_width + out_width / 50
                || original.height > out_height + out_height / 50
            {
                let _ = downscaled(original, out_width, out_height);
            }
        }
    };
    for (index, layer) in layers.iter().enumerate() {
        if layer.alpha == 0 {
            continue;
        }
        if let Some((bitmap, bounds, _, alpha)) = layer.outgoing
            && alpha != 0
        {
            warm(bounds, bitmap);
        }
        if let Some(source) = layer
            .bitmap
            .or(video.filter(|_| Some(index) == movie_layer))
        {
            warm(layer.bounds, source);
        }
    }
}

struct PoolState {
    generation: u64,
    count: usize,
    job: usize,
    vtable: usize,
    remaining: usize,
}

struct BandPool {
    workers: usize,
    serialize: std::sync::Mutex<()>,
    shared: std::sync::Arc<(
        std::sync::Mutex<PoolState>,
        std::sync::Condvar,
        std::sync::Condvar,
    )>,
}

impl BandPool {
    fn new(total_threads: usize) -> Self {
        let mut workers = 0;
        let shared = std::sync::Arc::new((
            std::sync::Mutex::new(PoolState {
                generation: 0,
                count: 0,
                job: 0,
                vtable: 0,
                remaining: 0,
            }),
            std::sync::Condvar::new(),
            std::sync::Condvar::new(),
        ));
        for worker_id in 0..total_threads.saturating_sub(1) {
            let shared = std::sync::Arc::clone(&shared);
            let worker = std::thread::Builder::new()
                .name(format!("hazama-band-{worker_id}"))
                .spawn(move || {
                    let (lock, work_cv, done_cv) = &*shared;
                    let mut seen = 0u64;
                    loop {
                        let (data, vtable, count) = {
                            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                            while state.generation == seen {
                                state = work_cv.wait(state).unwrap_or_else(|e| e.into_inner());
                            }
                            seen = state.generation;
                            (state.job, state.vtable, state.count)
                        };
                        let band_index = worker_id + 1;
                        if band_index < count && data != 0 {
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                // Safety: `BandPool::run` blocks on `done_cv` until `remaining == 0`,
                                // so the trait object outlives every worker invocation.
                                let func: &(dyn Fn(usize) + Sync) = unsafe {
                                    std::mem::transmute::<[usize; 2], &(dyn Fn(usize) + Sync)>([
                                        data, vtable,
                                    ])
                                };
                                func(band_index);
                            }));
                        }
                        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                        state.remaining -= 1;
                        if state.remaining == 0 {
                            done_cv.notify_one();
                        }
                    }
                });
            // A missing band would keep remaining above zero indefinitely.
            if worker.is_err() {
                break;
            }
            workers += 1;
        }
        Self {
            workers,
            serialize: std::sync::Mutex::new(()),
            shared,
        }
    }

    fn total_threads(&self) -> usize {
        self.workers + 1
    }

    fn run<F: Fn(usize) + Sync>(&self, count: usize, f: F) {
        if count <= 1 || self.workers == 0 {
            for i in 0..count {
                f(i);
            }
            return;
        }
        let _guard = self.serialize.lock().unwrap_or_else(|e| e.into_inner());
        let trait_obj: &(dyn Fn(usize) + Sync) = &f;
        let [data, vtable]: [usize; 2] = unsafe { std::mem::transmute(trait_obj) };
        let (lock, work_cv, done_cv) = &*self.shared;
        {
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.count = count;
            state.job = data;
            state.vtable = vtable;
            state.remaining = self.workers;
            state.generation = state.generation.wrapping_add(1);
            work_cv.notify_all();
        }
        // Even if the caller's band panics, the borrowed closure must stay
        // alive until all other threads have stopped accessing the buffers.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(0)));
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        while state.remaining > 0 {
            state = done_cv.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.job = 0;
        state.vtable = 0;
        drop(state);
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
    }
}

fn band_pool() -> &'static BandPool {
    static POOL: std::sync::OnceLock<BandPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(16);
        BandPool::new(threads)
    })
}

#[allow(clippy::too_many_arguments)]
fn render_band(
    scene: &Scene,
    layers: &[Layer<'_>],
    movie_layer: Option<usize>,
    video: Option<&Bitmap>,
    font: Option<&FontArc>,
    debug: bool,
    reveal: Option<(&str, &str, usize, f32)>,
    stride: usize,
    pixels: &mut [u8],
) {
    let background = color_channels(scene.background());
    if background == [0, 0, 0] {
        pixels.fill(0);
    } else {
        for pixel in pixels.chunks_exact_mut(3) {
            pixel.copy_from_slice(&background);
        }
    }
    for (index, layer) in layers.iter().enumerate() {
        if matches!(layer.kind, Kind::Panel | Kind::Memo)
            || (matches!(layer.kind, Kind::Menu | Kind::Button) && layer.bitmap.is_none())
        {
            let (fill_color, fill_alpha) = if matches!(layer.kind, Kind::Menu | Kind::Button) {
                if layer.color != -1 && layer.color != 0 {
                    (color_channels(layer.color), layer.alpha)
                } else {
                    ([16, 16, 24], ((u16::from(layer.alpha) * 204) / 255) as u8)
                }
            } else {
                (color_channels(layer.color), layer.alpha)
            };
            if matches!(layer.kind, Kind::Menu | Kind::Button) || layer.color != -1 {
                fill(pixels, stride, layer.clip, fill_color, fill_alpha);
            }
            if layer.border_width <= 0 && matches!(layer.kind, Kind::Menu | Kind::Button) {
                outline(
                    pixels,
                    stride,
                    layer.bounds,
                    layer.clip,
                    1,
                    [180, 180, 196],
                    layer.alpha,
                );
            }
        }
        if let Some((bitmap, bounds, clip, alpha)) = layer.outgoing {
            blit(pixels, stride, bounds, clip, alpha, bitmap);
        }
        // A transparent movie can play above a second, still running loop.
        // Both normal drawing and transition captures need the lower frame.
        let background_movie = if layer.movie_playing && Some(index) != movie_layer {
            scene.movie_frame(layer.source)
        } else {
            None
        };
        if layer.kind == Kind::Slider && layer.slider_knob.is_some() {
            draw_slider(pixels, stride, layer);
        } else if let Some(source) = layer
            .bitmap
            .or(video.filter(|_| Some(index) == movie_layer))
            .or(background_movie.as_deref())
        {
            if layer.flip_x || layer.flip_y {
                blit_flipped(
                    pixels,
                    stride,
                    layer.bounds,
                    layer.clip,
                    layer.alpha,
                    source,
                    (layer.flip_x, layer.flip_y),
                );
            } else {
                blit(
                    pixels,
                    stride,
                    layer.bounds,
                    layer.clip,
                    layer.alpha,
                    source,
                );
            }
        }
        if layer.alpha != 0 {
            if let Some(color) = layer.cinema_background() {
                fill(
                    pixels,
                    stride,
                    layer.clip,
                    color_channels(color),
                    layer.alpha,
                );
            }
            for sprite in layer.cinema_sprites() {
                draw_sprite(pixels, stride, layer, sprite, scene);
            }
        }
        if layer.border_width > 0 {
            outline(
                pixels,
                stride,
                layer.bounds,
                layer.clip,
                layer.border_width,
                color_channels(layer.border_color),
                layer.alpha,
            );
        }
        if !debug
            && let Some(font) = scene.font_for(layer.font_name).or(font)
            && matches!(
                layer.kind,
                Kind::Caption | Kind::Message | Kind::Memo | Kind::Button
            )
        {
            // A load can replace the content of a still-animating message box.
            let progress = reveal
                .filter(|(name, text, _, _)| *name == layer.name && *text == layer.text)
                .map(|(_, _, count, opacity)| (count, opacity));
            draw_text(pixels, stride, layer, font, progress);
        }
    }
    // Diagnostic outlines make the empty controls visible on the original black screen.
    if debug {
        for layer in layers {
            let color = match layer.kind {
                Kind::Panel => [116, 155, 246],
                Kind::Message => [101, 221, 174],
                Kind::Caption => [240, 192, 125],
                Kind::Memo => [186, 148, 246],
                Kind::Image
                | Kind::Button
                | Kind::Movie
                | Kind::Cinema
                | Kind::Menu
                | Kind::Slider => continue,
            };
            outline(pixels, stride, layer.bounds, layer.clip, 2, color, 255);
        }
    }
}

fn draw_slider(data: &mut [u8], stride: usize, layer: &Layer<'_>) {
    if layer.scrollbar_arrows.is_some() {
        draw_scrollbar(data, stride, layer);
        return;
    }
    let (Some(rail), Some(knob)) = (layer.bitmap, layer.slider_knob) else {
        return;
    };
    let rail_width = (rail.width / 2) as i32;
    let knob_width = (knob.width / 3) as i32;
    let rail_bounds = Rect {
        x: layer.bounds.x + knob_width / 2,
        y: layer.bounds.y,
        width: rail.width as i32,
        height: rail.height as i32,
    };
    let track = Rect {
        width: rail_width,
        ..rail_bounds
    };
    if let Some(clip) = track.clip(layer.clip) {
        blit(data, stride, rail_bounds, clip, layer.alpha, rail);
    }
    let filled = Rect {
        width: (rail_width as f32 * layer.slider_fraction).round() as i32,
        ..track
    };
    if let Some(clip) = filled.clip(layer.clip) {
        blit(
            data,
            stride,
            Rect {
                x: rail_bounds.x - rail_width,
                ..rail_bounds
            },
            clip,
            layer.alpha,
            rail,
        );
    }
    let knob_bounds = Rect {
        x: layer.bounds.x + (rail_width as f32 * layer.slider_fraction).round() as i32,
        y: layer.bounds.y,
        width: knob.width as i32,
        height: knob.height as i32,
    };
    if let Some(clip) = (Rect {
        width: knob_width,
        ..knob_bounds
    })
    .clip(layer.clip)
    {
        blit(data, stride, knob_bounds, clip, layer.alpha, knob);
    }
}

fn draw_scrollbar(data: &mut [u8], stride: usize, layer: &Layer<'_>) {
    let (Some(rail), Some(knob), Some(arrows)) =
        (layer.bitmap, layer.slider_knob, layer.scrollbar_arrows)
    else {
        return;
    };
    let width = layer.bounds.width;
    let arrow = arrows.height as i32;
    let paint = |data: &mut [u8], bounds: Rect, viewport: Rect, image: &Bitmap| {
        if let Some(clip) = viewport.clip(layer.clip) {
            blit(data, stride, bounds, clip, layer.alpha, image);
        }
    };
    let top = Rect {
        height: arrow,
        ..layer.bounds
    };
    let bottom = Rect {
        y: layer.bounds.y + layer.bounds.height - arrow,
        ..top
    };
    // The arrow atlas has three up states followed by three down states.
    paint(
        data,
        Rect {
            width: arrows.width as i32,
            ..top
        },
        top,
        arrows,
    );
    paint(
        data,
        Rect {
            x: bottom.x - 3 * width,
            width: arrows.width as i32,
            ..bottom
        },
        bottom,
        arrows,
    );
    let track = Rect {
        y: top.y + arrow,
        height: (layer.bounds.height - 2 * arrow).max(0),
        ..layer.bounds
    };
    if track.height <= 0 {
        return;
    }
    // The first half is the normal rail; repeat its pattern at its native pitch.
    for y in (track.y..track.y + track.height).step_by(rail.height.max(1)) {
        paint(
            data,
            Rect {
                y,
                width: rail.width as i32,
                height: rail.height as i32,
                ..track
            },
            Rect {
                y,
                height: (track.y + track.height - y).min(rail.height as i32),
                ..track
            },
            rail,
        );
    }
    let thumb_height = (knob.height as i32).min(track.height).max(width);
    let thumb = Rect {
        y: track.y + ((track.height - thumb_height) as f32 * layer.slider_fraction).round() as i32,
        height: thumb_height,
        ..track
    };
    paint(
        data,
        Rect {
            width: knob.width as i32,
            ..thumb
        },
        thumb,
        knob,
    );
}

fn blit(data: &mut [u8], stride: usize, bounds: Rect, clip: Rect, opacity: u8, image: &Bitmap) {
    if opacity == 0 {
        return;
    }
    if scale() != 1.0 {
        blit_scaled(data, stride, bounds, clip, opacity, image, (false, false));
        return;
    }
    if opacity == 255
        && clip == bounds
        && bounds.x == 0
        && bounds.y == 0
        && bounds.width as usize == image.width
        && bounds.height as usize == image.height
        && stride == image.width * 3
        && image.opaque
    {
        for (target, source) in data.chunks_exact_mut(3).zip(image.rgba.chunks_exact(4)) {
            target.copy_from_slice(&source[..3]);
        }
        return;
    }
    for y in clip.y..clip.y + clip.height {
        let source_y = ((i64::from(y) - i64::from(bounds.y)) * image.height as i64
            / i64::from(bounds.height)) as usize;
        for x in clip.x..clip.x + clip.width {
            let source_x = ((i64::from(x) - i64::from(bounds.x)) * image.width as i64
                / i64::from(bounds.width)) as usize;
            let source = (source_y * image.width + source_x) * 4;
            let alpha = u16::from(image.rgba[source + 3]) * u16::from(opacity) / 255;
            let dest = y as usize * stride + x as usize * 3;
            blend(
                &mut data[dest..dest + 3],
                [
                    image.rgba[source],
                    image.rgba[source + 1],
                    image.rgba[source + 2],
                ],
                alpha,
            );
        }
    }
}

/// Source sample for output pixel centre `(u, v)` given in image fractions (0..1). HD companions
/// are sampled 1:1 (nearest); plain bitmaps drawn above their size are filtered bilinearly.
fn sample(image: &Bitmap, u: f32, v: f32) -> [u8; 4] {
    if let Some(hd) = image.hd.as_deref() {
        let x = ((u * hd.width as f32) as usize).min(hd.width - 1);
        let y = ((v * hd.height as f32) as usize).min(hd.height - 1);
        let i = (y * hd.width + x) * 4;
        return hd.rgba[i..i + 4].try_into().unwrap();
    }
    let fx = (u * image.width as f32 - 0.5).clamp(0.0, (image.width - 1) as f32);
    let fy = (v * image.height as f32 - 0.5).clamp(0.0, (image.height - 1) as f32);
    let (x0, y0) = (fx as usize, fy as usize);
    let (x1, y1) = (
        (x0 + 1).min(image.width - 1),
        (y0 + 1).min(image.height - 1),
    );
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let at =
        |x: usize, y: usize| &image.rgba[(y * image.width + x) * 4..(y * image.width + x) * 4 + 4];
    let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    let mut out = [0u8; 4];
    // Interpolate colour weighted by alpha so transparent texels do not bleed dark fringes.
    let weights = [
        (1.0 - tx) * (1.0 - ty) * f32::from(a[3]),
        tx * (1.0 - ty) * f32::from(b[3]),
        (1.0 - tx) * ty * f32::from(c[3]),
        tx * ty * f32::from(d[3]),
    ];
    let total: f32 = weights.iter().sum();
    let alpha = (1.0 - tx) * (1.0 - ty) * f32::from(a[3])
        + tx * (1.0 - ty) * f32::from(b[3])
        + (1.0 - tx) * ty * f32::from(c[3])
        + tx * ty * f32::from(d[3]);
    if total > 0.0 {
        for channel in 0..3 {
            out[channel] = ((f32::from(a[channel]) * weights[0]
                + f32::from(b[channel]) * weights[1]
                + f32::from(c[channel]) * weights[2]
                + f32::from(d[channel]) * weights[3])
                / total)
                .round() as u8;
        }
    }
    out[3] = alpha.round() as u8;
    out
}

// The weak source keeps its allocation identity unique even when an HD image
// is evicted and the allocator reuses memory for the next animation frame.
struct CachedScale {
    source: std::sync::Weak<Bitmap>,
    output: std::sync::Arc<Bitmap>,
}

/// Box-filtered copies of HD images keyed by (image, width, height), and their total bytes.
type DownscaleCache = (
    std::collections::HashMap<(usize, usize, usize), CachedScale>,
    usize,
);

/// Box-filtered copies of HD images at the size they were last drawn, shared by render threads.
static DOWNSCALED: std::sync::Mutex<Option<DownscaleCache>> = std::sync::Mutex::new(None);

fn downscaled(
    image: &std::sync::Arc<Bitmap>,
    width: usize,
    height: usize,
) -> std::sync::Arc<Bitmap> {
    let key = (std::sync::Arc::as_ptr(image) as usize, width, height);
    let cached = DOWNSCALED.lock().ok().and_then(|cache| {
        cache
            .as_ref()
            .and_then(|c| c.0.get(&key).map(|v| v.output.clone()))
    });
    if let Some(found) = cached {
        return found;
    }
    let mut rgba = vec![0; width * height * 4];
    let span = |out: usize, out_count: usize, count: usize| {
        let first = out * count / out_count;
        let last = ((out + 1) * count)
            .div_ceil(out_count)
            .clamp(first + 1, count);
        (first, last)
    };
    let columns: Vec<(usize, usize)> = (0..width).map(|x| span(x, width, image.width)).collect();
    for y in 0..height {
        let (top, bottom) = span(y, height, image.height);
        for (x, &(first, last)) in columns.iter().enumerate() {
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in top..bottom {
                let row = sy * image.width * 4;
                for texel in image.rgba[row + first * 4..row + last * 4].chunks_exact(4) {
                    let alpha = u32::from(texel[3]);
                    r += u32::from(texel[0]) * alpha;
                    g += u32::from(texel[1]) * alpha;
                    b += u32::from(texel[2]) * alpha;
                    a += alpha;
                    n += 1;
                }
            }
            if let (Some(red), Some(green), Some(blue), Some(alpha)) = (
                r.checked_div(a),
                g.checked_div(a),
                b.checked_div(a),
                a.checked_div(n),
            ) {
                let target = &mut rgba[(y * width + x) * 4..(y * width + x) * 4 + 4];
                target.copy_from_slice(&[red as u8, green as u8, blue as u8, alpha as u8]);
            }
        }
    }
    let bitmap = std::sync::Arc::new(Bitmap {
        width,
        height,
        opaque: image.opaque,
        rgba,
        hd: None,
    });
    if let Ok(mut guard) = DOWNSCALED.lock() {
        let cache = guard.get_or_insert_with(Default::default);
        if cache.1 > 192 * 1024 * 1024 {
            cache.0.retain(|_, entry| entry.source.strong_count() > 0);
            cache.1 = cache.0.values().map(|entry| entry.output.rgba.len()).sum();
            if cache.1 > 192 * 1024 * 1024 {
                cache.0.clear();
                cache.1 = 0;
            }
        }
        if let std::collections::hash_map::Entry::Vacant(slot) = cache.0.entry(key) {
            cache.1 += bitmap.rgba.len();
            slot.insert(CachedScale {
                source: std::sync::Arc::downgrade(image),
                output: bitmap.clone(),
            });
        }
    }
    bitmap
}

fn blit_scaled(
    data: &mut [u8],
    stride: usize,
    bounds: Rect,
    clip: Rect,
    opacity: u8,
    image: &Bitmap,
    (flip_x, flip_y): (bool, bool),
) {
    if image.width == 0 || image.height == 0 || bounds.width <= 0 || bounds.height <= 0 {
        return;
    }
    let s = scale();
    let area = scaled(clip);
    let (left, top) = (bounds.x as f32 * s, bounds.y as f32 * s);
    let (width, height) = (bounds.width as f32 * s, bounds.height as f32 * s);
    // HD companions at their own size are sampled nearest: precompute the source column of every
    // output column.
    // Only when the sizes already match: oversized plain bitmaps (e.g. movie frames during a
    // resize) must not enter the downscale cache, which is keyed by address.
    let matches = |have: usize, want: f32| (have as f32 - want).abs() <= want * 0.02 + 1.0;
    let full_size = (matches(image.width, width) && matches(image.height, height)).then_some(image);
    if let Some(original) = image.hd.as_deref().or(full_size) {
        // Drawn smaller than its size (thumbnails, zoomed-out documents, HD frames below 1440p):
        // use a box-filtered copy at the output size so thin strokes keep an even weight.
        let (out_width, out_height) = (
            width.round().max(1.0) as usize,
            height.round().max(1.0) as usize,
        );
        let resized;
        let hd = if let Some(source) = &image.hd
            && (original.width > out_width + out_width / 50
                || original.height > out_height + out_height / 50)
        {
            resized = downscaled(source, out_width, out_height);
            &*resized
        } else {
            original
        };
        let columns: Vec<usize> = (area.x..area.x + area.width)
            .map(|x| {
                let mut u = ((x as f32 + 0.5 - left) / width).clamp(0.0, 0.999_999);
                if flip_x {
                    u = 0.999_999 - u;
                }
                ((u * hd.width as f32) as usize).min(hd.width - 1)
            })
            .collect();
        let contiguous = !columns.is_empty()
            && columns.last().copied().unwrap() == columns[0] + columns.len() - 1
            && columns.windows(2).all(|w| w[1] == w[0] + 1);
        for y in area.y..area.y + area.height {
            let mut v = ((y as f32 + 0.5 - top) / height).clamp(0.0, 0.999_999);
            if flip_y {
                v = 0.999_999 - v;
            }
            let source_row = ((v * hd.height as f32) as usize).min(hd.height - 1) * hd.width * 4;
            let row = row(y) * stride + area.x as usize * 3;
            let target = &mut data[row..row + area.width as usize * 3];
            if opacity == 255 && hd.opaque {
                if contiguous {
                    let src_start = source_row + columns[0] * 4;
                    let src_slice = &hd.rgba[src_start..src_start + columns.len() * 4];
                    for (pixel, texel) in target.chunks_exact_mut(3).zip(src_slice.chunks_exact(4))
                    {
                        pixel[0] = texel[0];
                        pixel[1] = texel[1];
                        pixel[2] = texel[2];
                    }
                } else {
                    for (pixel, &column) in target.chunks_exact_mut(3).zip(&columns) {
                        let source = source_row + column * 4;
                        pixel[0] = hd.rgba[source];
                        pixel[1] = hd.rgba[source + 1];
                        pixel[2] = hd.rgba[source + 2];
                    }
                }
            } else {
                for (pixel, &column) in target.chunks_exact_mut(3).zip(&columns) {
                    let source = source_row + column * 4;
                    let texel = &hd.rgba[source..source + 4];
                    let alpha = texel[3];
                    if alpha == 255 && opacity == 255 {
                        pixel[0] = texel[0];
                        pixel[1] = texel[1];
                        pixel[2] = texel[2];
                    } else if alpha != 0 {
                        blend(
                            pixel,
                            [texel[0], texel[1], texel[2]],
                            u16::from(alpha) * u16::from(opacity) / 255,
                        );
                    }
                }
            }
        }
        return;
    }
    for y in area.y..area.y + area.height {
        let mut v = ((y as f32 + 0.5 - top) / height).clamp(0.0, 0.999_999);
        if flip_y {
            v = 0.999_999 - v;
        }
        let row = row(y) * stride;
        for x in area.x..area.x + area.width {
            let mut u = ((x as f32 + 0.5 - left) / width).clamp(0.0, 0.999_999);
            if flip_x {
                u = 0.999_999 - u;
            }
            let [r, g, b, a] = sample(image, u, v);
            let dest = row + x as usize * 3;
            if a == 255 && opacity == 255 {
                data[dest..dest + 3].copy_from_slice(&[r, g, b]);
            } else if a != 0 {
                blend(
                    &mut data[dest..dest + 3],
                    [r, g, b],
                    u16::from(a) * u16::from(opacity) / 255,
                );
            }
        }
    }
}

fn blit_flipped(
    data: &mut [u8],
    stride: usize,
    bounds: Rect,
    clip: Rect,
    alpha: u8,
    image: &Bitmap,
    (flip_x, flip_y): (bool, bool),
) {
    if scale() != 1.0 {
        blit_scaled(data, stride, bounds, clip, alpha, image, (flip_x, flip_y));
        return;
    }
    for y in clip.y..clip.y + clip.height {
        let sy =
            ((y - bounds.y) as usize * image.height / bounds.height as usize).min(image.height - 1);
        let sy = if flip_y { image.height - 1 - sy } else { sy };
        for x in clip.x..clip.x + clip.width {
            let sx = ((x - bounds.x) as usize * image.width / bounds.width as usize)
                .min(image.width - 1);
            let sx = if flip_x { image.width - 1 - sx } else { sx };
            let source = (sy * image.width + sx) * 4;
            let dest = y as usize * stride + x as usize * 3;
            blend(
                &mut data[dest..dest + 3],
                image.rgba[source..source + 3].try_into().unwrap(),
                u16::from(image.rgba[source + 3]) * u16::from(alpha) / 255,
            );
        }
    }
}

// The position of a mirrored Cinema image refers to the same source pixel
// as in the unmirrored image. For example, with pivot zero and y=19 a
// vertically flipped 20-pixel image occupies rows 0 through 19.
fn cinema_origin(position: f64, pivot: f64, scale: f64, size: i32, flip: bool, zoom: f64) -> i32 {
    if flip {
        ((position + pivot * scale + zoom).round() as i32).saturating_sub(size)
    } else {
        (position - pivot * scale).round() as i32
    }
}

fn draw_sprite(
    data: &mut [u8],
    stride: usize,
    layer: &Layer<'_>,
    sprite: CinemaSprite<'_>,
    scene: &Scene,
) {
    let opacity = ((u16::from(sprite.alpha) * u16::from(layer.alpha) + 127) / 255) as u8;
    if opacity == 0 {
        return;
    }
    // A zoomed Image/Cinema component scales its whole stage: positions and sprites alike.
    let (zx, zy) = layer.zoom;
    // Cinema clip coordinates belong to the stage, independent of the sprite pivot.
    let stage_clip = if let Some([left, top, width, height]) = sprite.clip {
        let viewport = Rect {
            x: layer
                .bounds
                .x
                .saturating_add((f64::from(left) * zx).round() as i32),
            y: layer
                .bounds
                .y
                .saturating_add((f64::from(top) * zy).round() as i32),
            width: (f64::from(width) * zx).round() as i32,
            height: (f64::from(height) * zy).round() as i32,
        };
        let Some(clip) = layer.clip.clip(viewport) else {
            return;
        };
        clip
    } else {
        layer.clip
    };
    let x = f64::from(layer.bounds.x) + sprite.x * zx;
    let y = f64::from(layer.bounds.y) + sprite.y * zy;
    let image = match sprite.content {
        CinemaSpriteContent::Bitmap(image) => image,
        CinemaSpriteContent::Text {
            text,
            font,
            height,
            style,
            color,
        } => {
            if let Some(face) = scene.font_for(font.trim_start_matches('@')) {
                let mut caption = layer.clone();
                caption.kind = Kind::Caption;
                caption.clip = if sprite.clip.is_some() {
                    stage_clip
                } else {
                    layer.content_clip
                };
                caption.bounds.x = x.round() as i32;
                caption.bounds.y = y.round() as i32;
                caption.text = text;
                caption.text_styles.clear();
                // LCM stores a VCL font size in points; component FontHeight is pixels.
                caption.font_height =
                    (f64::from(height) * 96.0 / 72.0 * (sprite.scale.1 * zy).abs()).round() as i32;
                caption.font_style = style;
                caption.font_color = i32::from_le_bytes([color[0], color[1], color[2], 0]);
                caption.alpha = opacity;
                caption.align_x = 0;
                draw_text(data, stride, &caption, face, None);
            }
            return;
        }
        CinemaSpriteContent::Rectangle {
            width,
            height,
            color,
            border_width,
            border_color,
        } => {
            let bounds = Rect {
                x: x.round() as i32,
                y: y.round() as i32,
                width: (f64::from(width) * zx).round() as i32,
                height: (f64::from(height) * zy).round() as i32,
            };
            if let Some(clip) = bounds.clip(stage_clip) {
                if border_width > 0 {
                    outline(
                        data,
                        stride,
                        bounds,
                        clip,
                        border_width,
                        border_color,
                        opacity,
                    );
                } else {
                    fill(data, stride, clip, color, opacity);
                }
            }
            return;
        }
    };
    let (px, py) = sprite.pivot;
    let (sx, sy) = (sprite.scale.0 * zx, sprite.scale.1 * zy);
    if sx == 0.0 || sy == 0.0 {
        return;
    }
    if sprite.angle == 0.0 && sx > 0.0 && sy > 0.0 {
        let width = (image.width as f64 * sx).round() as i32;
        let height = (image.height as f64 * sy).round() as i32;
        let bounds = Rect {
            x: cinema_origin(x, px, sx, width, sprite.flip.0, zx),
            y: cinema_origin(y, py, sy, height, sprite.flip.1, zy),
            width,
            height,
        };
        if let Some(clip) = bounds.clip(stage_clip) {
            if sprite.flip.0 || sprite.flip.1 {
                blit_flipped(data, stride, bounds, clip, opacity, image, sprite.flip);
            } else {
                blit(data, stride, bounds, clip, opacity, image);
            }
        }
        return;
    }
    // Reflect in local coordinates about the pivot, before rotating.
    let sx = if sprite.flip.0 { -sx } else { sx };
    let sy = if sprite.flip.1 { -sy } else { sy };
    let (sin, cos) = sprite.angle.to_radians().sin_cos();
    let mut left = f64::INFINITY;
    let mut top = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    for (u, v) in [
        (0.0, 0.0),
        (0.0, image.height as f64),
        (image.width as f64, 0.0),
        (image.width as f64, image.height as f64),
    ] {
        let u = (u - px) * sx;
        let v = (v - py) * sy;
        let dx = u * cos - v * sin + x;
        let dy = u * sin + v * cos + y;
        left = left.min(dx);
        top = top.min(dy);
        right = right.max(dx);
        bottom = bottom.max(dy);
    }
    let bounds = Rect {
        x: left.floor() as i32,
        y: top.floor() as i32,
        width: (right.ceil() - left.floor()) as i32,
        height: (bottom.ceil() - top.floor()) as i32,
    };
    if let Some(clip) = bounds.clip(stage_clip) {
        let s = f64::from(scale());
        let centre = if s == 1.0 { 0.0 } else { 0.5 };
        let clip = scaled(clip);
        for dy in clip.y..clip.y + clip.height {
            for dx in clip.x..clip.x + clip.width {
                let u = (f64::from(dx) + centre) / s - x;
                let v = (f64::from(dy) + centre) / s - y;
                let source_x = ((u * cos + v * sin) / sx + px).floor() as i32;
                let source_y = ((-u * sin + v * cos) / sy + py).floor() as i32;
                if source_x >= 0
                    && source_y >= 0
                    && source_x < image.width as i32
                    && source_y < image.height as i32
                {
                    let dest = row(dy) * stride + dx as usize * 3;
                    let [r, g, b, alpha] = if s == 1.0 {
                        let source = (source_y as usize * image.width + source_x as usize) * 4;
                        image.rgba[source..source + 4].try_into().unwrap()
                    } else {
                        let su = ((u * cos + v * sin) / sx + px) / image.width as f64;
                        let sv = ((-u * sin + v * cos) / sy + py) / image.height as f64;
                        sample(image, su as f32, sv as f32)
                    };
                    blend(
                        &mut data[dest..dest + 3],
                        [r, g, b],
                        u16::from(alpha) * u16::from(opacity) / 255,
                    );
                }
            }
        }
    }
}

pub fn preview_font() -> Result<FontArc, Box<dyn Error>> {
    let path = std::env::var_os("HAZAMA_LIVEMAKER_FONT")
        .map(PathBuf::from)
        .or_else(|| {
            if cfg!(windows) {
                std::env::var_os("WINDIR").map(|dir| PathBuf::from(dir).join("Fonts/msgothic.ttc"))
            } else {
                None
            }
        })
        .ok_or("set HAZAMA_LIVEMAKER_FONT to a TrueType font")?;
    FontArc::try_from_vec(std::fs::read(&path)?)
        .map_err(|_| format!("could not load font {}", path.display()).into())
}

pub fn named_fonts() -> &'static [(&'static str, FontArc)] {
    static FONTS: std::sync::OnceLock<Vec<(&'static str, FontArc)>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let Some(root) = std::env::var_os("WINDIR").map(|root| PathBuf::from(root).join("Fonts"))
        else {
            return Vec::new();
        };
        if std::env::var_os("HAZAMA_LIVEMAKER_FONT").is_some() {
            return Vec::new();
        }
        let face = |file: &str, index| {
            FontVec::try_from_vec_and_index(std::fs::read(root.join(file)).ok()?, index)
                .ok()
                .map(FontArc::new)
        };
        let fixed_gothic = face("msgothic.ttc", 0);
        let mincho = face("msmincho.ttc", 0);
        let proportional_gothic = face("msgothic.ttc", 2);
        [
            ("ＭＳ ゴシック", fixed_gothic.clone()),
            ("ＭＳ Ｐゴシック", proportional_gothic.clone()),
            (
                "ＭＳ 明朝",
                mincho.clone().or_else(|| proportional_gothic.clone()),
            ),
            (
                "ＭＳ Ｐ明朝",
                face("msmincho.ttc", 1).or(proportional_gothic),
            ),
            ("MS UI Gothic", face("msgothic.ttc", 1)),
            ("MS Mincho", mincho),
            ("Arial", face("arial.ttf", 0)),
        ]
        .into_iter()
        .filter_map(|(family, font)| font.map(|font| (family, font)))
        .collect()
    })
}

fn draw_text(
    data: &mut [u8],
    stride: usize,
    layer: &Layer<'_>,
    font: &FontArc,
    progress: Option<(usize, f32)>,
) {
    let size = layer.font_height.clamp(1, 128) as f32;
    let start_x = layer.bounds.x as f32;
    let s = scale();
    // Layout uses the clip in game units; only the pixel test uses the scaled surface.
    let pixel_area = scaled(layer.clip);
    // Offsets (bold, border, underline) are one game pixel: that many output pixels.
    let reach = s.round().max(1.0) as i32;
    let wrap = matches!(layer.kind, Kind::Message | Kind::Memo);
    let max_width = if wrap {
        // Moving a text box partly offscreen must clip, never reflow its text.
        let available = layer.bounds.width as f32;
        // Keep glyph overhangs inside the right edge of the message box.
        (available - 3.0).max(1.0)
    } else {
        f32::INFINITY
    };
    let ui_message = layer.kind == Kind::Message && layer.font_name == "MS UI Gothic";
    let font_out = font.as_scaled(PxScale::from(size * s));
    let font = font.as_scaled(PxScale::from(size));
    let glyphs = control_glyphs(
        layer.text,
        &layer.text_styles,
        layer.font_style,
        size,
        layer.font_border,
        ui_message,
        |ch| font.h_advance(font.glyph_id(ch)),
    );
    let lines = wrap_lines(&glyphs, max_width);
    let line_height = |font: f32| {
        hazama_livemaker::text_layout::message_line_height(
            font,
            layer.line_space,
            wrap && layer.text_styles.iter().any(|s| s.style & 1 != 0),
        )
    };
    // Message and memo controls clip at their viewport; they do not shrink their
    // font to fit it. The cursor and history layout use this same scripted size.
    let mut y = layer.bounds.y as f32
        + font.ascent()
        + if wrap && layer.text_styles.iter().any(|s| s.style & 1 != 0) {
            2.0
        } else {
            0.0
        };
    let draw = |pixels: &mut [u8], x, y, coverage: f32, color| {
        if pixel_area.contains(x, y) {
            let start = row(y) * stride + x as usize * 3;
            blend(
                &mut pixels[start..start + 3],
                color,
                (coverage * f32::from(layer.alpha)).round() as u16,
            );
        }
    };
    for line in lines {
        let space = layer.bounds.width as f32 - line.width;
        let mut x = start_x
            + match layer.align_x {
                1 => space / 2.0,
                2 => space,
                _ => 0.0,
            };
        let line_start = x;
        for item in &glyphs[line.range] {
            let style = layer
                .text_styles
                .iter()
                .find(|s| s.index == item.index && s.style >= 0)
                .map_or(layer.font_style, |s| s.style);
            let bold = style & 1 != 0;
            let italic = style & 2 != 0;
            let color = color_channels(
                layer
                    .text_styles
                    .iter()
                    .find(|s| s.index == item.index && s.color != -1)
                    .map_or(layer.font_color, |s| s.color),
            );
            let opacity = match progress {
                Some((count, _)) if item.index > count => return,
                Some((count, opacity)) if item.index == count => opacity,
                _ => 1.0,
            };
            #[cfg(windows)]
            if ui_message
                && bold
                && !italic
                && let Some(mask) = dialogue_gdi::glyph(
                    item.character,
                    (size * s).round() as i32,
                    if layer.font_border { reach as usize } else { 0 },
                )
            {
                let left = ((x + 1.0) * s).round() as i32 + mask.left;
                let top = (y.round() * s).round() as i32 - mask.ascent;
                x += item.advance;
                let first = (pixel_area.y - top).clamp(0, mask.height as i32) as usize;
                let end =
                    (pixel_area.y + pixel_area.height - top).clamp(0, mask.height as i32) as usize;
                let edge = color_channels(layer.font_border_color);
                for i in first * mask.width..end * mask.width {
                    let fill = u32::from(mask.fill[i]);
                    let outline = u32::from(mask.edge.get(i).copied().unwrap_or(0));
                    let behind = (outline * (255 - fill) + 127) / 255;
                    let alpha = fill + behind;
                    if alpha == 0 {
                        continue;
                    }
                    // Composite the glyph and its outline first. Apply the
                    // message opacity only once, including during fades.
                    let ink = if behind == 0 {
                        color
                    } else if fill == 0 {
                        edge
                    } else {
                        std::array::from_fn(|c| {
                            ((u32::from(color[c]) * fill + u32::from(edge[c]) * behind + alpha / 2)
                                / alpha) as u8
                        })
                    };
                    draw(
                        data,
                        left + (i % mask.width) as i32,
                        top + (i / mask.width) as i32,
                        opacity * alpha as f32 / 255.0,
                        ink,
                    );
                }
                continue;
            }
            let id = font.glyph_id(item.character);
            if s != 1.0 {
                // Above 960x540: cached coverage masks (glyph + dilated border) so each output
                // pixel is blended once per layer instead of once per border offset.
                let (gx, gy) = (x * s, y * s);
                x += item.advance;
                let (ix, iy) = (gx.floor(), gy.floor());
                let quarter = |v: f32| ((v * 4.0).round() as u8).min(3);
                let key = GlyphKey {
                    font: std::ptr::from_ref(font_out.font).cast::<u8>() as usize,
                    glyph: id.0,
                    size: (size * s * 16.0).round() as u32,
                    fx: quarter(gx - ix),
                    fy: quarter(gy - iy),
                    border: if layer.font_border { reach } else { 0 },
                };
                let Some(mask) = glyph_mask(&font_out, key) else {
                    continue;
                };
                let (left, top) = (ix as i32 + mask.left, iy as i32 + mask.top);
                if layer.font_border {
                    let edge = color_channels(layer.font_border_color);
                    for (index, &coverage) in mask.edge.iter().enumerate() {
                        if coverage > 0.0 {
                            let (mx, my) =
                                ((index % mask.width) as i32, (index / mask.width) as i32);
                            draw(data, left + mx, top + my, coverage * opacity, edge);
                        }
                    }
                }
                for (index, &coverage) in mask.fill.iter().enumerate() {
                    if coverage <= 0.0 {
                        continue;
                    }
                    let (mx, my) = ((index % mask.width) as i32, (index / mask.width) as i32);
                    let row = top + my;
                    let slant = if italic {
                        ((gy - row as f32) * 0.19).round() as i32
                    } else {
                        0
                    };
                    let column = left + mx + slant;
                    draw(data, column, row, coverage * opacity, color);
                    if bold {
                        for step in 1..=reach {
                            draw(data, column + step, row, coverage * opacity * 0.85, color);
                        }
                    }
                }
                continue;
            }
            let glyph = id.with_scale_and_position(font_out.scale(), point(x * s, y * s));
            x += item.advance;
            if let Some(outline) = font_out.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                if layer.font_border {
                    let edge = color_channels(layer.font_border_color);
                    outline.draw(|dx, dy, coverage| {
                        let x = bounds.min.x as i32 + dx as i32;
                        let row = bounds.min.y as i32 + dy as i32;
                        for (ox, oy) in [
                            (-1, -1),
                            (0, -1),
                            (1, -1),
                            (-1, 0),
                            (1, 0),
                            (-1, 1),
                            (0, 1),
                            (1, 1),
                        ] {
                            for step in 1..=reach {
                                draw(
                                    data,
                                    x + ox * step,
                                    row + oy * step,
                                    coverage * opacity,
                                    edge,
                                );
                            }
                        }
                    });
                }
                outline.draw(|dx, dy, coverage| {
                    let row = bounds.min.y as i32 + dy as i32;
                    let slant = if italic {
                        ((y * s - row as f32) * 0.19).round() as i32
                    } else {
                        0
                    };
                    let x = bounds.min.x as i32 + dx as i32 + slant;
                    draw(data, x, row, coverage * opacity, color);
                    if bold {
                        for step in 1..=reach {
                            draw(data, x + step, row, coverage * opacity * 0.85, color);
                        }
                    }
                });
            }
        }
        for (flag, row) in [(4, y + 1.0), (8, y - font.ascent() * 0.32)] {
            if layer.font_style & flag != 0 {
                for column in (line_start * s).round() as i32..(x * s).round() as i32 {
                    for step in 0..reach {
                        draw(
                            data,
                            column,
                            (row * s).round() as i32 + step,
                            1.0,
                            color_channels(layer.font_color),
                        );
                    }
                }
            }
        }
        y += line_height(size);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    font: usize,
    glyph: u16,
    /// Pixel size in 1/16 px.
    size: u32,
    /// Sub-pixel origin in quarter pixels.
    fx: u8,
    fy: u8,
    /// Border reach in output pixels (0 = no border).
    border: i32,
}

/// Glyph coverage and its dilated border on one padded grid; `left`/`top` are relative to the
/// integer pen position.
struct GlyphMask {
    left: i32,
    top: i32,
    width: usize,
    fill: Vec<f32>,
    edge: Vec<f32>,
}

type GlyphCache = std::collections::HashMap<GlyphKey, std::sync::Arc<GlyphMask>>;

/// Rasterized glyph masks shared by render threads.
static GLYPHS: std::sync::Mutex<Option<GlyphCache>> = std::sync::Mutex::new(None);

fn glyph_mask(
    font: &ab_glyph::PxScaleFont<&FontArc>,
    key: GlyphKey,
) -> Option<std::sync::Arc<GlyphMask>> {
    let cached = GLYPHS
        .lock()
        .ok()
        .and_then(|cache| cache.as_ref().and_then(|c| c.get(&key).cloned()));
    if let Some(mask) = cached {
        return Some(mask);
    }
    let origin = point(f32::from(key.fx) / 4.0, f32::from(key.fy) / 4.0);
    let outline = font.outline_glyph(
        ab_glyph::GlyphId(key.glyph).with_scale_and_position(font.scale(), origin),
    )?;
    let bounds = outline.px_bounds();
    let pad = key.border.max(0) as usize;
    let (inner_width, inner_height) = (bounds.width() as usize, bounds.height() as usize);
    let (width, height) = (inner_width + 2 * pad, inner_height + 2 * pad);
    let mut fill = vec![0.0f32; width * height];
    outline.draw(|x, y, coverage| {
        let index = (y as usize + pad) * width + x as usize + pad;
        if let Some(cell) = fill.get_mut(index) {
            *cell = coverage.min(1.0);
        }
    });
    let mut edge = vec![0.0f32; if pad > 0 { width * height } else { 0 }];
    if pad > 0 {
        let reach = pad as i32;
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let mut best = 0.0f32;
                for (ox, oy) in [
                    (-1, -1),
                    (0, -1),
                    (1, -1),
                    (-1, 0),
                    (1, 0),
                    (-1, 1),
                    (0, 1),
                    (1, 1),
                ] {
                    for step in 1..=reach {
                        let (sx, sy) = (x - ox * step, y - oy * step);
                        if sx >= 0 && sy >= 0 && (sx as usize) < width && (sy as usize) < height {
                            best = best.max(fill[sy as usize * width + sx as usize]);
                        }
                    }
                }
                edge[y as usize * width + x as usize] = best;
            }
        }
    }
    let mask = std::sync::Arc::new(GlyphMask {
        left: bounds.min.x as i32 - pad as i32,
        top: bounds.min.y as i32 - pad as i32,
        width,
        fill,
        edge,
    });
    if let Ok(mut guard) = GLYPHS.lock() {
        let cache = guard.get_or_insert_with(Default::default);
        if cache.len() > 20_000 {
            cache.clear();
        }
        cache.insert(key, mask.clone());
    }
    Some(mask)
}

/// FFmpeg reading a file instead of the stdin pipe.
pub(crate) fn ffmpeg_file_command(path: &Path) -> Command {
    let mut command = ffmpeg_base();
    command
        .arg("-i")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    command
}

fn ffmpeg_base() -> Command {
    let ffmpeg = std::env::current_exe()
        .ok()
        .map(|path| path.with_file_name("ffmpeg-path.txt"))
        .and_then(|config| {
            let path = std::fs::read_to_string(&config).ok()?;
            let path = path.trim_start_matches('\u{feff}').trim();
            let executable = config.with_file_name(path);
            executable.is_file().then_some(executable)
        })
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let mut command = Command::new(ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub(crate) fn ffmpeg_command(format: &str) -> Command {
    let ffmpeg = std::env::current_exe()
        .ok()
        .map(|path| path.with_file_name("ffmpeg-path.txt"))
        .and_then(|config| {
            let path = std::fs::read_to_string(&config).ok()?;
            let path = path.trim_start_matches('\u{feff}').trim();
            let executable = config.with_file_name(path);
            executable.is_file().then_some(executable)
        })
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let mut command = Command::new(ffmpeg);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-protocol_whitelist",
            "pipe",
            "-f",
            format,
            "-i",
            "pipe:0",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub fn video_still(bytes: &[u8], width: u32, height: u32) -> io::Result<Bitmap> {
    video_still_at(bytes, width, height, "2")
}

pub fn video_still_at(bytes: &[u8], width: u32, height: u32, seconds: &str) -> io::Result<Bitmap> {
    let mut child = ffmpeg_command("asf")
        .args([
            "-ss",
            seconds,
            "-frames:v",
            "1",
            "-an",
            "-vf",
            &format!("scale={width}:{height}"),
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            io::Error::other(format!(
                "FFmpeg is required for the WMV title background: {e}"
            ))
        })?;
    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("FFmpeg pipe unavailable"))?;
    let output = std::thread::scope(|scope| {
        let writer = scope.spawn(move || input.write_all(bytes));
        let output = child.wait_with_output()?;
        writer
            .join()
            .map_err(|_| io::Error::other("FFmpeg input thread stopped"))?
            .or_else(|error| {
                if error.kind() == io::ErrorKind::BrokenPipe {
                    Ok(())
                } else {
                    Err(error)
                }
            })?;
        Ok::<_, io::Error>(output)
    })?;
    if !output.status.success() || output.stdout.len() != width as usize * height as usize * 4 {
        return Err(io::Error::other(format!(
            "FFmpeg failed to decode the WMV background: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(Bitmap {
        width: width as usize,
        height: height as usize,
        rgba: output.stdout,
        opaque: true,
        hd: None,
    })
}

#[cfg(windows)]
pub struct VideoLoop {
    pub frames: Option<std::sync::mpsc::Receiver<io::Result<Bitmap>>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
impl Drop for VideoLoop {
    fn drop(&mut self) {
        drop(self.frames.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// An upscaled replacement for an archive movie: `<hd-movies dir>/<folder>/<stem>.mp4`, where the
/// directory comes from `hd-movies-path.txt` next to the EXE.
pub fn hd_movie(source: &str) -> Option<PathBuf> {
    let config = std::env::current_exe()
        .ok()?
        .with_file_name("hd-movies-path.txt");
    let dir = std::fs::read_to_string(&config).ok()?;
    let dir = config.with_file_name(dir.trim_start_matches('\u{feff}').trim());
    let relative = Path::new(&source.replace('\\', "/")).with_extension("mp4");
    let path = dir.join(relative);
    path.is_file().then_some(path)
}

/// Decode a movie at `width`x`height` (the output size, Lanczos) from the archive bytes or, when
/// given, from an HD replacement file.
#[cfg(windows)]
pub fn video_loop_from(
    bytes: Vec<u8>,
    file: Option<PathBuf>,
    width: u32,
    height: u32,
    repeat: bool,
) -> VideoLoop {
    use std::io::Read;
    let (send, receive) = std::sync::mpsc::sync_channel(4);
    let worker = std::thread::spawn(move || {
        loop {
            let result = (|| {
                let mut command = match &file {
                    Some(path) => ffmpeg_file_command(path),
                    None => ffmpeg_command("asf"),
                };
                let mut child = command
                    .args([
                        "-an",
                        "-vf",
                        &format!("scale={width}:{height}:flags=lanczos,fps=30"),
                        "-pix_fmt",
                        "rgba",
                        "-f",
                        "rawvideo",
                        "pipe:1",
                    ])
                    .stderr(Stdio::null())
                    .spawn()?;
                let input = child.stdin.take();
                let mut output = child.stdout.take().expect("piped video output");
                let frame_count = std::thread::scope(|scope| {
                    if let Some(mut input) = input {
                        let bytes = &bytes;
                        scope.spawn(move || {
                            let _ = input.write_all(bytes);
                            drop(input);
                        });
                    }
                    let mut count = 0;
                    loop {
                        let mut frame = vec![0; width as usize * height as usize * 4];
                        if output.read_exact(&mut frame).is_err() {
                            break;
                        }
                        let frame = Bitmap {
                            width: width as usize,
                            height: height as usize,
                            rgba: frame,
                            opaque: true,
                            hd: None,
                        };
                        if send.send(Ok(frame)).is_err() {
                            let _ = child.kill();
                            let _ = child.wait();
                            return Ok(false);
                        }
                        count += 1;
                    }
                    Ok::<_, io::Error>(count > 0)
                })?;
                if !child.wait()?.success() {
                    return Err(io::Error::other("FFmpeg stopped decoding the video"));
                }
                Ok::<_, io::Error>(frame_count)
            })();
            match result {
                Ok(true) if repeat => {}
                Ok(_) => return,
                Err(error) => {
                    let _ = send.send(Err(error));
                    return;
                }
            }
        }
    });
    VideoLoop {
        frames: Some(receive),
        worker: Some(worker),
    }
}

fn color_channels(value: i32) -> [u8; 3] {
    let [red, green, blue, _] = value.to_le_bytes();
    [red, green, blue]
}

fn outline(
    pixels: &mut [u8],
    stride: usize,
    bounds: Rect,
    clip: Rect,
    thickness: i32,
    color: [u8; 3],
    alpha: u8,
) {
    let thickness = thickness.min(bounds.width).min(bounds.height);
    let right = bounds.x.saturating_add(bounds.width - thickness);
    let bottom = bounds.y.saturating_add(bounds.height - thickness);
    let strips = [
        Rect {
            height: thickness,
            ..bounds
        },
        Rect {
            y: bottom,
            height: thickness,
            ..bounds
        },
        Rect {
            width: thickness,
            ..bounds
        },
        Rect {
            x: right,
            width: thickness,
            ..bounds
        },
    ];
    for strip in strips {
        if let Some(area) = strip.clip(clip) {
            fill(pixels, stride, area, color, alpha);
        }
    }
}

fn fill(data: &mut [u8], stride: usize, area: Rect, color: [u8; 3], alpha: u8) {
    let area = scaled(area);
    if area.width <= 0 || area.height <= 0 {
        return;
    }
    let x = area.x as usize * 3;
    let y = area.y as usize;
    let row_length = area.width as usize * 3;
    let alpha = u16::from(alpha);
    for row in data
        .chunks_exact_mut(stride)
        .skip(y - BAND.get().0.max(0) as usize)
        .take(area.height as usize)
    {
        for pixel in row[x..x + row_length].chunks_exact_mut(3) {
            blend(pixel, color, alpha);
        }
    }
}

fn blend(pixel: &mut [u8], color: [u8; 3], alpha: u16) {
    for (channel, source) in pixel.iter_mut().zip(color) {
        *channel =
            ((u16::from(source) * alpha + u16::from(*channel) * (255 - alpha) + 127) / 255) as u8;
    }
}

#[cfg(test)]
mod wrapping_tests {
    use super::*;
    use hazama_livemaker::text_layout::TextGlyph;

    #[test]
    fn cinema_flip_preserves_the_anchor_and_uses_the_visible_source_strip() {
        assert_eq!(cinema_origin(19.0, 0.0, 2.0, 20, true, 1.0), 0);
        assert_eq!(cinema_origin(500.0, 474.0, 1.0, 1000, true, 1.0), -25);
        assert_eq!(cinema_origin(500.0, 474.0, 1.0, 1000, false, 1.0), 26);
        let image = Bitmap {
            width: 3,
            height: 2,
            rgba: (1..=6).flat_map(|r| [r, 0, 0, 255]).collect(),
            opaque: true,
            hd: None,
        };
        let mut pixels = [0; 12];
        let bounds = Rect {
            x: -1,
            y: 0,
            width: 3,
            height: 2,
        };
        let clip = Rect {
            x: 0,
            width: 2,
            ..bounds
        };
        blit_flipped(&mut pixels, 6, bounds, clip, 255, &image, (true, true));
        assert_eq!(pixels, [5, 0, 0, 4, 0, 0, 2, 0, 0, 1, 0, 0]);
    }

    #[test]
    fn downscale_cache_follows_the_hd_source_not_the_frame_buffer() {
        let mut source = std::sync::Arc::new(Bitmap {
            width: 2,
            height: 2,
            rgba: [10, 11, 12, 255].repeat(4),
            opaque: true,
            hd: None,
        });
        let old = downscaled(&source, 1, 1);
        assert_eq!(old.rgba, [10, 11, 12, 255]);
        std::sync::Arc::make_mut(&mut source).rgba = [90, 70, 30, 255].repeat(4);
        let next = downscaled(&source, 1, 1);
        assert_eq!(next.rgba, [90, 70, 30, 255]);
        assert_eq!(old.rgba, [10, 11, 12, 255]);
    }

    #[test]
    fn wraps_japanese_without_losing_glyphs_or_starting_a_line_with_a_comma() {
        let input = "今日は雨、明日は晴れ。\nおわり。";
        let glyphs: Vec<_> = input
            .chars()
            .enumerate()
            .map(|(index, character)| TextGlyph {
                index,
                character,
                advance: 10.0,
            })
            .collect();
        let wrapped: Vec<String> = wrap_lines(&glyphs, 40.0)
            .into_iter()
            .map(|line| {
                glyphs[line.range]
                    .iter()
                    .map(|glyph| glyph.character)
                    .collect()
            })
            .collect();
        assert_eq!(wrapped, ["今日は", "雨、明日", "は晴れ。", "おわり。"]);
    }
}
