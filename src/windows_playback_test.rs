//! Headless playback against the installed game. The input snapshot is read only.
use super::*;
use hazama_livemaker::vm::{AudioEvent, CLICK_LEFT};

#[path = "windows_choice_test.rs"]
mod choices;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Input {
    Ctrl,
    ReadOnly,
    Manual,
    History,
}

// A later save may open with the first nodes scrolled out of the viewport.
// Find them through the same bounded pan as the mouse, without editing status.
fn show_chapter(t: &mut Title) -> Result<(), String> {
    use hazama_livemaker::vm::PanSurface::Navigator;
    if t.button("感染").is_some() || !t.vm.scene().contains("感染") {
        return Ok(());
    }
    t.vm.pan_by(Navigator, i32::MIN, i32::MIN)?;
    let panel =
        t.vm.scene()
            .layers()
            .into_iter()
            .find(|l| l.name == "矩形")
            .ok_or("navigator missing")?
            .bounds;
    for _ in 0..=panel.height / 360 {
        for _ in 0..=panel.width / 480 {
            if t.button("感染").is_some() {
                return Ok(());
            }
            t.vm.pan_by(Navigator, 480, 0)?;
        }
        t.vm.pan_by(Navigator, i32::MIN, 360)?;
    }
    Err("chapter outside navigator".into())
}

fn chapter(mode: Input) -> Result<App, Box<dyn Error>> {
    let source = PathBuf::from(std::env::var_os("HAZAMA_GAME").ok_or("HAZAMA_GAME")?);
    let save_path = PathBuf::from(std::env::var_os("HAZAMA_SNAPSHOT").ok_or("HAZAMA_SNAPSHOT")?);
    let save_dir =
        std::env::temp_dir().join(format!("hazama-playback-{}-{mode:?}", std::process::id()));
    let mut t = crate::title_scene(crate::open(&source)?, true, Some(&save_path))?;
    t.vm.set_save_dir(save_dir.clone());
    t.vm.enable_live_text();
    for name in [
        "タイトル開始",
        "ロードシールド",
        "明徴編背景",
        "感染",
        "開始",
    ] {
        if name == "感染" {
            show_chapter(&mut t)?;
        }
        let Some(mut action) = t.button(name) else {
            if matches!(name, "ロードシールド" | "明徴編背景") {
                continue;
            }
            return Err("Snapshot does not have the requested chapter".into());
        };
        if matches!(name, "感染" | "開始") {
            t.run_hover(&action, true)?;
            action = t
                .button(if name == "感染" { "s" } else { "開始s" })
                .ok_or("no hover target")?;
        }
        let mut delay = t.run_click(&action)?;
        if name == "開始" {
            break;
        }
        for _ in 0..200 {
            let Some((ms, _)) = delay else { break };
            t.vm.tick(ms.max(16));
            delay = t.run_dispatched()?;
        }
        for _ in 0..30 {
            t.vm.tick(50);
            if t.resume_ready() {
                t.resume()?;
            }
            t.run_idle()?;
            t.vm.end_input_frame();
        }
    }
    Ok(headless(t, source, save_path, save_dir))
}

fn headless(t: Title, source: PathBuf, save_path: PathBuf, save_dir: PathBuf) -> App {
    let now = Instant::now();
    App {
        title: t,
        source,
        save_path: Some(save_path),
        save_dir,
        image: Image {
            width: 960,
            height: 540,
            pixels: vec![0; 960 * 540],
        },
        rgb: vec![0; 960 * 540 * 3],
        last_scene_rev: 0,
        stale: false,
        frame: None,
        movie: None,
        stream: None,
        backgrounds: Default::default(),
        next_video_frame: None,
        hover: None,
        cursor: None,
        smooth_scale: false,
        clipboard: false,
        doc_text: None,
        last_hook: String::new(),
        hd: false,
        scale: 1.0,
        client: (960, 540),
        game: (960, 540),
        tracking: false,
        right_down_handled: false,
        left_pressed: None,
        pan: PanInput::default(),
        transition: None,
        view: View::Navigator,
        audio: crate::audio::Audio::default(),
        last_tick: now,
        next_nav_idle: now,
        next_skip: now,
        last_status: Vec::new(),
        next_status_check: now,
        reveal: None,
        delay: None,
        error: None,
        windowed: None,
    }
}

