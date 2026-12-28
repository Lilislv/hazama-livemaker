#[path = "windows_pan.rs"]
mod pan;
use pan::PanInput;
use std::error::Error;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACK_BRUSH, BeginPaint, DIB_RGB_COLORS, DT_CALCRECT,
    DT_NOPREFIX, DT_WORDBREAK, DrawTextW, EndPaint, FillRect, GetMonitorInfoW, GetStockObject,
    HALFTONE, HDC, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    PAINTSTRUCT, SRCCOPY, ScreenToClient, SetBkMode, SetBrushOrgEx, SetStretchBltMode,
    SetTextColor, StretchDIBits, TRANSPARENT,
};
use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN,
    VK_ESCAPE, VK_F9, VK_F11, VK_RETURN, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW,
    DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_STYLE, GWLP_USERDATA, GetClientRect,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowRect, IDC_ARROW, IDC_HAND, IDC_SIZEALL,
    KillTimer, LoadCursorW, MB_OK, MSG, MessageBoxW, PostQuitMessage, RegisterClassW, SW_SHOW,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SetCursor, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, TranslateMessage, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_PAINT, WM_PRINTCLIENT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SIZE, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};

const VIDEO_TIMER: usize = 1;
const MOVIE_AUDIO_TRACK: &str = "\u{1}movie_audio";
/// FFmpeg decodes movies at `fps=30`; gate channel consumption on wall time so videos never speed
/// up to match the 60 Hz UI pacer.
const VIDEO_FRAME_PERIOD: Duration = Duration::from_nanos(33_333_333);
/// Original executable: loop budget at VA 0x1c30f8 is 16, frame divisor at
/// 0x1cdf24 is 1 (ApplicationEventsIdle at 0x1be870). Keep script
/// callbacks on that clock rather than tying them to the host's displayed frames.
const IDLE_PERIOD: Duration = Duration::from_millis(16);
// Keep page turns independent of the display rate and of catch-up idle callbacks.
const SKIP_PERIOD: Duration = Duration::from_millis(80);

fn video_frame_due(next: &mut Option<Instant>, now: Instant) -> bool {
    match *next {
        None => {
            *next = Some(now + VIDEO_FRAME_PERIOD);
            true
        }
        Some(target) if now >= target => {
            let overdue = now.duration_since(target);
            *next = Some(if overdue > Duration::from_millis(150) {
                now + VIDEO_FRAME_PERIOD
            } else {
                target + VIDEO_FRAME_PERIOD
            });
            true
        }
        Some(_) => false,
    }
}

use hazama_livemaker::vm::char_delay_ms;

fn idle_steps(next: &mut Instant, now: Instant) -> u32 {
    if now < *next {
        return 0;
    }
    let overdue = now.duration_since(*next);
    if overdue > Duration::from_millis(300) {
        *next = now + IDLE_PERIOD;
        return 0;
    }
    let steps = (overdue.as_millis() / IDLE_PERIOD.as_millis() + 1).min(8) as u32;
    *next += IDLE_PERIOD * steps;
    steps
}

#[cfg(test)]
mod idle_tests {
    use super::*;

    #[test]
    fn reveal_uses_whole_glyphs_and_skips_zero_duration_records() {
        let start = Instant::now() + Duration::from_secs(1);
        let reveal = Reveal {
            layer: String::new(),
            text: "前出\n出出".into(),
            base: 1,
            end: 5,
            start,
            delays: vec![50, 25, 0, 25, 80],
        };
        assert_eq!(reveal.visible_at(start - Duration::from_millis(1)), 1);
        for (elapsed, visible) in [(0, 2), (24, 2), (25, 4), (49, 4), (50, 5), (200, 5)] {
            assert_eq!(
                reveal.visible_at(start + Duration::from_millis(elapsed)),
                visible
            );
        }
    }

    #[test]
    fn only_a_captured_drag_reaches_the_edge_outside_the_viewport() {
        let point = |x: i16, y: i16, drag| {
            let packed = ((y as u16 as LPARAM) << 16) | (x as u16 as LPARAM);
            pointer_position((0, 20, 1920, 1080), (960, 540), packed, drag)
        };
        assert_eq!(point(960, 560, false), Some((480, 270)));
        assert_eq!(point(960, 1100, false), None);
        assert_eq!(point(960, 1100, true), Some((480, 539)));
        assert_eq!(point(-16, 8, true), Some((0, 0)));
        assert_eq!(point(1940, 560, true), Some((959, 270)));
        assert_eq!(point(180, 19, false), None);
        assert_eq!(pointer_position((0, 0, 0, 0), (960, 540), 0, true), None);
    }

    #[test]
    fn idle_animation_cadence_is_independent_of_display_rate() {
        for hz in [20, 40, 60, 144] {
            let start = Instant::now();
            let mut next = start + IDLE_PERIOD;
            let mut total = 0;
            for frame in 1..=hz {
                total += idle_steps(
                    &mut next,
                    start + Duration::from_secs_f64(f64::from(frame) / f64::from(hz)),
                );
            }
            assert_eq!(
                total, 62,
                "{hz} displayed frames must run the same number of scripted idle steps"
            );
        }
    }

    #[test]
    fn suspended_window_does_not_burst_scripted_animations() {
        let start = Instant::now();
        let mut next = start;
        assert_eq!(idle_steps(&mut next, start + Duration::from_secs(2)), 0);
        assert_eq!(
            idle_steps(&mut next, start + Duration::from_secs(2) + IDLE_PERIOD),
            1
        );
    }

    #[test]
    fn video_pacing_caps_consumption_to_30_fps() {
        for hz in [60, 120, 144] {
            let start = Instant::now();
            let mut next = None;
            let mut popped = 0;
            for tick in 0..hz {
                let now = start + Duration::from_secs_f64(f64::from(tick) / f64::from(hz));
                if video_frame_due(&mut next, now) {
                    popped += 1;
                }
            }
            assert!(
                (29..=31).contains(&popped),
                "expected ~30 video frames/s at {hz} Hz tick rate, got {popped}"
            );
        }
    }

    #[test]
    fn text_speed_maps_livemaker_slider_units_to_ms() {
        assert_eq!(char_delay_ms(0, 50), 0);
        assert_eq!(char_delay_ms(-1, 50), 0);
        assert_eq!(char_delay_ms(64, 50), 12);
        assert_eq!(char_delay_ms(128, 50), 25);
        assert_eq!(char_delay_ms(256, 50), 50);
        assert_eq!(char_delay_ms(320, 50), 62);
        assert_eq!(char_delay_ms(640, 50), 125);
        assert_eq!(char_delay_ms(128, 0), 0);
        assert_eq!(char_delay_ms(128, 100), 50);
        assert_eq!(char_delay_ms(128, 25), 12);
        assert_eq!(char_delay_ms(256, 25), 25);
        assert_eq!(char_delay_ms(256, -80), 80);
        assert_eq!(char_delay_ms(128, -100), 100);
        assert_eq!(char_delay_ms(0, -50), 50);
    }
}
/// Frame message posted by the pacer thread.
const WM_FRAME: u32 = 0x8000 + 1;
/// A pacer frame message is waiting in the queue.
static FRAME_QUEUED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Signals the pacer thread to stop when the window closes.
static PACER_STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn launch() -> ExitCode {
    // Leave a console shared with an interactive shell attached.
    let mut processes = [0; 2];
    if unsafe { GetConsoleProcessList(processes.as_mut_ptr(), 2) } == 1 {
        unsafe { FreeConsole() };
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("LiveMaker: {error}");
            let text = wide(&format!(
                "Не удалось открыть диагностику LiveMaker.\n\n{error}"
            ));
            let title = wide("Hazama LiveMaker");
            unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_OK) };
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    // Per-monitor DPI awareness: the client area is in physical pixels, so HD frames are shown 1:1
    // instead of being stretched (blurred) by Windows on scaled displays.
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let config = std::env::current_exe()?.with_file_name("game-path.txt");
    let source = std::fs::read_to_string(&config)
        .ok()
        .map(|path| PathBuf::from(path.trim_start_matches('\u{feff}').trim()))
        .filter(|path| !path.as_os_str().is_empty())
        .map(|path| config.with_file_name(path))
        .filter(|path| path.exists());
    let source = match source {
        Some(source) => source,
        None => match pick_game()? {
            Some(source) => source,
            None => return Ok(()),
        },
    };
    let archive = super::open(&source).map_err(|error| format!("{}\n{error}", source.display()))?;
    let doc_text = std::fs::read_to_string(config.with_file_name("doc-text-path.txt"))
        .ok()
        .map(|text| config.with_file_name(text.trim_start_matches('\u{feff}').trim()))
        .filter(|path| path.is_dir());
    let hd_pack = std::fs::read_to_string(config.with_file_name("hd-pak-path.txt"))
        .ok()
        .map(|text| config.with_file_name(text.trim_start_matches('\u{feff}').trim()))
        .filter(|path| path.is_file())
        .or_else(|| Some(config.with_file_name("hd.pak")).filter(|path| path.is_file()));
    if let Some(path) = &hd_pack
        && let Err(error) = hazama_livemaker::hdpak::open(path)
    {
        eprintln!("HD pack {}: {error}", path.display());
    }
    // Prefer the newer of the port's own status.dat and the original game's save.dat so
    // progress saved in the original game is picked up automatically.
    let save_dir = config.with_file_name("hazama-save");
    let own_status = save_dir.join("status.dat");
    let orig_save = std::fs::read_to_string(config.with_file_name("save-path.txt"))
        .ok()
        .filter(|text| !text.trim().is_empty())
        .map(|text| config.with_file_name(text.trim_start_matches('\u{feff}').trim()))
        .filter(|path| path.is_file());
    let save_path = match (own_status.is_file(), orig_save) {
        (true, Some(orig)) => {
            let own_mtime = std::fs::metadata(&own_status)
                .and_then(|m| m.modified())
                .ok();
            let orig_mtime = std::fs::metadata(&orig).and_then(|m| m.modified()).ok();
            if orig_mtime > own_mtime {
                Some(orig)
            } else {
                Some(own_status)
            }
        }
        (true, None) => Some(own_status),
        (false, orig) => orig,
    };
    let screenshot_source = std::fs::read_to_string(config.with_file_name("screenshots-path.txt"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|s| config.with_file_name(s.trim_start_matches('\u{feff}').trim()))
        .unwrap_or_else(|| {
            if source.is_dir() {
                source.join("SS")
            } else {
                source.with_file_name("SS")
            }
        });
    hazama_livemaker::vm::import_screenshots(&screenshot_source, &save_dir)?;
    let mut title = if let Some(seed) = std::env::var_os("HAZAMA_COVERAGE_SEED") {
        super::coverage_seed(archive, save_path.as_deref(), std::path::Path::new(&seed))?
    } else {
        super::title_scene_launch(archive, true, save_path.as_deref())?
    };
    title.vm.set_save_dir(save_dir.clone());
    let (width, height) = title.vm.scene().size();
    let movie = title.movie_source();
    let repeat = movie.as_ref().is_some_and(|(_, repeat)| *repeat);
    let movie_bytes = match &movie {
        Some((source, _)) => Some(title.vm.asset(source)?),
        None => None,
    };
    let frame = match &movie_bytes {
        Some(bytes) => Some(std::sync::Arc::new(preview::video_still_at(
            bytes, width, height, "0",
        )?)),
        None => None,
    };
    let stream = match (&movie, &movie_bytes) {
        (Some((source, _)), Some(bytes)) => Some(preview::video_loop_from(
            bytes.clone(),
            preview::hd_movie(source),
            width,
            height,
            repeat,
        )),
        _ => None,
    };
    let initial_view = if title.reading {
        View::Reading
    } else if title.in_menu() {
        View::Menu
    } else if title.at_title() {
        View::Title
    } else {
        View::Navigator
    };
    let initial_delay = title
        .idle_delay
        .take()
        .map(|(ms, skip)| (Instant::now() + Duration::from_millis(ms.into()), skip));
    let mut app = App {
        title,
        source,
        save_path,
        rgb: vec![0; width as usize * height as usize * 3],
        stale: false,
        last_scene_rev: 0,
        image: Image {
            width: width as i32,
            height: height as i32,
            pixels: vec![0; width as usize * height as usize],
        },
        frame,
        movie,
        stream,
        backgrounds: Default::default(),
        next_video_frame: None,
        hover: None,
        cursor: None,
        smooth_scale: false,
        clipboard: doc_text.is_some(),
        doc_text,
        last_hook: String::new(),
        hd: hazama_livemaker::hdpak::is_open(),
        scale: 1.0,
        client: (width as i32, height as i32),
        game: (width as i32, height as i32),
        tracking: false,
        right_down_handled: false,
        left_pressed: None,
        pan: PanInput::default(),
        transition: None,
        view: initial_view,
        audio: super::audio::Audio::default(),
        last_tick: Instant::now(),
        next_nav_idle: Instant::now(),
        next_skip: Instant::now(),
        save_dir,
        last_status: Vec::new(),
        next_status_check: Instant::now(),
        reveal: None,
        delay: initial_delay,
        error: None,
        windowed: None,
    };
    if let (Some((source, _)), Some(frame)) = (&app.movie, &app.frame) {
        app.title.vm.set_movie_frame(source, frame);
    }
    app.flush_audio();
    if let (Some((_, false)), Some(bytes)) = (&app.movie, movie_bytes) {
        app.audio
            .play_movie_audio(MOVIE_AUDIO_TRACK, bytes, app.title.movie_volume());
    }
    app.render();
    show(&mut app)?;
    Ok(())
}

