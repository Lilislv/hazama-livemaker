#[cfg(windows)]
mod audio;
mod preview;
#[cfg(all(test, windows))]
mod scenario_test;
#[cfg(windows)]
mod windows;

use hazama_livemaker::archive::Archive;
use hazama_livemaker::novel::NovelText;
use hazama_livemaker::script::{Argument, Script};
use hazama_livemaker::vm::{Event, Vm};
use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

type FileArchive = Archive<BufReader<fs::File>>;

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    if std::env::args_os().len() == 1 {
        return windows::launch();
    }

    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().and_then(|value| value.into_string().ok());
    let path = args.next().map(PathBuf::from);
    let argument = args.next();
    let Some(path) = path.filter(|_| args.next().is_none()) else {
        return Err(usage().into());
    };
    if matches!(mode.as_deref(), Some("frame" | "title")) {
        let output = argument.as_deref().ok_or_else(usage)?;
        let archive = open(&path)?;
        return if mode.as_deref() == Some("title") {
            let frame = title_frame(archive)?;
            preview::save_rgb(frame.width, frame.height, &frame.rgb, Path::new(output))
        } else {
            first_message_frame(archive, Path::new(output))
        };
    }
    let page = argument
        .as_deref()
        .map(|value| value.to_str().ok_or_else(usage))
        .transpose()?;
    match (mode.as_deref(), page) {
        (Some(stage @ ("title-start" | "title-navigator" | "title-play")), output) => {
            let mut title = title_scene(open(&path)?, false, None)?;
            let action = title.button("タイトル開始").ok_or("Start is unavailable")?;
            title.activate(&action)?;
            title.advance_tutorial()?;
            if stage != "title-start" {
                let button = title
                    .button("ロードシールド")
                    .ok_or("navigator confirmation is unavailable")?;
                title.confirm_tutorial(&button)?;
            }
            if stage == "title-play" {
                let target = title
                    .button("過去へ馳せる夢")
                    .ok_or("opening chapter is unavailable")?;
                title.run_handler(&target.enter, &target.name)?;
                let confirmation = title
                    .button("s")
                    .ok_or("chapter selection is unavailable")?;
                title.run_handler(&confirmation.click, &confirmation.name)?;
                let start = title.button("開始").ok_or("chapter start is unavailable")?;
                title.run_handler(&start.enter, &start.name)?;
                let focused = title
                    .button("開始s")
                    .ok_or("chapter click handler is unavailable")?;
                title.run_handler(&focused.click, &focused.name)?;
            }
            let scene = title.vm.scene();
            println!(
                "Start drew {} layers, including {} visible text blocks",
                scene.layers().len(),
                scene
                    .layers()
                    .iter()
                    .filter(|layer| !layer.text.is_empty())
                    .count()
            );
            if let Some(output) = output {
                let frame = scene_frame(&mut title)?;
                preview::save_rgb(frame.width, frame.height, &frame.rgb, Path::new(output))?;
            }
            Ok(())
        }
        (Some("inspect"), None) => inspect(open(&path)?),
        (Some("trace"), page) => trace(open(&path)?, page),
        (Some("text"), Some(page)) => print_text(open(&path)?, page),
        _ => Err(usage().into()),
    }
}

fn usage() -> &'static str {
    "Usage: hazama-livemaker <inspect|trace|text> <EXE|VFF|game directory> [archive script]\n       hazama-livemaker <title|frame> <EXE|VFF|game directory> <output.png>\n       hazama-livemaker <title-start|title-navigator|title-play> <EXE|VFF|game directory> [output.png]"
}

fn open(path: &Path) -> Result<FileArchive, Box<dyn Error>> {
    if !path.is_dir() {
        return Ok(Archive::open(path)?);
    }
    let mut candidates = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let candidate = entry.path();
        if !entry.file_type()?.is_file()
            || !candidate
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            continue;
        }
        candidates.push(candidate);
    }
    if let [candidate] = candidates.as_slice() {
        return Ok(Archive::open(candidate)?);
    }
    let mut found = None;
    for candidate in candidates {
        if let Ok(archive) = Archive::open(candidate) {
            if found.is_some() {
                return Err("several LiveMaker executables found; specify the desired file".into());
            }
            found = Some(archive);
        }
    }
    found.ok_or_else(|| format!("no readable LiveMaker executable in {}", path.display()).into())
}

fn inspect(mut archive: FileArchive) -> Result<(), Box<dyn Error>> {
    let names: Vec<_> = archive
        .entries()
        .iter()
        .map(|entry| entry.name.clone())
        .collect();
    let mut formats = BTreeMap::new();
    let mut commands = BTreeMap::new();
    let mut pages = 0;
    let mut text_blocks = 0;
    let mut glyphs = 0;
    for name in &names {
        let extension = Path::new(name)
            .extension()
            .and_then(OsStr::to_str)
            .unwrap_or("");
        *formats.entry(extension.to_ascii_lowercase()).or_insert(0) += 1;
        if !extension.eq_ignore_ascii_case("lsb") {
            continue;
        }
        let script =
            Script::parse(&archive.read(name)?).map_err(|error| format!("{name}: {error}"))?;
        pages += 1;
        for command in script.commands {
            *commands.entry(command.name).or_insert(0) += 1;
            for argument in command.arguments {
                if let Argument::Novel(raw) = argument {
                    let text = NovelText::parse(&raw)
                        .map_err(|error| format!("{name}:{}: {error}", command.line))?;
                    text_blocks += 1;
                    glyphs += text.literal_text().chars().count();
                }
            }
        }
    }
    println!("VFF {}: {} assets", archive.version(), names.len());
    for (format, count) in formats {
        println!("  .{format}: {count}");
    }
    let total: usize = commands.values().sum();
    println!(
        "LSB 117: {pages} scripts, {total} commands, {} distinct opcodes",
        commands.len()
    );
    println!("TpWord: {text_blocks} text blocks, {glyphs} literal characters and line breaks");
    Ok(())
}