fn fixture(mode: &str) -> Result<App, Box<dyn Error>> {
    use std::fs;
    let source = PathBuf::from(std::env::var_os("HAZAMA_GAME").ok_or("HAZAMA_GAME")?);
    let save_path = PathBuf::from(std::env::var_os("HAZAMA_SNAPSHOT").ok_or("HAZAMA_SNAPSHOT")?);
    let dir = std::env::temp_dir().join(format!(
        "hazama-{mode}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&dir)?;
    let seed = dir.join("fixture.json");
    let save = match mode {
        "reference-list" => {
            // A real early save only has one page. Provide a separate
            // Status103 fixture and let the script build its own controls.
            let mut status = b"Status103".to_vec();
            status.extend(180u32.to_le_bytes());
            for id in 1..=180 {
                let key = format!("rk{id}");
                status.push(1);
                status.extend((key.len() as u32).to_le_bytes());
                status.extend(key.as_bytes());
                status.extend(0u32.to_le_bytes());
                status.extend(1u32.to_le_bytes());
                status.extend(5i32.to_le_bytes());
                status.extend([1, 0, 255, 255, 255, 255, 0]);
            }
            let path = dir.join("pages.dat");
            let mut title = crate::title_scene(crate::open(&source)?, true, Some(&save_path))?;
            title.vm.load_status_bytes(&status)?;
            fs::write(&path, title.vm.status_bytes())?;
            Some(path)
        }
        _ => Some(save_path.clone()),
    };
    let (mode, entry) = if mode == "dictionary-short" {
        ("dictionary", 6)
    } else {
        (mode, 46)
    };
    fs::write(
        &seed,
        serde_json::to_vec(&serde_json::json!({"mode":mode, "entry":entry}))?,
    )?;
    let mut t = crate::coverage_seed(crate::open(&source)?, save.as_deref(), &seed)?;
    t.vm.set_save_dir(dir.clone());
    let mut app = headless(t, source, save_path, dir.clone());
    app.view = app.menu_view();
    Ok(app)
}

fn bounds(app: &App, name: &str) -> hazama_livemaker::scene::Rect {
    app.title
        .vm
        .scene()
        .layers()
        .iter()
        .find(|l| l.name == name)
        .expect("missing scroll surface")
        .bounds
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT"]
fn live_pan_navigator() -> Result<(), Box<dyn Error>> {
    let mut app = fixture("navigator")?;
    assert!(app.view == View::Navigator);
    let start = bounds(&app, "矩形");
    let p = (700, 240);
    assert!(app.begin_pan(p));
    assert!(!app.finish_pan(Some((702, 241)))?);
    assert_eq!(bounds(&app, "矩形"), start);
    assert!(app.begin_pan(p));
    assert!(app.drag_pan((655, 182))?);
    assert!(app.finish_pan(Some((650, 180)))?);
    let moved = bounds(&app, "矩形");
    assert_eq!((moved.x, moved.y), (start.x - 50, start.y - 60));
    assert_eq!(bounds(&app, "タイム基準位置").y, moved.y);
    assert!(app.wheel_pan(true, -120)?);
    assert!(app.wheel_pan(false, -120)?);
    assert!(app.wheel_pan(false, 60)?);
    app.title.vm.set_mouse(1, 1);
    app.run_idle_steps(8)?;
    let scrolled = bounds(&app, "矩形");
    assert_eq!((scrolled.x, scrolled.y), (moved.x + 90, moved.y + 36));
    assert_eq!(bounds(&app, "タイム基準位置").y, scrolled.y);
    assert!(!app.title.reading && app.title.button("開始").is_none());
    app.wheel_pan(true, 12000)?;
    app.wheel_pan(false, 12000)?;
    let end = bounds(&app, "矩形");
    assert_eq!((end.x + end.width, end.y + end.height), (960, 540));
    std::fs::remove_dir_all(&app.save_dir)?;
    Ok(())
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT"]
fn live_pan_windows_messages() -> Result<(), Box<dyn Error>> {
    use windows_sys::Win32::UI::WindowsAndMessaging::WS_POPUP;
    let mut app = fixture("navigator")?;
    let old = bounds(&app, "矩形");
    // Hidden test viewport. Exercise the same signed Win32 messages as the
    // real window, without sending system-wide input or displaying the game.
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            0,
            0,
            1920,
            1080,
            null_mut(),
            null_mut(),
            GetModuleHandleW(std::ptr::null()),
            null_mut(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, std::ptr::from_mut(&mut app) as isize);
        let pos = |x: LPARAM, y: LPARAM| (x * 2) | ((y * 2) << 16);
        let delta = |d: i16| (d as u16 as WPARAM) << 16;
        window_proc(hwnd, WM_LBUTTONDOWN, 1, pos(700, 300));
        window_proc(hwnd, WM_MOUSEMOVE, 1, pos(680, 280));
        window_proc(hwnd, WM_LBUTTONUP, 0, pos(670, 270));
        window_proc(hwnd, WM_MOUSEWHEEL, delta(-120), 0);
        window_proc(hwnd, WM_MOUSEHWHEEL, delta(120), 0);
        window_proc(hwnd, WM_MOUSEWHEEL, delta(60) | 4, 0);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
    }
    let moved = bounds(&app, "矩形");
    assert_eq!((moved.x, moved.y), (old.x - 75, old.y - 102));
    assert_eq!(bounds(&app, "タイム基準位置").y, moved.y);
    assert!(!app.pan.captured() && !app.title.vm.clicked(CLICK_LEFT));
    assert!(!app.title.reading && app.error.is_none());
    std::fs::remove_dir_all(&app.save_dir)?;
    Ok(())
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT"]
fn live_pan_paper_and_dictionary() -> Result<(), Box<dyn Error>> {
    for (mode, layer) in [
        ("report", "リファレンス詳細"),
        ("document", "リファレンス詳細"),
        ("dictionary", "出来事テキスト"),
        ("dictionary-short", "出来事テキスト"),
    ] {
        let mut app = fixture(mode)?;
        if mode.starts_with("dictionary") {
            for _ in 0..50 {
                app.tick_script(app.last_tick + IDLE_PERIOD)?;
                app.title.vm.take_audio();
            }
            assert_eq!(
                bounds(&app, layer).height > bounds(&app, "テキストサブ矩形").height,
                mode == "dictionary"
            );
        }
        let old = bounds(&app, layer);
        assert!(
            app.begin_pan((143, 326)),
            "no pan for {mode}, {:?}",
            app.title.vm.pan_surface()
        );
        assert!(app.drag_pan((143, 305))?);
        assert!(app.finish_pan(Some((143, 305)))?);
        if mode == "dictionary-short" {
            assert!(app.wheel_pan(false, 120)?);
            assert_eq!(bounds(&app, layer), old);
            std::fs::remove_dir_all(&app.save_dir)?;
            continue;
        }
        assert_eq!(bounds(&app, layer).y, old.y - 21, "{mode}");
        assert!(app.wheel_pan(false, 120)?);
        assert!(bounds(&app, layer).y < old.y - 21, "{mode}");
        app.wheel_pan(false, -480)?;
        assert_eq!(bounds(&app, layer).y, old.y, "{mode}");
        std::fs::remove_dir_all(&app.save_dir)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT"]
fn live_pan_history() -> Result<(), Box<dyn Error>> {
    play(Input::History)
}

fn check_history(mut app: App) -> Result<(), Box<dyn Error>> {
    let cursor = app.title.vm.text_cursor();
    let button = app.title.button("ログボタン").ok_or("log button")?;
    app.reading_button(&button)?;
    for _ in 0..100 {
        app.tick_script(app.last_tick + IDLE_PERIOD)?;
        app.title.vm.take_audio();
    }
    let shown = |app: &App| {
        app.title
            .vm
            .scene()
            .layers()
            .into_iter()
            .find(|l| l.name == "履歴用メッセージボックス")
            .map(|l| l.text.to_string())
            .unwrap_or_default()
    };
    let original = shown(&app);
    assert!(!original.is_empty());
    assert!(app.wheel_pan(false, -240)?);
    let prev = shown(&app);
    assert!(!prev.is_empty() && prev != original);
    assert!(app.begin_pan((410, 300)));
    assert!(app.finish_pan(Some((410, 156)))?);
    assert!(shown(&app) == original);
    let (name, handler) = app
        .title
        .vm
        .scene()
        .right_click_handler_at(500, 300)
        .ok_or("history close")?;
    app.title.run_handler(&handler, &name)?;
    for _ in 0..100 {
        app.tick_script(app.last_tick + IDLE_PERIOD)?;
        app.title.vm.take_audio();
    }
    assert!(!app.title.vm.scene().contains("履歴用メッセージボックス"));
    assert!(app.title.reader_ready());
    assert_eq!(cursor, app.title.vm.text_cursor());
    std::fs::remove_dir_all(&app.save_dir)?;
    Ok(())
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT"]
fn live_pan_reference_pages() -> Result<(), Box<dyn Error>> {
    let mut app = fixture("reference-list")?;
    let page = |a: &App| a.title.vm.variable_debug("現在のサムネイルページ");
    let settle = |app: &mut App| -> io::Result<()> {
        for _ in 0..100 {
            app.tick_script(app.last_tick + IDLE_PERIOD)?;
            app.title.vm.take_audio();
        }
        Ok(())
    };
    assert_eq!(page(&app).as_deref(), Some("Integer(0)"));
    assert!(app.title.button("サムネイル矢印右").is_some());
    assert!(app.wheel_pan(false, 60)?);
    settle(&mut app)?;
    assert_eq!(page(&app).as_deref(), Some("Integer(0)"));
    assert!(app.wheel_pan(false, 60)?);
    settle(&mut app)?;
    assert_eq!(page(&app).as_deref(), Some("Integer(1)"));
    assert!(app.wheel_pan(true, 120)?);
    settle(&mut app)?;
    assert_eq!(page(&app).as_deref(), Some("Integer(2)"));
    // One drag, including a large release movement, must turn only one page.
    assert!(app.begin_pan((370, 230)));
    assert!(app.drag_pan((390, 230))?);
    assert!(app.drag_pan((430, 230))?);
    assert!(app.finish_pan(Some((540, 230)))?);
    settle(&mut app)?;
    assert_eq!(page(&app).as_deref(), Some("Integer(1)"));
    assert!(app.wheel_pan(false, -120)?);
    settle(&mut app)?;
    assert_eq!(page(&app).as_deref(), Some("Integer(0)"));
    std::fs::remove_dir_all(&app.save_dir)?;
    Ok(())
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT"]
fn live_document_drag_in_viewport() -> Result<(), Box<dyn Error>> {
    let mut app = fixture("report")?;
    assert!(app.view == View::Menu);
    let mut now = app.last_tick;
    let mut frames = |app: &mut App, x: i32, y: i32, count: usize| -> io::Result<()> {
        assert!((0..960).contains(&x) && (0..540).contains(&y));
        app.title.vm.set_mouse(x, y);
        for _ in 0..count {
            now += IDLE_PERIOD;
            app.tick_script(now)?;
            app.title.vm.take_audio();
        }
        Ok(())
    };
    let scroll = |app: &App| {
        -app.title
            .vm
            .scene()
            .layers()
            .iter()
            .find(|l| l.name == "リファレンス詳細")
            .unwrap()
            .bounds
            .y
    };
    // The paper is taller than the viewport. Only mouse movements are
    // allowed to pan it. Always pick the top piece through the hit test.
    for (i, sy, x, paper_y) in [(2, 300, 515, 1211), (1, 300, 319, 1056), (0, 270, 457, 643)] {
        for _ in 0..250 {
            if scroll(&app) == 0 {
                break;
            }
            frames(&mut app, 480, 4, 1)?;
        }
        assert_eq!(scroll(&app), 0);
        frames(&mut app, 480, sy, 3)?;
        let (name, handler) = app
            .title
            .vm
            .scene()
            .left_down_handler_at(480, sy)
            .ok_or("no down handler")?;
        assert_eq!(name, format!("レポート{i}"));
        app.left_pressed = app.title.button(&name);
        app.title.vm.set_mouse_button(true, true);
        app.title.run_handler(&handler, &name)?;
        frames(&mut app, 480, sy, 3)?;
        for _ in 0..250 {
            if scroll(&app) >= paper_y - 320 {
                break;
            }
            frames(&mut app, x, 530, 1)?;
        }
        let drop_y = paper_y - scroll(&app);
        frames(&mut app, x, drop_y, 2)?;
        app.title.vm.set_mouse_button(true, false);
        app.title.vm.click(CLICK_LEFT);
        let action = app.left_pressed.take().ok_or("no release handler")?;
        app.title.run_click(&action)?;
        frames(&mut app, x, drop_y, 200)?;
    }
    assert_eq!(
        app.title.vm.variable_debug("rk190").as_deref(),
        Some("Integer(5)")
    );
    assert_eq!(
        app.title.vm.variable_debug("rk193").as_deref(),
        Some("Integer(1)")
    );
    std::fs::remove_dir_all(&app.save_dir)?;
    Ok(())
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT with the start of 明徴編 unlocked"]
fn live_chapter_skip() -> Result<(), Box<dyn Error>> {
    play(Input::Ctrl)
}

#[test]
#[ignore = "requires HAZAMA_GAME and a partially read HAZAMA_SNAPSHOT"]
fn live_chapter_read_only() -> Result<(), Box<dyn Error>> {
    play(Input::ReadOnly)
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT with the start of 明徴編 unlocked"]
fn live_chapter_manual() -> Result<(), Box<dyn Error>> {
    play(Input::Manual)
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT"]
fn live_title_hover_geometry() -> Result<(), Box<dyn Error>> {
    let source = PathBuf::from(std::env::var_os("HAZAMA_GAME").ok_or("HAZAMA_GAME")?);
    let save = PathBuf::from(std::env::var_os("HAZAMA_SNAPSHOT").ok_or("HAZAMA_SNAPSHOT")?);
    let mut t = crate::title_scene(crate::open(&source)?, true, Some(&save))?;
    let button = t.button("タイトル開始").ok_or("no title button")?;
    t.vm.set_mouse(100, 280);
    t.run_hover(&button, true)?;
    for _ in 0..30 {
        t.vm.tick(16);
        t.run_idle()?;
        t.vm.end_input_frame();
        let layers = t.vm.scene().layers();
        let start = layers.iter().find(|l| l.name == "タイトル開始").unwrap();
        let highlight = layers.iter().find(|l| l.name == "タイトルボタンs").unwrap();
        assert_eq!((start.bounds.width, start.bounds.height), (265, 39));
        assert_eq!(highlight.bounds, start.bounds);
        assert_eq!(highlight.clip, start.clip);
    }
    Ok(())
}

fn check_video_pair(app: &mut App) -> Result<(), Box<dyn Error>> {
    fn decode(
        stream: &preview::VideoLoop,
    ) -> Result<std::sync::Arc<hazama_livemaker::gal::Bitmap>, Box<dyn Error>> {
        let frames = stream.frames.as_ref().ok_or("missing decoder")?;
        let mut frame = frames.recv_timeout(Duration::from_secs(10))??;
        // The background clip begins with two seconds of identical frames.
        for _ in 0..90 {
            let next = frames.recv_timeout(Duration::from_secs(10))??;
            if next.rgba != frame.rgba
                && next
                    .rgba
                    .chunks_exact(4)
                    .step_by(32)
                    .filter(|px| px[0] > 45 || px[1] > 45 || px[2] > 45)
                    .take(20)
                    .count()
                    == 20
            {
                return Ok(std::sync::Arc::new(next));
            }
            frame = next;
        }
        Err("movie did not advance".into())
    }
    assert!(
        app.title
            .vm
            .scene()
            .layers()
            .iter()
            .filter(|l| l.movie_playing)
            .all(|l| l.repeating)
    );
    app.render();
    app.sync_movie()?;
    assert_eq!(app.backgrounds.len(), 1);
    let front = decode(app.stream.as_ref().unwrap())?;
    let (path, bg) = app.backgrounds.iter_mut().next().unwrap();
    let back = decode(&bg.stream)?;
    for frame in [&front, &back] {
        assert_eq!((frame.width, frame.height), (2560, 1440));
    }
    app.title.vm.set_movie_frame(path, &back);
    app.title
        .vm
        .set_movie_frame(&app.movie.as_ref().unwrap().0, &front);
    bg.frame = Some(back);
    app.frame = Some(front);
    assert!(!app.sync_movie()?);
    // Keep the text and caret identical between samples, irrespective of
    // decoder latency or the machine's wall clock.
    let reveal = app.reveal.take();
    app.render();
    let with_background = app.image.pixels.clone();
    app.backgrounds.clear();
    app.render();
    app.reveal = reveal;
    assert!(
        with_background != app.image.pixels,
        "lower movie was omitted"
    );
    app.stream = None;
    app.movie = None;
    app.frame = None;
    Ok(())
}

fn check_timed_glyphs(app: &App) {
    let scene = app.title.vm.scene();
    assert!(
        scene
            .layers()
            .iter()
            .all(|l| !l.movie_playing && !matches!(l.name, "人物1" | "人物2" | "000" | "111"))
    );
    let reveal = app.reveal.as_ref().expect("no timed reveal");
    let offset = reveal.text.find("直感").expect("wrong message in reveal");
    let at = reveal.text[..offset].chars().count();
    assert!(reveal.base <= at && reveal.end >= at + 2);
    assert!(reveal.delays[at] > 0);
    // Sample exactly the two glyphs in the real compositor. The VM text can
    // exist while a hidden window or an opaque overlay prevents display.
    let mut native_bounds = None;
    for scale in [1.0, 8.0 / 3.0] {
        let (w, h) = preview::scaled_size(scene, scale);
        let render = |count, opacity| {
            let mut rgb = vec![0; (w * h * 3) as usize];
            preview::render_scaled(
                scene,
                None,
                scene.caption_font(),
                false,
                Some((&reveal.layer, &reveal.text, count, opacity)),
                scale,
                &mut rgb,
            );
            rgb
        };
        let before = render(at, 0.0);
        let partial = render(at + 1, 0.0);
        let full = render(at + 2, 0.0);
        let difference = |pixels: &[u8]| {
            before
                .iter()
                .zip(pixels)
                .map(|(x, y)| u64::from(x.abs_diff(*y)))
                .sum::<u64>()
        };
        let half = difference(&partial);
        assert!(
            half > 1000 && difference(&full) > half,
            "glyphs hidden or static at {w}x{h}"
        );
        // A second paint at the same clock must not retain old pixels or
        // accumulate the outline. Check both glyphs in logical coordinates.
        assert!(partial == render(at + 1, 0.0));
        let mut boxes = Vec::new();
        for (old, new) in [(&before, &partial), (&partial, &full)] {
            let mut bounds = [w, h, 0, 0];
            for (i, (a, b)) in old.chunks_exact(3).zip(new.chunks_exact(3)).enumerate() {
                if a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 32) {
                    let (x, y) = (i as u32 % w, i as u32 / w);
                    bounds = [
                        bounds[0].min(x),
                        bounds[1].min(y),
                        bounds[2].max(x),
                        bounds[3].max(y),
                    ];
                }
            }
            assert!(bounds[2] > bounds[0] && bounds[3] > bounds[1]);
            boxes.extend(bounds.map(|x| x as f32 / scale));
        }
        if let Some(ref expected) = native_bounds {
            assert!(
                boxes
                    .iter()
                    .zip(expected)
                    .all(|(a, b): (&f32, &f32)| (a - b).abs() <= 2.0),
                "glyphs shifted at {w}x{h}: {expected:?} vs {boxes:?}"
            );
        } else {
            native_bounds = Some(boxes);
        }
    }
}

fn check_fade(app: &App) {
    let scene = app.title.vm.scene();
    let layers = scene.layers();
    let fade = layers.last().unwrap();
    let (before, _, _, _) = fade.outgoing.unwrap();
    let after = fade.bitmap.unwrap();
    for frame in [before, after] {
        assert_eq!((frame.width, frame.height), (2560, 1440));
    }
    let rendered = preview::fade_frame(scene, app.output_scale()).unwrap();
    let a = u32::from(fade.alpha);
    let mut edges = 0;
    for p in (0..rendered.rgba.len()).step_by(4 * 17) {
        let (b, c) = (u32::from(before.rgba[p]), u32::from(after.rgba[p]));
        if b.abs_diff(c) > 120 {
            edges += 1;
        }
        let expected = ((255 - a) * b + a * c + 127) / 255;
        assert!(expected.abs_diff(rendered.rgba[p].into()) <= 1);
    }
    assert!(edges > 20, "expected a transition containing text");
}

// Hold the fade clock still. Only changing the source video should move pixels.
fn check_movie_fade(app: &mut App) -> Result<(), Box<dyn Error>> {
    let scene = app.title.vm.scene();
    let layers = scene.layers();
    let source = layers
        .iter()
        .rfind(|l| l.movie_playing)
        .unwrap()
        .source
        .to_owned();
    let stream = preview::video_loop_from(
        app.title.vm.asset(&source)?,
        preview::hd_movie(&source),
        2560,
        1440,
        true,
    );
    let frames = stream.frames.as_ref().ok_or("missing decoder")?;
    let scene = app.title.vm.scene();
    let read = || frames.recv_timeout(Duration::from_secs(10));
    let first = read()??;
    for _ in 0..100 {
        let next = read()??;
        if first.rgba == next.rgba {
            continue;
        }
        for scale in [1.0, 8.0 / 3.0] {
            let (w, h) = preview::scaled_size(scene, scale);
            let draw = |video| {
                let mut rgb = vec![0; (w * h * 3) as usize];
                preview::render_scaled(
                    scene,
                    Some(video),
                    scene.caption_font(),
                    false,
                    None,
                    scale,
                    &mut rgb,
                );
                rgb
            };
            assert!(
                draw(&first) != draw(&next),
                "movie frozen during fade at {w}x{h}"
            );
        }
        return Ok(());
    }
    Err("no distinct frames during movie fade".into())
}

fn play(mode: Input) -> Result<(), Box<dyn Error>> {
    let frames = std::env::var_os("HAZAMA_QA_FRAMES").map(PathBuf::from);
    if let Some(dir) = &frames {
        std::fs::create_dir_all(dir)?;
    }
    let mut decode = mode == Input::Manual && std::env::var_os("HAZAMA_QA_VIDEO").is_some();
    let mut decode_fade = decode;
    let mut swaps = Vec::new();
    let mut checked_swap = false;
    if mode == Input::Manual
        && let Some(path) = std::env::var_os("HAZAMA_QA_HD")
    {
        hazama_livemaker::hdpak::open(Path::new(&path))?;
    }
    let mut hints = std::collections::HashSet::new();
    let mut opacity = std::collections::HashSet::new();
    let mut checked_fade = false;
    let mut app = chapter(mode)?;
    app.hd = true;
    app.client = (2560, 1440);
    assert_eq!(app.output_scale(), 8.0 / 3.0);
    let start = app.last_tick;
    let mut pages = 0;
    let mut last = None;
    let mut stationary = 0;
    let mut voice = None;
    let mut seen_reading = false;
    let mut last_cursor = None;
    let trace = std::env::var_os("HAZAMA_QA_TRACE").is_some();
    let mut read_skip_started = false;
    let mut stopped = None;
    let mut advanced = false;
    let mut last_input = 0;
    let mut animated_frames = 0;
    let intro_click = if mode == Input::Manual { 0 } else { 201 };
    for i in 1..=20000 {
        let now = start + Duration::from_millis(i * 16);
        if let Some((_, _)) = &app.transition {
            app.transition = None;
        }
        if i == intro_click {
            app.title.vm.click(CLICK_LEFT);
        }
        app.tick_script(now)?;
        if mode == Input::Manual
            && let Some(dir) = &frames
            && let Some(("00000488.lsb", line @ (12 | 49))) = app.title.vm.instruction_location()
            && let Some(cursor) = app.title.vm.text_cursor()
        {
            let scene = app.title.vm.scene();
            let key = format!("{line}-{cursor}");
            let file = dir.join(format!("{key}.rgb"));
            if !file.exists() {
                let mut rgb = vec![0; 960 * 540 * 3];
                preview::render_scaled(
                    scene,
                    None,
                    scene.caption_font(),
                    false,
                    None,
                    1.0,
                    &mut rgb,
                );
                std::fs::write(file, rgb)?;
                for l in scene.layers().iter().filter(|l| {
                    l.kind == hazama_livemaker::scene::Kind::Message && !l.text.is_empty()
                }) {
                    eprintln!(
                        "frame {key} {i} {:?} {} {} {} {} {:?} {:?} {} {:?}",
                        l.font_name,
                        l.font_height,
                        l.font_style,
                        l.line_space,
                        l.alpha,
                        l.bounds,
                        l.clip,
                        l.text.chars().count(),
                        l.text_styles.first()
                    );
                }
            }
        }
        for ev in app.title.vm.take_audio() {
            if let AudioEvent::Play { track, .. } = ev
                && track == "VOICE"
            {
                voice = Some(i);
            }
        }
        if let Some(at) = voice
            && i - at >= 25
        {
            app.title.vm.update_sound("VOICE", 400, true);
            voice = None;
        }
        if mode == Input::Manual && !checked_swap {
            let scene = app.title.vm.scene();
            if let Some((1, t, d @ (2000 | 3000))) = scene.transition_state()
                && ((t < 16) || (decode_fade && d == 3000 && t >= d / 2))
                && scene
                    .layers()
                    .iter()
                    .any(|l| l.movie_playing && l.name == "ムービー")
            {
                if t < 16 {
                    let images = scene
                        .layers()
                        .iter()
                        .filter(|l| matches!(l.name, "人物1" | "人物2" | "000"))
                        .map(|l| l.name.to_owned())
                        .collect::<Vec<_>>();
                    swaps.push((d, images));
                } else {
                    check_movie_fade(&mut app)?;
                    decode_fade = false;
                }
            } else if app.title.vm.instruction_location() == Some(("00000488.lsb", 12))
                && app.title.vm.text_cursor() == Some(30)
            {
                let expected = [(2000, "人物2"), (2000, "人物1"), (3000, "000")]
                    .map(|(d, name)| (d, vec![name.to_owned()]));
                assert!(
                    swaps.ends_with(&expected),
                    "unexpected sprite sequence {swaps:?}"
                );
                let layers = scene.layers();
                assert!(layers.iter().any(|l| l.name == "000"));
                assert!(!layers.iter().any(|l| matches!(l.name, "人物1" | "人物2")));
                // In the native frame both corners are clear of the former
                // silhouettes. Sample without the variable movie particles.
                let frame = preview::fade_frame(scene, 1.0)?;
                let pixel = |x: usize, y: usize| &frame.rgba[(y * frame.width + x) * 4..][..3];
                assert_eq!(pixel(160, 465), [0; 3]);
                assert_eq!(pixel(830, 420), [0; 3]);
                assert!(pixel(750, 190)[0] > 80);
                checked_swap = true;
            }
        }
        if mode == Input::Manual
            && app.title.vm.instruction_location() == Some(("00000488.lsb", 49))
            && let Some(cursor) = app.title.vm.text_cursor()
        {
            let layers = app.title.vm.scene().layers();
            if layers
                .iter()
                .any(|l| l.name == "メッセージボックス" && l.alpha > 0 && l.text.contains("直感"))
                && hints.insert(cursor)
            {
                check_timed_glyphs(&app);
            }
            if let Some(top) = layers.iter().find(|l| l.movie_playing && l.name == "111") {
                let movies = layers.iter().filter(|l| l.movie_playing);
                assert_eq!(movies.clone().count(), 2);
                for m in movies {
                    let r = m.bounds;
                    assert_eq!((r.x, r.y, r.width, r.height), (0, 0, 960, 540));
                }
                opacity.insert(top.alpha);
                if decode && (20..200).contains(&top.alpha) {
                    drop(layers);
                    check_video_pair(&mut app)?;
                    decode = false;
                }
            }
        }
        if !checked_fade
            && mode == Input::Manual
            && pages > 85
            && app
                .title
                .vm
                .instruction_location()
                .is_some_and(|(_, line)| line == 548)
            && app
                .title
                .vm
                .scene()
                .transition_state()
                .is_some_and(|(m, t, d)| m == 1 && t > d / 3 && t < d)
        {
            check_fade(&app);
            checked_fade = true;
        }
        let vm = &app.title.vm;
        if pages == 0 && i % 10 == 0 {
            let layers = vm.scene().layers();
            if layers
                .iter()
                .any(|l| l.name == "選択時間" && l.alpha > 0 && !l.text.is_empty())
            {
                animated_frames += 1;
            }
            if trace && i % 100 == 0 {
                eprintln!(
                    "intro {i}: {:?}",
                    layers
                        .iter()
                        .filter(|l| l.name == "選択時間")
                        .map(|l| (l.bounds.y, l.alpha))
                        .collect::<Vec<_>>()
                );
            }
        }
        let pos = vm.instruction_location().map(|(p, l)| (p.to_string(), l));
        let cursor = vm.text_cursor();
        if let Some(c) = cursor
            && last_cursor != Some(c)
            && pos.as_ref().is_some_and(|(p, _)| p == "00000488.lsb")
        {
            pages += 1;
            last_cursor = Some(c);
        }
        let state = (
            pos,
            cursor,
            vm.spinning(),
            vm.text_interrupted(),
            app.title.reading_choices,
            vm.text_waiting_for_input(),
            app.delay.is_some(),
            vm.read_skip_active(),
        );
        if last.as_ref() == Some(&state) {
            stationary += 1;
        } else {
            stationary = 0;
            if trace {
                eprintln!(
                    "frame={i} pages={pages} {state:?} read={:?} time={:?} delay={:?}",
                    vm.variable_debug("既読"),
                    vm.timing_state(),
                    app.delay
                        .map(|(d, s)| (d.saturating_duration_since(now), s))
                );
            }
            last = Some(state);
        }
        if stationary > 800 {
            return Err(format!(
                "stuck frame={i} pages={pages} {last:?} clock={:?}",
                vm.timing_state()
            )
            .into());
        }
        if seen_reading && !app.title.reading {
            assert_ne!(mode, Input::History, "history was never opened");
            app.title.vm.set_key(17, false);
            if app.view == View::Prompt {
                let shield = app.title.button("ロードシールド").ok_or("missing prompt")?;
                app.activate(&shield)?;
            }
            for frame in 1..=60 {
                app.transition = None;
                app.tick_script(now + Duration::from_millis(frame * 16))?;
                app.title.vm.take_audio();
            }
            eprintln!(
                "{mode:?}: {pages} distinct chapter cursor positions, intro {animated_frames} samples, view={}",
                app.view.caption()
            );
            assert!(app.view == View::Navigator && app.title.vm.scene().contains("タイム基準位置"));
            // Scenario thumbnails create their clickable shield on mouse enter.
            show_chapter(&mut app.title)?;
            let node = app
                .title
                .button("感染")
                .ok_or("chapter no longer available")?;
            app.title.run_hover(&node, true)?;
            let action = app
                .title
                .button("s")
                .ok_or("hover did not open the scenario panel")?;
            app.activate(&action)?;
            for frame in 61..=185 {
                app.tick_script(now + Duration::from_millis(frame * 16))?;
                app.title.vm.take_audio();
                if app.title.button("開始").is_some() {
                    break;
                }
            }
            let confirm = app.title.button("開始").ok_or_else(|| {
                format!(
                    "no start control after returning: {:?}, {} controls",
                    app.title.vm.instruction_location(),
                    app.title
                        .vm
                        .scene()
                        .layers()
                        .iter()
                        .filter(|l| l.accepts_click && !l.on_click.is_empty())
                        .count()
                )
            })?;
            app.title.run_hover(&confirm, true)?;
            assert!(app.title.button("開始s").is_some());
            if mode == Input::Manual {
                assert!(animated_frames > 10);
                eprintln!(
                    "{} timed hints, {} opacity levels",
                    hints.len(),
                    opacity.len()
                );
                assert_eq!(hints.len(), 2);
                assert!(opacity.len() > 10 && !decode);
                assert!(checked_fade);
                assert!(checked_swap && !decode_fade);
            }
            assert!(pages >= 100);
            if mode == Input::ReadOnly {
                assert!(advanced);
            }
            return Ok(());
        }
        if !seen_reading && pages > 0 && vm.text_waiting_for_input() {
            seen_reading = true;
            if matches!(mode, Input::Ctrl | Input::ReadOnly) {
                let key = if mode == Input::Ctrl { 17 } else { 83 };
                app.title.vm.set_key(key, true);
                app.title.vm.click(key);
            }
            continue;
        }
        if !seen_reading || mode == Input::Ctrl {
            continue;
        }
        if mode == Input::ReadOnly {
            read_skip_started |= vm.read_skip_active();
            if read_skip_started
                && !vm.read_skip_active()
                && vm.text_waiting_for_input()
                && !vm.text_interrupted()
            {
                if stopped.is_none() {
                    assert_eq!(vm.variable_debug("既読").as_deref(), Some("Flag(0)"));
                }
                let (at, first_page) = *stopped.get_or_insert((i, pages));
                if i < at + 65 {
                    assert_eq!(pages, first_page, "unread page skipped");
                    continue;
                }
                advanced |= pages > first_page;
            } else if stopped.is_none() {
                app.title.vm.set_key(83, false);
                continue;
            }
        }
        if app.title.vm.text_waiting_for_input() && app.title.reader_ready() && i >= last_input + 15
        {
            if mode == Input::History && pages >= 40 && !app.title.vm.text_interrupted() {
                return check_history(app);
            }
            last_input = i;
            app.reading_input()?;
        }
    }
    Err("chapter never returned to the navigator".into())
}

#[test]
#[ignore = "requires HAZAMA_GAME and HAZAMA_SNAPSHOT"]
fn live_preview_once() -> Result<(), Box<dyn Error>> {
    use hazama_livemaker::vm::Event;
    let source = PathBuf::from(std::env::var_os("HAZAMA_GAME").ok_or("HAZAMA_GAME")?);
    let save_path = PathBuf::from(std::env::var_os("HAZAMA_SNAPSHOT").ok_or("HAZAMA_SNAPSHOT")?);
    let mut t = crate::title_scene(crate::open(&source)?, true, Some(&save_path))?;
    let dir = std::env::temp_dir().join(format!("hazama-preview-{}", std::process::id()));
    t.vm.set_save_dir(dir.clone());
    t.vm.enable_live_text();
    // Seed only this isolated branch. 202 ends the first arc. The real
    // completion script schedules a preview, then its tail clears the flag.
    let mut fixture = b"Status103".to_vec();
    let states = [
        ("選択シナリオ", 202i32),
        ("st202", 3),
        ("st84", 0),
        ("全体進行", 14),
        ("メタシナリオ発生", 0),
    ];
    fixture.extend((states.len() as u32).to_le_bytes());
    for (name, value) in states {
        let key = encoding_rs::SHIFT_JIS.encode(name).0;
        fixture.push(1);
        fixture.extend((key.len() as u32).to_le_bytes());
        fixture.extend(key.as_ref());
        fixture.extend(0u32.to_le_bytes());
        fixture.extend(1u32.to_le_bytes());
        fixture.extend(value.to_le_bytes());
        fixture.extend([1, 0, 255, 255, 255, 255, 0]);
    }
    t.vm.load_status_bytes(&fixture)?;
    for pass in 0..2 {
        t.vm.capture_at("000015DC.lsb", 10)?;
        for _ in 0..5000 {
            if t.vm.instruction_location().is_some_and(|(_, l)| l >= 499) {
                break;
            }
            t.vm.step()?;
        }
        assert_eq!(t.vm.variable_debug("st202").as_deref(), Some("Integer(12)"));
        assert_eq!(
            t.vm.variable_debug("メタシナリオ発生").as_deref(),
            Some(if pass == 0 { "Flag(1)" } else { "Flag(0)" })
        );
        assert_eq!(
            t.vm.variable_debug("全体進行").as_deref(),
            Some(if pass == 0 {
                "Integer(15)"
            } else {
                "Integer(16)"
            })
        );
        if pass == 1 {
            break;
        }
        t.vm.capture_at("000015B3.lsb", 0)?;
        let mut previews = 0;
        for _ in 0..120000 {
            if t.vm
                .instruction_location()
                .is_some_and(|(p, _)| p == "0000001C.lsb")
            {
                break;
            }

            match t.vm.step()? {
                Some(Event::Created(_, name)) if name == "予告" => previews += 1,
                Some(Event::Wait(ms) | Event::TextDelay { millis: ms, .. }) => {
                    t.vm.tick(ms.clamp(16, 10000));
                    let movies: Vec<_> =
                        t.vm.scene()
                            .layers()
                            .iter()
                            .filter(|l| l.movie_playing && !l.repeating)
                            .map(|l| l.name.to_owned())
                            .collect();
                    for name in movies {
                        t.vm.complete_movie(&name);
                    }
                }
                None => break,
                _ => {}
            }
        }
        assert_eq!(t.vm.instruction_location(), Some(("0000001C.lsb", 0)));
        assert_eq!(
            t.vm.variable_debug("メタシナリオ発生").as_deref(),
            Some("Flag(0)")
        );
        assert_eq!(
            t.vm.variable_debug("全体進行").as_deref(),
            Some("Integer(16)")
        );
        assert_eq!(previews, 1);
        let status = t.vm.status_bytes();
        t = crate::title_scene(crate::open(&source)?, true, Some(&save_path))?;
        t.vm.set_save_dir(dir.clone());
        t.vm.enable_live_text();
        t.vm.load_status_bytes(&status)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires HAZAMA_GAME and a separate HAZAMA_QA_SLOTS backup"]
fn live_saved_slots() -> Result<(), Box<dyn Error>> {
    let source = PathBuf::from(std::env::var_os("HAZAMA_GAME").ok_or("game")?);
    let backup = PathBuf::from(std::env::var_os("HAZAMA_QA_SLOTS").ok_or("backup")?);
    let scratch = std::env::temp_dir().join(format!(
        "hazama-slots-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&scratch)?;
    let mut tested = 0;
    for entry in std::fs::read_dir(&backup)? {
        let path = entry?.path();
        let Some(slot) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("slot"))
            .and_then(|n| n.strip_suffix(".dat"))
            .and_then(|n| n.parse::<i32>().ok())
        else {
            continue;
        };
        let dir = scratch.join(slot.to_string());
        std::fs::create_dir(&dir)?;
        std::fs::copy(&path, dir.join(format!("slot{slot}.dat")))?;
        let mut t = crate::title_scene(
            crate::open(&source)?,
            true,
            Some(&backup.join("status.dat")),
        )?;
        t.vm.set_save_dir(dir);
        t.vm.enable_live_text();
        let status = t.vm.status_bytes();
        t.vm.load_game_slot(slot)?;
        assert!(
            status == t.vm.status_bytes(),
            "slot {slot} changed global progress"
        );
        let scene = t.vm.scene();
        assert!(scene.caption_font().is_some());
        for scale in [1.0, 8.0 / 3.0] {
            let (w, h) = preview::scaled_size(scene, scale);
            let mut frame = vec![0; (w * h * 3) as usize];
            preview::render_scaled(
                scene,
                None,
                scene.caption_font(),
                false,
                None,
                scale,
                &mut frame,
            );
            let first = frame.clone();
            frame.fill(123);
            preview::render_scaled(
                scene,
                None,
                scene.caption_font(),
                false,
                None,
                scale,
                &mut frame,
            );
            assert!(frame == first, "unstable frame in slot {slot} at {w}x{h}");
        }
        eprintln!("slot {slot} loaded and redrawn");
        tested += 1;
    }
    assert!(tested > 0);
    std::fs::remove_dir_all(scratch)?;
    Ok(())
}

// Render a controlled archive starting at the same project entry as LiveMaker.
// This bypasses host input and real-time audio, not the script's waits or fades.
#[test]
#[ignore = "requires an isolated HAZAMA_QA_START archive and HAZAMA_QA_FRAMES directory"]
fn live_timeline_frames() -> Result<(), Box<dyn Error>> {
    let source = PathBuf::from(std::env::var_os("HAZAMA_QA_START").ok_or("archive")?);
    let dir = PathBuf::from(std::env::var_os("HAZAMA_QA_FRAMES").ok_or("frames")?);
    std::fs::create_dir_all(&dir)?;
    let (mut vm, _) = hazama_livemaker::vm::Vm::boot_project(crate::open(&source)?)?;
    crate::configure_renderer(&mut vm, true)?;
    vm.set_save_dir(dir.join("scratch"));
    for _ in 0..10_000 {
        if vm.step()? == Some(hazama_livemaker::vm::Event::Jump("0000001C.lsb".into(), 0)) {
            break;
        }
    }
    vm.capture_at("0000001C.lsb", 0)?;
    vm.enable_live_text();
    let t = Title {
        vm,
        reading: true,
        reading_choices: false,
        idle_delay: None,
    };
    let mut app = headless(t, source, dir.join("scratch/status.dat"), dir.clone());
    app.view = View::Reading;
    let start = app.last_tick;
    app.advance_reading(start)?;
    let mut old = None;
    let mut ended = None;
    let profile_only = std::env::var_os("HAZAMA_QA_PROFILE").is_some();
    // Isolated effect probes need not contain a page with dialogue.
    let until_ms = std::env::var("HAZAMA_QA_END_MS")
        .ok()
        .map(|s| s.parse::<u64>())
        .transpose()?;
    for frame in 0..1500 {
        let ms = frame * 1000 / 60;
        let now = start + Duration::from_millis(ms);
        let tick = Instant::now();
        app.tick_script(now)?;
        let cost = tick.elapsed();
        let scene = app.title.vm.scene();
        let loc = (
            app.title.vm.text_cursor(),
            scene.transition_state().map(|(m, _, d)| (m, d)),
            app.title.vm.text_waiting_for_input(),
        );
        if std::env::var_os("HAZAMA_QA_LAYERS").is_some() && ms % 250 == 0 && ms < 2750 {
            eprintln!("frame {ms}");
            for l in scene.layers() {
                eprintln!(
                    "{:?} {:?} {} {} {} {} {:?}",
                    l.kind,
                    l.bounds,
                    l.alpha,
                    l.priority,
                    l.bitmap.is_some(),
                    l.source.rsplit('.').next().unwrap_or("").len(),
                    l.cinema_sprites()
                        .map(|s| (s.x as i32, s.y as i32, s.alpha))
                        .collect::<Vec<_>>()
                );
            }
        }
        if old != Some(loc) {
            eprintln!(
                "{ms} {loc:?} {:?} tick={cost:?} wait={:?}",
                app.title.vm.instruction_location(),
                app.delay
                    .map(|(until, _)| until.saturating_duration_since(now))
            );
            old = Some(loc);
        }
        if profile_only {
            if until_ms.map_or_else(
                || loc.2 && ms >= *ended.get_or_insert(ms) + 1250,
                |end| ms >= end,
            ) {
                return Ok(());
            }
            continue;
        }
        let mut pixels = vec![0; 960 * 540 * 3];
        let show = app
            .reveal
            .as_ref()
            .map(|r| (r.layer.as_str(), r.text.as_str(), r.visible_at(now), 0.0));
        preview::render_scaled(
            scene,
            None,
            scene.caption_font(),
            false,
            show,
            1.0,
            &mut pixels,
        );
        std::fs::write(dir.join(format!("{ms:05}.rgb")), pixels)?;
        if until_ms.map_or_else(
            || loc.2 && ms >= *ended.get_or_insert(ms) + 1250,
            |end| ms >= end,
        ) {
            return Ok(());
        }
    }
    Err("expected a page within 25 seconds".into())
}