fn pick_game() -> io::Result<Option<PathBuf>> {
    let filter = wide("Архив или оригинальный EXE (*.exe;*.vff)\0*.exe;*.vff\0");
    let title = wide("Hazama LiveMaker — выберите файл игры");
    let mut path = vec![0; 32_768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrTitle: title.as_ptr(),
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..OPENFILENAMEW::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        return if code == 0 {
            Ok(None)
        } else {
            Err(io::Error::other(format!(
                "Диалог выбора файла вернул код {code:#x}"
            )))
        };
    }
    let length = path
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(path.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&path[..length]))))
}

struct Image {
    width: i32,
    height: i32,
    pixels: Vec<u32>,
}

/// Frame timing written to stderr once a second when `HAZAMA_PROFILE` is set.
#[derive(Default)]
struct Profile {
    started: Option<Instant>,
    renders: u32,
    render: Duration,
    convert: Duration,
    paints: u32,
    paint: Duration,
    ticks: u32,
    tick: Duration,
    busy: Duration,
    messages: std::collections::BTreeMap<u32, u32>,
}

impl Profile {
    fn report(&mut self) {
        let started = *self.started.get_or_insert_with(Instant::now);
        if started.elapsed() < Duration::from_secs(1) {
            return;
        }
        let avg = |total: Duration, n: u32| total.as_secs_f64() * 1000.0 / f64::from(n.max(1));
        eprintln!(
            "PROFILE busy {:.0} ms/s messages {:?} renders {} ({:.1} ms + convert {:.1} ms) paints {} ({:.1} ms) ticks {} ({:.1} ms incl. render)",
            self.busy.as_secs_f64() * 1000.0,
            self.messages,
            self.renders,
            avg(self.render, self.renders),
            avg(self.convert, self.renders),
            self.paints,
            avg(self.paint, self.paints),
            self.ticks,
            avg(self.tick, self.ticks),
        );
        *self = Self {
            started: Some(Instant::now()),
            ..Self::default()
        };
    }
}

thread_local! {
    static PROFILE: std::cell::RefCell<Option<Profile>> = std::cell::RefCell::new(
        std::env::var_os("HAZAMA_PROFILE").map(|_| Profile::default()),
    );
}

fn profile(update: impl FnOnce(&mut Profile)) {
    PROFILE.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            update(p);
            p.report();
        }
    });
}