fn trace(archive: FileArchive, page: Option<&str>) -> Result<(), Box<dyn Error>> {
    let (mut vm, page) = match page {
        Some(page) => (Vm::boot(archive, page)?, page.to_owned()),
        None => Vm::boot_project(archive)?,
    };
    let (width, height) = vm.scene().size();
    println!("Entry: {page} ({width}×{height})");
    for steps in 0..10_000 {
        match vm.step() {
            Ok(Some(Event::Call(page, label, count))) => {
                println!("  {steps:>5} call {page}:{label} ({count} arguments)")
            }
            Ok(Some(Event::Jump(page, label))) => println!("  {steps:>5} jump {page}:{label}"),
            Ok(Some(Event::Return)) => println!("  {steps:>5} return"),
            Ok(Some(Event::Wait(time))) => println!("  {steps:>5} wait {time} ms"),
            Ok(Some(Event::Created(kind, name))) => {
                println!("  {steps:>5} create {kind:?} {name}")
            }
            Ok(Some(Event::Reset(page, index))) => println!("  {steps:>5} reset {page}:{index}"),
            Ok(Some(Event::Page)) => println!("  {steps:>5} dialogue waits for input"),
            Ok(Some(Event::TextDelay { millis, .. })) => {
                println!("  {steps:>5} text delay {millis} ms")
            }
            Ok(Some(Event::Advance)) => {}
            Ok(None) => {
                println!(
                    "Finished after {steps} steps; {} variables",
                    vm.variable_count()
                );
                return Ok(());
            }
            Err(stop) => {
                println!(
                    "Stopped after {steps} steps; {} variables",
                    vm.variable_count()
                );
                println!("{stop}");
                println!("History formats: {}", vm.scene().history_count());
                for layer in vm.scene().layers() {
                    println!("  {:?} {} {:?}", layer.kind, layer.name, layer.bounds);
                }
                return Ok(());
            }
        }
    }
    Err("trace instruction limit reached".into())
}

fn first_message_frame(archive: FileArchive, output: &Path) -> Result<(), Box<dyn Error>> {
    let vm = first_message(archive)?;
    preview::save(vm.scene(), output)?;
    for layer in vm.scene().layers() {
        println!("{:?} {} {:?}", layer.kind, layer.name, layer.bounds);
    }
    Ok(())
}

fn first_message(archive: FileArchive) -> Result<Vm<BufReader<fs::File>>, Box<dyn Error>> {
    use hazama_livemaker::scene::Kind;

    let (mut vm, _) = Vm::boot_project(archive)?;
    for _ in 0..10_000 {
        match vm.step() {
            Ok(Some(Event::Created(Kind::Message, name))) => {
                if !vm.scene().layers().iter().any(|layer| layer.name == name) {
                    continue;
                }
                return Ok(vm);
            }
            Ok(Some(_)) => {}
            Ok(None) => {
                return Err("the script finished before creating a visible message window".into());
            }
            Err(stop) => return Err(stop.to_string().into()),
        }
    }
    Err("frame instruction limit reached".into())
}

struct Frame {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

fn title_frame(archive: FileArchive) -> Result<Frame, Box<dyn Error>> {
    let mut title = title_scene(archive, false, None)?;
    scene_frame(&mut title)
}

fn scene_frame(title: &mut Title) -> Result<Frame, Box<dyn Error>> {
    let (width, height) = title.vm.scene().size();
    let video = if let Some((source, _)) = title.movie_source() {
        let bytes = title.vm.asset(&source)?;
        Some(preview::video_still(&bytes, width, height)?)
    } else {
        None
    };
    let rgb = preview::compose(title.vm.scene(), video.as_ref(), false)?;
    Ok(Frame { width, height, rgb })
}

type FileVm = Vm<BufReader<fs::File>>;

struct Title {
    vm: FileVm,
    reading: bool,
    reading_choices: bool,
    idle_delay: Option<(u32, bool)>,
}

#[derive(Clone)]
struct Button {
    name: String,
    click: String,
    enter: String,
    #[cfg(windows)]
    leave: String,
    /// A preview menu item: its index, and the menu's handler that follows the click.
    item: Option<usize>,
    after_click: String,
}

impl Button {
    /// Identity for hover tracking: menu items share their menu's name.
    #[cfg(windows)]
    fn key(&self) -> (&str, Option<usize>) {
        (&self.name, self.item)
    }
}

impl Title {
    fn at_title(&self) -> bool {
        self.button("タイトル開始").is_some()
            || self.vm.scene().layers().iter().any(|l| {
                l.kind == hazama_livemaker::scene::Kind::Movie
                    && matches!(l.name, "サークルロゴ" | "タイトル最初" | "タイトルループ")
            })
    }

    fn button(&self, name: &str) -> Option<Button> {
        self.find_button(|layer| layer.name == name)
    }

    #[cfg(windows)]
    fn button_at(&self, x: i32, y: i32) -> Option<Button> {
        self.find_button(|layer| {
            layer.clip.contains(x, y)
                && !(layer.on_click.is_empty() && layer.mouse_enter.is_empty())
        })
    }

    #[cfg(windows)]
    fn hover_button_at(&self, x: i32, y: i32) -> Option<Button> {
        self.find_button(|layer| {
            layer.clip.contains(x, y)
                && !(layer.mouse_enter.is_empty() && layer.mouse_leave.is_empty())
        })
    }