thread_local! {
    static ESC_CONSUMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct BackgroundMovie {
    stream: preview::VideoLoop,
    frame: Option<std::sync::Arc<Bitmap>>,
    next_frame: Option<Instant>,
}

struct App {
    title: Title,
    source: PathBuf,
    save_path: Option<PathBuf>,
    image: Image,
    rgb: Vec<u8>,
    /// The scene changed since `image` was composed; WM_PAINT renders before painting.
    stale: bool,
    /// `Scene::revision()` of the last frame composed into `image`.
    last_scene_rev: u64,
    frame: Option<std::sync::Arc<Bitmap>>,
    movie: Option<(String, bool)>,
    stream: Option<preview::VideoLoop>,
    backgrounds: std::collections::HashMap<String, BackgroundMovie>,
    /// Next wall-clock instant a decoded 30 fps movie frame may be presented.
    next_video_frame: Option<Instant>,
    hover: Option<Button>,
    cursor: Option<LPARAM>,
    smooth_scale: bool,
    /// Copy the shown text to the clipboard for text hookers (F7).
    clipboard: bool,
    /// Text of document pages (`doc-text-path.txt`): `<dir>/<archive path without .gal>.txt`.
    doc_text: Option<PathBuf>,
    /// Last text put on the clipboard.
    last_hook: String,
    /// Compose frames at the window's resolution with HD images (F8).
    hd: bool,
    /// Output pixels per game unit of the current frame buffers.
    scale: f32,
    /// Client area of the window, used to pick the output scale.
    client: (i32, i32),
    /// Game coordinate space (960x540); `image` holds the output pixels.
    game: (i32, i32),
    tracking: bool,
    right_down_handled: bool,
    // Mouse-down controls retain their hover and release target throughout a drag.
    left_pressed: Option<Button>,
    pan: PanInput,
    transition: Option<(Instant, Vec<u32>)>,
    view: View,
    audio: super::audio::Audio,
    last_tick: Instant,
    next_nav_idle: Instant,
    next_skip: Instant,
    save_dir: PathBuf,
    last_status: Vec<u8>,
    next_status_check: Instant,
    reveal: Option<Reveal>,
    delay: Option<(Instant, bool)>,
    error: Option<String>,
    windowed: Option<(isize, RECT)>,
}

struct Reveal {
    layer: String,
    text: String,
    base: usize,
    end: usize,
    start: Instant,
    delays: Vec<u32>,
}

impl Reveal {
    fn visible_at(&self, now: Instant) -> usize {
        let Some(elapsed) = now.checked_duration_since(self.start) else {
            return self.base;
        };
        let mut remaining = elapsed.as_millis().min(u32::MAX.into()) as u32;
        for i in self.base..self.end {
            let delay = self.delays.get(i).copied().unwrap_or(50);
            if remaining < delay {
                // Native text appears a whole glyph at a time. The interval
                // is spent showing it before advancing to the next glyph.
                return i + 1;
            }
            remaining -= delay;
        }
        self.end
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Title,
    Prompt,
    Navigator,
    Menu,
    Reading,
}

impl View {
    fn caption(self) -> &'static str {
        match self {
            Self::Title => "Hazama LiveMaker — титульный экран",
            Self::Prompt => "Hazama LiveMaker — вход в навигатор",
            Self::Navigator => "Hazama LiveMaker — навигатор сценариев",
            Self::Menu => "Hazama LiveMaker — меню игры",
            Self::Reading => "Hazama LiveMaker — сценарий",
        }
    }
}

impl App {
    /// Apply the script's window mode without changing the renderer's coordinate space.
    fn sync_fullscreen(&mut self, window: HWND) -> io::Result<()> {
        let fullscreen = self.title.vm.fullscreen();
        if fullscreen == self.windowed.is_some() {
            return Ok(());
        }
        unsafe {
            let (style, rect) = if fullscreen {
                let style = GetWindowLongPtrW(window, GWL_STYLE);
                let mut rect = RECT::default();
                if GetWindowRect(window, &mut rect) == 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..MONITORINFO::default()
                };
                if GetMonitorInfoW(
                    MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
                    &mut info,
                ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                self.windowed = Some((style, rect));
                (style & !(WS_OVERLAPPEDWINDOW as isize), info.rcMonitor)
            } else {
                self.windowed.take().expect("saved windowed placement")
            };
            SetWindowLongPtrW(window, GWL_STYLE, style);
            if SetWindowPos(
                window,
                null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
    fn toggle_fullscreen(&mut self, window: HWND) -> io::Result<()> {
        let next = !self.title.vm.fullscreen();
        self.title.vm.set_fullscreen(next);
        self.sync_fullscreen(window)?;
        self.stale = true;
        unsafe {
            SetWindowTextW(window, wide(&self.caption()).as_ptr());
            InvalidateRect(window, std::ptr::null(), 0);
        }
        Ok(())
    }

    fn is_skipping(&self) -> bool {
        self.title.vm.ctrl_skip_active() || self.title.vm.read_skip_active()
    }

    fn caption(&self) -> String {
        if self.error.is_some() {
            "Hazama LiveMaker — сценарий остановился".into()
        } else {
            let mut caption = self.view.caption().to_owned();
            if self.hd && self.scale > 1.0 {
                caption.push_str(&format!(" · HD {}p F8", self.image.height));
            }
            if self.smooth_scale {
                caption.push_str(" · сглаживание F9");
            }
            if self.clipboard {
                caption.push_str(" · буфер F7");
            }
            caption.push_str(" · F11");
            caption
        }
    }

    fn navigator_view(&self) -> View {
        if self.title.button("ロードシールド").is_some() {
            View::Prompt
        } else {
            View::Navigator
        }
    }

    fn menu_view(&self) -> View {
        if self.title.at_title() {
            View::Title
        } else if self.title.in_menu() {
            View::Menu
        } else {
            self.navigator_view()
        }
    }

    /// Output pixels per game unit for the current window: 1 when HD is off or the window is
    /// small, up to 8/3 (2560x1440) for the HD pack.
    fn output_scale(&self) -> f32 {
        if !self.hd {
            return 1.0;
        }
        let fit = (self.client.0 as f32 / self.game.0 as f32)
            .min(self.client.1 as f32 / self.game.1 as f32);
        // Eighth steps during resize, but keep the exact 1440p pack resolution.
        if fit >= 8.0 / 3.0 {
            8.0 / 3.0
        } else {
            ((fit * 8.0).floor() / 8.0).max(1.0)
        }
    }

    fn render(&mut self) {
        let scale = self.output_scale();
        if scale != self.scale {
            self.scale = scale;
            let (width, height) = (
                (self.game.0 as f32 * scale).round() as i32,
                (self.game.1 as f32 * scale).round() as i32,
            );
            self.rgb = vec![0; width as usize * height as usize * 3];
            self.image = Image {
                width,
                height,
                pixels: vec![0; width as usize * height as usize],
            };
            self.transition = None;
            // Reopening a one-shot movie here would restart its soundtrack
            // and script clock on every resize, F8 or fullscreen toggle.
            if self.movie.as_ref().is_some_and(|(_, repeating)| *repeating) {
                self.movie = None;
            }
        }
        let render_started = Instant::now();
        let reveal = self
            .reveal
            .as_ref()
            .filter(|r| r.base < r.end)
            .map(|reveal| {
                let count = reveal.visible_at(self.last_tick.max(Instant::now()));
                (reveal.layer.as_str(), reveal.text.as_str(), count, 0.0)
            });
        let fade_elapsed = self
            .transition
            .as_ref()
            .map(|(start, _)| start.elapsed().as_millis().min(440) as u32);
        if fade_elapsed == Some(440) {
            self.transition = None;
        }
        let fade = self
            .transition
            .as_ref()
            .zip(fade_elapsed)
            .map(|((_, previous), elapsed)| (previous.as_slice(), elapsed));
        preview::render_scaled_bgra(
            self.title.vm.scene(),
            self.frame.as_deref(),
            self.title.vm.scene().caption_font(),
            reveal,
            scale,
            &mut self.rgb,
            &mut self.image.pixels,
            fade,
        );
        self.last_scene_rev = self.title.vm.scene().revision();
        let render_time = render_started.elapsed();
        profile(|p| {
            p.renders += 1;
            p.render += render_time;
        });
    }

    /// The text a hooker should see now: the shown document page (from the doc-text database) or
    /// the message box page.
    fn current_hook_text(&self) -> Option<String> {
        let scene = self.title.vm.scene();
        let layers = scene.layers();
        if let Some(dir) = &self.doc_text
            && let Some(source) = layers
                .iter()
                .rev()
                .filter(|l| l.alpha > 0 && l.bitmap.is_some())
                .map(|l| l.source.replace('\\', "/"))
                .find(|s| s.contains("リファレンス詳細/rrr"))
        {
            let path = Path::new(&source);
            // Zoom crops reuse the text of page 0 of the same material.
            let page = match path.file_stem().and_then(|s| s.to_str()) {
                Some(stem) if stem.starts_with("部分拡大") => path.with_file_name("0.txt"),
                _ => path.with_extension("txt"),
            };
            if let Ok(text) = std::fs::read_to_string(dir.join(page)) {
                return Some(text.trim_start_matches('\u{feff}').trim().to_owned());
            }
        }
        if !self.title.reading {
            return None;
        }
        layers
            .iter()
            .find(|l| {
                l.kind == hazama_livemaker::scene::Kind::Message && l.name == "メッセージボックス"
            })
            .map(|l| l.text.replace('\r', "").trim().to_owned())
            .filter(|t| !t.is_empty())
    }

    fn hook_text(&mut self) {
        let Some(text) = self.current_hook_text() else {
            return;
        };
        if text == self.last_hook {
            return;
        }
        if set_clipboard(&text) {
            self.last_hook = text;
        }
    }

    /// Write the status table to the port's own save folder when it changed.
    fn persist_status(&mut self) -> io::Result<()> {
        let bytes = self.title.vm.status_bytes();
        if bytes == self.last_status {
            return Ok(());
        }
        let path = self.save_dir.join("status.dat");
        self.title.vm.write_port_status(&bytes)?;
        self.last_status = bytes;
        // Later title rebuilds read progress from the port's file.
        self.save_path = Some(path);
        Ok(())
    }

    fn tick(&mut self) -> Result<bool, io::Error> {
        let started = Instant::now();
        let result = self.tick_inner();
        if std::env::var_os("HAZAMA_TRACE_STATE").is_some() {
            eprintln!(
                "state pc={:?} cursor={:?} depth={} spin={} reading={} interrupted={} effect={} delay={} ready={} skip={} read={:?} clock={:?}",
                self.title.vm.instruction_location(),
                self.title.vm.text_cursor(),
                self.title.vm.call_depth(),
                self.title.vm.spinning(),
                self.title.reading,
                self.title.vm.text_interrupted(),
                self.title.vm.effect_handler_active(),
                self.delay.is_some(),
                self.title.playback_ready(),
                self.title.vm.read_skip_active(),
                self.title.vm.variable_debug("既読"),
                self.title.vm.timing_state()
            );
        }
        if self.clipboard {
            self.hook_text();
        }
        profile(|p| {
            p.ticks += 1;
            p.tick += started.elapsed();
        });
        result
    }

    fn tick_inner(&mut self) -> Result<bool, io::Error> {
        if self.error.is_some() {
            return Ok(false);
        }
        if Instant::now() >= self.next_status_check {
            self.next_status_check = Instant::now() + Duration::from_secs(2);
            if self.last_status.is_empty() {
                // The imported state is the baseline; only changes are written.
                self.last_status = self.title.vm.status_bytes();
            } else {
                self.persist_status()?;
            }
        }
        use std::sync::mpsc::TryRecvError;
        let now = Instant::now();
        let mut redraw = self.tick_script(now)?;
        self.flush_audio();
        self.audio
            .tick(|name, position, finished| self.title.vm.update_sound(name, position, finished));
        redraw |= self.sync_movie()?;
        for (source, movie) in &mut self.backgrounds {
            if video_frame_due(&mut movie.next_frame, now)
                && let Some(frames) = &movie.stream.frames
                && let Ok(frame) = frames.try_recv()
            {
                let frame = std::sync::Arc::new(frame?);
                self.title.vm.set_movie_frame(source, &frame);
                movie.frame = Some(frame);
                redraw = true;
            }
        }
        if self.stream.is_some() && video_frame_due(&mut self.next_video_frame, now) {
            let next_frame = self.stream.as_ref().map(|stream| {
                stream
                    .frames
                    .as_ref()
                    .expect("active video receiver")
                    .try_recv()
            });
            match next_frame {
                Some(Ok(Ok(frame))) => {
                    let frame = std::sync::Arc::new(frame);
                    if let Some((source, _)) = &self.movie {
                        self.title.vm.set_movie_frame(source, &frame);
                    }
                    self.frame = Some(frame);
                    redraw = true;
                }
                Some(Ok(Err(error))) => {
                    self.stream = None;
                    return Err(error);
                }
                Some(Err(TryRecvError::Disconnected)) => {
                    self.stream = None;
                    self.audio.stop_track(MOVIE_AUDIO_TRACK);
                    let finished = self.movie.as_ref().and_then(|(source, repeat)| {
                        (!repeat)
                            .then(|| {
                                self.title
                                    .vm
                                    .scene()
                                    .layers()
                                    .iter()
                                    .find(|l| {
                                        l.kind == hazama_livemaker::scene::Kind::Movie
                                            && l.source == source
                                    })
                                    .map(|l| l.name.to_owned())
                            })
                            .flatten()
                    });
                    if let Some(name) = finished
                        && let Some(handler) = self.title.vm.complete_movie(&name)
                    {
                        if !handler.is_empty() {
                            self.title
                                .run_handler(&handler, &name)
                                .map_err(io::Error::other)?;
                        }
                        if self.title.resume_ready() {
                            let _ = self.title.resume().map_err(io::Error::other)?;
                        }
                        self.flush_audio();
                        let _ = self.sync_movie()?;
                        redraw = true;
                    }
                }
                _ => {}
            }
        }
        // The final tick must also paint the last letter, after the deadline has passed.
        if let Some(reveal) = &mut self.reveal
            && reveal.base < reveal.end
        {
            redraw = true;
            if reveal.visible_at(self.last_tick.max(Instant::now())) == reveal.end {
                reveal.base = reveal.end;
            }
        }
        redraw |= self.transition.is_some();
        redraw |= self.title.vm.scene().revision() != self.last_scene_rev;
        redraw |= self.output_scale() != self.scale;
        if redraw {
            // Composed once per displayed frame, in WM_PAINT.
            self.stale = true;
        }
        Ok(redraw)
    }

    /// One iteration of the same script clock for live playback and frame-by-frame QA.
    fn tick_script(&mut self, now: Instant) -> io::Result<bool> {
        self.title
            .vm
            .set_fade_renderer(preview::fade_frame, self.output_scale());
        let elapsed = now
            .saturating_duration_since(self.last_tick)
            .as_millis()
            .min(u32::MAX.into()) as u32;
        // Carry fractional milliseconds across frames so 60 Hz isn't rounded to 62.5 Hz.
        self.last_tick += Duration::from_millis(elapsed.into());
        let mut redraw = self.title.vm.tick(elapsed);
        let mut input_frame = !matches!(self.view, View::Reading | View::Menu | View::Navigator);
        if self.title.resume_ready() && self.transition.is_none() {
            let delay = self.title.resume().map_err(io::Error::other)?;
            if self.title.reading {
                if self.view != View::Reading && self.title.playback_ready() {
                    self.present_reading(delay)
                        .map_err(|e| io::Error::other(e.to_string()))?;
                } else {
                    self.delay = delay
                        .map(|(ms, skippable)| (now + Duration::from_millis(ms.into()), skippable));
                    if self.title.vm.text_waiting_for_input()
                        || (delay.is_some() && self.title.vm.text_cursor().is_some())
                    {
                        self.start_reveal(Duration::ZERO);
                        if self.is_skipping() {
                            self.next_skip = now + SKIP_PERIOD;
                        }
                    }
                }
            } else {
                let view = self.menu_view();
                if view != self.view {
                    self.present(view)
                        .map_err(|e| io::Error::other(e.to_string()))?;
                }
            }
        }
        let idle_steps = if self.transition.is_none() {
            idle_steps(&mut self.next_nav_idle, now)
        } else {
            0
        };
        if self.view == View::Navigator && idle_steps > 0 {
            self.title.vm.set_idle_event(true);
            self.run_idle_steps(idle_steps).map_err(io::Error::other)?;
            self.title.vm.set_idle_event(false);
            input_frame = true;
        }
        // While reading or inside menus (Reference letter cleansing / object edge-scrolling),
        // component OnIdle handlers drive the quick menu bar, auto mode, and interactive views.
        let mut idle_advanced = false;
        if matches!(self.view, View::Title | View::Reading | View::Menu) && idle_steps > 0 {
            let previous = (
                self.title
                    .vm
                    .instruction_location()
                    .map(|(p, l)| (p.to_owned(), l)),
                self.title.vm.text_cursor(),
            );
            self.run_idle_steps(idle_steps).map_err(io::Error::other)?;
            let current = (
                self.title
                    .vm
                    .instruction_location()
                    .map(|(p, l)| (p.to_owned(), l)),
                self.title.vm.text_cursor(),
            );
            if self.title.reader_ready() && previous != current {
                idle_advanced = true;
                self.delay = self
                    .title
                    .idle_delay
                    .take()
                    .map(|(ms, skippable)| (now + Duration::from_millis(ms.into()), skippable));
                self.start_reveal(Duration::ZERO);
            }
            input_frame = true;
            if self.view == View::Reading && !self.title.reading {
                // Idle handlers can enter timed text while no message window is visible.
                let view = self.menu_view();
                self.present(view)
                    .map_err(|e| io::Error::other(e.to_string()))?;
            }
        }
        if input_frame {
            self.title.vm.end_input_frame();
        }
        if self.title.playback_ready()
            && let Some((ms, skippable)) = self.title.idle_delay.take()
        {
            self.delay = Some((now + Duration::from_millis(ms.into()), skippable));
        }
        // A resumed effect may have yielded a page in the existing Reading view.
        // Its old WAIT deadline must not consume that newly displayed page.
        if self.title.playback_ready() && self.title.vm.text_waiting_for_input() {
            self.delay = None;
        }
        if self.view == View::Reading {
            self.title.vm.clear_read_skip_for_ctrl();
        }
        let skipping = self.is_skipping();
        if skipping {
            if let Some(reveal) = &mut self.reveal
                && reveal.base < reveal.end
            {
                reveal.base = reveal.end;
                redraw = true;
            }
        } else {
            self.next_skip = now;
        }
        let can_skip = skipping
            && !idle_advanced
            && now >= self.next_skip
            && self.view == View::Reading
            && self.transition.is_none()
            && !self.title.reading_choices
            && !self.title.vm.scene().contains("システムメニュー背景");
        // Even while skipping, mandatory delays must expire on the ordinary clock.
        let advance = match self.delay {
            Some((until, skippable)) if self.title.playback_ready() => {
                if skippable && can_skip && until > now {
                    let remaining = (until - now).as_millis().min(5000) as u32;
                    self.title.vm.tick(remaining);
                    true
                } else {
                    now >= until
                }
            }
            None => {
                can_skip
                    && self.title.vm.ctrl_skip_active()
                    && self.title.reader_ready()
                    && self.title.vm.text_waiting_for_input()
            }
            _ => false,
        };
        if advance {
            self.advance_reading(now).map_err(io::Error::other)?;
            if skipping {
                self.next_skip = now + SKIP_PERIOD;
            }
            redraw = true;
        }
        Ok(redraw)
    }

    fn run_idle_steps(&mut self, steps: u32) -> Result<bool, String> {
        // Navigator components and dynamically created controls use the same event
        // scheduler as the rest of the game, including timers and suspended handlers.
        let mut changed = false;
        for _ in 0..steps {
            let previous = self.title.vm.text_cursor();
            changed |= self
                .title
                .run_idle_with_input(self.last_tick >= self.next_skip, self.pan.manual())?;
            self.title.vm.end_input_frame();
            if self.title.vm.text_cursor() != previous || self.title.idle_delay.is_some() {
                if self.is_skipping() {
                    self.next_skip = self.last_tick + SKIP_PERIOD;
                }
                // Don't overwrite a just-yielded delay or advance another page
                // while processing a backlog of input frames.
                break;
            }
        }
        Ok(changed)
    }

    fn flush_audio(&mut self) {
        self.title.vm.use_native_audio();
        self.audio.set_muted(!self.title.vm.sound_on());
        for event in self.title.vm.take_audio() {
            self.audio.dispatch(event, |path| self.title.vm.asset(path));
        }
    }

    fn start_reveal(&mut self, delay: Duration) {
        let layers = self.title.vm.scene().layers();
        let Some(layer) = layers
            .iter()
            .rev()
            .filter(|layer| {
                layer.kind == hazama_livemaker::scene::Kind::Message && !layer.text.is_empty()
            })
            .min_by_key(|layer| layer.name != "メッセージボックス")
        else {
            self.reveal = None;
            return;
        };
        let base = self
            .reveal
            .as_ref()
            .filter(|previous| {
                layer.name == previous.layer && layer.text.starts_with(&previous.text)
            })
            .map_or(0, |previous| previous.end);
        let end = layer.text.chars().count();
        let base = if self.is_skipping() { end } else { base };
        self.reveal = Some(Reveal {
            layer: layer.name.into(),
            text: layer.text.into(),
            base,
            end,
            start: self.last_tick + delay,
            delays: layer
                .text
                .chars()
                .enumerate()
                .map(|(i, ch)| {
                    if matches!(ch, '\r' | '\n') {
                        return 0;
                    }
                    let speed = layer.text_timings.get(i).copied().unwrap_or(50);
                    char_delay_ms(layer.text_delay, speed)
                })
                .collect(),
        });
    }

    fn advance_reading(&mut self, now: Instant) -> Result<(), String> {
        self.delay = None;
        let next = self.title.next_page()?;
        if !self.title.reading {
            return self
                .present(self.menu_view())
                .map_err(|error| error.to_string());
        }
        if let Some((millis, skippable)) = next {
            self.delay = Some((now + Duration::from_millis(millis.into()), skippable));
        }
        self.start_reveal(Duration::ZERO);
        self.stale = true;
        Ok(())
    }

    /// Typed characters go to the topmost visible text entry (EditNew/MemoNew), e.g. the
    /// player-name dialog. Backspace deletes; other control characters are ignored.
    fn type_char(&mut self, code: u32) -> Result<bool, String> {
        if self.title.vm.user_events_blocked() || self.transition.is_some() {
            return Ok(false);
        }
        let Some((name, mut text)) = self
            .title
            .vm
            .text_entry()
            .map(|(name, text)| (name.to_owned(), text.to_owned()))
        else {
            return Ok(false);
        };
        match char::from_u32(code) {
            Some('\u{8}') => {
                text.pop();
            }
            Some(ch) if !ch.is_control() => text.push(ch),
            _ => return Ok(false),
        }
        self.title.vm.set_component_text(&name, text)?;
        self.stale = true;
        Ok(true)
    }

    /// An edit dialog owns Enter/Escape even if its script ignores them
    /// (e.g. validation failed or no Cancel button was offered).
    fn control_key(&mut self, key: u16, repeat: bool) -> Result<bool, String> {
        if !matches!(
            key,
            VK_TAB | VK_RETURN | VK_ESCAPE | VK_SPACE | VK_UP | VK_DOWN
        ) {
            return Ok(false);
        }
        let vk = i32::from(key);
        if self.title.vm.key_suppressed(vk) && !matches!(key, VK_UP | VK_DOWN) {
            return Ok(true);
        }
        if self.title.vm.text_entry().is_some() {
            // Space is delivered separately through WM_CHAR. Only the edit
            // control's own navigation keys belong in its OnNotify callback.
            if !repeat
                && matches!(key, VK_TAB | VK_RETURN | VK_ESCAPE)
                && self.title.vm.dispatch_edit_key(vk)?
            {
                let delay = self.title.run_dispatched()?;
                if self.view == View::Reading && self.title.vm.text_entry().is_none() {
                    self.finish_reading_action(delay)?;
                }
            }
        } else if self.view == View::Reading
            && self.title.reading_choices
            && matches!(key, VK_UP | VK_DOWN | VK_RETURN | VK_SPACE)
            && !self.title.vm.user_events_blocked()
            && !self.title.vm.scene().contains("システムメニュー背景")
        {
            let Some(menu) = self.title.find_button(|l| l.menu_item.is_some()) else {
                return Ok(false);
            };
            let items: Vec<_> = self
                .title
                .vm
                .scene()
                .layers()
                .iter()
                .filter(|l| l.name == menu.name && l.accepts_click)
                .filter_map(|l| l.menu_item)
                .collect();
            let current = self
                .hover
                .as_ref()
                .filter(|b| b.name == menu.name)
                .and_then(|b| items.iter().position(|&i| Some(i) == b.item));
            let next = match key {
                VK_UP => current.map_or(items.len() - 1, |i| i.saturating_sub(1)),
                VK_DOWN => current.map_or(0, |i| (i + 1).min(items.len() - 1)),
                _ => current.unwrap_or(0),
            };
            let Some(button) = self
                .title
                .find_button(|l| l.name == menu.name && l.menu_item == Some(items[next]))
            else {
                return Ok(false);
            };
            if current != Some(next) {
                if let Some(old) = self.hover.take()
                    && self.title.vm.scene().contains(&old.name)
                {
                    self.title.run_hover(&old, false)?;
                }
                self.title.run_hover(&button, true)?;
                self.hover = Some(button.clone());
            }
            if matches!(key, VK_RETURN | VK_SPACE) && !repeat {
                self.hover = None;
                self.activate(&button).map_err(|error| error.to_string())?;
            }
        } else {
            return Ok(false);
        }
        self.title.vm.consume_click(vk);
        self.title
            .vm
            .consume_click(hazama_livemaker::vm::KEY_REPEAT + vk);
        self.title.vm.suppress_key_until_release(vk);
        self.stale = true;
        Ok(true)
    }

    /// Run a component key callback and follow the view it leads to.
    fn key_callback(&mut self, callback: Option<(String, String)>) -> Result<bool, String> {
        let Some((name, handler)) = callback else {
            return Ok(false);
        };
        let delay = self.title.run_handler(&handler, &name)?;
        if self.title.resume_ready() && self.transition.is_none() {
            let _ = self.title.resume()?;
        }
        self.flush_audio();
        self.sync_movie().map_err(|error| error.to_string())?;
        if self.title.reading && self.view != View::Reading {
            self.present_reading(delay)
                .map_err(|error| error.to_string())?;
        } else if !self.title.reading {
            let view = self.menu_view();
            if view != self.view {
                self.present(view).map_err(|error| error.to_string())?;
            } else {
                self.stale = true;
            }
        } else {
            self.stale = true;
        }
        Ok(true)
    }

    fn reading_button(&mut self, button: &Button) -> Result<(), String> {
        let delay = self.title.run_click(button)?;
        self.finish_reading_action(delay)
    }

    fn finish_reading_action(&mut self, delay: Option<(u32, bool)>) -> Result<(), String> {
        if self.title.reading {
            self.delay = delay.map(|(millis, skippable)| {
                (
                    self.last_tick.max(Instant::now()) + Duration::from_millis(millis.into()),
                    skippable,
                )
            });
            self.stale = true;
            Ok(())
        } else {
            let view = self.menu_view();
            self.present(view).map_err(|error| error.to_string())
        }
    }

    fn reading_input(&mut self) -> Result<(), String> {
        if !self.title.reader_ready() {
            return Ok(());
        }
        // The script consumes this gesture to cancel read-skip before another page advances.
        if self.title.vm.read_skip_active() {
            return Ok(());
        }
        if let Some(reveal) = &mut self.reveal
            && reveal.visible_at(self.last_tick.max(Instant::now())) < reveal.end
        {
            reveal.base = reveal.end;
            self.stale = true;
        } else if self.delay.is_none_or(|(_, skippable)| skippable) {
            self.advance_reading(self.last_tick.max(Instant::now()))?;
        }
        Ok(())
    }

    fn game_point(&self, window: HWND, coords: LPARAM) -> Option<(i32, i32)> {
        pointer_position(
            fit(window, &self.image)?,
            self.game,
            coords,
            self.left_pressed.is_some() || self.pan.captured(),
        )
    }

    fn click_at(&mut self, window: HWND, coords: LPARAM) -> Result<Option<Button>, String> {
        let Some((x, y)) = self.game_point(window, coords) else {
            return Ok(None);
        };
        let button = self.title.button_at(x, y);
        if button
            .as_ref()
            .is_some_and(|button| button.click.is_empty())
        {
            self.hover(self.title.hover_button_at(x, y))?;
            Ok(self.title.button_at(x, y))
        } else {
            Ok(button)
        }
    }

    fn hover(&mut self, button: Option<Button>) -> Result<bool, String> {
        if self
            .left_pressed
            .as_ref()
            .is_some_and(|b| self.title.vm.scene().contains(&b.name))
        {
            return Ok(false);
        }
        if self.transition.is_some() {
            return Ok(false);
        }
        if self.hover.as_ref().map(Button::key) == button.as_ref().map(Button::key) {
            return Ok(false);
        }
        let previous = self.hover.take();
        if let Some(previous) = previous
            && self.title.vm.scene().contains(&previous.name)
        {
            self.title.run_hover(&previous, false)?;
        }
        if let Some(button) = &button {
            self.title.run_hover(button, true)?;
        }
        // OnMouseIn can create a shield at this same position with its own
        // OnMouseOut. Remember that control so leaving runs the matching cleanup.
        self.hover = if button.is_some() {
            let (x, y) = self.title.vm.mouse_position();
            self.title.hover_button_at(x, y).or(button)
        } else {
            None
        };
        self.stale = true;
        Ok(true)
    }

    fn activate(&mut self, action: &Button) -> Result<(), Box<dyn Error>> {
        if action.click.is_empty() {
            return Ok(());
        }
        match self.view {
            View::Title if action.name == "タイトル開始" => {
                let was_fullscreen = self.title.vm.fullscreen() || self.windowed.is_some();
                self.persist_status()?;
                let mut next = super::title_scene(
                    super::open(&self.source)?,
                    true,
                    self.save_path.as_deref(),
                )?;
                next.vm.set_save_dir(self.save_dir.clone());
                next.vm.set_fullscreen(was_fullscreen);
                next.vm.take_audio();
                next.activate(action)?;
                next.advance_tutorial()?;
                next.vm.enable_live_text();
                self.audio.stop_loops();
                self.title = next;
                self.present(self.navigator_view())?;
            }
            View::Title | View::Menu => {
                self.title.vm.enable_live_text();
                let delay = self.title.run_click(action)?;
                if self.title.resume_ready() && self.transition.is_none() {
                    let _ = self.title.resume()?;
                }
                self.flush_audio();
                self.sync_movie()?;
                if self.title.reading {
                    self.present_reading(delay)?;
                } else {
                    let view = self.menu_view();
                    if view == self.view {
                        self.stale = true;
                    } else {
                        self.present(view)?;
                    }
                }
            }
            View::Prompt => {
                self.title.confirm_tutorial(action)?;
                self.title.vm.enable_live_text();
                self.present(self.navigator_view())?;
            }
            View::Navigator => {
                let delay = self.title.run_click(action)?;
                if self.title.reading {
                    self.present_reading(delay)?;
                } else {
                    self.stale = true;
                }
            }
            View::Reading if self.title.reading_choices => {
                self.reading_button(action)?;
                if self.title.reading {
                    self.start_reveal(Duration::ZERO);
                }
            }
            View::Reading => {}
        }
        Ok(())
    }

    fn present_reading(&mut self, delay: Option<(u32, bool)>) -> Result<(), Box<dyn Error>> {
        self.audio.stop_loops();
        self.present(View::Reading)?;
        self.delay = delay.map(|(millis, skippable)| {
            (
                self.last_tick + Duration::from_millis(millis.into()),
                skippable,
            )
        });
        Ok(())
    }

    fn sync_movie(&mut self) -> io::Result<bool> {
        let layers = self.title.vm.scene().layers();
        let mut playing = layers.iter().rev().filter(|l| l.movie_playing);
        let next = playing.next().map(|l| (l.source.to_owned(), l.repeating));
        // Keep looping movies running behind transparent foreground clips.
        // Otherwise promoting the overlay loses the first movie completely.
        let mut lower = std::collections::HashSet::new();
        for layer in playing.filter(|l| l.repeating) {
            if next.as_ref().is_some_and(|(path, _)| path == layer.source) {
                continue;
            }
            lower.insert(layer.source.to_owned());
        }
        drop(layers);
        let restored = next.as_ref().and_then(|(path, repeat)| {
            if *repeat {
                self.backgrounds.remove(path)
            } else {
                None
            }
        });
        self.backgrounds.retain(|name, _| lower.contains(name));
        for name in lower {
            if self.backgrounds.contains_key(&name) {
                continue;
            }
            let movie = if self.movie.as_ref().is_some_and(|(s, r)| *r && s == &name)
                && let Some(stream) = self.stream.take()
            {
                BackgroundMovie {
                    stream,
                    frame: self.frame.take(),
                    next_frame: self.next_video_frame.take(),
                }
            } else {
                let bytes = self.title.vm.asset(&name)?;
                let stream = preview::video_loop_from(
                    bytes,
                    preview::hd_movie(&name),
                    self.image.width as u32,
                    self.image.height as u32,
                    true,
                );
                BackgroundMovie {
                    stream,
                    frame: None,
                    next_frame: None,
                }
            };
            self.backgrounds.insert(name, movie);
        }
        if next == self.movie {
            return Ok(false);
        }
        self.audio.stop_track(MOVIE_AUDIO_TRACK);
        if let Some(movie) = restored {
            self.stream = Some(movie.stream);
            self.frame = movie.frame;
            self.next_video_frame = movie.next_frame;
            self.movie = next;
            return Ok(true);
        }
        self.stream = if let Some((source, repeat)) = &next {
            // Decoded straight at the output size (and from an HD replacement when present).
            let (width, height) = (self.image.width as u32, self.image.height as u32);
            let bytes = self.title.vm.asset(source)?;
            if !*repeat {
                self.audio.play_movie_audio(
                    MOVIE_AUDIO_TRACK,
                    bytes.clone(),
                    self.title.movie_volume(),
                );
            }
            Some(preview::video_loop_from(
                bytes,
                preview::hd_movie(source),
                width,
                height,
                *repeat,
            ))
        } else {
            None
        };
        self.frame = None;
        self.next_video_frame = None;
        self.movie = next;
        Ok(true)
    }

    fn present(&mut self, view: View) -> Result<(), Box<dyn Error>> {
        self.sync_movie()?;
        self.last_tick = self.last_tick.max(Instant::now());
        self.hover = None;
        self.cursor = None;
        self.pan = PanInput::default();
        self.view = view;
        if view == View::Reading {
            let delay = if self.is_skipping() {
                Duration::ZERO
            } else {
                Duration::from_millis(160)
            };
            self.start_reveal(delay);
        } else {
            self.reveal = None;
            self.delay = None;
        }
        // The script supplies the chapter's own transitions. An extra fade
        // through black here used to hide the first frames and block input.
        self.transition =
            if view == View::Reading || self.title.vm.scene().transition_state().is_some() {
                None
            } else {
                Some((Instant::now(), self.image.pixels.clone()))
            };
        self.stale = true;
        Ok(())
    }

    fn back(&mut self) -> Result<(), Box<dyn Error>> {
        // Keep the progress of the abandoned screen before the title is rebuilt from the file.
        let was_fullscreen = self.title.vm.fullscreen() || self.windowed.is_some();
        self.persist_status()?;
        self.title = super::title_scene_playback(
            super::open(&self.source)?,
            true,
            self.save_path.as_deref(),
            true,
        )?;
        self.title.vm.set_save_dir(self.save_dir.clone());
        self.title.vm.set_fullscreen(was_fullscreen);
        self.error = None;
        self.last_tick = Instant::now();
        self.audio.clear();
        self.present(View::Title)
    }

    fn report_error(&mut self, window: HWND, error: String) {
        self.error = Some(error);
        self.delay = None;
        self.stream = None;
        self.backgrounds.clear();
        self.audio.clear();
        unsafe {
            SetWindowTextW(window, wide(&self.caption()).as_ptr());
            InvalidateRect(window, std::ptr::null(), 0);
        }
    }
}

fn show(app: &mut App) -> io::Result<()> {
    let name = wide("HazamaLiveMakerPreview");
    let title = wide(&app.caption());
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: name.as_ptr(),
            ..WNDCLASSW::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut window_rect = RECT {
            left: 0,
            top: 0,
            right: app.image.width,
            bottom: app.image.height,
        };
        if AdjustWindowRectEx(&mut window_rect, WS_OVERLAPPEDWINDOW, 0, 0) == 0 {
            return Err(io::Error::last_os_error());
        }
        // The app outlives the window, including messages during creation and destruction.
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            window_rect.right - window_rect.left,
            window_rect.bottom - window_rect.top,
            null_mut(),
            null_mut(),
            instance,
            std::ptr::from_mut(app).cast(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        ShowWindow(window, SW_SHOW);
        // 1 ms system timer resolution so the single 16 ms pacer thread wakes smoothly (~60 Hz).
        windows_sys::Win32::Media::timeBeginPeriod(1);
        PACER_STOP.store(false, std::sync::atomic::Ordering::Release);
        FRAME_QUEUED.store(false, std::sync::atomic::Ordering::Release);
        let target = window as isize;
        std::thread::spawn(move || {
            let mut next = Instant::now();
            while !PACER_STOP.load(std::sync::atomic::Ordering::Acquire) {
                next += Duration::from_millis(16);
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                } else {
                    next = now;
                }
                if PACER_STOP.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                if !FRAME_QUEUED.swap(true, std::sync::atomic::Ordering::AcqRel)
                    && windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                        target as HWND,
                        WM_FRAME,
                        0,
                        0,
                    ) == 0
                {
                    break;
                }
            }
        });
        let mut message = MSG::default();
        loop {
            match GetMessageW(&mut message, null_mut(), 0, 0) {
                0 => return Ok(()),
                -1 => {
                    let error = io::Error::last_os_error();
                    DestroyWindow(window);
                    return Err(error);
                }
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let started = Instant::now();
    let result = unsafe { window_proc_inner(window, message, wparam, lparam) };
    // ReleaseCapture can synchronously re-enter the window procedure. Finish
    // dispatching the drop and release the mutable App borrow first.
    if matches!(message, WM_LBUTTONUP | WM_KILLFOCUS) && unsafe { GetCapture() } == window {
        unsafe {
            ReleaseCapture();
        }
    }
    let elapsed = started.elapsed();
    profile(|p| {
        p.busy += elapsed;
        *p.messages.entry(message).or_default() += 1;
    });
    result
}

unsafe fn window_proc_inner(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_NCCREATE => {
                let creation = &*(lparam as *const CREATESTRUCTW);
                SetWindowLongPtrW(window, GWLP_USERDATA, creation.lpCreateParams as isize);
                DefWindowProcW(window, message, wparam, lparam)
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let started = Instant::now();
                if let Some(app) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App).as_mut()
                    && app.stale
                {
                    let prev_scale = app.scale;
                    app.stale = false;
                    app.render();
                    if app.scale != prev_scale {
                        SetWindowTextW(window, wide(&app.caption()).as_ptr());
                    }
                }
                let dc = BeginPaint(window, &mut paint);
                paint_image(window, dc);
                EndPaint(window, &paint);
                profile(|p| {
                    p.paints += 1;
                    p.paint += started.elapsed();
                });
                0
            }
            WM_ERASEBKGND => 1,
            WM_SIZE => {
                if let Some(app) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App).as_mut() {
                    let (width, height) = (lparam as u16 as i32, (lparam >> 16) as u16 as i32);
                    if width > 0 && height > 0 {
                        app.client = (width, height);
                        if app.output_scale() != app.scale {
                            app.stale = true;
                            InvalidateRect(window, std::ptr::null(), 0);
                        }
                    }
                }
                DefWindowProcW(window, message, wparam, lparam)
            }
            WM_PRINTCLIENT => {
                paint_image(window, wparam as HDC);
                0
            }
            WM_FRAME => {
                FRAME_QUEUED.store(false, std::sync::atomic::Ordering::Release);
                window_proc_inner(window, WM_TIMER, VIDEO_TIMER, 0)
            }
            WM_TIMER if wparam == VIDEO_TIMER => {
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                if let Some(app) = app.as_mut() {
                    let previous_view = app.view;
                    match app.tick() {
                        Ok(redraw) => {
                            if app.title.vm.terminated() {
                                if let Err(error) = app.persist_status() {
                                    app.report_error(window, error.to_string());
                                    return 0;
                                }
                                DestroyWindow(window);
                                return 0;
                            }
                            if let Err(error) = app.sync_fullscreen(window) {
                                app.report_error(window, error.to_string());
                                return 0;
                            }
                            if app.view != previous_view {
                                SetWindowTextW(window, wide(&app.caption()).as_ptr());
                            }
                            if redraw {
                                InvalidateRect(window, std::ptr::null(), 0);
                            }
                        }
                        Err(error) => app.report_error(window, error.to_string()),
                    }
                }
                0
            }
            WM_MOUSEMOVE | WM_MOUSELEAVE => {
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                if let Some(app) = app.as_mut().filter(|app| app.error.is_none()) {
                    let over = if message == WM_MOUSEMOVE {
                        let mut physical = POINT::default();
                        let physical_move = GetCursorPos(&mut physical) != 0
                            && ScreenToClient(window, &mut physical) != 0
                            && physical.x == (lparam as u16 as i16) as i32
                            && physical.y == ((lparam >> 16) as u16 as i16) as i32;
                        // Posted input has its own pointer position. Arming OS leave
                        // tracking for it immediately synthesizes a contradictory leave.
                        if !app.tracking && physical_move {
                            let mut event = TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: window,
                                dwHoverTime: 0,
                            };
                            app.tracking = TrackMouseEvent(&mut event) != 0;
                        }
                        app.cursor = Some(lparam);
                        let point = app.game_point(window, lparam);
                        if let Some((x, y)) = point {
                            app.title.vm.set_mouse(x, y);
                            match app.drag_pan((x, y)) {
                                Ok(true) => {
                                    SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
                                    InvalidateRect(window, std::ptr::null(), 0);
                                    return 0;
                                }
                                Err(e) => {
                                    app.report_error(window, e);
                                    return 0;
                                }
                                Ok(false) => {}
                            }
                        } else {
                            app.title.vm.set_mouse(0, 0);
                        }
                        point.and_then(|(x, y)| app.title.hover_button_at(x, y))
                    } else {
                        app.tracking = false;
                        if app.pan.captured() {
                            return 0;
                        }
                        if app.left_pressed.is_none() {
                            app.cursor = None;
                            app.title.vm.set_mouse(0, 0);
                        }
                        None
                    };
                    let cursor = if over.is_some() { IDC_HAND } else { IDC_ARROW };
                    SetCursor(LoadCursorW(null_mut(), cursor));
                    match app.hover(over) {
                        Ok(true) => {
                            InvalidateRect(window, std::ptr::null(), 0);
                        }
                        Err(error) => app.report_error(window, error),
                        Ok(false) => {}
                    }
                }
                0
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                if let Some(app) = app
                    .as_mut()
                    .filter(|app| app.error.is_none() && app.transition.is_none())
                {
                    let delta = ((wparam >> 16) as u16) as i16;
                    if delta != 0 {
                        // Win32 vertical deltas are positive toward the top,
                        // horizontal deltas positive toward the right.
                        let side = message == WM_MOUSEHWHEEL;
                        let horizontal = side || (wparam & 0x0004) != 0; // MK_SHIFT
                        let distance = if side {
                            i32::from(delta)
                        } else {
                            -i32::from(delta)
                        };
                        // Ctrl keeps the game's original wheel actions (jump
                        // to unread scenarios, rotate a piece, etc.).
                        if side || (wparam & 0x0008) == 0 {
                            match app.wheel_pan(horizontal, distance) {
                                Ok(true) => {
                                    InvalidateRect(window, std::ptr::null(), 0);
                                    return 0;
                                }
                                Err(e) => {
                                    app.report_error(window, e);
                                    return 0;
                                }
                                Ok(false) => {}
                            }
                        }
                        if side {
                            return DefWindowProcW(window, message, wparam, lparam);
                        }
                        use hazama_livemaker::vm::{
                            CLICK_WHEEL_DOWN, CLICK_WHEEL_UP, KEY_WHEEL_DOWN, KEY_WHEEL_UP,
                        };
                        let (click, key) = if delta < 0 {
                            (CLICK_WHEEL_DOWN, KEY_WHEEL_DOWN)
                        } else {
                            (CLICK_WHEEL_UP, KEY_WHEEL_UP)
                        };
                        app.title.vm.click(click);
                        app.title.vm.click(key);
                        let point = app.cursor.and_then(|coords| app.game_point(window, coords));
                        let target = app
                            .title
                            .vm
                            .scene()
                            .wheel_handler_at(point, delta < 0)
                            .or_else(|| app.title.vm.scene().wheel_handler_at(None, delta < 0));
                        if let Some((name, handler)) = target {
                            match app.title.run_handler(&handler, &name) {
                                Ok(delay) => {
                                    if app.title.reading && app.view != View::Reading {
                                        if let Err(error) = app.present_reading(delay) {
                                            app.report_error(window, error.to_string());
                                            return 0;
                                        }
                                    } else if !app.title.reading {
                                        let view = app.menu_view();
                                        if view != app.view {
                                            if let Err(error) = app.present(view) {
                                                app.report_error(window, error.to_string());
                                                return 0;
                                            }
                                        } else {
                                            app.stale = true;
                                        }
                                    } else {
                                        app.stale = true;
                                    }
                                    SetWindowTextW(window, wide(&app.caption()).as_ptr());
                                    InvalidateRect(window, std::ptr::null(), 0);
                                }
                                Err(error) => app.report_error(window, error),
                            }
                        } else if delta < 0 && app.view == View::Reading {
                            if let Err(error) = app.reading_input() {
                                app.report_error(window, error);
                            }
                            InvalidateRect(window, std::ptr::null(), 0);
                        }
                    }
                }
                0
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                if let Some(app) = app.as_mut() {
                    let left = message == WM_LBUTTONDOWN;
                    if left {
                        app.left_pressed = None;
                    } else {
                        app.right_down_handled = false;
                    }
                    app.title.vm.set_mouse_button(left, true);
                    if app.error.is_none()
                        && app.transition.is_none()
                        && let Some((x, y)) = app.game_point(window, lparam)
                    {
                        app.cursor = Some(lparam);
                        app.title.vm.set_mouse(x, y);
                        if left {
                            app.title.vm.focus_at(x, y);
                        }
                        let target = if left {
                            app.title.vm.scene().left_down_handler_at(x, y)
                        } else {
                            app.title.vm.scene().right_click_handler_at(x, y)
                        };
                        if left && target.is_none() && app.begin_pan((x, y)) {
                            SetCapture(window);
                            return 0;
                        }
                        if let Some((name, handler)) = target {
                            if left {
                                app.pan = PanInput::default();
                                app.left_pressed = app.title.button(&name);
                                if app.left_pressed.is_some() {
                                    SetCapture(window);
                                }
                            }
                            if !left {
                                app.right_down_handled = true;
                                if app.hover.as_ref().is_some_and(|b| b.name != name)
                                    && !app.title.vm.scene().layers().iter().any(|l| {
                                        l.name == name
                                            && (!l.mouse_enter.is_empty()
                                                || !l.mouse_leave.is_empty())
                                    })
                                    && let Err(error) = app.hover(None)
                                {
                                    app.report_error(window, error);
                                    return 0;
                                }
                            }
                            match app.title.run_handler(&handler, &name) {
                                Ok(delay) => {
                                    if app.title.reading && app.view != View::Reading {
                                        if let Err(error) = app.present_reading(delay) {
                                            app.report_error(window, error.to_string());
                                            return 0;
                                        }
                                    } else if !app.title.reading {
                                        let view = app.menu_view();
                                        if view != app.view {
                                            if let Err(error) = app.present(view) {
                                                app.report_error(window, error.to_string());
                                                return 0;
                                            }
                                        } else {
                                            app.stale = true;
                                        }
                                    } else {
                                        app.stale = true;
                                    }
                                    SetWindowTextW(window, wide(&app.caption()).as_ptr());
                                    InvalidateRect(window, std::ptr::null(), 0);
                                }
                                Err(error) => app.report_error(window, error),
                            }
                        }
                    }
                }
                0
            }
            WM_RBUTTONUP => {
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                if let Some(app) = app.as_mut() {
                    app.title.vm.set_mouse_button(false, false);
                    // A component already acted on this gesture at button-down.
                    // Its release must not open a second modal over the restored reader.
                    if !std::mem::take(&mut app.right_down_handled) {
                        let target = app
                            .game_point(window, lparam)
                            .and_then(|(x, y)| app.title.vm.scene().right_up_handler_at(x, y));
                        if let Some((name, handler)) = target {
                            if app.hover.as_ref().is_some_and(|b| b.name != name)
                                && !app.title.vm.scene().layers().iter().any(|l| {
                                    l.name == name
                                        && (!l.mouse_enter.is_empty() || !l.mouse_leave.is_empty())
                                })
                                && let Err(error) = app.hover(None)
                            {
                                app.report_error(window, error);
                                return 0;
                            }
                            match app.title.run_handler(&handler, &name) {
                                Ok(delay) => {
                                    let result = if app.title.reading && app.view != View::Reading {
                                        app.present_reading(delay)
                                    } else if !app.title.reading {
                                        let view = app.menu_view();
                                        if view != app.view {
                                            app.present(view)
                                        } else {
                                            app.stale = true;
                                            Ok(())
                                        }
                                    } else {
                                        app.stale = true;
                                        Ok(())
                                    };
                                    if let Err(e) = result {
                                        app.report_error(window, e.to_string());
                                    }
                                    SetWindowTextW(window, wide(&app.caption()).as_ptr());
                                    InvalidateRect(window, std::ptr::null(), 0);
                                }
                                Err(e) => app.report_error(window, e),
                            }
                        } else {
                            app.title.vm.click(hazama_livemaker::vm::CLICK_RIGHT);
                        }
                    }
                }
                0
            }
            WM_SYSKEYDOWN => {
                let vk = wparam as u16;
                let alt = lparam & (1 << 29) != 0;
                let repeat = lparam & (1 << 30) != 0;
                if vk == VK_RETURN && alt {
                    if !repeat
                        && let Some(app) =
                            (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App).as_mut()
                        && let Err(error) = app.toggle_fullscreen(window)
                    {
                        app.report_error(window, error.to_string());
                    }
                    return 0;
                }
                DefWindowProcW(window, message, wparam, lparam)
            }
            WM_KEYDOWN => {
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                if let Some(app) = app.as_mut() {
                    let vk = wparam as u16 as i32;
                    let repeat = lparam & (1 << 30) != 0;
                    if wparam as u16 == VK_F11 {
                        if !repeat && let Err(error) = app.toggle_fullscreen(window) {
                            app.report_error(window, error.to_string());
                        }
                        return 0;
                    }
                    app.title.vm.set_key(vk, true);
                    if app.error.is_none() && app.transition.is_none() {
                        match app.control_key(wparam as u16, repeat) {
                            Ok(true) => {
                                InvalidateRect(window, std::ptr::null(), 0);
                                return 0;
                            }
                            Ok(false) => {}
                            Err(error) => {
                                app.report_error(window, error);
                                return 0;
                            }
                        }
                    }
                    // Auto-repeat (bit 30) does not re-fire OnKeyDown handlers.
                    app.title.vm.click(if repeat {
                        hazama_livemaker::vm::KEY_REPEAT + vk
                    } else {
                        vk
                    });
                    let callback = if repeat {
                        app.title.vm.scene().key_repeat_handler()
                    } else {
                        app.title.vm.scene().key_down_handler()
                    };
                    if let Some(cb) = callback
                        && app.error.is_none()
                        && app.transition.is_none()
                    {
                        if let Err(error) = app.key_callback(Some(cb)) {
                            app.report_error(window, error);
                        } else {
                            InvalidateRect(window, std::ptr::null(), 0);
                        }
                    }
                }
                0
            }
            WM_CAPTURECHANGED => {
                if let Some(app) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App).as_mut()
                    && (app.pan.captured() || app.left_pressed.is_some())
                {
                    app.pan = PanInput::default();
                    app.left_pressed = None;
                    app.title.vm.set_mouse_button(true, false);
                }
                0
            }
            WM_KILLFOCUS => {
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                if let Some(app) = app.as_mut() {
                    app.title.vm.clear_inputs();
                    app.pan = PanInput::default();
                    app.right_down_handled = false;
                    app.left_pressed = None;
                }
                0
            }
            WM_LBUTTONUP | WM_KEYUP => {
                if let Some(app) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App).as_mut() {
                    if message == WM_LBUTTONUP {
                        if app.pan.captured() {
                            let point = app.game_point(window, lparam);
                            let dropped = app.finish_pan(point);
                            app.title.vm.set_mouse_button(true, false);
                            match dropped {
                                Ok(true) => {
                                    InvalidateRect(window, std::ptr::null(), 0);
                                    return 0;
                                }
                                Err(e) => {
                                    app.report_error(window, e);
                                    return 0;
                                }
                                Ok(false) => {}
                            }
                        }
                        if app.left_pressed.is_some()
                            && let Some((x, y)) = app.game_point(window, lparam)
                        {
                            app.title.vm.set_mouse(x, y);
                        }
                        app.title.vm.set_mouse_button(true, false);
                        app.title.vm.click(hazama_livemaker::vm::CLICK_LEFT);
                    } else {
                        let vk = wparam as u16 as i32;
                        if app.title.vm.key_suppressed(vk) {
                            app.title.vm.set_key(vk, false);
                            return 0;
                        }
                        // Esc that closed a modal menu must not also leave the scenario.
                        ESC_CONSUMED.set(
                            vk == i32::from(VK_ESCAPE)
                                && (app.title.vm.key_suppressed(vk)
                                    || app.title.vm.scene().contains("システムメニュー背景")),
                        );
                        app.title.vm.set_key(vk, false);
                        if app.error.is_none() && app.transition.is_none() {
                            match app.key_callback(app.title.vm.scene().key_up_handler()) {
                                Ok(true) => {
                                    SetWindowTextW(window, wide(&app.caption()).as_ptr());
                                    InvalidateRect(window, std::ptr::null(), 0);
                                    return 0;
                                }
                                Ok(false) => {}
                                Err(error) => {
                                    app.report_error(window, error);
                                    return 0;
                                }
                            }
                        }
                    }
                }
                if message == WM_KEYUP && wparam as u16 == 0x76 {
                    // F7: copy shown text to the clipboard (text hookers) on/off.
                    if let Some(app) =
                        (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App).as_mut()
                    {
                        app.clipboard = !app.clipboard;
                        app.last_hook.clear();
                        SetWindowTextW(window, wide(&app.caption()).as_ptr());
                    }
                    return 0;
                }
                if message == WM_KEYUP && wparam as u16 == 0x77 {
                    // F8: HD output on/off (only with an HD pack).
                    if let Some(app) =
                        (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App).as_mut()
                        && hazama_livemaker::hdpak::is_open()
                    {
                        app.hd = !app.hd;
                        app.stale = true;
                        SetWindowTextW(window, wide(&app.caption()).as_ptr());
                        InvalidateRect(window, std::ptr::null(), 0);
                    }
                    return 0;
                }
                if message == WM_KEYUP && wparam as u16 == VK_F9 {
                    let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                    if let Some(app) = app.as_mut() {
                        app.smooth_scale = !app.smooth_scale;
                        SetWindowTextW(window, wide(&app.caption()).as_ptr());
                        InvalidateRect(window, std::ptr::null(), 0);
                    }
                    return 0;
                }
                if message == WM_KEYUP && !matches!(wparam as u16, VK_RETURN | VK_SPACE | VK_ESCAPE)
                {
                    return DefWindowProcW(window, message, wparam, lparam);
                }
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                let result = app.as_mut().and_then(|app| {
                    if app.title.vm.events_blocked() {
                        if message == WM_LBUTTONUP {
                            app.left_pressed = None;
                        }
                        return None;
                    }
                    if message == WM_KEYUP && wparam as u16 == VK_ESCAPE {
                        if app.view == View::Title && app.error.is_none() {
                            return None;
                        }
                        // In the navigator the game's "ESC" idle component fades out and jumps to
                        // the title itself. While reading, that jump would leave the window in the
                        // reading view, so the port rebuilds the title instead.
                        if app.error.is_none()
                            && app.view == View::Navigator
                            && app.title.vm.scene().idle_handler("ESC").is_some()
                        {
                            return None;
                        }
                        if app.title.vm.text_interrupted() || ESC_CONSUMED.get() {
                            return None;
                        }
                        return Some(app.back().map_err(|error| error.to_string()));
                    }
                    if app.error.is_some() || app.transition.is_some() {
                        app.left_pressed = None;
                        return None;
                    }
                    if message == WM_LBUTTONUP
                        && let Some(button) = app.left_pressed.take()
                        && app.title.vm.scene().contains(&button.name)
                    {
                        return Some(if app.view == View::Reading {
                            app.reading_button(&button)
                        } else {
                            app.activate(&button).map_err(|error| error.to_string())
                        });
                    }
                    if message == WM_LBUTTONUP
                        && let Some((x, y)) = app.game_point(window, lparam)
                    {
                        match app.title.vm.slider_input_at(x, y) {
                            Ok(Some(dispatched)) => {
                                if dispatched && let Err(error) = app.title.run_dispatched() {
                                    return Some(Err(error));
                                }
                                app.stale = true;
                                return Some(Ok(()));
                            }
                            Err(error) => return Some(Err(error)),
                            Ok(None) => {}
                        }
                    }
                    if app.view == View::Reading && !app.title.reading_choices {
                        if message == WM_KEYUP && wparam as u16 == VK_SPACE {
                            return None;
                        }
                        if message == WM_LBUTTONUP {
                            match app.click_at(window, lparam) {
                                Ok(Some(button)) if !button.click.is_empty() => {
                                    return Some(app.reading_button(&button));
                                }
                                Err(error) => return Some(Err(error)),
                                _ => {}
                            }
                        }
                        return Some(app.reading_input());
                    }
                    let button = if message == WM_KEYUP {
                        match app.view {
                            View::Title => app.title.button("タイトル開始"),
                            View::Prompt => app.title.button("ロードシールド"),
                            View::Navigator | View::Menu | View::Reading => {
                                match app.cursor.map(|coords| app.click_at(window, coords)) {
                                    Some(Ok(button)) => button,
                                    Some(Err(error)) => return Some(Err(error)),
                                    None => None,
                                }
                            }
                        }
                    } else {
                        match app.click_at(window, lparam) {
                            Ok(button) => button,
                            Err(error) => return Some(Err(error)),
                        }
                    };
                    button.map(|button| app.activate(&button).map_err(|error| error.to_string()))
                });
                match result {
                    Some(Err(error)) => {
                        if let Some(app) = app.as_mut() {
                            app.report_error(window, error);
                        }
                    }
                    Some(Ok(())) => {
                        if let Some(app) = app.as_mut() {
                            if app.title.vm.terminated() {
                                if let Err(error) = app.persist_status() {
                                    app.report_error(window, error.to_string());
                                    return 0;
                                }
                                DestroyWindow(window);
                                return 0;
                            }
                            if let Err(error) = app.sync_fullscreen(window) {
                                app.report_error(window, error.to_string());
                                return 0;
                            }
                            SetWindowTextW(window, wide(&app.caption()).as_ptr());
                            InvalidateRect(window, std::ptr::null(), 0);
                        }
                    }
                    None => {}
                }
                0
            }
            WM_CHAR => {
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                if let Some(app) = app.as_mut().filter(|app| app.error.is_none()) {
                    match app.type_char(wparam as u32) {
                        Ok(true) => {
                            InvalidateRect(window, std::ptr::null(), 0);
                        }
                        Ok(false) => {}
                        Err(error) => app.report_error(window, error),
                    }
                }
                0
            }
            WM_CLOSE => {
                if let Some(app) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App).as_mut() {
                    if let Err(error) = app
                        .title
                        .vm
                        .request_termination()
                        .and_then(|()| app.title.run_dispatched().map(|_| ()))
                    {
                        app.report_error(window, error);
                        return 0;
                    }
                    if app.title.vm.terminated() {
                        if let Err(error) = app.persist_status() {
                            app.report_error(window, error.to_string());
                            return 0;
                        }
                        DestroyWindow(window);
                    }
                }
                0
            }
            WM_DESTROY => {
                PACER_STOP.store(true, std::sync::atomic::Ordering::Release);
                KillTimer(window, VIDEO_TIMER);
                let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
                if let Some(app) = app.as_mut().filter(|app| app.error.is_none()) {
                    let _ = app.persist_status();
                }
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

fn paint_image(window: HWND, dc: HDC) {
    unsafe {
        let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *const App;
        if let Some(app) = app.as_ref() {
            let image = &app.image;
            let mut area = RECT::default();
            if GetClientRect(window, &mut area) != 0 {
                let (left, top, width, height) = fit_rect(area, image);
                for band in [
                    RECT {
                        bottom: top,
                        ..area
                    },
                    RECT {
                        top: top + height,
                        ..area
                    },
                    RECT {
                        top,
                        bottom: top + height,
                        right: left,
                        ..area
                    },
                    RECT {
                        left: left + width,
                        top,
                        bottom: top + height,
                        ..area
                    },
                ] {
                    if band.left < band.right && band.top < band.bottom {
                        FillRect(dc, &band, GetStockObject(BLACK_BRUSH).cast());
                    }
                }
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: image.width,
                        biHeight: -image.height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        ..BITMAPINFOHEADER::default()
                    },
                    ..BITMAPINFO::default()
                };
                if app.smooth_scale && (width != image.width || height != image.height) {
                    SetStretchBltMode(dc, HALFTONE);
                    SetBrushOrgEx(dc, 0, 0, null_mut());
                }
                StretchDIBits(
                    dc,
                    left,
                    top,
                    width,
                    height,
                    0,
                    0,
                    image.width,
                    image.height,
                    image.pixels.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                if let Some(error) = &app.error {
                    paint_error(dc, area, error);
                }
            }
        }
    }
}

/// Put UTF-16 text on the Windows clipboard (CF_UNICODETEXT).
fn set_clipboard(text: &str) -> bool {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .collect();
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        if memory.is_null() {
            return false;
        }
        let target = GlobalLock(memory).cast::<u16>();
        if target.is_null() {
            GlobalFree(memory);
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
        GlobalUnlock(memory);
        if OpenClipboard(null_mut()) == 0 {
            GlobalFree(memory);
            return false;
        }
        let copied = EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT, memory).is_null();
        if !copied {
            GlobalFree(memory);
        }
        CloseClipboard();
        copied
    }
}

fn pointer_position(
    (left, top, width, height): (i32, i32, i32, i32),
    (game_w, game_h): (i32, i32),
    coords: LPARAM,
    dragging: bool,
) -> Option<(i32, i32)> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let x = (coords as u16 as i16) as i32 - left;
    let y = ((coords >> 16) as u16 as i16) as i32 - top;
    if !dragging && (!(0..width).contains(&x) || !(0..height).contains(&y)) {
        return None;
    }
    Some((
        x.clamp(0, width - 1) * game_w / width,
        y.clamp(0, height - 1) * game_h / height,
    ))
}

fn fit(window: HWND, image: &Image) -> Option<(i32, i32, i32, i32)> {
    let mut area = RECT::default();
    (unsafe { GetClientRect(window, &mut area) } != 0).then(|| fit_rect(area, image))
}