    fn find_button(
        &self,
        matches: impl Fn(&hazama_livemaker::scene::Layer<'_>) -> bool,
    ) -> Option<Button> {
        self.vm
            .scene()
            .layers()
            .into_iter()
            .rev()
            .find(|layer| {
                layer.accepts_click
                    && !(layer.on_click.is_empty()
                        && layer.mouse_enter.is_empty()
                        && layer.mouse_leave.is_empty())
                    && matches(layer)
            })
            .map(|layer| Button {
                name: layer.name.into(),
                click: layer.on_click.into(),
                enter: layer.mouse_enter.into(),
                #[cfg(windows)]
                leave: layer.mouse_leave.into(),
                item: layer.menu_item,
                after_click: layer.after_click.into(),
            })
    }

    fn activate(&mut self, action: &Button) -> Result<(), Box<dyn Error>> {
        self.vm.dispatch(&action.click, &action.name)?;
        self.run_until_message()
    }

    fn run_until_message(&mut self) -> Result<(), Box<dyn Error>> {
        for _ in 0..100_000 {
            match self.vm.step().map_err(|stop| stop.to_string())? {
                Some(Event::Wait(_))
                    if self.vm.scene().layers().iter().any(|layer| {
                        layer.kind == hazama_livemaker::scene::Kind::Message
                            && !layer.text.trim().is_empty()
                    }) =>
                {
                    return Ok(());
                }
                Some(_) => {}
                None => return Err("script ended before drawing the first message".into()),
            }
        }
        Err("title action instruction limit reached".into())
    }

    fn movie_source(&self) -> Option<(String, bool)> {
        self.vm
            .scene()
            .layers()
            .into_iter()
            .rev()
            .find(|layer| layer.kind == hazama_livemaker::scene::Kind::Movie && layer.movie_playing)
            .map(|layer| (layer.source.to_owned(), layer.repeating))
    }

    #[cfg(windows)]
    fn movie_volume(&self) -> i32 {
        self.vm
            .scene()
            .layers()
            .into_iter()
            .rev()
            .find(|layer| layer.kind == hazama_livemaker::scene::Kind::Movie && layer.movie_playing)
            .map_or(1000, |layer| self.vm.movie_volume(layer.name))
    }

    fn advance_tutorial(&mut self) -> Result<(), Box<dyn Error>> {
        for _ in 0..100_000 {
            match self.vm.step().map_err(|stop| stop.to_string())? {
                Some(Event::Wait(0))
                    if self
                        .vm
                        .scene()
                        .layers()
                        .iter()
                        .any(|layer| layer.kind == hazama_livemaker::scene::Kind::Image) =>
                {
                    return Ok(());
                }
                Some(_) => {}
                None if !self.vm.scene().layers().is_empty() => return Ok(()),
                None => return Err("script ended while opening the navigator".into()),
            }
        }
        Err("navigator instruction limit reached".into())
    }

    fn confirm_tutorial(&mut self, button: &Button) -> Result<(), Box<dyn Error>> {
        self.vm.dispatch(&button.click, &button.name)?;
        self.advance_tutorial()
    }

    /// Fire every OnIdle handler once, as LiveMaker does while waiting for input.
    /// While reading, the message box idle handlers build the quick menu bar.
    fn run_idle(&mut self) -> Result<bool, String> {
        self.run_idle_with_input(true, None)
    }

    fn run_idle_with_input(
        &mut self,
        allow_skip: bool,
        manual: Option<hazama_livemaker::vm::PanSurface>,
    ) -> Result<bool, String> {
        // Delays belong to the frame that yielded them. A modal fade can finish before
        // the paused reader becomes ready, so do not replay its old deadline afterward.
        self.idle_delay = None;
        let mut handlers = self.vm.scene().idle_handlers();
        // While reading, Esc is the window's job (it rebuilds the title); the game's "ESC"
        // component would jump to the title from inside an idle handler and strand the view.
        if self.reading {
            handlers.retain(|(name, _)| name != "ESC");
        }
        handlers.extend(self.vm.timer_handlers());
        if handlers.is_empty() {
            return Ok(false);
        }
        let (reading, choices) = (self.reading, self.reading_choices);
        if reading {
            self.vm.clear_read_skip_for_ctrl();
        }
        let interrupted = self.vm.text_interrupted();
        let modal_menu = self.vm.scene().contains("システムメニュー背景");
        if modal_menu && self.vm.clicked(27) {
            self.vm.click(hazama_livemaker::vm::CLICK_RIGHT);
            self.vm.suppress_key_until_release(27);
        }
        let had_cursor = self.vm.scene().contains("メッセージカーソル");
        let active: Vec<_> = handlers
            .iter()
            .filter(|(n, h)| self.vm.handler_active(h, n))
            .cloned()
            .collect();
        self.vm.set_idle_event(true);
        let mut result = Ok(());
        if self.vm.spinning() {
            match self.resume() {
                Ok(Some(delay)) => self.idle_delay = Some(delay),
                Ok(None) => {}
                Err(error) => result = Err(error),
            }
        }
        for (name, handler) in handlers {
            if result.is_err() {
                break;
            }
            if active.contains(&(name.clone(), handler.clone()))
                || self.vm.handler_active(&handler, &name)
            {
                continue;
            }
            // A handler can delete later components; skip the ones that are gone.
            if !self.vm.scene().contains(&name) {
                continue;
            }
            // While the port turns pages itself, the message box script must not see the
            // clicks that already advanced the text (it would clear the box a second time).
            if reading && handler.contains("メッセージボックス\\アイドル時") {
                use hazama_livemaker::vm::{CLICK_LEFT, CLICK_WHEEL_DOWN, KEY_WHEEL_DOWN};
                let mut mask = if self.vm.read_skip_active() {
                    Vec::new()
                } else {
                    vec![CLICK_LEFT, 13, KEY_WHEEL_DOWN, CLICK_WHEEL_DOWN]
                };
                if modal_menu {
                    mask.push(27);
                }
                self.vm.set_click_mask(&mask);
            } else {
                self.vm.set_click_mask(if modal_menu { &[27] } else { &[] });
            }
            // Keep the scripted scrollbar, clock and position bookkeeping live
            // without also applying edge scrolling to a manual drag or wheel.
            let mouse = self.vm.mouse_position();
            let mask = manual.is_some_and(|p| p.edge_handler(&name));
            if mask {
                let (w, h) = self.vm.scene().size();
                self.vm.set_mouse(w as i32 / 2, h as i32 / 2);
            }
            let result_handler = self.run_handler(&handler, &name);
            if mask {
                self.vm.set_mouse(mouse.0, mouse.1);
            }
            match result_handler {
                Ok(Some(delay)) => self.idle_delay = Some(delay),
                Ok(None) => {}
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        self.vm.set_idle_event(false);
        self.vm.set_click_mask(&[]);
        if result.is_ok()
            && reading
            && self.vm.message_event_pending()
            && !self.vm.handler_active(
                "ノベルシステム\\メッセージボックス\\終了待ち.lsc",
                "メッセージボックス",
            )
        {
            self.vm.dispatch_poll(
                "ノベルシステム\\メッセージボックス\\終了待ち.lsc",
                "メッセージボックス",
            )?;
            result = self.run_dispatched().map(|_| ());
        }
        // Preserve the paused reader across component event dispatch.
        self.reading |=
            reading && (choices || self.vm.text_cursor().is_some() || self.vm.text_interrupted());
        // A timed effect can yield while the quick bar is clickable. Once a
        // TextIns page resumes, no earlier modal wait owns the next click.
        self.reading_choices =
            (self.reading_choices || choices) && self.reading && !self.vm.text_waiting_for_input();
        if (self.in_menu() && self.vm.text_cursor().is_none() && !self.vm.text_interrupted())
            || self.at_title()
            || (self.vm.scene().contains("タイム基準位置")
                && self.vm.text_cursor().is_none()
                && !self.vm.text_interrupted())
        {
            self.reading = false;
            self.reading_choices = false;
        }
        let cursor_dismissed = had_cursor && !self.vm.scene().contains("メッセージカーソル");
        let skipping = self.vm.ctrl_skip_active() || self.vm.read_skip_active();
        let skip_waiting = !had_cursor && self.vm.text_waiting_for_input() && skipping;
        if result.is_ok()
            && reading
            && !choices
            && !modal_menu
            && !interrupted
            && self.reader_ready()
            && (!skipping || allow_skip)
            && (cursor_dismissed || skip_waiting)
        {
            self.vm.clear_read_skip_for_ctrl();
            self.idle_delay = self.next_page()?;
        }
        if self.vm.text_waiting_for_input() {
            self.idle_delay = None;
        }
        result.map(|()| true)
    }

    /// Timed playback also runs before the message box exists (chapter cards and fades).
    /// A dispatched modal handler still owns the paused flow until it returns.
    fn playback_ready(&self) -> bool {
        self.reading && !self.vm.text_interrupted()
    }

    fn resume_ready(&self) -> bool {
        self.vm.spinning() && (!self.reading || self.vm.text_cursor().is_none())
    }

    fn reader_ready(&self) -> bool {
        self.playback_ready()
            && !self.vm.events_blocked()
            && (self.vm.text_waiting_for_input()
                || self.vm.scene().layers().iter().any(|l| {
                    l.kind == hazama_livemaker::scene::Kind::Message
                        && l.name == "メッセージボックス"
                }))
    }

    fn reset_reading_cursor(&mut self) {
        // Batched playback can replace the native cursor between idle frames. Retire
        // its derived animation so 00001F8A builds it at the new text end.
        for name in [
            "メッセージカーソル改",
            "カーソル矩形",
            "カーソル矩形伸びる",
            "カーソル移動",
        ] {
            self.vm.remove_component(name);
        }
    }

    fn run_handler(&mut self, handler: &str, sender: &str) -> Result<Option<(u32, bool)>, String> {
        self.run_event(handler, sender, None, false)
    }

    /// Hover enter/leave for a button; menu items also switch to their hover image.
    #[cfg(windows)]
    fn run_hover(&mut self, button: &Button, entering: bool) -> Result<(), String> {
        if let Some(item) = button.item {
            self.vm
                .set_menu_hover(&button.name, entering.then_some(item));
        }
        let handler = if entering {
            &button.enter
        } else {
            &button.leave
        };
        self.run_event(handler, &button.name, button.item, false)?;
        Ok(())
    }

    /// A click; a menu item then runs the menu's play-end handler, which takes the choice.
    fn run_click(&mut self, button: &Button) -> Result<Option<(u32, bool)>, String> {
        if self.vm.user_events_blocked() {
            return Ok(None);
        }
        let select = button.item.is_some();
        let auto_close = select && self.vm.menu_auto_close(&button.name);
        let delay = if button.click.is_empty() && auto_close {
            self.vm.close_menu(&button.name);
            if self.vm.spinning() {
                self.resume()?
            } else {
                None
            }
        } else {
            self.run_event(&button.click, &button.name, button.item, select)?
        };
        if !button.click.is_empty() || select {
            // The component owns this gesture. Leaving it in @LClick lets the
            // message idle handler immediately cancel a newly enabled read-skip.
            self.vm.consume_click(hazama_livemaker::vm::CLICK_LEFT);
        }
        if self.reading || button.after_click.is_empty() {
            return Ok(delay);
        }
        self.run_event(&button.after_click, &button.name, button.item, false)
    }

    fn run_event(
        &mut self,
        handler: &str,
        sender: &str,
        item: Option<usize>,
        select: bool,
    ) -> Result<Option<(u32, bool)>, String> {
        if self.vm.user_events_blocked() {
            return Ok(None);
        }
        if handler.is_empty() {
            return Ok(None);
        }
        match item {
            Some(item) if select => self.vm.dispatch_menu_select(handler, sender, item)?,
            Some(item) => self.vm.dispatch_menu(handler, sender, item)?,
            None => self.vm.dispatch(handler, sender)?,
        }
        self.run_dispatched()
    }

    fn run_dispatched(&mut self) -> Result<Option<(u32, bool)>, String> {
        // An idle VM has nothing to return to, so dispatch pushes no frame. Only a return below
        // the handler's own depth ends it; returns from its nested calls keep it running.
        let mut base = self.vm.call_depth();
        let mut reset = false;
        for _ in 0..100_000 {
            let effect = self.vm.current_effect_handler();
            match self.vm.step().map_err(|stop| stop.to_string())? {
                Some(Event::Reset(_, _)) => {
                    reset = true;
                    self.reading = false;
                    self.reading_choices = false;
                }
                // A flow parked in a polling loop or conditional Wait continues once the handler
                // returns, stopping when that resumed handler itself returns.
                Some(Event::Return)
                    if !reset && self.vm.call_depth() < base && self.vm.spinning() =>
                {
                    base = self.vm.event_base_depth();
                }
                Some(Event::Return) if effect && self.vm.text_cursor().is_some() => {
                    base = self.vm.event_base_depth();
                }
                Some(Event::Return) if !reset && self.vm.call_depth() < base => return Ok(None),
                Some(Event::Page) => {
                    self.reset_reading_cursor();
                    self.reading = true;
                    self.reading_choices = false;
                    return Ok(None);
                }
                Some(Event::TextDelay { millis, skippable }) => {
                    self.reading = true;
                    self.reading_choices = false;
                    return Ok(Some((millis, skippable)));
                }
                Some(Event::Wait(0)) => {
                    if self.vm.effect_handler_active() {
                        self.reading = true;
                        self.reading_choices = false;
                    }
                    if self.reading || reset {
                        self.wait_for_reader();
                    }
                    return Ok(None);
                }
                Some(Event::Wait(millis)) if self.vm.spinning() => {
                    if self.vm.effect_handler_active() {
                        self.reading = true;
                        self.reading_choices = false;
                    }
                    return Ok(Some((millis, false)));
                }
                None => {
                    if self.reading {
                        self.reading = false;
                        self.reading_choices = false;
                    }
                    return Ok(None);
                }
                _ => {}
            }
        }
        Err("handler did not return".into())
    }

    /// Step a flow parked in a polling loop until it yields again.
    fn resume(&mut self) -> Result<Option<(u32, bool)>, String> {
        if !self.vm.spinning() {
            return Ok(None);
        }
        let mut base = self.vm.event_base_depth();
        let mut reset = false;
        for _ in 0..100_000 {
            let effect = self.vm.current_effect_handler();
            match self.vm.step().map_err(|stop| stop.to_string())? {
                Some(Event::Reset(_, _)) => {
                    reset = true;
                    self.reading = false;
                    self.reading_choices = false;
                }
                Some(Event::Return)
                    if !reset && self.vm.call_depth() < base && self.vm.spinning() =>
                {
                    base = self.vm.event_base_depth();
                }
                Some(Event::Return) if effect && self.vm.text_cursor().is_some() => {
                    base = self.vm.event_base_depth();
                }
                Some(Event::Return) if !reset && self.vm.call_depth() < base => return Ok(None),
                Some(Event::Page) => {
                    self.reset_reading_cursor();
                    self.reading = true;
                    self.reading_choices = false;
                    return Ok(None);
                }
                Some(Event::TextDelay { millis, skippable }) => {
                    self.reading = true;
                    self.reading_choices = false;
                    return Ok(Some((millis, skippable)));
                }
                Some(Event::Wait(0)) | None => return Ok(None),
                _ => {}
            }
        }
        Err("resumed loop did not yield".into())
    }

    fn next_page(&mut self) -> Result<Option<(u32, bool)>, String> {
        self.reading_choices = false;
        for _ in 0..100_000 {
            match self.vm.step().map_err(|stop| stop.to_string())? {
                Some(Event::Reset(_, _)) => {
                    self.reading = false;
                    self.reading_choices = false;
                }
                Some(Event::Page) => {
                    self.reset_reading_cursor();
                    self.reading = true;
                    return Ok(None);
                }
                Some(Event::Wait(0)) => {
                    self.wait_for_reader();
                    return Ok(None);
                }
                // After a Reset out of the chapter (e.g. the loading screen after the credits)
                // nobody is reading: the host would drop the delay and the flow would stay
                // parked behind the Wait. Let the VM time pass and keep stepping instead.
                Some(Event::Wait(millis)) if !self.reading && !self.vm.spinning() => {
                    self.vm.tick(millis);
                }
                Some(Event::Wait(millis)) => return Ok(Some((millis, true))),
                Some(Event::TextDelay { millis, skippable }) => {
                    self.reading = true;
                    return Ok(Some((millis, skippable)));
                }
                Some(_) => {}
                None if self.vm.terminated()
                    || self.in_menu()
                    || self.at_title()
                    || (self.vm.scene().idle_handler("時計").is_some()
                        && self
                            .vm
                            .scene()
                            .layers()
                            .iter()
                            .any(|layer| layer.name == "タイム基準位置")) =>
                {
                    self.reading = false;
                    return Ok(None);
                }
                None => return Err("the chapter script ended".into()),
            }
        }
        let location = self
            .vm
            .instruction_location()
            .map_or_else(String::new, |(page, line)| format!("{page}:{line}: "));
        Err(format!("{location}dialogue instruction limit reached"))
    }

    fn wait_for_reader(&mut self) {
        if self.vm.effect_handler_active() {
            self.reading = true;
            self.reading_choices = false;
            return;
        }
        let layers = self.vm.scene().layers();
        if self.at_title()
            || layers.iter().any(|layer| {
                matches!(layer.name, "ロードシールド" | "タイトル開始")
                    || Self::is_menu_layer(layer.name)
            })
            || self.vm.scene().idle_handler("時計").is_some()
                && layers.iter().any(|layer| layer.name == "タイム基準位置")
        {
            self.reading = false;
            self.reading_choices = false;
        } else {
            self.reading_choices = layers.iter().any(|layer| {
                layer.accepts_click
                    && !layer.on_click.is_empty()
                    && (layer.menu_item.is_some() || !layer.mouse_enter.is_empty())
            });
            self.reading |= self.reading_choices;
        }
    }

    fn in_menu(&self) -> bool {
        self.vm
            .scene()
            .layers()
            .iter()
            .any(|layer| Self::is_menu_layer(layer.name))
    }

    fn is_menu_layer(name: &str) -> bool {
        matches!(
            name,
            "リファレンス背景"
                | "リファレンス背景r"
                | "リファレンス背景rr"
                | "レポート背景"
                | "書簡背景"
                | "書簡背景2"
                | "リファレンス詳細"
                | "ワード背景"
                | "雑談背景"
                | "メモタグ"
        )
    }
}

fn run_initializer(vm: &mut FileVm, page: &str, index: u32) -> Result<(), String> {
    vm.capture_at(page, index)?;
    for _ in 0..10_000 {
        match vm.step().map_err(|stop| stop.to_string())? {
            Some(Event::Return) if vm.call_depth() == 0 => return Ok(()),
            None => break,
            _ => {}
        }
    }
    Err(format!("initializer {page}:{index} did not return"))
}

/// Native QA entry points. Used only when HAZAMA_COVERAGE_SEED names an explicit fixture.
/// Fixtures and saves live under target/port-qa; the original archive remains read only.
#[cfg(windows)]
fn coverage_seed(
    archive: FileArchive,
    save: Option<&Path>,
    path: &Path,
) -> Result<Title, Box<dyn Error>> {
    let seed: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
    let mut t = title_scene(archive, true, save)?;
    let mode = seed["mode"].as_str().unwrap_or("effect");
    if mode == "original-slot" {
        t.vm.enable_live_text();
        let slot = seed["slot"].as_i64().ok_or("QA original slot")? as i32;
        let folder = Path::new(seed["save_dir"].as_str().ok_or("QA save directory")?);
        t.vm.set_save_dir(folder.to_owned());
        t.vm.load_game_slot(slot)?;
        t.vm.use_native_audio();
        t.reading = false;
        t.reading_choices = false;
        t.idle_delay = t.next_page()?;
        return Ok(t);
    }
    if mode == "credits" {
        let visible: Vec<_> =
            t.vm.scene()
                .layers()
                .iter()
                .map(|l| l.name.to_owned())
                .collect();
        for name in visible {
            t.vm.remove_component(&name);
        }
        t.vm.use_native_audio();
        t.vm.capture_at("00000FCF.lsb", 52)?;
        t.vm.enable_live_text();
        t.reading = true;
        t.reading_choices = false;
        t.idle_delay = t.next_page()?;
        return Ok(t);
    }
    if matches!(mode, "document" | "report" | "reference-list") {
        if mode == "report" {
            let mut status = b"Status103".to_vec();
            status.extend(4u32.to_le_bytes());
            for (name, value) in [("rk190", 1i32), ("rk41", 5), ("rk127", 5), ("rk191", 5)] {
                status.push(1);
                status.extend((name.len() as u32).to_le_bytes());
                status.extend(name.as_bytes());
                status.extend(0u32.to_le_bytes());
                status.extend(1u32.to_le_bytes());
                status.extend(value.to_le_bytes());
                status.extend([1, 0, 255, 255, 255, 255, 0]);
            }
            t.vm.load_status_bytes(&status)?;
        }
        let b = t.button("タイトルリファレンス").ok_or("QA reference")?;
        t.run_hover(&b, true)?;
        t.run_click(&b)?;
        for _ in 0..30 {
            t.vm.tick(100);
            if t.resume_ready() {
                t.resume()?;
            }
            t.run_idle()?;
        }
        if mode == "reference-list" {
            return Ok(t);
        }
        if mode == "report" {
            let mut status = b"Status103".to_vec();
            status.extend(1u32.to_le_bytes());
            status.push(4);
            let name = "ID\u{4fdd}\u{5b58}";
            let name = encoding_rs::SHIFT_JIS.encode(name).0;
            status.extend((name.len() as u32).to_le_bytes());
            status.extend(name.as_ref());
            status.extend(0u32.to_le_bytes());
            status.extend(1u32.to_le_bytes());
            status.extend(3u32.to_le_bytes());
            status.extend(b"190");
            status.extend([1, 0, 255, 255, 255, 255, 0]);
            t.vm.load_status_bytes(&status)?;
            let mut delay = t.run_handler("0000001E.lsc:000000D7", "")?;
            for _ in 0..100 {
                let Some((ms, _)) = delay else { break };
                t.vm.tick(ms.max(16));
                delay = t.run_dispatched()?;
            }
            for _ in 0..50 {
                t.vm.tick(100);
                if t.resume_ready() {
                    t.resume()?;
                }
                t.run_idle()?;
            }
            let mut unlimited = b"Status103".to_vec();
            unlimited.extend(1u32.to_le_bytes());
            unlimited.push(3);
            let name = encoding_rs::SHIFT_JIS.encode("\u{7121}\u{5236}\u{9650}").0;
            unlimited.extend((name.len() as u32).to_le_bytes());
            unlimited.extend(name.as_ref());
            unlimited.extend(0u32.to_le_bytes());
            unlimited.extend(1u32.to_le_bytes());
            unlimited.push(1);
            unlimited.extend([1, 0, 255, 255, 255, 255, 0]);
            t.vm.load_status_bytes(&unlimited)?;
            for _ in 0..2 {
                let b = t
                    .button("\u{30ec}\u{30dd}\u{30fc}\u{30c8}\u{30d7}\u{30e9}\u{30b9}")
                    .ok_or("QA report plus")?;
                t.run_hover(&b, true)?;
                let mut delay = t.run_click(&b)?;
                for _ in 0..100 {
                    let Some((ms, _)) = delay else { break };
                    t.vm.tick(ms.max(16));
                    delay = t.run_dispatched()?;
                }
                for _ in 0..30 {
                    t.vm.tick(100);
                    if t.resume_ready() {
                        t.resume()?;
                    }
                    t.run_idle()?;
                }
            }
            t.vm.enable_live_text();
            return Ok(t);
        }
        let b = t.button("19").ok_or("QA document entry")?;
        t.run_hover(&b, true)?;
        t.run_click(&b)?;
        for _ in 0..40 {
            t.vm.tick(100);
            if t.resume_ready() {
                t.resume()?;
            }
            t.run_idle()?;
        }
        if let Some(b) = t.button("リファレンス概要") {
            t.run_hover(&b, true)?;
            t.run_click(&b)?;
            for _ in 0..40 {
                t.vm.tick(100);
                if t.resume_ready() {
                    t.resume()?;
                }
                t.run_idle()?;
            }
        }
        t.vm.enable_live_text();
        return Ok(t);
    }
    if mode == "ura" && seed["unlock_ura"].as_bool() == Some(true) {
        let mut status = b"Status103".to_vec();
        status.extend(1u32.to_le_bytes());
        status.push(1);
        let name = encoding_rs::SHIFT_JIS.encode("裏ルート変数").0;
        status.extend((name.len() as u32).to_le_bytes());
        status.extend(name.as_ref());
        for n in [1u32, 10000, 10000] {
            status.extend(n.to_le_bytes());
        }
        for _ in 0..10000 {
            status.extend(3i32.to_le_bytes());
        }
        status.extend([1, 0, 255, 255, 255, 255, 0]);
        t.vm.load_status_bytes(&status)?;
    }
    if mode == "error_box" {
        let page = seed["page"].as_str().unwrap_or("000000F2.lsb");
        let index = seed["instruction"].as_u64().unwrap_or(69) as u32;
        t.vm.capture_at(page, index)?;
        t.vm.enable_live_text();
        t.reading = true;
        t.idle_delay = if mode == "error_box" {
            t.next_page()?
        } else {
            Some((3000, false))
        };
        return Ok(t);
    }
    if mode == "dictionary" {
        // Select an entry by its opaque data id, preserving the original entry handler.
        let bytes = t.vm.asset("データベース/事典出来事.tsv")?;
        let table = encoding_rs::SHIFT_JIS.decode(&bytes).0;
        let id = seed["entry"].as_u64().unwrap_or(6).to_string();
        let row: Vec<_> = table
            .lines()
            .skip(1)
            .map(|s| s.split('\t').collect::<Vec<_>>())
            .find(|r| r.first() == Some(&id.as_str()))
            .ok_or("QA entry id")?;
        let row: Vec<String> = row.into_iter().map(str::to_owned).collect();
        let b = t.button("タイトル事典").ok_or("dictionary")?;
        t.run_hover(&b, true)?;
        t.run_click(&b)?;
        let mut status = b"Status103".to_vec();
        status.extend(2u32.to_le_bytes());
        let string = |out: &mut Vec<u8>, s: &str| {
            let s = encoding_rs::SHIFT_JIS.encode(s).0;
            out.extend((s.len() as u32).to_le_bytes());
            out.extend(s.as_ref());
        };
        status.push(4);
        string(&mut status, "事典編");
        status.extend(0u32.to_le_bytes());
        status.extend(1u32.to_le_bytes());
        string(&mut status, &row[4]);
        status.extend([1, 0, 255, 255, 255, 255, 0]);
        status.push(3);
        string(&mut status, "出来事解禁");
        for n in [2u32, 1000, 2, 2000] {
            status.extend(n.to_le_bytes());
        }
        status.extend([1; 2000]);
        status.extend([1, 0, 255, 255, 255, 255, 0]);
        t.vm.load_status_bytes(&status)?;
        let b = t.button("事件").ok_or("category")?;
        t.run_hover(&b, true)?;
        t.run_click(&b)?;
        t.run_handler("00001878.lsc:000019B4", &row[8])?;
        t.vm.enable_live_text();
        return Ok(t);
    }
    let b = t.button("タイトル開始").ok_or("start")?;
    t.activate(&b)?;
    t.advance_tutorial()?;
    if let Some(b) = t.button("ロードシールド") {
        t.confirm_tutorial(&b)?;
    }
    if mode == "navigator" {
        t.vm.enable_live_text();
        return Ok(t);
    }
    if mode == "ura" {
        let data = t.vm.asset("データベース/裏ルート.tsv")?;
        let table = encoding_rs::SHIFT_JIS.decode(&data).0;
        let valid: Vec<u32> = table
            .lines()
            .skip(1)
            .filter_map(|s| s.split('\t').nth(2)?.parse().ok())
            .collect();
        let nodes: Vec<_> =
            t.vm.scene()
                .layers()
                .iter()
                .filter(|l| l.accepts_click && l.on_click.is_empty() && !l.mouse_enter.is_empty())
                .map(|l| l.name.to_owned())
                .collect();
        for node in nodes {
            if t.vm.scene().contains(&format!("{node}LOCK")) {
                continue;
            }
            let Some(b) = t.button(&node) else {
                continue;
            };
            t.run_hover(&b, true)?;
            let selected =
                t.vm.variable_debug("選択シナリオ")
                    .unwrap_or_default()
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect::<String>()
                    .parse::<u32>()
                    .unwrap_or(0);
            if valid.contains(&selected) {
                let b = t.button("s").ok_or("QA node shield")?;
                let area =
                    t.vm.scene()
                        .layers()
                        .iter()
                        .find(|l| l.name == b.name)
                        .map(|l| l.clip)
                        .ok_or("QA node bounds")?;
                if let Some((name, handler)) =
                    t.vm.scene().right_up_handler_at(area.x + 1, area.y + 1)
                {
                    t.run_handler(&handler, &name)?;
                } else {
                    t.run_click(&b)?;
                }
                if t.button("裏ルートボタン").is_some() {
                    t.vm.enable_live_text();
                    return Ok(t);
                }
            }
            t.run_hover(&b, false)?;
        }
        return Err("QA ura node unavailable".into());
    }
    let b = t
        .button("四月病")
        .or_else(|| {
            let bounds =
                t.vm.scene()
                    .layers()
                    .iter()
                    .find(|l| l.name.ends_with("New"))
                    .map(|l| l.bounds)?;
            t.button_at(bounds.x + 20, bounds.y + 25)
        })
        .ok_or("QA chapter")?;
    t.run_hover(&b, true)?;
    let b = t.button("s").ok_or("QA node")?;
    t.run_click(&b)?;
    let b = t.button("開始").ok_or("start")?;
    t.run_hover(&b, true)?;
    let b = t.button("開始s").ok_or("focused start")?;
    t.run_click(&b)?;
    for _ in 0..3 {
        t.vm.tick(100);
        t.run_idle()?;
        t.vm.end_input_frame();
    }
    // The imported save can open on a different arc. Follow its original hidden
    // pauses to a visible message before installing an explicit audit fixture.
    for _ in 0..100 {
        if t.vm
            .scene()
            .layers()
            .iter()
            .any(|l| l.kind == hazama_livemaker::scene::Kind::Message && !l.text.is_empty())
        {
            break;
        }
        if let Some((ms, _)) = t.next_page()? {
            t.vm.tick(ms.max(17));
        }
        t.run_idle()?;
        t.vm.end_input_frame();
    }
    t.vm.enable_live_text();
    if mode == "exit" {
        t.vm.capture_at(
            seed["page"].as_str().ok_or("QA page")?,
            seed["instruction"].as_u64().ok_or("QA instruction")? as u32,
        )?;
        t.reading = true;
        t.idle_delay = Some((3000, false));
        return Ok(t);
    }
    if mode == "effect" {
        let page = seed["page"].as_str().ok_or("QA page")?;
        let instruction = seed["instruction"].as_u64().ok_or("QA instruction")? as u32;
        let token = seed["token"].as_u64().ok_or("QA token")? as usize;
        t.vm.capture_text_at(page, instruction, token)?;
        t.reading = true;
        t.reading_choices = false;
        t.idle_delay = t.next_page()?;
    }
    Ok(t)
}

fn title_scene(
    archive: FileArchive,
    audio: bool,
    save: Option<&Path>,
) -> Result<Title, Box<dyn Error>> {
    title_scene_playback(archive, audio, save, false)
}

fn title_scene_playback(
    archive: FileArchive,
    audio: bool,
    save: Option<&Path>,
    live: bool,
) -> Result<Title, Box<dyn Error>> {
    title_scene_entry(archive, audio, save, live, false)
}

#[cfg(windows)]
fn title_scene_launch(
    archive: FileArchive,
    audio: bool,
    save: Option<&Path>,
) -> Result<Title, Box<dyn Error>> {
    title_scene_entry(archive, audio, save, true, true)
}

fn configure_renderer(vm: &mut FileVm, audio: bool) -> Result<(), Box<dyn Error>> {
    match preview::preview_font() {
        Ok(font) => vm.set_caption_font(font),
        Err(error) if audio => return Err(error),
        Err(_) => {}
    }
    for (family, font) in preview::named_fonts() {
        vm.set_font_face(family, font.clone());
    }
    vm.set_capture_renderer(|scene| {
        let rgb = preview::compose(scene, None, false).map_err(|e| e.to_string())?;
        let (width, height) = scene.size();
        Ok(hazama_livemaker::gal::Bitmap {
            width: width as usize,
            height: height as usize,
            rgba: rgb
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            opaque: true,
            hd: None,
        })
    });
    Ok(())
}

fn title_scene_entry(
    archive: FileArchive,
    audio: bool,
    save: Option<&Path>,
    live: bool,
    include_logo: bool,
) -> Result<Title, Box<dyn Error>> {
    // This edition enters the title menu here after the intro and first-run dialogs.
    const TITLE_PAGE: &str = "000000F2.lsb";
    const LOGO_ENTRY: u32 = 603;
    const MENU_ENTRY: u32 = 89;
    let (mut vm, _) = Vm::boot_project(archive)?;
    configure_renderer(&mut vm, audio)?;
    for _ in 0..10_000 {
        if vm.step().map_err(|stop| stop.to_string())?
            == Some(Event::Jump("0000001C.lsb".into(), 0))
        {
            // Apply the new-game defaults before entering the post-intro title screen.
            run_initializer(&mut vm, "0000001C.lsb", 7474)?;
            vm.capture_at(TITLE_PAGE, 287)?;
            for _ in 287..294 {
                vm.step().map_err(|stop| stop.to_string())?;
            }
            // Skipping the intro also skips the project's database and array setup.
            // Run the original initializer before restoring the player's variables.
            run_initializer(&mut vm, "00001F85.lsb", 3)?;
            if let Some(path) = save {
                // Either the port's own Status103 file or an original VFF save.dat.
                let bytes =
                    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
                if bytes.starts_with(b"Status103") {
                    vm.load_status_bytes(&bytes)
                } else {
                    vm.load_status(Archive::open(path)?)
                }
                .map_err(|error| format!("{}: {error}", path.display()))?;
                // Run the post-clear launch hook (000000F2.lsb:616-627) when progress == 150.
                if vm.variable_debug("全体進行").as_deref() == Some("Integer(150)") {
                    vm.capture_at(TITLE_PAGE, 591)?;
                    for _ in 0..32 {
                        if vm.instruction_location() == Some((TITLE_PAGE, 640)) {
                            break;
                        }
                        if vm.step().map_err(|stop| stop.to_string())?.is_none() {
                            break;
                        }
                    }
                }
            }
            let start_entry = if include_logo
                && vm.variable_debug("初回起動チェック").as_deref() == Some("Flag(1)")
                && vm.variable_debug("全部了承").as_deref() == Some("Flag(1)")
            {
                LOGO_ENTRY
            } else {
                MENU_ENTRY
            };
            vm.capture_at(TITLE_PAGE, start_entry)?;
            if live {
                vm.enable_live_text();
            }
            if audio {
                vm.enable_audio();
            }
            for _ in 0..512 {
                let event = vm.step().map_err(|stop| stop.to_string())?;
                let layers = vm.scene().layers();
                // The final wait holds the completed title menu on screen.
                if event == Some(Event::Wait(0))
                    && (live
                        || layers
                            .iter()
                            .any(|layer| layer.kind == hazama_livemaker::scene::Kind::Caption))
                {
                    layers
                        .iter()
                        .rev()
                        .find(|layer| layer.kind == hazama_livemaker::scene::Kind::Movie)
                        .ok_or("title script did not create a video background")?;
                    return Ok(Title {
                        vm,
                        reading: false,
                        reading_choices: false,
                        idle_delay: None,
                    });
                }
                if event.is_none() {
                    break;
                }
            }
            return Err("title script ended before drawing its menu".into());
        }
    }
    Err("title initialization instruction limit reached".into())
}

fn print_text(mut archive: FileArchive, page: &str) -> Result<(), Box<dyn Error>> {
    let script = Script::parse(&archive.read(page)?)?;
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    for command in script.commands {
        for argument in command.arguments {
            if let Argument::Novel(raw) = argument {
                let text = NovelText::parse(&raw)?.literal_text();
                if !text.trim().is_empty() {
                    writeln!(output, "[{}]\n{text}", command.line)?;
                }
            }
        }
    }
    Ok(())
}