fn fit_rect(area: RECT, image: &Image) -> (i32, i32, i32, i32) {
    let scale = (f64::from(area.right) / f64::from(image.width))
        .min(f64::from(area.bottom) / f64::from(image.height));
    let width = (f64::from(image.width) * scale).round() as i32;
    let height = (f64::from(image.height) * scale).round() as i32;
    (
        (area.right - width) / 2,
        (area.bottom - height) / 2,
        width,
        height,
    )
}

fn paint_error(dc: HDC, area: RECT, error: &str) {
    const MARGIN: i32 = 12;
    let text = wide(&format!("Сценарий остановился. Esc — к титулу.\r\n{error}"));
    let mut layout = RECT {
        left: MARGIN,
        top: 0,
        right: (area.right - MARGIN).max(MARGIN + 1),
        bottom: area.bottom,
    };
    unsafe {
        let flags = DT_WORDBREAK | DT_NOPREFIX;
        let height = DrawTextW(dc, text.as_ptr(), -1, &mut layout, flags | DT_CALCRECT);
        layout.right = (area.right - MARGIN).max(MARGIN + 1);
        layout.bottom = area.bottom - MARGIN;
        layout.top = (layout.bottom - height).max(MARGIN);
        let band = RECT {
            top: layout.top - MARGIN,
            ..area
        };
        FillRect(dc, &band, GetStockObject(BLACK_BRUSH).cast());
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0x00_96_bd_ff);
        DrawTextW(dc, text.as_ptr(), -1, &mut layout, flags);
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
use crate::{Button, Title, preview};
use hazama_livemaker::gal::Bitmap;

#[cfg(test)]
#[path = "windows_playback_test.rs"]
mod playback_test;
