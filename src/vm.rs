//! Execution of the startup subset and its platform-neutral scene.
use crate::archive::{Archive, normalize};
use crate::cinema::Cinema;
use crate::database::Database;
use crate::menu::{Menu, MenuItem};
use crate::novel::{NovelText, Token};
use crate::project::Project;
use crate::read::cp932;
use crate::scene::{self, Component, Easing, Kind, Scene};
use crate::script::{Argument, Command, Expression, Operand, Script, Target};
use crate::value::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::{self, Read, Seek, Write};

mod pan;
pub use pan::PanSurface;

const MAX_CALL_DEPTH: usize = 128;
type CaptureRenderer = fn(&Scene) -> Result<crate::gal::Bitmap, String>;
type FadeRenderer = fn(&Scene, f32) -> Result<crate::gal::Bitmap, String>;
pub const GAME_ENTRY: &str = "ゲームメイン.lsb";

#[derive(Debug)]
pub struct Stop {
    pub page: String,
    pub line: u32,
    pub command: &'static str,
    pub reason: String,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{} {}: {}",
            self.page, self.line, self.command, self.reason
        )
    }
}

impl std::error::Error for Stop {}

#[derive(Debug, PartialEq)]
pub enum Event {
    Call(String, u32, usize),
    Jump(String, u32),
    Return,
    Wait(u32),
    Created(Kind, String),
    Reset(String, u32),
    Page,
    TextDelay { millis: u32, skippable: bool },
    Advance,
}

#[derive(Debug)]
pub enum AudioEvent {
    Restore {
        track: String,
        path: String,
        looping: bool,
        volume: i32,
        position: u32,
        paused: bool,
    },
    Rename {
        track: String,
        name: String,
    },
    Play {
        track: String,
        path: String,
        looping: bool,
        volume: i32,
        delay: u32,
        paused: bool,
    },
    Pause {
        track: String,
        paused: bool,
    },
    Stop {
        track: String,
        millis: u32,
    },
    Volume {
        track: String,
        value: i32,
        millis: u32,
    },
}

enum TextFlow {
    Continue,
    Clear,
    Page,
    Delay { millis: u32, skippable: bool },
}

#[derive(Clone)]
struct Position {
    page: String,
    index: usize,
    branches: Vec<(u32, bool)>,
    parameters: Vec<Value>,
    locals: HashMap<String, Value>,
    sender: String,
    /// This frame yielded inside a polling loop or conditional Wait and resumes after events.
    spinning: bool,
    /// Marks the entry frame of an event handler pushed by `dispatch`.
    event_root: bool,
    /// Caller variable receiving `@Result` when this `Call` frame returns.
    result_target: Option<String>,
    /// Menu to delete automatically when this `ON_SELECT` handler returns.
    close_menu: Option<String>,
    /// Active TpWord playback owned by this frame so dispatched UI events don't advance story text.
    text: Option<TextPlayback>,
}

type VariableStack = Vec<Vec<(String, Option<Value>)>>;

enum SlotRequest {
    Save {
        slot: i32,
        caption: String,
        after_load: Option<Target>,
    },
    Load(i32),
}

#[derive(Clone)]
struct SaveSlot {
    page: String,
    index: u32,
    /// The saving frame moved to the resume label, and the call stack under it. LiveMaker
    /// resumes inside the saved context: the resume code ends with `Exit` into the caller,
    /// e.g. the paused text page of the chapter.
    frame: Option<Position>,
    returns: Vec<Position>,
    variables: HashMap<String, Value>,
    database: Database,
    scene: Scene,
    sounds: Vec<String>,
    var_stack: VariableStack,
    clock: Option<u32>,
    blocked_ms: u32,
}

pub struct Vm<R> {
    archive: Archive<R>,
    scripts: HashMap<String, Script>,
    variables: HashMap<String, Value>,
    returns: Vec<Position>,
    current: Option<Position>,
    scene: Scene,
    still: bool,
    database: Database,
    session_saves: HashMap<i32, SaveSlot>,
    pending_slot: Option<SlotRequest>,
    save_captions: HashMap<i32, String>,
    original_slots: HashMap<i32, Vec<u8>>,
    var_stack: VariableStack,
    mem_files: HashSet<String>,
    snapshots: HashMap<String, crate::gal::Bitmap>,
    capture_renderer: Option<CaptureRenderer>,
    fade_renderer: Option<(FadeRenderer, f32)>,
    temp: Option<String>,
    random: u32,
    elapsed_ms: u32,
    blocked_until: u32,
    live_text: bool,
    idle_event: bool,
    audio: Option<Vec<AudioEvent>>,
    native_audio: bool,
    sounds: Vec<String>,
    /// While back-edges since the last yield. A modal loop polls a flag set by event handlers.
    loop_turns: u32,
    /// Status (scope 3) variables and project settings, in save order.
    status_names: Vec<String>,
    read_marks: crate::save::ReadMarks,
    /// The port's own save folder: GameSave slots are written there as `slotN.dat`.
    save_dir: Option<std::path::PathBuf>,
    /// Last cursor position in 960×540 game coordinates for `@MouseX`/`@MouseY`.
    mouse: (i32, i32),
    /// Currently pressed mouse buttons `(left, right)` for `@LPush`/`@RPush`.
    mouse_buttons: (bool, bool),
    /// Currently pressed virtual-key codes for `@KeyPush[vk]`.
    keys_down: HashSet<i32>,
    /// One-shot inputs since the last input frame: `@KeyClick[vk]` (vk), `@KeyRepeat[vk]`
    /// (`KEY_REPEAT + vk`), `@LClick`, `@RClick`, `@WheelUp`, `@WheelDown` (negative codes).
    clicks: HashSet<i32>,
    /// Codes hidden from the handler that runs now (the port already acted on them).
    click_mask: HashSet<i32>,
    suppressed_keys: HashSet<i32>,
    active_component: String,
    /// True after a `Terminate` opcode cleanly ended the game.
    terminated: bool,
    exit_script: String,
    termination_requested: bool,
}

// HZLMSLOT1 stores per-frame state in locals. Keep the evaluated flag
// there so restoring a dynamic Hist expression never runs script code.
const SAVED_HIST: &str = "\u{1}text_hist";

fn original_hist(command: &Command) -> bool {
    // All TextIns flags in this edition are literal. Older saves and native
    // imports do not have a snapshot of the evaluated expression.
    let Some(Argument::Expression(expr)) = command.arguments.get(2) else {
        return true;
    };
    !matches!(expr.as_slice(), [op] if op.operator == 1
        && matches!(op.operands.as_slice(), [Operand::Integer(0) | Operand::Flag(0)]))
}

#[derive(Clone)]
struct TextPlayback {
    target: String,
    tokens: std::sync::Arc<[Token]>,
    timings: std::sync::Arc<[i32]>,
    cursor: usize,
    text: String,
    history_len: usize,
    history_enabled: bool,
    /// Time still needed to show the current run before its next inline event.
    /// Restored saves already include the visible text.
    pending_ms: u32,
    clear: bool,
    line: u32,
    phase: TextPhase,
}

#[derive(Clone, Copy)]
enum TextPhase {
    Start,
    Playing,
    /// Yield the click wait after its handler returns; a trailing break also ends playback.
    Page {
        finished: bool,
    },
    Finished,
}

impl TextPlayback {
    fn waiting_for_input(&self) -> bool {
        self.cursor > 0 && matches!(self.phase, TextPhase::Start | TextPhase::Finished)
    }

    fn restore_wait(&mut self) {
        // A running reader has already yielded Page. A GameLoad resumes the
        // saved handler and steps the VM again before the first user click.
        // Yield that same wait once, without replaying text, audio or marks.
        if self.waiting_for_input() {
            self.phase = TextPhase::Page {
                finished: matches!(self.phase, TextPhase::Finished),
            };
        }
    }
}

fn text_ordinal(text: &TextPlayback) -> u32 {
    text.tokens[..text.cursor]
        .iter()
        .filter(|token| match token {
            Token::Break(1 | 3) => true,
            Token::Event(e) => e.trim_matches('\u{1}').lines().next() == Some("PAUSE"),
            _ => false,
        })
        .count() as u32
}

/// LiveMaker scales a positive TpWord duration by PR_TEXTSPEED in 1/256 units.
/// At 128 a run of 16 normal (50) characters takes 400 ms, at 256 it takes 800.
pub fn char_delay_ms(text_delay: i32, speed: i32) -> u32 {
    if speed < 0 {
        // Negative TpWord speed = fixed per-character delay in ms, independent of user setting.
        speed.unsigned_abs()
    } else if text_delay <= 0 || speed == 0 {
        0
    } else {
        ((text_delay as u64 * speed as u64) / 256).min(u32::MAX as u64) as u32
    }
}

fn scripted_text_event(event: &str) -> bool {
    let mut fields = event.trim_matches('\u{1}').lines();
    match fields.next().unwrap_or("") {
        "" | "PAUSE" | "TEXTCLEAR" => false,
        // A zero-duration word delay has no polling interval. The LSB Wait opcode's
        // zero-duration form is also used for unbounded conditional waits.
        "WAIT" => {
            fields
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(0)
                > 0
        }
        _ => true,
    }
}

enum TextHandler {
    PlayStart,
    Playing,
    NotifyPause,
    PlayEnd,
    NotifyEvent(String),
}

enum TextStep {
    Handler(TextHandler),
    Yield(Event),
    Finished,
}

impl<R: Read + Seek> Vm<R> {
    pub fn boot(archive: Archive<R>, page: &str) -> io::Result<Self> {
        Self::start(archive, Some(page)).map(|(vm, _)| vm)
    }

    pub fn boot_project(archive: Archive<R>) -> io::Result<(Self, String)> {
        Self::start(archive, None)
    }

    fn start(mut archive: Archive<R>, page: Option<&str>) -> io::Result<(Self, String)> {
        let project = match archive.read("live.lpb") {
            Ok(bytes) => Project::parse(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Project {
                width: 960,
                height: 540,
                entry: GAME_ENTRY.into(),
                exit: String::new(),
                globals: HashMap::new(),
            },
            Err(error) => return Err(error),
        };
        let page = normalize(page.unwrap_or(&project.entry));
        let script = Script::parse(&archive.read(&page)?)?;
        let vm = Self {
            archive,
            scripts: HashMap::from([(page.clone(), script)]),
            variables: project.globals,
            returns: Vec::new(),
            current: Some(Position {
                page: page.clone(),
                index: 0,
                branches: Vec::new(),
                parameters: Vec::new(),
                locals: HashMap::new(),
                sender: String::new(),
                spinning: false,
                event_root: false,
                result_target: None,
                close_menu: None,
                text: None,
            }),
            scene: Scene::new(project.width, project.height),
            still: false,
            database: Database::default(),
            session_saves: HashMap::new(),
            pending_slot: None,
            save_captions: HashMap::new(),
            original_slots: HashMap::new(),
            var_stack: Vec::new(),
            mem_files: HashSet::new(),
            snapshots: HashMap::new(),
            capture_renderer: None,
            fade_renderer: None,
            temp: None,
            random: 0x5026_965b,
            elapsed_ms: 0,
            blocked_until: 0,
            live_text: false,
            idle_event: false,
            audio: None,
            native_audio: false,
            sounds: Vec::new(),
            loop_turns: 0,
            status_names: Vec::new(),
            read_marks: crate::save::ReadMarks::default(),
            save_dir: None,
            mouse: (0, 0),
            mouse_buttons: (false, false),
            keys_down: HashSet::new(),
            clicks: HashSet::new(),
            click_mask: HashSet::new(),
            suppressed_keys: HashSet::new(),
            active_component: String::new(),
            terminated: false,
            exit_script: project.exit,
            termination_requested: false,
        };
        let mut vm = vm;
        // Project settings (Status*) are saved with the status variables.
        let mut settings: Vec<_> = vm
            .variables
            .keys()
            .filter(|name| !name.starts_with('@'))
            .cloned()
            .collect();
        settings.sort();
        for name in settings {
            vm.mark_status(&name);
        }
        Ok((vm, page))
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn set_mouse(&mut self, x: i32, y: i32) {
        self.mouse = (x, y);
    }

    pub fn mouse_position(&self) -> (i32, i32) {
        self.mouse
    }

    /// Text-entry focus suppresses the reading shortcuts that require @ActiveCompo == "".
    pub fn focus_at(&mut self, x: i32, y: i32) {
        self.active_component = self
            .scene
            .layers()
            .iter()
            .rev()
            .find(|l| l.kind == Kind::Memo && l.accepts_click && l.clip.contains(x, y))
            .map_or_else(String::new, |l| l.name.to_owned());
    }

    pub fn text_entry(&self) -> Option<(&str, &str)> {
        self.scene.text_entry(&self.active_component)
    }

    pub fn set_mouse_button(&mut self, left: bool, down: bool) {
        if std::env::var_os("HAZAMA_TRACE_REPORT").is_some() {
            let detail = "\u{30ea}\u{30d5}\u{30a1}\u{30ec}\u{30f3}\u{30b9}\u{8a73}\u{7d30}";
            eprintln!(
                "REPORT mouse={:?} left={left} down={down} scroll={:?} rk190={:?} rk193={:?}",
                self.mouse,
                self.scene.get(detail, 15, None),
                self.variables.get("rk190"),
                self.variables.get("rk193")
            );
            for i in 0..3 {
                let name = format!("\u{30ec}\u{30dd}\u{30fc}\u{30c8}{i}");
                eprintln!(
                    "REPORT piece={i} props={:?}",
                    [4, 5, 81].map(|key| self.scene.get(&name, key, None))
                );
            }
        }
        if left {
            self.mouse_buttons.0 = down;
        } else {
            self.mouse_buttons.1 = down;
        }
    }

    pub fn set_key(&mut self, vk: i32, down: bool) {
        if down {
            self.keys_down.insert(vk);
        } else {
            self.keys_down.remove(&vk);
            self.suppressed_keys.remove(&vk);
        }
    }

    /// True while a key press was already used by a modal script (e.g. Esc closing a menu).
    pub fn key_suppressed(&self, vk: i32) -> bool {
        self.suppressed_keys.contains(&vk)
    }

    pub fn suppress_key_until_release(&mut self, vk: i32) {
        if self.keys_down.contains(&vk) {
            self.suppressed_keys.insert(vk);
        }
    }

    pub fn clear_inputs(&mut self) {
        self.mouse_buttons = (false, false);
        self.keys_down.clear();
        self.clicks.clear();
        self.suppressed_keys.clear();
    }

    /// Record a one-shot input (`CLICK_*`, a virtual-key code, or `KEY_REPEAT + vk`) that
    /// `@LClick`/`@KeyClick[vk]`/... report until [`Self::end_input_frame`].
    pub fn click(&mut self, code: i32) {
        self.clicks.insert(code);
    }

    pub fn consume_click(&mut self, code: i32) {
        self.clicks.remove(&code);
    }

    pub fn clicked(&self, code: i32) -> bool {
        self.clicks.contains(&code)
            && !self.click_mask.contains(&code)
            && !self.suppressed_keys.contains(&code)
    }

    /// Hide codes from the handlers run until the mask is reset (empty slice resets it).
    pub fn set_click_mask(&mut self, codes: &[i32]) {
        self.click_mask = codes.iter().copied().collect();
    }

    /// Forget one-shot inputs once the scripts had a frame to see them.
    pub fn end_input_frame(&mut self) {
        self.clicks.clear();
    }

    /// True after the script explicitly ended the program via `Terminate`.
    pub fn terminated(&self) -> bool {
        self.terminated
    }

    /// Execute the project's close hook before reporting a clean termination.
    pub fn request_termination(&mut self) -> Result<(), String> {
        if self.termination_requested || self.terminated {
            return Ok(());
        }
        let destination = if self.exit_script.is_empty() {
            None
        } else {
            Some(self.resolve_handler(&self.exit_script.clone())?)
        };
        self.returns.clear();
        self.current = destination;
        self.termination_requested = true;
        self.terminated = self.current.is_none();
        Ok(())
    }

    pub fn fullscreen(&self) -> bool {
        self.variables
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("@FullScr"))
            .is_some_and(|(_, value)| value.number().unwrap_or(0) != 0)
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        let key = self
            .variables
            .keys()
            .find(|name| name.eq_ignore_ascii_case("@FullScr"))
            .cloned()
            .unwrap_or_else(|| "@FullScr".into());
        self.variables
            .insert(key, Value::Flag(u8::from(fullscreen)));
        self.variables.insert(
            "ステータスフルスクリーン".into(),
            Value::Integer(i32::from(fullscreen)),
        );
    }

    pub fn sound_on(&self) -> bool {
        self.variables
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("@SoundON"))
            .is_none_or(|(_, value)| value.number().unwrap_or(1) != 0)
    }

    pub fn set_menu_hover(&mut self, name: &str, index: Option<usize>) {
        self.scene.set_menu_hover(name, index);
    }

    pub fn menu_auto_close(&self, name: &str) -> bool {
        self.scene.menu_auto_close(name)
    }

    pub fn close_menu(&mut self, name: &str) {
        self.scene.delete(name);
    }

    pub fn remove_component(&mut self, name: &str) {
        self.scene.delete(name);
    }

    pub fn slider_input_at(&mut self, x: i32, y: i32) -> Result<Option<bool>, String> {
        let Some((name, handler, value)) = self.scene.slider_input_at(x, y) else {
            return Ok(None);
        };
        if !handler.is_empty() {
            self.dispatch(&handler, &name)?;
            if let Some(position) = self.current.as_mut() {
                position.parameters = vec![Value::Text(value.to_string())];
            }
        }
        Ok(Some(!handler.is_empty()))
    }

    /// Update a component's text property (e.g. keyboard entry into an `EditNew` control).
    pub fn set_component_text(&mut self, name: &str, text: String) -> Result<(), String> {
        self.scene.set(name, scene::TEXT, Value::Text(text))
    }

    /// The flow is parked in a polling loop and should be stepped again after events or ticks.
    pub fn spinning(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|position| position.spinning)
    }

    pub fn effect_handler_active(&self) -> bool {
        self.current
            .iter()
            .chain(self.returns.iter())
            .any(|p| p.locals.contains_key("\u{1}text_effect"))
    }

    pub fn current_effect_handler(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|p| p.locals.contains_key("\u{1}text_effect"))
    }

    fn waiting_for_media(&self, position: &Position) -> bool {
        position
            .locals
            .get("\u{1}media_wait")
            .and_then(|v| v.as_text().ok())
            .is_some_and(|name| self.scene.media_stopping(name))
    }

    pub fn events_blocked(&self) -> bool {
        self.elapsed_ms < self.blocked_until
            || self.current.iter().chain(&self.returns).any(|p| {
                p.locals.contains_key("\u{1}media_block")
                    && self.waiting_for_media(p)
                    && p.locals
                        .get("\u{1}wake")
                        .and_then(|v| v.number().ok())
                        .is_some_and(|end| self.elapsed_ms < end as u32)
            })
    }

    pub fn user_events_blocked(&self) -> bool {
        self.events_blocked() && !self.idle_event
    }

    /// Call depth of the innermost active dispatched event handler, or 0 for the main flow.
    pub fn event_base_depth(&self) -> usize {
        if self
            .current
            .as_ref()
            .is_some_and(|position| position.event_root)
        {
            self.returns.len()
        } else {
            self.returns
                .iter()
                .rposition(|position| position.event_root)
                .unwrap_or(0)
        }
    }

    /// EditNew routes control keys through OnNotify (not the screen OnKeyDown).
    /// The script reads the decimal virtual key and current text from @ParamStr.
    pub fn dispatch_edit_key(&mut self, key: i32) -> Result<bool, String> {
        let Some((name, text)) = self.text_entry() else {
            return Ok(false);
        };
        let Value::Text(handler) = self.scene.get(name, 0x22, None) else {
            return Ok(false);
        };
        if handler.is_empty() || self.user_events_blocked() {
            return Ok(false);
        }
        let (sender, value) = (name.to_owned(), text.to_owned());
        self.dispatch(&handler, &sender)?;
        if let Some(position) = self.current.as_mut() {
            position.parameters = vec![Value::Text(key.to_string()), Value::Text(value)];
        }
        Ok(true)
    }

    /// Run a menu item's event: @ParamStr[0] is the item name, [1] its index.
    pub fn dispatch_menu(&mut self, handler: &str, menu: &str, item: usize) -> Result<(), String> {
        let name = self
            .scene
            .menu_item_name(menu, item)
            .ok_or_else(|| format!("{menu:?} has no menu item {item}"))?
            .to_owned();
        self.dispatch(handler, menu)?;
        if let Some(position) = self.current.as_mut() {
            position.parameters = vec![
                Value::Text(name),
                Value::Integer(i32::try_from(item).map_err(|_| "menu item index overflow")?),
            ];
        }
        Ok(())
    }

    /// Run a menu item's `ON_SELECT` handler, auto-closing the menu when the handler returns.
    pub fn dispatch_menu_select(
        &mut self,
        handler: &str,
        menu: &str,
        item: usize,
    ) -> Result<(), String> {
        let auto_close = self.scene.menu_auto_close(menu);
        self.dispatch_menu(handler, menu, item)?;
        if auto_close && let Some(position) = self.current.as_mut() {
            position.close_menu = Some(menu.to_owned());
        }
        Ok(())
    }

    pub fn set_caption_font(&mut self, font: ab_glyph::FontArc) {
        self.scene.set_caption_font(font);
    }

    pub fn set_capture_renderer(&mut self, renderer: CaptureRenderer) {
        self.capture_renderer = Some(renderer);
    }

    /// Full-screen crossfades can use the host resolution. Save thumbnails,
    /// script captures and spatial wipes keep their original coordinates.
    pub fn set_fade_renderer(&mut self, renderer: FadeRenderer, scale: f32) {
        self.fade_renderer = Some((renderer, scale));
    }

    pub fn set_movie_frame(&mut self, source: &str, frame: &std::sync::Arc<crate::gal::Bitmap>) {
        self.scene.set_movie_frame(source, frame);
    }

    pub fn set_font_face(&mut self, family: &str, font: ab_glyph::FontArc) {
        self.scene.set_font_face(family, font);
    }

    pub fn asset(&mut self, path: &str) -> io::Result<Vec<u8>> {
        self.archive.read(path)
    }

    pub fn load_status(&mut self, mut save: Archive<impl Read + Seek>) -> io::Result<()> {
        self.load_status_bytes(&save.read("STATUSSAVEDATA")?)?;
        let slots: Vec<_> = save
            .entries()
            .iter()
            .filter_map(|entry| {
                entry
                    .name
                    .strip_prefix("GAMESAVEDATA")
                    .and_then(|n| n.parse::<i32>().ok())
                    .map(|slot| (slot, entry.name.clone()))
            })
            .collect();
        for (slot, name) in slots {
            self.original_slots.insert(slot, save.read(&name)?);
        }
        Ok(())
    }

    /// Import a Status103 table: the original save's or the port's own `status.dat`.
    pub fn load_status_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        let status = crate::save::parse(bytes)?;
        self.read_marks = crate::save::ReadMarks::parse(&status.tail)?;
        for (name, value) in status.variables {
            self.mark_status(&name);
            self.variables.insert(name, value);
        }
        Ok(())
    }

    /// The current status table in the original layout, for the port's own save file.
    pub fn status_bytes(&self) -> Vec<u8> {
        crate::save::encode(
            self.status_names
                .iter()
                .filter_map(|name| Some((name.as_str(), self.variables.get(name)?))),
            &self.read_marks.encode(),
        )
    }

    /// Keep GameSave slots in this folder and load them from it after a restart.
    pub fn set_save_dir(&mut self, dir: std::path::PathBuf) {
        let imported = dir.join("album-status-imported");
        if !imported.exists()
            && let Ok(bytes) = std::fs::read(dir.join("album-import.dat"))
            && let Ok(status) = crate::save::parse(&bytes)
        {
            let vacant: Vec<_> = status
                .variables
                .iter()
                .find(|(name, _)| name == "アルバム存在")
                .and_then(|(_, value)| {
                    if let Value::Array(flags) = value {
                        Some(flags)
                    } else {
                        None
                    }
                })
                .map(|flags| {
                    flags
                        .iter()
                        .enumerate()
                        .filter_map(|(index, flag)| {
                            let occupied = match self.variables.get("アルバム存在") {
                                Some(Value::Array(current)) => current
                                    .get(index)
                                    .is_some_and(|v| v.number().unwrap_or(0) != 0),
                                _ => false,
                            };
                            (flag.number().unwrap_or(0) != 0 && !occupied).then_some(index)
                        })
                        .collect()
                })
                .unwrap_or_default();
            for (name, value) in status.variables {
                if ["アルバム配列", "アルバム存在", "アルバム情報", "タグ"].contains(&name.as_str())
                {
                    self.mark_status(&name);
                    match self.variables.get_mut(&name) {
                        Some(current) => merge_album_slots(current, &value, &vacant),
                        None => {
                            self.variables.insert(name, value);
                        }
                    }
                }
            }
            // Persist the imported metadata before recording completion, including
            // when the user leaves without changing any other progress variables.
            if crate::save::replace_port_file(&dir.join("status.dat"), &self.status_bytes()).is_ok()
            {
                let _ = std::fs::write(imported, b"1");
            }
        }
        if let Ok(files) = std::fs::read_dir(dir.join("SS")) {
            for entry in files.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let bitmap = std::fs::read(&path).and_then(|bytes| decode_screenshot(&bytes));
                if let Ok(bitmap) = bitmap {
                    for key in [format!("SS\\{name}"), format!("SS/{name}")] {
                        self.mem_files.insert(key.clone());
                        self.snapshots.insert(key, bitmap.clone());
                    }
                }
            }
        }
        if let Ok(files) = std::fs::read_dir(&dir) {
            for entry in files.flatten() {
                let path = entry.path();
                if let Some(name) = path.file_name().and_then(|s| s.to_str())
                    && let Some(slot) = name
                        .strip_prefix("slot")
                        .and_then(|s| s.strip_suffix(".cap"))
                        .and_then(|s| s.parse::<i32>().ok())
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    self.save_captions.insert(slot, text);
                }
            }
        }
        if let Ok(files) = std::fs::read_dir(dir.join("thumbs")) {
            for entry in files.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(stem) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let orig_name = stem.strip_suffix(".png").unwrap_or(stem);
                if let Ok(bitmap) = std::fs::read(&path).and_then(|bytes| decode_screenshot(&bytes))
                {
                    let key = format!("save:{orig_name}");
                    self.mem_files.insert(key.clone());
                    self.snapshots.insert(key, bitmap);
                }
            }
        }
        self.save_dir = Some(dir);
    }

    /// Only write the port's own status table, never the imported game archive.
    pub fn write_port_status(&self, bytes: &[u8]) -> io::Result<()> {
        let dir = self
            .save_dir
            .as_ref()
            .ok_or_else(|| crate::read::invalid("no save directory"))?;
        // A GameSave and the host's periodic status flush can cover the
        // same changes. Keep the last *different* version in backups.
        let path = dir.join("status.dat");
        if std::fs::read(&path).is_ok_and(|previous| previous == bytes) {
            return Ok(());
        }
        crate::save::replace_port_file(&path, bytes)
    }

    fn slot_path(&self, slot: i32) -> Option<std::path::PathBuf> {
        Some(self.save_dir.as_ref()?.join(format!("slot{slot}.dat")))
    }

    fn write_slot(&self, slot: i32, saved: &SaveSlot) -> io::Result<()> {
        let Some(path) = self.slot_path(slot) else {
            return Ok(());
        };
        let mut w = crate::persist::Writer::default();
        w.bytes.extend_from_slice(SLOT_MAGIC);
        w.str(&saved.page);
        w.u32(saved.index);
        let mut names: Vec<_> = saved.variables.keys().collect();
        names.sort();
        w.len(names.len());
        for name in names {
            w.str(name);
            w.value(&saved.variables[name]);
        }
        saved.database.encode(&mut w);
        saved.scene.encode(&mut w);
        w.bool(saved.frame.is_some());
        if let Some(frame) = &saved.frame {
            self.encode_position(&mut w, frame);
        }
        w.len(saved.returns.len());
        for frame in &saved.returns {
            self.encode_position(&mut w, frame);
        }
        w.len(saved.sounds.len());
        for sound in &saved.sounds {
            w.str(sound);
        }
        // Older HZLMSLOT1 readers stop after the sound names. Keep this
        // optional tail separate from their fixed-width position records.
        if let Some(clock) = saved.clock {
            w.bytes.extend_from_slice(SLOT_STATE);
            w.u32(clock);
            w.u32(saved.blocked_ms);
            w.len(saved.var_stack.len());
            for group in &saved.var_stack {
                w.len(group.len());
                for (name, value) in group {
                    w.str(name);
                    w.bool(value.is_some());
                    if let Some(value) = value {
                        w.value(value);
                    }
                }
            }
        }
        crate::save::replace_port_file(&path, &w.bytes)
    }

    fn read_slot(&mut self, slot: i32) -> io::Result<Option<SaveSlot>> {
        let Some(path) = self.slot_path(slot) else {
            return self.read_original_slot(slot);
        };
        // If the player saved more recently in the original game, prefer that slot over an older port copy.
        if let Some(dir) = self.save_dir.as_ref().and_then(|dir| dir.parent())
            && let Ok(config) = std::fs::read_to_string(dir.join("save-path.txt"))
        {
            let orig = dir.join(config.trim_start_matches('\u{feff}').trim());
            let orig_mtime = std::fs::metadata(&orig).and_then(|m| m.modified()).ok();
            let own_mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if orig_mtime.is_some()
                && own_mtime.is_some_and(|own| orig_mtime.unwrap() > own)
                && let Some(slot) = self.read_original_slot(slot)?
            {
                return Ok(Some(slot));
            }
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return self.read_original_slot(slot);
            }
            Err(error) => return Err(error),
        };
        let mut r = crate::persist::Reader::new(&bytes);
        if r.input.get(..SLOT_MAGIC.len()) != Some(SLOT_MAGIC.as_slice()) {
            return Err(crate::read::invalid(format!(
                "{}: not a Hazama slot",
                path.display()
            )));
        }
        r.input = &r.input[SLOT_MAGIC.len()..];
        let page = r.str()?;
        let index = r.u32()?;
        let mut variables = HashMap::new();
        for _ in 0..r.len()? {
            let name = r.str()?;
            variables.insert(name, r.value()?);
        }
        let database = Database::decode(&mut r)?;
        let mut scene = self.scene.clone();
        let archive = &mut self.archive;
        let warnings = scene.restore(&mut r, &mut |asset: &str| read_asset(archive, asset))?;
        for warning in warnings {
            let _ = writeln!(io::stderr(), "slot {slot}: {warning}");
        }
        let frame = if r.bool()? {
            Some(self.decode_position(&mut r)?)
        } else {
            None
        };
        let mut returns = Vec::new();
        for _ in 0..r.len()? {
            returns.push(self.decode_position(&mut r)?);
        }
        let sounds = (0..r.len()?).map(|_| r.str()).collect::<io::Result<_>>()?;
        let mut var_stack = Vec::new();
        let mut clock = None;
        let mut blocked_ms = 0;
        if !r.input.is_empty() {
            r.input = r
                .input
                .strip_prefix(SLOT_STATE)
                .ok_or_else(|| crate::read::invalid("invalid saved VM state header"))?;
            clock = Some(r.u32()?);
            blocked_ms = r.u32()?;
            for _ in 0..r.len()? {
                let mut group = Vec::new();
                for _ in 0..r.len()? {
                    let name = r.str()?;
                    let value = r.bool()?.then(|| r.value()).transpose()?;
                    group.push((name, value));
                }
                var_stack.push(group);
            }
            if !r.input.is_empty() {
                return Err(crate::read::invalid("unexpected data after saved VM state"));
            }
        }
        Ok(Some(SaveSlot {
            page,
            index,
            frame,
            returns,
            variables,
            database,
            scene,
            sounds,
            var_stack,
            clock,
            blocked_ms,
        }))
    }

    /// Load a port slot, importing the corresponding original snapshot on first use.
    pub fn load_game_slot(&mut self, slot: i32) -> Result<Event, String> {
        let saved = match self.session_saves.get(&slot).cloned() {
            Some(saved) => saved,
            None => self
                .read_slot(slot)
                .map_err(|error| format!("save slot {slot}: {error}"))?
                .ok_or_else(|| format!("save slot {slot} is empty"))?,
        };
        let destination = match saved.frame {
            Some(frame) => frame,
            None => self.resolve_saved_position(&saved.page, saved.index)?,
        };
        let event = Event::Reset(destination.page.clone(), saved.index);
        // LiveMaker 3 Status (scope 3) variables and persistent StatusDB tables are
        // global across saves and must survive GameLoad (e.g. returning from Reference
        // mid-chapter via slot 50).
        let live_status: Vec<(String, Value)> = self
            .status_names
            .iter()
            .filter_map(|name| Some((name.clone(), self.variables.get(name)?.clone())))
            .collect();
        if let Some(audio) = self.audio.as_mut() {
            for track in &self.sounds {
                audio.push(AudioEvent::Stop {
                    track: track.clone(),
                    millis: 0,
                });
            }
        }
        self.variables = saved.variables;
        for (name, value) in live_status {
            self.variables.insert(name, value);
        }
        self.database.restore_from_save(saved.database);
        self.scene = saved.scene;
        self.sounds = saved.sounds;
        self.returns = saved.returns;
        self.current = Some(destination);
        self.pending_slot = None;
        self.terminated = false;
        self.termination_requested = false;
        self.loop_turns = 0;
        self.var_stack = saved.var_stack;
        self.blocked_until = self.elapsed_ms.saturating_add(saved.blocked_ms);
        // The script clock keeps running across loads. A deadline from the
        // previous process would otherwise become a long, unrelated pause.
        for frame in self.current.iter_mut().chain(&mut self.returns) {
            if let Some(Value::Integer(deadline)) = frame.locals.get_mut("\u{1}wake") {
                let remaining = saved
                    .clock
                    .map_or(0, |then| (*deadline as u32).saturating_sub(then));
                *deadline = self.elapsed_ms.saturating_add(remaining) as i32;
            }
        }
        if let Some(text) = self
            .current
            .iter_mut()
            .chain(self.returns.iter_mut().rev())
            .find_map(|frame| frame.text.as_mut())
        {
            text.restore_wait();
        }
        if let Some(audio) = self.audio.as_mut() {
            for track in &self.sounds {
                audio.push(AudioEvent::Restore {
                    track: track.clone(),
                    path: self
                        .scene
                        .get(track, scene::SOURCE, None)
                        .as_text()
                        .unwrap_or("")
                        .to_owned(),
                    looping: self
                        .scene
                        .get(track, scene::REPEAT, None)
                        .number()
                        .unwrap_or(0)
                        != 0,
                    volume: self.scene.get(track, 29, None).number().unwrap_or(1000),
                    position: self
                        .scene
                        .get(track, scene::SOUND_POSITION, None)
                        .number()
                        .unwrap_or(0)
                        .max(0) as u32,
                    paused: self.scene.get(track, 28, None).number().unwrap_or(0) != 0,
                });
            }
        }
        Ok(event)
    }

    fn read_original_slot(&mut self, slot: i32) -> io::Result<Option<SaveSlot>> {
        let bytes = if let Some(bytes) = self.original_slots.get(&slot) {
            bytes.clone()
        } else {
            let Some(dir) = self.save_dir.as_ref().and_then(|dir| dir.parent()) else {
                return Ok(None);
            };
            let config = match std::fs::read_to_string(dir.join("save-path.txt")) {
                Ok(config) => config,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            };
            let path = dir.join(config.trim_start_matches('\u{feff}').trim());
            if !path.is_file() {
                return Ok(None);
            }
            let mut archive = Archive::open(path)?;
            let name = format!("GAMESAVEDATA{slot}");
            if !archive
                .entries()
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(&name))
            {
                return Ok(None);
            }
            archive.read(&name)?
        };
        let snapshot =
            crate::original_save::parse(&bytes, slot, |path| read_asset(&mut self.archive, path))?;
        if snapshot.page.is_empty() {
            return Err(crate::read::invalid(
                "original system snapshot has no resume destination",
            ));
        }
        let resume = self
            .resolve(
                &snapshot.page,
                &Target {
                    page: snapshot.page.clone(),
                    index: snapshot.index,
                },
            )
            .map_err(crate::read::invalid)?;
        let mut scene = self.scene.clone();
        scene.clear_original_import();
        let mut sounds = Vec::new();
        let mut text_states = Vec::new();
        for object in snapshot.objects {
            if object.kind == 0 {
                continue;
            }
            let kind = match object.kind {
                2 => Kind::Panel,
                4 => Kind::Cinema,
                8 => Kind::Image,
                9 => Kind::Caption,
                13 => Kind::Message,
                15 => Kind::Panel,
                17 => Kind::Movie,
                21 => Kind::Slider,
                26 => continue,
                _ => return Err(crate::read::invalid("original component type")),
            };
            let name = object
                .fields
                .get(&1)
                .and_then(|v| v.as_text().ok())
                .unwrap_or("")
                .to_owned();
            if let Some(text) = object.text {
                text_states.push((name.clone(), text));
            }
            let mut component = Component::new(kind, name.clone());
            component.fields = object.fields;
            let source = component
                .fields
                .get(&scene::SOURCE)
                .and_then(|v| v.as_text().ok())
                .unwrap_or("")
                .to_owned();
            if !source.is_empty() {
                if object.kind == 17 {
                    let duration = read_asset(&mut self.archive, &source)
                        .ok()
                        .and_then(|b| crate::media::duration_ms(&b))
                        .unwrap_or(0);
                    component.fields.insert(
                        scene::SOUND_DURATION,
                        Value::Integer(duration.min(i32::MAX as u32) as i32),
                    );
                    component.fields.insert(
                        scene::SOUND_NATIVE,
                        Value::Integer(i32::from(self.native_audio)),
                    );
                    sounds.push(name.clone());
                } else if object.kind == 4 {
                    let bytes = read_asset(&mut self.archive, &source)?;
                    let mut cinema =
                        self.load_cinema(&source, &bytes, component.number(scene::REPEAT, 0) != 0)?;
                    cinema.start_at(object.frame);
                    component.cinema = Some(cinema);
                } else if let Some(bitmap) = crate::gal::solid_source(&source, scene.size()) {
                    component.bitmap = Some(bitmap);
                } else if let Ok(bytes) = read_asset(&mut self.archive, &source) {
                    if bytes.starts_with(b"LiveMotion") {
                        let mut motion = self.load_cinema(
                            &source,
                            &bytes,
                            component.number(scene::REPEAT, 0) != 0,
                        )?;
                        motion.start_at(object.frame);
                        component.cinema = Some(motion);
                        component.cinema_component_alpha = true;
                    } else {
                        component.bitmap = crate::gal::decode_named(&source, &bytes).ok();
                    }
                }
            }
            scene.insert(component).map_err(crate::read::invalid)?;
        }
        let mut convert = |original: crate::original_save::Frame| -> io::Result<Position> {
            let mut frame = self
                .resolve(
                    &original.page,
                    &Target {
                        page: original.page.clone(),
                        index: original.index,
                    },
                )
                .map_err(crate::read::invalid)?;
            frame.parameters = original.parameters;
            frame.sender = original.sender;
            let _ = (original.state, original.active);
            Ok(frame)
        };
        let mut frame = convert(snapshot.frame)?;
        frame.page = resume.page;
        frame.index = resume.index;
        let mut returns = snapshot
            .returns
            .into_iter()
            .map(&mut convert)
            .collect::<io::Result<Vec<_>>>()?;
        for (target, text) in text_states {
            let source = self
                .resolve(
                    &text.page,
                    &Target {
                        page: text.page.clone(),
                        index: text.index,
                    },
                )
                .map_err(crate::read::invalid)?;
            let command = &self.scripts[&source.page].commands[source.index];
            let Some(Argument::Novel(raw)) = command.arguments.first() else {
                return Err(crate::read::invalid("original text source is not TextIns"));
            };
            let novel = NovelText::parse(raw)?;
            let (cursor, shown, clear, trailing_break) =
                original_text_cursor(&novel, &text, &snapshot.variables)?;
            scene
                .set(&target, scene::TEXT, Value::Text(shown.clone()))
                .map_err(crate::read::invalid)?;
            scene
                .set(
                    &target,
                    scene::TEXT_TRAILING_BREAK,
                    Value::Flag(u8::from(trailing_break)),
                )
                .map_err(crate::read::invalid)?;
            let owner = returns
                .iter_mut()
                .find(|f| f.page == source.page && f.index >= source.index);
            if let Some(owner) = owner {
                owner.index = source.index;
                let history_len = shown.len();
                owner.text = Some(TextPlayback {
                    target,
                    timings: novel.timings().into(),
                    tokens: novel.tokens.into(),
                    cursor,
                    text: shown,
                    history_len,
                    history_enabled: original_hist(command),
                    pending_ms: 0,
                    clear,
                    line: command.line,
                    phase: TextPhase::Page { finished: false },
                });
                // The original plays text asynchronously. Its message-end polling call is
                // represented by the port's TextPlayback, which resumes on the next click.
                let root = returns.iter().position(|f| f.text.is_some()).unwrap();
                returns.truncate(root + 1);
            }
        }
        let saved = SaveSlot {
            page: snapshot.page,
            index: snapshot.index,
            frame: Some(frame),
            returns,
            variables: snapshot.variables,
            database: self.database.clone(),
            scene,
            sounds,
            var_stack: Vec::new(),
            clock: None,
            blocked_ms: 0,
        };
        self.write_slot(slot, &saved)?;
        Ok(Some(saved))
    }

    fn encode_position(&self, w: &mut crate::persist::Writer, frame: &Position) {
        w.str(&frame.page);
        w.u32(frame.index as u32);
        w.len(frame.branches.len());
        for (depth, active) in &frame.branches {
            w.u32(*depth);
            w.bool(*active);
        }
        w.len(frame.parameters.len());
        for value in &frame.parameters {
            w.value(value);
        }
        let mut locals: Vec<_> = frame.locals.iter().collect();
        locals.sort_by(|a, b| a.0.cmp(b.0));
        w.len(locals.len() + usize::from(frame.text.is_some()));
        if let Some(text) = &frame.text {
            w.str(SAVED_HIST);
            w.value(&Value::Flag(u8::from(text.history_enabled)));
        }
        for (name, value) in locals {
            w.str(name);
            w.value(value);
        }
        w.str(&frame.sender);
        w.bool(frame.spinning);
        w.bool(frame.event_root);
        for text in [&frame.result_target, &frame.close_menu] {
            w.bool(text.is_some());
            w.str(text.as_deref().unwrap_or(""));
        }
        w.bool(frame.text.is_some());
        if let Some(text) = &frame.text {
            w.str(&text.target);
            w.u32(text.line);
            w.u32(text.cursor as u32);
            w.str(&text.text);
            w.bool(text.clear);
            let (phase, finished) = match text.phase {
                TextPhase::Start => (0, false),
                TextPhase::Playing => (1, false),
                TextPhase::Page { finished } => (2, finished),
                TextPhase::Finished => (3, false),
            };
            w.u8(phase);
            w.bool(finished);
        }
    }

    fn decode_position(&mut self, r: &mut crate::persist::Reader) -> io::Result<Position> {
        let page = r.str()?;
        let index = r.u32()? as usize;
        let mut frame = self
            .resolve_saved_position(&page, index as u32)
            .map_err(crate::read::invalid)?;
        frame.branches = (0..r.len()?)
            .map(|_| Ok((r.u32()?, r.bool()?)))
            .collect::<io::Result<_>>()?;
        frame.parameters = (0..r.len()?)
            .map(|_| r.value())
            .collect::<io::Result<_>>()?;
        for _ in 0..r.len()? {
            let name = r.str()?;
            frame.locals.insert(name, r.value()?);
        }
        frame.sender = r.str()?;
        frame.spinning = r.bool()?;
        frame.event_root = r.bool()?;
        let mut optional = || -> io::Result<Option<String>> {
            let present = r.bool()?;
            let text = r.str()?;
            Ok(present.then_some(text))
        };
        frame.result_target = optional()?;
        frame.close_menu = optional()?;
        if r.bool()? {
            let target = r.str()?;
            let line = r.u32()?;
            let cursor = r.u32()? as usize;
            let text = r.str()?;
            let clear = r.bool()?;
            let phase = match (r.u8()?, r.bool()?) {
                (0, _) => TextPhase::Start,
                (1, _) => TextPhase::Playing,
                (2, finished) => TextPhase::Page { finished },
                _ => TextPhase::Finished,
            };
            // The tokens come from the TextIns command of this frame's script.
            let (raw, default_hist) = self.scripts[&frame.page]
                .commands
                .iter()
                .find(|command| command.name == "TextIns" && command.line == line)
                .and_then(|command| match command.arguments.first() {
                    Some(Argument::Novel(raw)) => Some((raw.clone(), original_hist(command))),
                    _ => None,
                })
                .ok_or_else(|| {
                    crate::read::invalid(format!("{page}: no TextIns at line {line}"))
                })?;
            let novel =
                NovelText::parse(&raw).map_err(|error| crate::read::invalid(error.to_string()))?;
            if cursor > novel.tokens.len() {
                return Err(crate::read::invalid("saved text position is past the text"));
            }
            let history_len = text.len();
            frame.text = Some(TextPlayback {
                target,
                timings: novel.timings().into(),
                tokens: novel.tokens.into(),
                cursor,
                text,
                history_len,
                history_enabled: frame
                    .locals
                    .remove(SAVED_HIST)
                    .and_then(|v| v.number().ok())
                    .map_or(default_hist, |v| v != 0),
                pending_ms: 0,
                clear,
                line,
                phase,
            });
        }
        Ok(frame)
    }

    fn mark_status(&mut self, name: &str) {
        if !self.status_names.iter().any(|known| known == name) {
            self.status_names.push(name.to_owned());
        }
    }

    pub fn enable_audio(&mut self) {
        self.audio.get_or_insert_with(Vec::new);
    }

    pub fn take_audio(&mut self) -> Vec<AudioEvent> {
        self.audio.as_mut().map(std::mem::take).unwrap_or_default()
    }

    pub fn use_native_audio(&mut self) {
        self.native_audio = true;
        for name in &self.sounds {
            let _ = self.scene.set(name, scene::SOUND_NATIVE, Value::Integer(1));
        }
    }

    /// Driver feedback is applied before the next script polling turn.
    pub fn update_sound(&mut self, name: &str, position: u32, finished: bool) {
        if !self.scene.is_sound(name) {
            return;
        }
        if finished {
            self.scene.delete(name);
            self.sounds.retain(|n| n != name);
        } else {
            let _ = self.scene.set(
                name,
                scene::SOUND_POSITION,
                Value::Integer(position.min(i32::MAX as u32) as i32),
            );
        }
    }

    fn audio_event(&mut self, event: AudioEvent) {
        match &event {
            AudioEvent::Play {
                track,
                path,
                looping,
                volume,
                delay,
                paused,
            } => {
                let mut sound = Component::new(Kind::Movie, track.clone());
                let duration = read_asset(&mut self.archive, path)
                    .ok()
                    .and_then(|b| crate::media::duration_ms(&b))
                    .unwrap_or(0);
                for (key, value) in [
                    (scene::SOURCE, Value::Text(path.clone())),
                    (scene::REPEAT, Value::Integer(i32::from(*looping))),
                    (28, Value::Integer(i32::from(*paused))),
                    (29, Value::Integer(*volume)),
                    (
                        scene::SOUND_DURATION,
                        Value::Integer(duration.min(i32::MAX as u32) as i32),
                    ),
                    (
                        scene::SOUND_DELAY,
                        Value::Integer((*delay).min(i32::MAX as u32) as i32),
                    ),
                    (
                        scene::SOUND_NATIVE,
                        Value::Integer(i32::from(self.native_audio)),
                    ),
                ] {
                    sound.fields.insert(key, value);
                }
                let _ = self.scene.insert(sound);
                if !self.sounds.contains(track) {
                    self.sounds.push(track.clone());
                }
            }
            AudioEvent::Stop { track, millis } => {
                if self.scene.is_sound(track) {
                    if *millis == 0 {
                        self.scene.delete(track);
                    } else {
                        let _ = self.scene.set(
                            track,
                            scene::MEDIA_STOP,
                            Value::Integer((*millis).min(i32::MAX as u32) as i32),
                        );
                    }
                }
            }
            AudioEvent::Pause { track, paused } => {
                let _ = self
                    .scene
                    .set(track, 28, Value::Integer(i32::from(*paused)));
            }
            AudioEvent::Volume { track, value, .. } => {
                let _ = self.scene.set(track, 29, Value::Integer(*value));
            }
            AudioEvent::Rename { .. } | AudioEvent::Restore { .. } => {}
        }
        if let Some(audio) = &mut self.audio {
            audio.push(event);
        }
    }

    pub fn enable_live_text(&mut self) {
        self.live_text = true;
    }

    /// Deliver end-of-playback from the native video decoder.
    pub fn complete_movie(&mut self, name: &str) -> Option<String> {
        self.scene.complete_movie(name)
    }

    /// Return the configured volume (`0..=1000`) of a movie component.
    pub fn movie_volume(&self, name: &str) -> i32 {
        let raw = self.scene.get(name, 29, None).number().unwrap_or(1000);
        if raw <= 0 && !self.scene.contains(name) {
            1000
        } else {
            raw.clamp(0, 1000)
        }
    }

    pub fn set_idle_event(&mut self, idle: bool) {
        self.idle_event = idle;
    }

    pub fn tick(&mut self, elapsed: u32) -> bool {
        self.elapsed_ms = self.elapsed_ms.saturating_add(elapsed);
        // PropMotion writes the scene directly. Forward changed sound properties
        // to the host without SetProp, which would cancel the active interpolation.
        let sound_properties: Vec<_> = self
            .sounds
            .iter()
            .filter(|n| self.scene.is_sound(n))
            .map(|n| {
                (
                    n.clone(),
                    self.scene.get(n, 29, None),
                    self.scene.get(n, 28, None),
                )
            })
            .collect();
        let audio = &mut self.audio;
        let redraw = self.scene.tick(elapsed, |name, track, path, volume| {
            if let Some(audio) = audio {
                audio.push(AudioEvent::Play {
                    track: format!("{name}/{track}"),
                    path: path.into(),
                    volume,
                    looping: false,
                    delay: 0,
                    paused: false,
                });
            }
        });
        for (track, volume, paused) in sound_properties {
            if !self.scene.is_sound(&track) {
                continue;
            }
            let new_volume = self.scene.get(&track, 29, None);
            let new_paused = self.scene.get(&track, 28, None);
            if let Some(audio) = &mut self.audio {
                if new_volume != volume {
                    audio.push(AudioEvent::Volume {
                        track: track.clone(),
                        value: new_volume.number().unwrap_or(1000),
                        millis: 0,
                    });
                }
                if new_paused != paused {
                    audio.push(AudioEvent::Pause {
                        track,
                        paused: new_paused.number().unwrap_or(0) != 0,
                    });
                }
            }
        }
        self.sounds.retain(|name| self.scene.contains(name));
        redraw
    }

    fn load_cinema(&mut self, path: &str, bytes: &[u8], looping: bool) -> io::Result<Cinema> {
        parse_cinema(&mut self.archive, path, bytes, looping)
    }

    /// Enter an original script at an instruction index for a static scene capture.
    pub fn capture_at(&mut self, page: &str, index: u32) -> Result<(), String> {
        self.loop_turns = 0;
        self.pending_slot = None;
        self.terminated = false;
        self.termination_requested = false;
        self.current = Some(self.resolve(
            page,
            &Target {
                page: page.into(),
                index,
            },
        )?);
        self.returns.clear();
        self.still = true;
        Ok(())
    }

    /// Audit an original text event without replaying unrelated pages before it.
    /// The caller supplies the scene/variables by following the game's normal setup first.
    pub fn capture_text_at(
        &mut self,
        page: &str,
        instruction: u32,
        token: usize,
    ) -> Result<(), String> {
        self.capture_at(page, instruction)?;
        self.step().map_err(|e| e.to_string())?;
        let text = self
            .current
            .as_mut()
            .and_then(|p| p.text.as_mut())
            .ok_or("capture target is not a TextIns with an existing component")?;
        if token >= text.tokens.len() {
            return Err("text capture token is out of range".into());
        }
        text.cursor = token;
        Ok(())
    }

    /// Resolve an event's source script (optional `:label`) in the archive and pass the component as @Sender.
    pub fn dispatch(&mut self, handler: &str, sender: &str) -> Result<(), String> {
        self.loop_turns = 0;
        let mut position = self.resolve_handler(handler)?;
        position.locals.insert(
            "\u{1}event_source".into(),
            Value::Text(position.page.clone()),
        );
        position.sender = sender.into();
        position.event_root = true;
        if let Some(previous) = self.current.take() {
            self.returns.push(previous);
        }
        self.current = Some(position);
        Ok(())
    }

    /// Run one turn of a script's outer polling loop over a paused text frame.
    /// The boundary lives with the frame, including when it is saved inside a modal UI.
    pub fn dispatch_poll(&mut self, handler: &str, sender: &str) -> Result<(), String> {
        let mut position = self.resolve_handler(handler)?;
        position.locals.insert(
            "\u{1}event_source".into(),
            Value::Text(position.page.clone()),
        );
        let end = self.scripts[&position.page]
            .commands
            .iter()
            .enumerate()
            .skip(position.index)
            .find(|(_, c)| c.name == "WhileLoop" && c.indent == 0)
            .map(|(i, _)| i)
            .ok_or("polling handler has no outer loop")?;
        position
            .locals
            .insert("\u{1}poll_end".into(), Value::Integer(end as i32));
        position.sender = sender.into();
        position.event_root = true;
        if let Some(previous) = self.current.take() {
            self.returns.push(previous);
        }
        self.current = Some(position);
        Ok(())
    }

    pub fn handler_active(&self, handler: &str, sender: &str) -> bool {
        let source = normalize(
            &handler
                .split(':')
                .next()
                .unwrap_or(handler)
                .replace(".lsc", ".lsb"),
        );
        self.current.iter().chain(self.returns.iter()).any(|p| {
            p.event_root
                && p.locals
                    .get("\u{1}event_source")
                    .and_then(|v| v.as_text().ok())
                    .unwrap_or(&p.page)
                    == source
                && p.sender == sender
        })
    }

    pub fn message_event_pending(&self) -> bool {
        matches!(self.variables.get("__ユーザーイベント"), Some(Value::Text(s)) if !s.is_empty())
    }

    pub fn text_interrupted(&self) -> bool {
        self.current.as_ref().is_some_and(|p| p.text.is_none())
            && self.returns.iter().any(|p| p.text.is_some())
    }

    pub fn timer_handlers(&mut self) -> Vec<(String, String)> {
        self.scene.timer_handlers()
    }

    fn resolve_handler(&mut self, handler: &str) -> Result<Position, String> {
        let (source, label) = match handler.rsplit_once(':') {
            Some((source, label)) if !label.is_empty() && !label.contains(['\\', '/']) => {
                (source, Some(label))
            }
            _ => (handler, None),
        };
        let mut position = self.resolve(
            source,
            &Target {
                page: source.into(),
                index: 0,
            },
        )?;
        if let Some(label) = label {
            let index = self.scripts[&position.page]
                .commands
                .iter()
                .position(|command| {
                    command.name == "Label"
                        && matches!(command.arguments.as_slice(), [Argument::Text(name)] if name == label)
                })
                .ok_or_else(|| format!("missing event label {handler}"))?;
            position.index = index;
        }
        Ok(position)
    }

    fn return_from(&mut self, position: Position) {
        if let Some(menu) = position.close_menu {
            self.scene.delete(&menu);
        }
        let mut caller = self.returns.pop();
        if let Some(target) = position.result_target {
            let value = position
                .locals
                .get("@Result")
                .cloned()
                .unwrap_or(Value::Integer(0));
            if let Some(caller) = caller.as_mut()
                && let Some(local) = caller.locals.get_mut(&target)
            {
                *local = value;
            } else {
                self.variables.insert(target, value);
            }
        }
        self.current = caller;
        if self.current.is_none() && self.termination_requested {
            self.terminated = true;
        }
    }

    pub fn variable_count(&self) -> usize {
        self.variables.len()
    }

    /// A global variable formatted for diagnostics.
    /// A field of the active database table's current record, for diagnostics.
    pub fn database_text(&self, field: &str) -> String {
        self.database.text(field).to_owned()
    }

    pub fn variable_debug(&self, name: &str) -> Option<String> {
        self.variables.get(name).map(|value| format!("{value:?}"))
    }

    pub fn read_skip_active(&self) -> bool {
        self.variables
            .get("既読メッセージスキップ")
            .is_some_and(|v| v.number().unwrap_or(0) != 0)
    }

    pub fn ctrl_skip_active(&self) -> bool {
        self.keys_down.contains(&17)
            && self
                .variables
                .get("CTRLスキップON")
                .is_none_or(|v| v.number().unwrap_or(1) != 0)
    }

    /// Pure Ctrl-skip must advance without activating the S read-skip flag or its pink bottom banner.
    pub fn clear_read_skip_for_ctrl(&mut self) {
        if !self.ctrl_skip_active() {
            return;
        }
        let s_skip_on = self
            .variables
            .get("メッセージスキップ")
            .is_some_and(|v| v.number().unwrap_or(0) != 0);
        if s_skip_on {
            return;
        }
        self.variables
            .insert("既読スキップ使用済み".into(), Value::Flag(1));
        self.variables
            .insert("既読メッセージスキップ".into(), Value::Flag(0));
        self.scene.delete("既読スキップ土台");
    }

    pub fn call_depth(&self) -> usize {
        self.returns.len()
    }

    pub fn instruction_location(&self) -> Option<(&str, u32)> {
        let position = self.current.as_ref()?;
        let command = self
            .scripts
            .get(&position.page)?
            .commands
            .get(position.index)?;
        Some((&position.page, command.line))
    }

    /// Current token cursor inside an active `TextIns` playback, if any.
    pub fn text_cursor(&self) -> Option<usize> {
        self.current.as_ref()?.text.as_ref().map(|t| t.cursor)
    }

    pub fn text_waiting_for_input(&self) -> bool {
        self.current
            .as_ref()
            .and_then(|p| p.text.as_ref())
            .is_some_and(TextPlayback::waiting_for_input)
    }

    pub fn timing_state(&self) -> (u32, Option<u32>) {
        (
            self.elapsed_ms,
            self.current
                .as_ref()
                .and_then(|p| p.locals.get("\u{1}wake"))
                .and_then(|v| v.number().ok())
                .map(|v| v as u32),
        )
    }

    // Slot commands capture their arguments immediately. The scene and VM
    // state, however, belong to the end of the current scheduler batch.
    fn commit_slot(&mut self, source: &Position, returned: bool) -> Result<Option<Event>, String> {
        let Some(request) = self.pending_slot.take() else {
            return Ok(None);
        };
        let (slot, caption, after_load) = match request {
            SlotRequest::Load(slot) => return self.load_game_slot(slot).map(Some),
            SlotRequest::Save {
                slot,
                caption,
                after_load,
            } => (slot, caption, after_load),
        };
        let mut returns = self.returns.clone();
        let frame = if let Some(target) = after_load {
            let mut resume = self.resolve(&source.page, &target)?;
            // If the event has just returned, its suspended caller already
            // occupies current. Keep it underneath the after-load handler.
            if returned {
                returns.extend(self.current.iter().cloned());
            }
            resume.locals = source.locals.clone();
            // A wait may have ended this batch. The explicit destination
            // starts immediately and must not inherit the waiting PC's
            // deadline, media condition or polling-loop exit.
            for key in [
                "\u{1}wake",
                "\u{1}media_wait",
                "\u{1}media_block",
                "\u{1}poll_end",
            ] {
                resume.locals.remove(key);
            }
            resume.parameters = source.parameters.clone();
            resume.sender = source.sender.clone();
            resume.event_root = source.event_root;
            resume.result_target = source.result_target.clone();
            resume
        } else if let Some(current) = &self.current {
            current.clone()
        } else {
            let mut end = source.clone();
            end.index = self.scripts[&end.page].commands.len();
            end
        };
        let saved = SaveSlot {
            page: frame.page.clone(),
            index: frame.index as u32,
            frame: Some(frame),
            returns,
            variables: self.variables.clone(),
            database: self.database.clone(),
            scene: self.scene.clone(),
            sounds: self.sounds.clone(),
            var_stack: self.var_stack.clone(),
            clock: Some(self.elapsed_ms),
            blocked_ms: self.blocked_until.saturating_sub(self.elapsed_ms),
        };
        if self.save_dir.is_some() {
            // Shared progress (including read marks) must also survive
            // closing the process before the host's periodic flush.
            self.write_port_status(&self.status_bytes())
                .map_err(|error| format!("save slot {slot} status: {error}"))?;
        }
        self.write_slot(slot, &saved)
            .map_err(|error| format!("save slot {slot}: {error}"))?;
        if let Some(dir) = &self.save_dir {
            crate::save::replace_port_file(
                &dir.join(format!("slot{slot}.cap")),
                caption.as_bytes(),
            )
            .map_err(|error| format!("save slot {slot} caption: {error}"))?;
        }
        self.session_saves.insert(slot, saved);
        self.save_captions.insert(slot, caption);
        Ok(None)
    }

    fn finish_slot(&mut self, source: &Position, returned: bool) -> Result<Option<Event>, Stop> {
        let command = match self.pending_slot {
            None => return Ok(None),
            Some(SlotRequest::Save { .. }) => "GameSave",
            Some(SlotRequest::Load(_)) => "GameLoad",
        };
        self.commit_slot(source, returned).map_err(|reason| Stop {
            page: source.page.clone(),
            line: self.scripts[&source.page]
                .commands
                .get(source.index)
                .map_or(0, |c| c.line),
            command,
            reason,
        })
    }

    fn implicit_return(&mut self, position: Position) -> Result<Option<Event>, Stop> {
        if self.pending_slot.is_some() && (position.event_root || self.returns.is_empty()) {
            self.return_from(position.clone());
            if let Some(event) = self.finish_slot(&position, true)? {
                return Ok(Some(event));
            }
        } else {
            self.return_from(position);
        }
        Ok(self.current.as_ref().map(|_| Event::Return))
    }

    pub fn step(&mut self) -> Result<Option<Event>, Stop> {
        let Some(mut position) = self.current.clone() else {
            return Ok(None);
        };
        if position
            .locals
            .get("\u{1}poll_end")
            .and_then(|v| v.number().ok())
            == Some(position.index as i32)
        {
            return self
                .implicit_return(position)
                .map(|event| event.or(Some(Event::Return)));
        }
        if let Some(until) = position
            .locals
            .get("\u{1}wake")
            .and_then(|v| v.number().ok())
        {
            if self.elapsed_ms < until as u32
                && (!position.locals.contains_key("\u{1}media_wait")
                    || self.waiting_for_media(&position))
            {
                return Ok(Some(Event::Wait(0)));
            }
            position.locals.remove("\u{1}media_wait");
            position.locals.remove("\u{1}media_block");
            position.locals.remove("\u{1}wake");
            position.spinning = false;
        }
        while let Some(mut text) = position.text.take() {
            let next = self
                .play_text(&position, &mut text)
                .map_err(|reason| Stop {
                    page: position.page.clone(),
                    line: text.line,
                    command: "TextIns",
                    reason,
                })?;
            let event = match next {
                TextStep::Handler(handler) => {
                    let target = text.target.clone();
                    position.text = Some(text);
                    self.current = Some(position.clone());
                    let dispatched =
                        self.dispatch_text_handler(handler, &target)
                            .map_err(|reason| Stop {
                                page: position.page.clone(),
                                line: position.text.as_ref().unwrap().line,
                                command: "TextIns",
                                reason,
                            })?;
                    if !dispatched {
                        continue;
                    }
                    Event::Advance
                }
                TextStep::Yield(event) => {
                    position.text = Some(text);
                    if self.pending_slot.is_some() {
                        self.current = Some(position.clone());
                        return Ok(Some(self.finish_slot(&position, false)?.unwrap_or(event)));
                    }
                    self.current = Some(position);
                    event
                }
                TextStep::Finished => {
                    self.current = Some(position);
                    Event::Advance
                }
            };
            return Ok(Some(event));
        }
        let Some(command) = self.scripts[&position.page]
            .commands
            .get(position.index)
            .cloned()
        else {
            return self.implicit_return(position);
        };
        if command.muted {
            self.advance(position);
            return Ok(Some(Event::Advance));
        }
        let continuation = matches!(command.name, "Elseif" | "Else");
        while position.branches.last().is_some_and(|(depth, _)| {
            *depth > command.indent || (*depth == command.indent && !continuation)
        }) {
            position.branches.pop();
        }
        let result = self
            .execute(&mut position, &command)
            .map_err(|reason| Stop {
                page: position.page.clone(),
                line: command.line,
                command: command.name,
                reason,
            })?;
        if self.pending_slot.is_some() {
            let returned = result == Event::Return;
            // An event can span several calls and instructions with
            // NotUpdate=0. Only its exit or a real wait yields to the host.
            // Loop helpers have implicit NotUpdate; a diagnostic spin budget
            // must not commit a half-updated scene.
            let in_event = self
                .current
                .iter()
                .chain(&self.returns)
                .any(|p| p.event_root);
            let boundary = command.name == "DoEvent"
                || (matches!(result, Event::Wait(_)) && command.name != "While")
                || (returned && position.event_root)
                || matches!(result, Event::Reset(..))
                || self.current.is_none()
                || (!in_event
                    && !command.no_update
                    && !matches!(command.name, "WhileInit" | "WhileLoop")
                    && !(command.name == "While" && position.spinning));
            if boundary && let Some(event) = self.finish_slot(&position, returned)? {
                return Ok(Some(event));
            }
        }
        Ok(Some(result))
    }

    fn execute(&mut self, position: &mut Position, command: &Command) -> Result<Event, String> {
        use Argument::{Byte, Expression, ExpressionList, Target, Text};
        match (command.name, command.arguments.as_slice()) {
            ("VarNew", [Text(name), Byte(kind), Expression(initial), Byte(scope)]) => {
                if !matches!(scope, 0..=3) {
                    return Err(format!("variable scope {scope} is not implemented"));
                }
                if *scope == 3 {
                    self.mark_status(name);
                }
                if *scope == 3 && self.variables.contains_key(name) {
                    self.advance(position.clone());
                    return Ok(Event::Advance);
                }
                let initial = self.value(position, initial, None)?;
                let value = match (kind, initial) {
                    (0 | 1, None) => Value::Integer(0),
                    (2, None) => Value::Extended([0; 10]),
                    (3, None) => Value::Flag(0),
                    (4, None) => Value::Text(String::new()),
                    (0 | 1, Some(value)) => Value::Integer(number(&value)?),
                    (3, Some(value)) => Value::Flag(u8::from(number(&value)? != 0)),
                    (2, Some(value @ (Value::Extended(_) | Value::Real(_))))
                    | (4, Some(value @ Value::Text(_))) => value,
                    (2, Some(value)) => Value::Extended(extended(number(&value)?)),
                    (4, Some(value)) => Value::Text(format_value(&value)?),
                    _ => {
                        return Err(format!(
                            "variable initializer conversion to type {kind} is not implemented"
                        ));
                    }
                };
                if *scope == 2 {
                    position.locals.insert(name.clone(), value);
                } else {
                    self.variables.insert(name.clone(), value);
                }
            }
            ("VarDel", [Text(name)]) => {
                if position.locals.remove(name).is_none() {
                    self.variables.remove(name);
                }
            }
            ("Calc", [Expression(expression)]) => {
                self.store(position, expression)?;
            }
            (
                "BoxNew" | "MesNew" | "Caption" | "ImgNew" | "Movie" | "Cinema" | "MemoNew"
                | "SliderNew" | "Timer" | "TileNew" | "Button" | "EditNew" | "ScrollbarNew"
                | "MapImgNew" | "CGCaption",
                [Argument::Properties(fields)],
            ) if !matches!(
                command.name,
                "Movie"
                    | "Cinema"
                    | "MemoNew"
                    | "SliderNew"
                    | "Timer"
                    | "TileNew"
                    | "Button"
                    | "EditNew"
                    | "ScrollbarNew"
                    | "MapImgNew"
                    | "CGCaption"
            ) || self.still =>
            {
                let kind = match command.name {
                    "BoxNew" | "Timer" => Kind::Panel,
                    "MesNew" => Kind::Message,
                    "ImgNew" | "TileNew" | "MapImgNew" => Kind::Image,
                    "Button" => Kind::Button,
                    "Movie" => Kind::Movie,
                    "Cinema" => Kind::Cinema,
                    "MemoNew" | "EditNew" => Kind::Memo,
                    "SliderNew" | "ScrollbarNew" => Kind::Slider,
                    _ => Kind::Caption,
                };
                let name_expr = fields
                    .iter()
                    .find(|(key, _)| *key == scene::NAME)
                    .ok_or("component has no name field")?;
                let name = format_value(&self.required(position, &name_expr.1)?)?;
                let mut component = Component::new(kind, name.clone());
                // A back-screen replacement reserves the public name immediately.
                // The original CG handler reads the outgoing object's geometry and
                // priority through NAME_2 while evaluating the new object's fields.
                if let Some((_, parent)) = fields.iter().find(|(key, _)| *key == scene::PARENT)
                    && self
                        .value(position, parent, Some(&component))?
                        .is_some_and(|v| v.as_text().is_ok_and(|s| s == "\u{1}"))
                {
                    self.scene.reserve_back_name(&name)?;
                }
                let mut cinema_source = None;
                if kind == Kind::Cinema
                    && let Some((_, source)) = fields.iter().find(|(key, _)| *key == scene::SOURCE)
                    && let Some(source) = self.value(position, source, None)?
                    && !source.as_text()?.is_empty()
                {
                    let path = source.as_text()?;
                    // The reference viewer names `rrrNN\0→1.lcm` for materials that ship only
                    // GAL frames; the original shows an empty component there.
                    let bytes = match self.archive.read(path) {
                        Ok(bytes) => Some(bytes),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                            let _ = writeln!(io::stderr(), "Cinema {path}: missing, left empty");
                            None
                        }
                        Err(error) => return Err(format!("{path}: {error}")),
                    };
                    if let Some(bytes) = bytes {
                        if !bytes.starts_with(b"LiveCinema") || bytes.len() < 21 {
                            return Err(format!("{path}: invalid LiveCinema header"));
                        }
                        set_stage_size(&mut component, &bytes)
                            .map_err(|e| format!("{path}: {e}"))?;
                        cinema_source = Some((path.to_owned(), bytes));
                    } else {
                        component
                            .fields
                            .insert(scene::SOURCE, Value::Text(path.to_owned()));
                    }
                }
                if command.name == "ImgNew" {
                    let source = fields
                        .iter()
                        .find(|(key, _)| *key == scene::SOURCE)
                        .ok_or("image has no source field")?;
                    let source = self
                        .value(position, &source.1, None)?
                        .unwrap_or(Value::Text(String::new()));
                    let source = source.as_text()?.to_owned();
                    // The reference viewer creates an empty image and assigns the picture later,
                    // and tutorial scripts probe missing thumbnails by checking WIDTH == 0.
                    if !source.is_empty() {
                        // The novel system's default cursors are archived as `_name.gal`. Keep the
                        // script's name in SOURCE: idle scripts compare it to swap in animations.
                        let image = match self
                            .snapshots
                            .get(&source)
                            .cloned()
                            .or_else(|| crate::gal::solid_source(&source, self.scene.size()))
                        {
                            Some(bitmap) => Ok(Some(bitmap)),
                            None => read_asset(&mut self.archive, &source).and_then(|bytes| {
                                if bytes.starts_with(b"LiveMotion") {
                                    set_stage_size(&mut component, &bytes)?;
                                    cinema_source = Some((source.clone(), bytes));
                                    Ok(None)
                                } else {
                                    crate::gal::decode_named(&source, &bytes).map(Some)
                                }
                            }),
                        };
                        match image {
                            Ok(None) => {}
                            Ok(Some(bitmap)) => {
                                component
                                    .fields
                                    .insert(scene::WIDTH, Value::Integer(bitmap.width as i32));
                                component
                                    .fields
                                    .insert(scene::HEIGHT, Value::Integer(bitmap.height as i32));
                                component.bitmap = Some(bitmap);
                            }
                            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                                let _ =
                                    writeln!(io::stderr(), "ImgNew {source}: missing, left empty");
                            }
                            Err(error) => return Err(format!("{source}: {error}")),
                        }
                    }
                    component.fields.insert(scene::SOURCE, Value::Text(source));
                }
                if matches!(
                    command.name,
                    "SliderNew" | "ScrollbarNew" | "TileNew" | "Button" | "MapImgNew"
                ) && let Some((_, source)) = fields.iter().find(|(key, _)| *key == scene::SOURCE)
                    && let Some(source) = self.value(position, source, None)?
                    && !source.as_text()?.is_empty()
                {
                    let path = source.as_text()?.to_owned();
                    if let Ok(bytes) = self.archive.read(&path)
                        && let Ok(bitmap) = crate::gal::decode_named(&path, &bytes)
                    {
                        component
                            .fields
                            .insert(scene::WIDTH, Value::Integer(bitmap.width as i32));
                        component
                            .fields
                            .insert(scene::HEIGHT, Value::Integer(bitmap.height as i32));
                        component.bitmap = Some(bitmap);
                    }
                    component.fields.insert(scene::SOURCE, Value::Text(path));
                }
                // The scripts can compute positions from the size of the component being created.
                for (key, expression) in fields
                    .iter()
                    .filter(|(key, _)| matches!(*key, scene::WIDTH | scene::HEIGHT))
                {
                    if let Some(value) = self.value(position, expression, Some(&component))? {
                        component.fields.insert(*key, value);
                    }
                }
                for (key, expression) in fields.iter().filter(|(key, _)| {
                    !(matches!(*key, scene::NAME | scene::WIDTH | scene::HEIGHT)
                        || matches!(kind, Kind::Image | Kind::Button | Kind::Slider)
                            && *key == scene::SOURCE)
                }) {
                    if kind == Kind::Cinema && !scene::cinema_layout_field(*key) {
                        continue;
                    }
                    if let Some(value) = self.value(position, expression, Some(&component))? {
                        component.fields.insert(*key, value);
                    }
                }
                if let Some((path, bytes)) = cinema_source {
                    match self.load_cinema(&path, &bytes, component.number(scene::REPEAT, 0) != 0) {
                        Ok(mut cinema) => {
                            cinema.start_at(component.number(scene::INDEX, 0).max(0) as u32);
                            component.cinema_component_alpha = kind == Kind::Image;
                            component.cinema = Some(cinema);
                        }
                        Err(error) if kind == Kind::Image => {
                            return Err(format!("{path}: {error}"));
                        }
                        Err(error) => {
                            // The Windows player can run with its console detached.
                            let _ = writeln!(io::stderr(), "LiveCinema {path}: {error}");
                        }
                    }
                    component.fields.insert(scene::SOURCE, Value::Text(path));
                }
                if let Some(text) = component.fields.get(&scene::TEXT) {
                    let text = format_value(text)?;
                    component.fields.insert(scene::TEXT, Value::Text(text));
                }
                if kind == Kind::Slider {
                    let path = component.text(scene::SLIDER_KNOB);
                    if !path.is_empty() {
                        component.slider_knob = read_asset(&mut self.archive, path)
                            .and_then(|b| crate::gal::decode_named(path, &b))
                            .ok();
                    }
                    if command.name == "ScrollbarNew" {
                        let path = component.text(123);
                        if !path.is_empty() {
                            component.scrollbar_arrows = read_asset(&mut self.archive, path)
                                .and_then(|b| crate::gal::decode_named(path, &b))
                                .ok();
                        }
                        if let Some(rail) = &component.bitmap {
                            let arrow = component
                                .scrollbar_arrows
                                .as_ref()
                                .map_or(0, |b| b.height as i32);
                            component
                                .fields
                                .insert(scene::WIDTH, Value::Integer((rail.width / 2) as i32));
                            let height = component.number(158, rail.height as i32) + 2 * arrow;
                            component
                                .fields
                                .insert(scene::HEIGHT, Value::Integer(height));
                        }
                    } else if let (Some(rail), Some(knob)) =
                        (&component.bitmap, &component.slider_knob)
                    {
                        // Slider source has inactive/active halves, the mask has three states.
                        component.fields.insert(
                            scene::WIDTH,
                            Value::Integer((rail.width / 2 + knob.width / 3) as i32),
                        );
                    }
                }
                self.scene.insert(component)?;
                self.advance(position.clone());
                return Ok(Event::Created(kind, name));
            }
            ("PrevMenuNew", [Argument::Properties(fields)]) => {
                let mut component = Component::new(Kind::Menu, String::new());
                for (key, expression) in fields {
                    if let Some(value) = self.value(position, expression, None)? {
                        component.fields.insert(*key, value);
                    }
                }
                let name = component.text(scene::NAME).to_owned();
                if name.is_empty() {
                    return Err("a menu needs a nonempty name".into());
                }
                let source = component.text(scene::SOURCE).to_owned();
                let mut menu = Menu::default();
                if !source.is_empty() {
                    let bytes = self
                        .archive
                        .read(&source)
                        .map_err(|error| format!("{source}: {error}"))?;
                    let spec =
                        crate::menu::parse(&bytes).map_err(|error| format!("{source}: {error}"))?;
                    let archive = &mut self.archive;
                    let mut load = |file: &str| -> Result<Option<crate::gal::Bitmap>, String> {
                        if file.is_empty() {
                            return Ok(None);
                        }
                        let path = crate::menu::sibling(&source, file);
                        let bytes = archive
                            .read(&path)
                            .map_err(|error| format!("{path}: {error}"))?;
                        crate::gal::decode_named(&path, &bytes)
                            .map(Some)
                            .map_err(|error| format!("{path}: {error}"))
                    };
                    component.bitmap = load(&spec.background)?;
                    component
                        .fields
                        .insert(scene::WIDTH, Value::Integer(spec.width));
                    component
                        .fields
                        .insert(scene::HEIGHT, Value::Integer(spec.height));
                    for item in spec.items {
                        let normal = load(&item.path)?;
                        let hover = load(&item.hover_path)?;
                        let (width, height) = normal
                            .as_ref()
                            .or(hover.as_ref())
                            .map_or((0, 0), |bitmap| (bitmap.width as i32, bitmap.height as i32));
                        menu.items.push(MenuItem {
                            normal,
                            hover,
                            name: item.name,
                            left: item.left,
                            top: item.top,
                            width,
                            height,
                            group: item.group,
                            enabled: true,
                            visible: true,
                            selected: false,
                        });
                    }
                }
                menu.auto_close = component.number(scene::AUTO_CLOSE, 0) != 0;
                self.scene.insert_menu(component, menu)?;
                self.advance(position.clone());
                return Ok(Event::Created(Kind::Menu, name));
            }
            ("Menu", [Argument::Properties(fields)]) if self.still => {
                let mut component = Component::new(Kind::Menu, String::new());
                for (key, expression) in fields {
                    if let Some(value) = self.value(position, expression, Some(&component))? {
                        component.fields.insert(*key, value);
                    }
                }
                let name = component.text(scene::NAME).to_owned();
                if name.is_empty() {
                    return Err("a menu needs a nonempty name".into());
                }
                let font_name = component.text(scene::FONT_NAME).to_owned();
                let font_height = component.number(scene::FONT_HEIGHT, 24).clamp(1, 128);
                let line_space = component.number(scene::LINE_SPACE, 0);
                let margin = component.number(scene::MENU_MARGIN, 8).max(0);
                let raw_text = component.text(scene::TEXT).to_owned();
                let lines: Vec<&str> = if raw_text.is_empty() {
                    Vec::new()
                } else {
                    raw_text
                        .split('\n')
                        .map(|line| line.trim_end_matches('\r'))
                        .collect()
                };
                let mut max_item_width = 0i32;
                let mut measured = Vec::with_capacity(lines.len());
                for line in lines {
                    let (w, h) = self.scene.text_extent(line, &font_name, font_height);
                    max_item_width = max_item_width.max(w);
                    measured.push((line.to_owned(), h.max(font_height)));
                }
                let explicit_width = component.number(scene::WIDTH, 0);
                let item_width = if explicit_width > margin.saturating_mul(2) {
                    explicit_width - margin.saturating_mul(2)
                } else {
                    max_item_width.max(font_height.saturating_mul(4))
                };
                let width = explicit_width.max(item_width.saturating_add(margin.saturating_mul(2)));
                let mut y = margin;
                let mut menu = Menu {
                    items: Vec::with_capacity(measured.len()),
                    hovered: None,
                    auto_close: component.number(scene::AUTO_CLOSE, 0) != 0,
                };
                for (index, (label, height)) in measured.into_iter().enumerate() {
                    if index > 0 {
                        y = y.saturating_add(line_space);
                    }
                    menu.items.push(MenuItem {
                        name: label,
                        left: margin,
                        top: y,
                        width: item_width,
                        height,
                        normal: None,
                        hover: None,
                        group: 0,
                        enabled: true,
                        visible: true,
                        selected: false,
                    });
                    y = y.saturating_add(height);
                }
                let height = y.saturating_add(margin);
                component.fields.insert(scene::WIDTH, Value::Integer(width));
                component
                    .fields
                    .insert(scene::HEIGHT, Value::Integer(height));
                let before_open = component.text(scene::ON_BEFORE_OPEN).to_owned();
                self.scene.insert_menu(component, menu)?;
                if !before_open.is_empty() {
                    let mut callback = self.resolve_handler(&before_open)?;
                    callback.sender.clone_from(&name);
                    let mut next = position.clone();
                    next.index += 1;
                    self.returns.push(next);
                    self.current = Some(callback);
                } else {
                    self.advance(position.clone());
                }
                return Ok(Event::Created(Kind::Menu, name));
            }
            ("MenuClose", [Expression(target)]) => {
                if let Some(target) = self.value(position, target, None)? {
                    let name = format_value(&target)?;
                    if !name.is_empty() {
                        self.scene.delete(&name);
                    }
                }
            }
            ("GetProp", [Expression(object), Expression(property), Text(target)]) => {
                let object = format_value(&self.required(position, object)?)?;
                let property = property_id(&self.required(position, property)?)?;
                let value = self.scene.script_property(&object, property, None);
                if let Some(local) = position.locals.get_mut(target) {
                    *local = value;
                } else {
                    self.variables.insert(target.clone(), value);
                }
            }
            ("SetProp", [Expression(object), Expression(property), Expression(value)]) => {
                let object = self
                    .value(position, object, None)?
                    .unwrap_or(Value::Text(String::new()));
                let property = property_id(&self.required(position, property)?)?;
                let value = self.required(position, value)?;
                let name = format_value(&object)?;
                set_property(
                    &mut self.scene,
                    &mut self.archive,
                    &self.snapshots,
                    (&mut self.audio, &mut self.sounds),
                    &name,
                    property,
                    value,
                )?;
            }
            ("ObjDel", [Expression(object)]) => {
                if let Some(object) = self.value(position, object, None)? {
                    let name = format_value(&object)?;
                    if !name.is_empty() {
                        self.scene.delete(&name);
                        self.sounds.retain(|track| track != &name);
                        self.audio_event(AudioEvent::Stop {
                            track: name,
                            millis: 0,
                        });
                    }
                }
            }
            (
                "SaveCabinet" | "LoadCabinet",
                [
                    Argument::Properties(fields),
                    Expression(exclude),
                    ExpressionList(targets),
                ],
            ) if self.still => {
                let (_, name) = fields
                    .iter()
                    .find(|(key, _)| *key == scene::NAME)
                    .ok_or("cabinet has no name field")?;
                let name = self.required(position, name)?.as_text()?.to_owned();
                let exclude = self.required(position, exclude)?.number()? != 0;
                let targets = targets
                    .iter()
                    .map(|expr| Ok(self.required(position, expr)?.as_text()?.to_owned()))
                    .collect::<Result<Vec<_>, String>>()?;
                if command.name == "SaveCabinet" {
                    self.scene.save_cabinet(name, exclude, &targets);
                } else {
                    self.scene.load_cabinet(&name, exclude, &targets);
                }
            }
            ("FormatHist", [Expression(object), Expression(format)]) => {
                let object = self.required(position, object)?;
                let format = self
                    .value(position, format, None)?
                    .unwrap_or(Value::Text(String::new()));
                let format = format.as_text()?.to_owned();
                self.scene.format_history(object.as_text()?, format)?;
            }
            ("Sound", [Argument::Properties(fields)]) if self.still => {
                let mut name = String::new();
                let mut path = String::new();
                let mut looping = false;
                let mut volume = 1000;
                let mut delay = 0;
                let mut paused = false;
                for (key, expr) in fields {
                    if !matches!(*key, scene::NAME | scene::SOURCE | scene::REPEAT | 27..=29) {
                        continue;
                    }
                    if let Some(value) = self.value(position, expr, None)? {
                        match *key {
                            scene::NAME => name = value.as_text()?.to_owned(),
                            scene::SOURCE => path = value.as_text()?.to_owned(),
                            scene::REPEAT => looping = value.number()? != 0,
                            27 => delay = value.number()?.max(0) as u32,
                            28 => paused = value.number()? != 0,
                            29 => volume = value.number()?,
                            _ => unreachable!(),
                        }
                    }
                }
                if !path.is_empty() {
                    let track = if name.is_empty() { path.clone() } else { name };
                    if !self.sounds.iter().any(|existing| existing == &track) {
                        self.sounds.push(track.clone());
                    }
                    self.audio_event(AudioEvent::Play {
                        track,
                        path,
                        looping,
                        volume,
                        delay,
                        paused,
                    });
                }
            }
            (
                "MovieStop",
                [
                    Expression(target),
                    Expression(time),
                    Expression(wait),
                    Expression(stop_events),
                ],
            ) if self.still => {
                let track = self.required(position, target)?.as_text()?.to_owned();
                let millis = self.required(position, time)?.number()?.max(0) as u32;
                // Repeated fade requests must not restart the clock. An
                // immediate stop can still interrupt an existing fade.
                if millis == 0 || !self.scene.media_stopping(&track) {
                    if !self.scene.stop_movie(&track, millis) {
                        if millis == 0 {
                            self.sounds.retain(|name| name != &track);
                        }
                        self.audio_event(AudioEvent::Stop {
                            track: track.clone(),
                            millis,
                        });
                    }
                    if millis > 0
                        && self.scene.media_stopping(&track)
                        && self
                            .value(position, wait, None)?
                            .map_or(Ok(0), |v| v.number())?
                            != 0
                    {
                        let block = self
                            .value(position, stop_events, None)?
                            .map_or(Ok(0), |v| v.number())?
                            != 0;
                        position
                            .locals
                            .insert("\u{1}media_wait".into(), Value::Text(track));
                        if block {
                            position
                                .locals
                                .insert("\u{1}media_block".into(), Value::Flag(1));
                        }
                        return Ok(self.timed_wait(position, millis));
                    }
                }
            }
            ("MediaPlay", [Expression(target)]) if self.still => {
                let track = self.required(position, target)?.as_text()?.to_owned();
                if !self.scene.resume_media(&track) {
                    self.audio_event(AudioEvent::Pause {
                        track,
                        paused: false,
                    });
                }
            }
            (
                "Flip",
                [
                    Expression(_wipe),
                    Expression(_time),
                    Expression(_reverse),
                    Expression(act),
                    ExpressionList(targets),
                    Expression(delete),
                    ExpressionList(_param),
                    Expression(_source),
                    Expression(_stop_event),
                    Expression(_difference_only),
                ],
            ) if self.still => {
                let stay = match self.value(position, act, None)? {
                    Some(value) => value.number()? != 0,
                    None => false,
                };
                let delete = match self.value(position, delete, None)? {
                    Some(value) => value.number()? != 0,
                    None => false,
                };
                let mut names = Vec::new();
                for expr in targets {
                    if let Some(value) = self.value(position, expr, None)? {
                        collect_target_names(&value, &mut names)?;
                    }
                }
                let mode = self
                    .value(position, _wipe, None)?
                    .map_or(Ok(0), |v| v.number())?
                    .max(0) as u32;
                let duration = self
                    .value(position, _time, None)?
                    .map_or(Ok(0), |v| v.number())?
                    .max(0) as u32;
                let reverse = self
                    .value(position, _reverse, None)?
                    .map_or(Ok(0), |v| v.number())?
                    != 0;
                let stop = self
                    .value(position, _stop_event, None)?
                    .map_or(Ok(0), |v| v.number())?
                    != 0;
                let mut params = [0; 2];
                for (i, p) in _param.iter().take(2).enumerate() {
                    params[i] = self
                        .value(position, p, None)?
                        .map_or(Ok(0), |v| v.number())?;
                }
                let hd = self
                    .fade_renderer
                    .filter(|(_, scale)| mode == 1 && *scale > 1.0);
                let render = self.capture_renderer.map(|capture| {
                    move |scene: &Scene| match hd {
                        Some((renderer, scale)) => renderer(scene, scale),
                        None => capture(scene),
                    }
                });
                let before = if self.live_text && mode > 0 && duration > 0 {
                    render.map(|render| render(&self.scene)).transpose()?
                } else {
                    None
                };
                let prepared = self.scene.record_flip(mode > 0 && duration > 0);
                self.scene.flip(stay, &names, delete);
                if let (Some(before), Some(render)) = (before, render) {
                    let after = render(&self.scene)?;
                    self.scene.begin_transition(crate::effects::Transition::new(
                        before, after, mode, duration, reverse, params, prepared,
                    ));
                    if stop {
                        self.blocked_until = self
                            .blocked_until
                            .max(self.elapsed_ms.saturating_add(duration));
                    }
                    return Ok(self.timed_wait(position, duration));
                }
            }
            (
                "GameSave",
                [
                    Expression(slot),
                    Text(resume_page),
                    Argument::Word(resume_index),
                    Expression(caption),
                ],
            ) if self.still => {
                let slot = self.required(position, slot)?.number()?;
                let caption_text = self
                    .value(position, caption, None)?
                    .and_then(|v| format_value(&v).ok())
                    .unwrap_or_default();
                self.pending_slot = Some(SlotRequest::Save {
                    slot,
                    caption: caption_text,
                    after_load: (!resume_page.is_empty()).then(|| crate::script::Target {
                        page: resume_page.clone(),
                        index: *resume_index,
                    }),
                });
            }
            ("GameLoad", [Expression(slot)]) if self.still => {
                let slot = self.required(position, slot)?.number()?;
                self.pending_slot = Some(SlotRequest::Load(slot));
            }
            ("DoEvent", []) if self.live_text => {
                position.spinning = true;
                self.advance(position.clone());
                return Ok(Event::Wait(0));
            }
            ("DoEvent", []) => {}
            ("ClrHist", []) => self.scene.clear_history(),
            ("ClrRead", []) => self.read_marks = crate::save::ReadMarks::default(),
            (
                "CallHist",
                [
                    Expression(target),
                    Expression(start),
                    Expression(height),
                    Expression(_),
                    Expression(format),
                ],
            ) => {
                let target = self.required(position, target)?.as_text()?.to_owned();
                let start = self.required(position, start)?.number()?;
                let height = self.required(position, height)?.number()?;
                let format = match self.value(position, format, None)? {
                    Some(v) => v.as_text()?.to_owned(),
                    None => self
                        .variables
                        .get("メッセージボックス名")
                        .and_then(|v| v.as_text().ok())
                        .unwrap_or("")
                        .to_owned(),
                };
                self.scene.call_history(&target, start, height, &format)?;
            }
            (
                "TextIns",
                [
                    Argument::Novel(raw),
                    Expression(target),
                    Expression(hist),
                    Expression(_),
                    Expression(_),
                ],
            ) if self.still => {
                let target = self.required(position, target)?;
                let target = target.as_text()?;
                // Optional message controls have unconditional TextIns commands too.
                // LiveMaker does not expand their variables when the target was not created.
                if !self.scene.contains(target) {
                    self.advance(position.clone());
                    return Ok(Event::Advance);
                }
                let history_enabled = self
                    .value(position, hist, None)?
                    .map_or(Ok(1), |v| v.number())?
                    != 0;
                let novel = NovelText::parse(raw).map_err(|error| error.to_string())?;
                position.text = Some(TextPlayback {
                    target: target.into(),
                    timings: novel.timings().into(),
                    tokens: novel.tokens.into(),
                    cursor: 0,
                    text: String::new(),
                    history_len: 0,
                    history_enabled,
                    pending_ms: 0,
                    clear: false,
                    line: command.line,
                    phase: TextPhase::Start,
                });
            }
            ("WhileInit", [Expression(expression)]) => {
                self.store(position, expression)?;
            }
            ("While", [Expression(condition), Argument::Word(end)]) => {
                if !condition_true(self.value(position, condition, None)?)? {
                    position.spinning = false;
                    let mut next = position.clone();
                    next.index = *end as usize;
                    self.current = Some(next);
                    return Ok(Event::Advance);
                }
                // LiveMaker keeps handling input inside loops, so a modal loop such as the
                // choice runner can poll a flag that a click handler clears. Park here and let
                // the host deliver events; the condition is checked again on resume.
                if self.loop_turns > SPIN_LIMIT {
                    self.loop_turns = 0;
                    position.spinning = true;
                    self.current = Some(position.clone());
                    return Ok(Event::Wait(0));
                }
            }
            ("WhileLoop", [Expression(update), Argument::Word(start)]) => {
                self.loop_turns = self.loop_turns.saturating_add(1);
                self.store(position, update)?;
                let mut next = position.clone();
                next.index = *start as usize;
                self.current = Some(next);
                return Ok(Event::Advance);
            }
            ("Break" | "Continue", [Expression(condition), Argument::Word(index)]) => {
                if condition_true(self.value(position, condition, None)?)? {
                    let mut next = position.clone();
                    next.index = *index as usize;
                    self.current = Some(next);
                    return Ok(Event::Advance);
                }
            }
            (
                "PropMotion",
                [
                    Expression(motion),
                    Expression(object),
                    Expression(property),
                    Expression(value),
                    Expression(time),
                    Expression(easing),
                    Expression(stop_events),
                ],
            ) if self.still => {
                let name = format_value(&self.required(position, object)?)?;
                if self.scene.contains(&name) {
                    let key = property_id(&self.required(position, property)?)?;
                    let value = self.required(position, value)?;
                    if self.live_text {
                        let motion = format_value(&self.required(position, motion)?)?;
                        let duration = self.required(position, time)?.number()?.max(0) as u32;
                        let easing = match self.required(position, easing)?.number()? {
                            1 => Easing::Accelerate,
                            2 => Easing::Decelerate,
                            _ => Easing::Linear,
                        };
                        self.scene.animate_named(
                            &motion,
                            (&name, key),
                            value.number()?,
                            duration,
                            easing,
                        )?;
                        if self
                            .value(position, stop_events, None)?
                            .is_some_and(|v| v.number().unwrap_or(0) != 0)
                        {
                            self.blocked_until = self
                                .blocked_until
                                .max(self.elapsed_ms.saturating_add(duration));
                        }
                    } else if self.idle_event {
                        let duration = self.required(position, time)?.number()?.max(0) as u32;
                        self.scene.animate(
                            &name,
                            key,
                            value.number()?,
                            duration,
                            Easing::Linear,
                        )?;
                    } else {
                        self.scene.set(&name, key, value)?;
                    }
                }
            }
            ("TextClr", [Expression(object)]) => {
                if let Some(object) = self.value(position, object, None)? {
                    let name = format_value(&object)?;
                    if name.is_empty() {
                        self.scene.clear_messages();
                    } else {
                        self.set_message_text(&name, String::new(), false)?;
                    }
                } else {
                    self.scene.clear_messages();
                }
            }
            (
                "Wait",
                [
                    Expression(condition),
                    Expression(time),
                    Expression(stop_events),
                ],
            ) => {
                if condition_true(self.value(position, condition, None)?)? {
                    let delay = self.required(position, time)?.number()?.max(0) as u32;
                    let stop = self
                        .value(position, stop_events, None)?
                        .map_or(Ok(0), |v| v.number())?
                        != 0;
                    if self.live_text && stop && delay > 0 {
                        self.blocked_until = self
                            .blocked_until
                            .max(self.elapsed_ms.saturating_add(delay));
                    }
                    if self.still && delay == 0 {
                        if !self.live_text {
                            self.scene.remove_one_shot_movies();
                            self.scene.finish_one_shot_cinemas();
                        }
                        // A conditional zero-delay Wait polls until an event clears its condition
                        // (e.g. closing an unlock banner or modal menu). Park here so returning
                        // from the event handler re-checks the condition and resumes the caller.
                        if !is_constant_true(condition) {
                            if !condition_true(self.value(position, condition, None)?)? {
                                position.spinning = false;
                                self.advance(position.clone());
                                return Ok(Event::Advance);
                            }
                            position.spinning = true;
                            self.current = Some(position.clone());
                            return Ok(Event::Wait(0));
                        }
                    }
                    self.loop_turns = 0;
                    position.spinning = (self.idle_event || self.live_text) && delay > 0;
                    if position.spinning {
                        position.locals.insert(
                            "\u{1}wake".into(),
                            Value::Integer(self.elapsed_ms.saturating_add(delay) as i32),
                        );
                    }
                    self.advance(position.clone());
                    return Ok(Event::Wait(delay));
                }
                position.spinning = false;
            }
            ("If", [Expression(condition)]) => {
                let active = condition_true(self.value(position, condition, None)?)?;
                position.branches.push((command.indent, active));
                return Ok(self.enter_branch(position, command.indent, active));
            }
            ("Elseif", [Expression(condition)]) => {
                let matched = match position.branches.last() {
                    Some(&(depth, matched)) if depth == command.indent => matched,
                    _ => {
                        let active = condition_true(self.value(position, condition, None)?)?;
                        position.branches.push((command.indent, active));
                        return Ok(self.enter_branch(position, command.indent, active));
                    }
                };
                let active = !matched && condition_true(self.value(position, condition, None)?)?;
                if let Some((_, taken)) = position.branches.last_mut() {
                    *taken |= active;
                }
                return Ok(self.enter_branch(position, command.indent, active));
            }
            ("Else", []) => {
                let matched = match position.branches.last() {
                    Some(&(depth, _)) if depth == command.indent => {
                        position.branches.pop().unwrap().1
                    }
                    _ => true,
                };
                return Ok(self.enter_branch(position, command.indent, !matched));
            }
            ("Jump", [Target(target), Expression(condition)]) => {
                if condition_true(self.value(position, condition, None)?)? {
                    let mut destination = self.resolve(&position.page, target)?;
                    destination.sender.clone_from(&position.sender);
                    destination.parameters.clone_from(&position.parameters);
                    destination.event_root = position.event_root;
                    destination
                        .result_target
                        .clone_from(&position.result_target);
                    destination.close_menu.clone_from(&position.close_menu);
                    if destination.page == position.page {
                        destination.locals.clone_from(&position.locals);
                    } else if let Some(result) = position.locals.get("@Result") {
                        destination.locals.insert("@Result".into(), result.clone());
                    }
                    if let Some(source) = position.locals.get("\u{1}event_source") {
                        destination
                            .locals
                            .insert("\u{1}event_source".into(), source.clone());
                    }
                    let event = Event::Jump(destination.page.clone(), target.index);
                    self.current = Some(destination);
                    return Ok(event);
                }
            }
            (
                "Call",
                [
                    Target(target),
                    Text(result),
                    Expression(condition),
                    ExpressionList(arguments),
                ],
            ) => {
                if condition_true(self.value(position, condition, None)?)? {
                    if self.returns.len() >= MAX_CALL_DEPTH {
                        return Err("call stack limit reached".into());
                    }
                    let mut destination = self.resolve(&position.page, target)?;
                    destination.sender.clone_from(&position.sender);
                    destination.parameters = arguments
                        .iter()
                        .map(|argument| self.required(position, argument))
                        .collect::<Result<Vec<_>, String>>()?;
                    destination
                        .locals
                        .insert("@Result".into(), Value::Integer(0));
                    if !result.is_empty() {
                        destination.result_target = Some(result.clone());
                    }
                    let event = Event::Call(
                        destination.page.clone(),
                        target.index,
                        destination.parameters.len(),
                    );
                    let mut next = position.clone();
                    next.index += 1;
                    self.returns.push(next);
                    self.current = Some(destination);
                    return Ok(event);
                }
            }
            ("Exit", [Expression(condition)]) => {
                if condition_true(self.value(position, condition, None)?)? {
                    self.return_from(position.clone());
                    return Ok(Event::Return);
                }
            }
            ("Terminate", []) => {
                self.request_termination()?;
                return Ok(if self.terminated {
                    Event::Return
                } else {
                    Event::Advance
                });
            }
            ("Reset" | "PCReset", [Target(target), Byte(_)]) if self.still => {
                let destination = self.resolve(&position.page, target)?;
                let event = Event::Reset(destination.page.clone(), target.index);
                self.current = Some(destination);
                self.returns.clear();
                return Ok(event);
            }
            ("Label" | "Comment", _) => {}
            _ => return Err("command is parsed but has no runtime implementation".into()),
        }
        self.advance(position.clone());
        Ok(Event::Advance)
    }

    fn timed_wait(&mut self, position: &mut Position, millis: u32) -> Event {
        position.spinning = true;
        let wake = self.elapsed_ms.saturating_add(millis);
        position
            .locals
            .insert("\u{1}wake".into(), Value::Integer(wake as i32));
        self.advance(position.clone());
        Event::Wait(millis)
    }

    fn advance(&mut self, mut position: Position) {
        position.index += 1;
        self.current = Some(position);
    }

    fn play_text(
        &mut self,
        position: &Position,
        state: &mut TextPlayback,
    ) -> Result<TextStep, String> {
        match state.phase {
            TextPhase::Start => {
                state.phase = TextPhase::Playing;
                return Ok(TextStep::Handler(TextHandler::PlayStart));
            }
            TextPhase::Page { finished } => {
                state.phase = if finished {
                    TextPhase::Finished
                } else {
                    TextPhase::Start
                };
                self.loop_turns = 0;
                return Ok(TextStep::Yield(Event::Page));
            }
            TextPhase::Finished | TextPhase::Playing => {}
        }
        if state.clear {
            state.text.clear();
            state.history_len = 0;
            self.set_message_text(&state.target, String::new(), false)?;
            state.clear = false;
        }
        if matches!(state.phase, TextPhase::Finished) {
            return Ok(TextStep::Finished);
        }
        let tokens = std::sync::Arc::clone(&state.tokens);
        let live_script = self.live_text
            && self
                .scene
                .get(&state.target, 34, None)
                .as_text()
                .is_ok_and(|s| s.contains("メッセージボックス\\イベント"));
        let speed = self
            .scene
            .get(&state.target, 83, None)
            .number()
            .unwrap_or(50);
        while let Some(token) = tokens.get(state.cursor) {
            // The typewriter is asynchronous. Let the host draw the text
            // before a following motion, wait or clear can overwrite it.
            if live_script
                && state.pending_ms > 0
                && let Token::Event(event) = token
                && (scripted_text_event(event)
                    || event.trim_matches('\u{1}').lines().next() == Some("TEXTCLEAR"))
            {
                self.set_message_text(&state.target, state.text.clone(), false)?;
                let millis = std::mem::take(&mut state.pending_ms);
                self.loop_turns = 0;
                return Ok(TextStep::Yield(Event::TextDelay {
                    millis,
                    skippable: true,
                }));
            }
            let previous_len = state.text.len();
            state.cursor += 1;
            let pause = match token {
                Token::Character(ch) => {
                    self.scene.set_text_timing(
                        &state.target,
                        state.text.chars().count(),
                        state.timings[state.cursor - 1],
                    );
                    state.text.push(*ch);
                    None
                }
                Token::StyledCharacter {
                    character,
                    color,
                    link,
                    style,
                } => {
                    self.scene.set_text_timing(
                        &state.target,
                        state.text.chars().count(),
                        state.timings[state.cursor - 1],
                    );
                    self.scene.set_text_style(
                        &state.target,
                        state.text.chars().count(),
                        *color,
                        *link,
                        *style,
                    );
                    state.text.push(*character);
                    None
                }
                Token::Break(0 | 4) => {
                    state.text.push('\n');
                    None
                }
                Token::Break(1 | 3) => {
                    state.pending_ms = 0;
                    // MESOFF ends a message before its trailing page separator. That
                    // separator cannot wait for a click in a hidden message window.
                    if !self.scene.layers().iter().any(|l| l.name == state.target) {
                        state.text.clear();
                        state.history_len = 0;
                        state.clear = false;
                        continue;
                    }
                    state.clear = matches!(token, Token::Break(1)) && !state.text.trim().is_empty();
                    // pylivemaker's BreakType calls these PAGE (1) and CLEAR (3),
                    // distinct from PAUSE events. Preserve the port's click waits and
                    // use PLAYEND for their next-page cursor, not NOTIFY's continue cursor.
                    Some(TextHandler::PlayEnd)
                }
                Token::Variable(name) | Token::StyledVariable { name, .. } => {
                    let value = position
                        .locals
                        .get(name)
                        .or_else(|| self.variables.get(name))
                        .ok_or_else(|| format!("text variable {name:?} has no value"))?;
                    let value = format_value(value)?;
                    let start = state.text.chars().count();
                    for i in 0..value.chars().count() {
                        self.scene.set_text_timing(
                            &state.target,
                            start + i,
                            state.timings[state.cursor - 1],
                        );
                    }
                    if let Token::StyledVariable {
                        color, link, style, ..
                    } = token
                    {
                        let first = state.text.chars().count();
                        for (i, _) in value.chars().enumerate() {
                            self.scene.set_text_style(
                                &state.target,
                                first + i,
                                *color,
                                *link,
                                *style,
                            );
                        }
                    }
                    state.text.push_str(&value);
                    None
                }
                Token::Event(event) if live_script && scripted_text_event(event) => {
                    let trailing =
                        matches!(tokens.get(state.cursor), Some(Token::Break(0 | 1 | 3 | 4)));
                    self.set_message_text(&state.target, state.text.clone(), trailing)?;
                    return Ok(TextStep::Handler(TextHandler::NotifyEvent(event.clone())));
                }
                Token::Event(event) => match self.text_event(&state.target, event)? {
                    TextFlow::Continue => None,
                    TextFlow::Clear => {
                        self.record_text_history_delta(state);
                        state.text.clear();
                        state.history_len = 0;
                        self.set_message_text(&state.target, String::new(), false)?;
                        None
                    }
                    TextFlow::Page => Some(TextHandler::NotifyPause),
                    TextFlow::Delay { millis, skippable } => {
                        self.loop_turns = 0;
                        let trailing =
                            matches!(tokens.get(state.cursor), Some(Token::Break(0 | 1 | 3 | 4)));
                        self.set_message_text(&state.target, state.text.clone(), trailing)?;
                        return Ok(TextStep::Yield(Event::TextDelay { millis, skippable }));
                    }
                },
                _ => return Err("unsupported interactive TpWord token".into()),
            };
            if live_script && state.text.len() > previous_len && !matches!(token, Token::Break(_)) {
                let count = state.text[previous_len..].chars().count() as u32;
                state.pending_ms = state.pending_ms.saturating_add(
                    count.saturating_mul(char_delay_ms(speed, state.timings[state.cursor - 1])),
                );
                // The native OnPlaying handler brings the box back from
                // MESOFF on the first printable character (even without MESON).
                if state.text[..previous_len].trim().is_empty()
                    && !state.text.trim().is_empty()
                    && !self.scene.layers().iter().any(|l| l.name == state.target)
                {
                    self.set_message_text(&state.target, state.text.clone(), false)?;
                    return Ok(TextStep::Handler(TextHandler::Playing));
                }
            }
            if let Some(handler) = pause {
                state.pending_ms = 0;
                let waiting = !state.text.trim().is_empty();
                if waiting || matches!(handler, TextHandler::NotifyPause) {
                    let trailing = matches!(handler, TextHandler::PlayEnd)
                        || matches!(tokens.get(state.cursor), Some(Token::Break(0 | 1 | 3 | 4)));
                    self.set_message_text(&state.target, state.text.clone(), trailing)?;
                    if waiting {
                        self.record_text_history_delta(state);
                        self.mark_text_read(position, state, true);
                        state.phase = TextPhase::Page {
                            finished: state.cursor == tokens.len()
                                && matches!(handler, TextHandler::PlayEnd),
                        };
                    }
                    return Ok(TextStep::Handler(handler));
                }
            }
        }
        if !state.text.is_empty() {
            let since_break = tokens
                .iter()
                .rposition(|t| matches!(t, Token::Break(1 | 3)))
                .map_or(0, |i| i + 1);
            if tokens[since_break..].iter().any(|t| {
                matches!(
                    t,
                    Token::Character(_)
                        | Token::StyledCharacter { .. }
                        | Token::Variable(_)
                        | Token::StyledVariable { .. }
                )
            }) {
                self.record_text_history_delta(state);
            }
            self.set_message_text(&state.target, state.text.clone(), true)?;
            self.mark_text_read(position, state, false);
        }
        state.phase = TextPhase::Finished;
        Ok(TextStep::Handler(TextHandler::PlayEnd))
    }

    fn set_message_text(
        &mut self,
        target: &str,
        text: String,
        trailing_break: bool,
    ) -> Result<(), String> {
        let trailing = trailing_break && !text.is_empty() && !text.ends_with('\n');
        self.scene.set(target, scene::TEXT, Value::Text(text))?;
        self.scene.set(
            target,
            scene::TEXT_TRAILING_BREAK,
            Value::Flag(u8::from(trailing)),
        )
    }

    fn record_text_history_delta(&mut self, state: &mut TextPlayback) {
        if !state.history_enabled {
            return;
        }
        let format = self
            .variables
            .get("メッセージボックス名")
            .and_then(|v| v.as_text().ok());
        let mut byte_start = state.history_len.min(state.text.len());
        if byte_start > 0 {
            let trimmed = state.text[byte_start..].trim_start_matches('\n');
            byte_start = state.text.len() - trimmed.len();
        }
        let delta = &state.text[byte_start..];
        if delta.is_empty() {
            return;
        }
        let start_char = state.text[..byte_start].chars().count();
        self.scene
            .record_history_slice(&state.target, delta, start_char, format);
        state.history_len = state.text.len();
    }

    fn dispatch_text_handler(&mut self, event: TextHandler, target: &str) -> Result<bool, String> {
        let effect = matches!(&event, TextHandler::NotifyEvent(_));
        let read = self
            .current
            .as_ref()
            .and_then(|p| {
                let text = p.text.as_ref()?;
                Some(self.read_marks.contains(
                    &p.page,
                    self.text_instruction(p, text),
                    text_ordinal(text),
                ))
            })
            .unwrap_or(false);
        let (key, parameters) = match event {
            TextHandler::PlayStart => (0x66, vec![Value::Text(u8::from(read).to_string())]),
            TextHandler::Playing => (33, Vec::new()),
            TextHandler::NotifyPause => (0x22, vec![Value::Text("PAUSE".into())]),
            TextHandler::PlayEnd => (0x2c, Vec::new()),
            TextHandler::NotifyEvent(event) => (
                0x22,
                event
                    .trim_matches('\u{1}')
                    .split('\n')
                    .map(|s| Value::Text(s.trim_end_matches('\r').into()))
                    .collect(),
            ),
        };
        if let Value::Text(handler) = self.scene.get(target, key, None)
            && !handler.is_empty()
        {
            if self.returns.len() >= MAX_CALL_DEPTH {
                return Err("text event call depth exceeded".into());
            }
            // The phase is saved on the caller before dispatch. Exit, EOF and nested Calls
            // return through the ordinary event stack without repeating the notification.
            self.dispatch(&handler, target)?;
            if let Some(position) = self.current.as_mut() {
                position.parameters = parameters;
                if effect {
                    position
                        .locals
                        .insert("\u{1}text_effect".into(), Value::Flag(1));
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn text_instruction(&self, position: &Position, text: &TextPlayback) -> u32 {
        self.scripts[&position.page]
            .commands
            .iter()
            .position(|c| c.name == "TextIns" && c.line == text.line)
            .unwrap_or(position.index.saturating_sub(1)) as u32
    }

    fn mark_text_read(&mut self, position: &Position, text: &TextPlayback, paused: bool) {
        let ordinal = text_ordinal(text).saturating_sub(u32::from(paused));
        self.read_marks.insert(
            &position.page,
            self.text_instruction(position, text),
            ordinal,
        );
    }

    fn text_event(&mut self, target: &str, event: &str) -> Result<TextFlow, String> {
        let mut fields = event.trim_matches('\u{1}').lines();
        let command = fields.next().unwrap_or("");
        match command {
            "" | "NOREPAGE" | "REPAGE" | "LOCK" | "UNLOCK" => {}
            "TEXTCLEAR" => return Ok(TextFlow::Clear),
            "QUAKE" => {
                let names = fields.next().ok_or("shake has no target")?;
                let mode = fields.next().unwrap_or("QUAKE");
                let staggered = fields.next() == Some("1");
                let x = unsigned(fields.next()).min(4096);
                let y = unsigned(fields.next()).min(4096);
                let duration = unsigned(fields.next());
                let cycle = unsigned(fields.next()).max(1);
                if self.live_text {
                    self.scene
                        .shake(names, mode, staggered, (x, y), duration, cycle);
                }
            }
            "QUAKESTOP" => self.scene.stop_shake(unsigned(fields.next())),
            "PLAYMOVIE" => {
                let source = fields.next().ok_or("movie has no source")?;
                let zoom = unsigned(fields.next()).clamp(1, 1024);
                let x = fields.next().unwrap_or("C");
                let y = fields.next().unwrap_or("C");
                let repeat = fields.next() == Some("REPEAT");
                let overlay = fields.next() == Some("TRUE");
                let priority = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let alpha = fields
                    .next()
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(255);
                let (screen_width, screen_height) = self.scene.size();
                let width = (screen_width * zoom / 256).max(1) as i32;
                let height = (screen_height * zoom / 256).max(1) as i32;
                let mut movie = Component::new(Kind::Movie, "ムービー".into());
                movie.fields.extend([
                    (scene::SOURCE, Value::Text(format!("MOVIE/{source}"))),
                    (
                        scene::LEFT,
                        Value::Integer(aligned(x, screen_width as i32 - width)),
                    ),
                    (
                        scene::TOP,
                        Value::Integer(aligned(y, screen_height as i32 - height)),
                    ),
                    (scene::WIDTH, Value::Integer(width)),
                    (scene::HEIGHT, Value::Integer(height)),
                    (scene::REPEAT, Value::Flag(u8::from(repeat))),
                    (
                        scene::PRIORITY,
                        Value::Integer(if overlay { i32::MAX } else { priority }),
                    ),
                    (
                        scene::ALPHA,
                        Value::Integer(if overlay { 255 } else { alpha }),
                    ),
                ]);
                self.scene.insert(movie)?;
            }
            "STOPMOVIE" => self.scene.delete("ムービー"),
            "WAITPLAY" => {
                let target = fields.next().unwrap_or("");
                let millis = self.scene.cinema_millis(target);
                let millis = if millis > 0 {
                    millis
                } else {
                    self.scene.sound_millis(target)
                };
                return Ok(self.text_delay(millis, fields.next() == Some("CLICK")));
            }
            "PAUSE" => return Ok(TextFlow::Page),
            "WAIT" => {
                return Ok(self.text_delay(unsigned(fields.next()), fields.next() == Some("CLICK")));
            }
            "MOTION" => {
                let motion = fields.next().unwrap_or("");
                let name = fields.next().ok_or("motion has no target")?;
                let property = fields
                    .next()
                    .ok_or("motion has no property")?
                    .parse::<usize>()
                    .map_err(|error| error.to_string())?;
                let target = fields
                    .next()
                    .ok_or("motion has no value")?
                    .parse::<i32>()
                    .map_err(|error| error.to_string())?;
                let millis = unsigned(fields.next());
                let easing = match fields.next() {
                    Some("ACC" | "INC") => Easing::Accelerate,
                    Some("DEC") => Easing::Decelerate,
                    _ => Easing::Linear,
                };
                if matches!(
                    property.checked_add(1),
                    Some(scene::LEFT | scene::TOP | scene::ALPHA)
                ) {
                    let duration = if self.live_text { millis } else { 0 };
                    self.scene.animate_named(
                        motion,
                        (name, property + 1),
                        target,
                        duration,
                        easing,
                    )?;
                } else {
                    return Err(format!("unsupported TpWord MOTION property {property}"));
                }
                if fields.next() == Some("WAIT") {
                    return Ok(self.text_delay(millis, true));
                }
            }
            "PLAYSND" => {
                let path = fields.next().ok_or("sound has no source")?;
                let track = fields.next().ok_or("sound has no track")?;
                let looping = fields.next() == Some("REPEAT");
                let volume = fields
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(1000);
                let delay = unsigned(fields.next());
                if !self.sounds.iter().any(|name| name == track) {
                    self.sounds.push(track.into());
                }
                self.audio_event(AudioEvent::Play {
                    track: track.into(),
                    path: format!("サウンド/{path}"),
                    looping,
                    volume,
                    delay,
                    paused: false,
                });
            }
            "STOPSND" | "CHGVOL" => {
                let track = fields.next().ok_or("sound has no track")?.to_owned();
                if command == "STOPSND" {
                    self.sounds.retain(|name| name != &track);
                }
                let value = if command == "CHGVOL" {
                    fields.next().and_then(|volume| volume.parse::<i32>().ok())
                } else {
                    None
                };
                let millis = unsigned(fields.next());
                let event = match value {
                    Some(value) => AudioEvent::Volume {
                        track,
                        value,
                        millis,
                    },
                    None => AudioEvent::Stop { track, millis },
                };
                self.audio_event(event);
                if fields.next() == Some("WAIT") {
                    return Ok(self.text_delay(millis, true));
                }
            }
            "MESEND" => {
                self.variables
                    .insert("__メッセージ終了".into(), Value::Flag(1));
            }
            "MENUDISABLED" | "MENUENABLED" => {
                self.variables.insert(
                    "右クリックメニュー禁止".into(),
                    Value::Flag(u8::from(command == "MENUDISABLED")),
                );
            }
            "SAVELOADENABLE" | "SAVELOADDISABLE" => {
                self.variables.insert(
                    "セーブロード禁止".into(),
                    Value::Flag(u8::from(command == "SAVELOADDISABLE")),
                );
            }
            "MESON" | "MESOFF" => {
                let parent = self.scene.get(target, scene::PARENT, None);
                let parent = parent.as_text()?;
                let object = if parent.is_empty() { target } else { parent };
                self.scene.set(
                    object,
                    scene::VISIBLE,
                    Value::Flag(u8::from(command == "MESON")),
                )?;
            }
            "DELETECG" => {
                let names = fields.next().unwrap_or("");
                let fade = fields.next() == Some("1");
                let millis = unsigned(fields.next());
                let duration = if fade && self.live_text { millis } else { 0 };
                for name in names.split(',') {
                    self.scene.fade_out(name, duration)?;
                }
            }
            "CREATECG" | "CHANGECG" => {
                let name = fields.next().ok_or("graphic event has no name")?;
                let path = fields.next().ok_or("graphic event has no path")?;
                let mode = fields.next().unwrap_or("");
                let extension = path.rsplit_once('.').map_or("", |(_, ext)| ext);
                let color = path
                    .strip_prefix('$')
                    .and_then(|hex| i32::from_str_radix(hex, 16).ok());
                if extension.eq_ignore_ascii_case("gal")
                    || extension.eq_ignore_ascii_case("lcm")
                    || extension.eq_ignore_ascii_case("lmt")
                    || color.is_some()
                {
                    let bytes = if color.is_some() {
                        Vec::new()
                    } else {
                        self.archive
                            .read(path)
                            .map_err(|e| format!("{path}: {e}"))?
                    };
                    let mut component = if extension.eq_ignore_ascii_case("gal") || color.is_some()
                    {
                        Component::new(Kind::Image, name.into())
                    } else {
                        Component::new(Kind::Cinema, name.into())
                    };
                    let (width, height) = if component.kind == Kind::Image {
                        let bitmap = if let Some(color) = color {
                            let (w, h) = self.scene.size();
                            let [r, g, b, _] = color.to_le_bytes();
                            component.fields.insert(9, Value::Integer(color));
                            crate::gal::Bitmap {
                                width: w as usize,
                                height: h as usize,
                                rgba: [r, g, b, 255].repeat(w as usize * h as usize),
                                opaque: true,
                                hd: None,
                            }
                        } else {
                            crate::gal::decode_named(path, &bytes)
                                .map_err(|e| format!("{path}: {e}"))?
                        };
                        let size = (bitmap.width as i32, bitmap.height as i32);
                        component.bitmap = Some(bitmap);
                        size
                    } else {
                        match self.load_cinema(path, &bytes, mode == "REPEAT") {
                            Ok(cinema) => {
                                let size = cinema.size;
                                component.cinema = Some(cinema);
                                component.cinema_component_alpha = true;
                                size
                            }
                            Err(error) => {
                                let _ = writeln!(io::stderr(), "LiveCinema {path}: {error}");
                                return Ok(TextFlow::Continue);
                            }
                        }
                    };
                    if command == "CHANGECG"
                        && self.scene.contains(name)
                        && let Some(bitmap) = component.bitmap
                    {
                        let fade = fields.next().is_some_and(|s| !s.is_empty() && s != "0");
                        let millis = unsigned(fields.next());
                        let alpha = fields
                            .nth(6)
                            .and_then(|value| value.parse().ok())
                            .unwrap_or(255);
                        let duration = if fade && self.live_text { millis } else { 0 };
                        self.scene
                            .change_bitmap(name, path.to_owned(), bitmap, alpha, duration);
                        return Ok(self.text_delay(if mode == "WAIT" { millis } else { 0 }, true));
                    }
                    let (screen_width, screen_height) = self.scene.size();
                    let mut x = "C";
                    let mut y = "B";
                    let mut priority = 0;
                    let mut duration = 0;
                    let mut alpha = 255;
                    if command == "CREATECG" {
                        fields.next(); // Target canvas.
                        x = fields.next().unwrap_or("C");
                        y = fields.next().unwrap_or("B");
                        priority = fields
                            .next()
                            .and_then(|value| value.parse().ok())
                            .unwrap_or(0);
                        let fade = fields.next().is_some_and(|s| !s.is_empty() && s != "0");
                        let millis = unsigned(fields.next());
                        if fade && self.live_text {
                            duration = millis;
                        }
                        alpha = fields
                            .nth(6)
                            .and_then(|value| value.parse().ok())
                            .unwrap_or(255);
                    }
                    component.fields.extend([
                        (scene::WIDTH, Value::Integer(width)),
                        (scene::HEIGHT, Value::Integer(height)),
                        (
                            scene::LEFT,
                            Value::Integer(aligned(x, screen_width as i32 - width)),
                        ),
                        (
                            scene::TOP,
                            Value::Integer(aligned(y, screen_height as i32 - height)),
                        ),
                        (scene::SOURCE, Value::Text(path.to_owned())),
                        (scene::PRIORITY, Value::Integer(priority)),
                        (
                            scene::ALPHA,
                            Value::Integer(if duration == 0 { alpha } else { 0 }),
                        ),
                    ]);
                    self.scene.insert(component)?;
                    if duration != 0 {
                        self.scene
                            .animate(name, scene::ALPHA, alpha, duration, Easing::Linear)?;
                    }
                }
            }
            _ => return Err(format!("TpWord event {command} is not implemented")),
        }
        Ok(TextFlow::Continue)
    }

    fn text_delay(&self, millis: u32, skippable: bool) -> TextFlow {
        if self.live_text && millis != 0 {
            TextFlow::Delay { millis, skippable }
        } else {
            TextFlow::Continue
        }
    }

    fn store(&mut self, position: &mut Position, expression: &Expression) -> Result<(), String> {
        let evaluation = self.evaluate(position, expression, None)?;
        self.commit_bindings(position, evaluation.bindings)?;
        for (format, pages) in evaluation.history_pages {
            self.scene.history_limit(&format, pages)?;
        }
        if evaluation.delete_stack > 0 {
            let keep = self.returns.len().saturating_sub(evaluation.delete_stack);
            self.returns.truncate(keep);
        }
        Ok(())
    }

    fn commit_bindings(
        &mut self,
        position: &mut Position,
        bindings: HashMap<String, Value>,
    ) -> Result<(), String> {
        for (name, value) in bindings {
            if name.starts_with("____") {
                continue;
            }
            if name.eq_ignore_ascii_case("@MouseX") {
                self.mouse.0 = value.number()?;
                continue;
            }
            if name.eq_ignore_ascii_case("@MouseY") {
                self.mouse.1 = value.number()?;
                continue;
            }
            if name.eq_ignore_ascii_case("@ActiveCompo") {
                self.active_component = format_value(&value)?;
                continue;
            }
            let name = if name.eq_ignore_ascii_case("@Temp") {
                self.temp.clone().ok_or("@Temp has no bound variable")?
            } else if name.eq_ignore_ascii_case("@Result") {
                "@Result".into()
            } else {
                name
            };
            // A database string assigned to an integer counter must still
            // compare numerically against the next field (e.g. 99 < "100").
            // Don't change string-to-string comparisons or padded identifiers.
            let previous = position
                .locals
                .get(&name)
                .or_else(|| self.variables.get(&name));
            let value = match (&value, previous) {
                (Value::Text(text), Some(Value::Integer(_))) if !name.starts_with('@') => {
                    if let Ok(n) = text.parse::<i32>()
                        && text == &n.to_string()
                    {
                        Value::Integer(n)
                    } else {
                        value
                    }
                }
                _ => value,
            };
            if let Some(local) = position.locals.get_mut(&name) {
                *local = value;
            } else {
                self.variables.insert(name, value);
            }
        }
        Ok(())
    }

    fn required(
        &mut self,
        position: &mut Position,
        expression: &Expression,
    ) -> Result<Value, String> {
        self.value(position, expression, None)?
            .ok_or_else(|| "expected a value".into())
    }

    fn value(
        &mut self,
        position: &mut Position,
        expression: &Expression,
        staged: Option<&Component>,
    ) -> Result<Option<Value>, String> {
        let result = self.evaluate(position, expression, staged)?;
        if !result.history_pages.is_empty() {
            return Err("history settings cannot be changed here".into());
        }
        let value = expression
            .last()
            .and_then(|last| result.bindings.get(&last.destination).cloned());
        self.commit_bindings(position, result.bindings)?;
        if result.delete_stack > 0 {
            let keep = self.returns.len().saturating_sub(result.delete_stack);
            self.returns.truncate(keep);
        }
        Ok(value)
    }

    fn evaluate(
        &mut self,
        position: &Position,
        expression: &Expression,
        staged: Option<&Component>,
    ) -> Result<Evaluation, String> {
        evaluate(
            Inputs {
                globals: &self.variables,
                position,
                scene: &mut self.scene,
                archive: &mut self.archive,
                database: &mut self.database,
                var_stack: &mut self.var_stack,
                mem_files: &mut self.mem_files,
                snapshots: &mut self.snapshots,
                save_captions: &self.save_captions,
                capture_renderer: self.capture_renderer,
                save_dir: self.save_dir.as_deref(),
                temp: &mut self.temp,
                random: &mut self.random,
                ticks: self.elapsed_ms as i32,
                call_depth: self.returns.len() as i32,
                staged,
                sounds: &mut self.sounds,
                audio: &mut self.audio,
                mouse: self.mouse,
                mouse_buttons: self.mouse_buttons,
                keys_down: &self.keys_down,
                clicks: &self.clicks,
                click_mask: &self.click_mask,
                active_component: &self.active_component,
                suppressed_keys: &self.suppressed_keys,
            },
            expression,
        )
    }

    fn enter_branch(&mut self, position: &Position, indent: u32, active: bool) -> Event {
        let mut next = position.clone();
        next.index += 1;
        if !active {
            let commands = &self.scripts[&next.page].commands;
            while commands
                .get(next.index)
                .is_some_and(|command| command.indent > indent)
            {
                next.index += 1;
            }
        }
        self.current = Some(next);
        Event::Advance
    }

    // A caller suspended in its last Call, Wait or TextIns points one past
    // the script. It returns naturally on the next step. Jumps still require
    // an actual instruction.
    fn resolve_saved_position(&mut self, page: &str, index: u32) -> Result<Position, String> {
        let mut frame = self.resolve(
            page,
            &Target {
                page: page.into(),
                index: 0,
            },
        )?;
        if index as usize > self.scripts[&frame.page].commands.len() {
            return Err(format!("{page}: invalid saved instruction index {index}"));
        }
        frame.index = index as usize;
        Ok(frame)
    }

    fn resolve(&mut self, current: &str, target: &Target) -> Result<Position, String> {
        let mut page = if target.page.is_empty() {
            current.to_owned()
        } else {
            normalize(&target.page)
        };
        match page.rsplit_once('.').map(|(_, extension)| extension) {
            Some(extension) if extension.eq_ignore_ascii_case("lsc") => {
                page.truncate(page.len() - 3);
                page.push_str("lsb");
            }
            None => page.push_str(".lsb"),
            _ => {}
        }
        if !self.scripts.contains_key(&page) {
            let raw = self
                .archive
                .read(&page)
                .map_err(|error| error.to_string())?;
            let script = Script::parse(&raw).map_err(|error| format!("{page}: {error}"))?;
            self.scripts.insert(page.clone(), script);
        }
        let commands = &self.scripts[&page].commands;
        let index = target.index as usize;
        if index >= commands.len() {
            return Err(format!("{page}: missing instruction index {index}"));
        }
        Ok(Position {
            page,
            index,
            branches: Vec::new(),
            parameters: Vec::new(),
            locals: HashMap::new(),
            sender: String::new(),
            spinning: false,
            event_root: false,
            result_target: None,
            close_menu: None,
            text: None,
        })
    }
}

/// Read an archived asset. The novel system's default cursors are stored as `_name.gal`
/// while its scripts name them without the underscore; the script's name stays in SOURCE.
fn original_text_cursor(
    novel: &NovelText,
    saved: &crate::original_save::TextState,
    variables: &HashMap<String, Value>,
) -> io::Result<(usize, String, bool, bool)> {
    let mut groups = Vec::new();
    let mut start = 0;
    for (i, t) in novel.tokens.iter().enumerate() {
        if matches!(t, Token::Break(1)) {
            groups.push((start, i));
            start = i + 1;
        }
    }
    groups.push((start, novel.tokens.len()));
    let mut input = saved.bytes.as_slice();
    let mut result = None;
    for (ordinal, (start, end)) in groups.into_iter().enumerate() {
        crate::read::take(&mut input, 13)?;
        crate::read::string(&mut input)?;
        let mut shown = String::new();
        let mut last_visible = start;
        let mut has_hidden = false;
        for (i, token) in novel.tokens[start..end].iter().enumerate() {
            match token {
                Token::Character(ch) | Token::StyledCharacter { character: ch, .. } => {
                    let alpha = crate::read::u32_le(&mut input)?;
                    if alpha != 0 {
                        if has_hidden {
                            return Err(crate::read::invalid(
                                "noncontiguous original text visibility",
                            ));
                        }
                        shown.push(*ch);
                        last_visible = start + i + 1;
                    } else {
                        has_hidden = true;
                    }
                }
                Token::Image(_) => {
                    crate::read::u32_le(&mut input)?;
                }
                Token::Break(0 | 4) if !has_hidden => shown.push('\n'),
                Token::Variable(name) | Token::StyledVariable { name, .. } if !has_hidden => {
                    if let Some(value) = variables.get(name) {
                        shown.push_str(&format_value(value).map_err(crate::read::invalid)?);
                    }
                }
                _ => {}
            }
        }
        if ordinal == saved.ordinal as usize {
            let mut cursor = last_visible;
            let mut clear = false;
            while let Some(token) = novel.tokens.get(cursor) {
                if matches!(
                    token,
                    Token::Character(_)
                        | Token::StyledCharacter { .. }
                        | Token::Variable(_)
                        | Token::StyledVariable { .. }
                ) {
                    break;
                }
                cursor += 1;
                if matches!(token, Token::Break(1 | 3)) {
                    clear = matches!(token, Token::Break(1));
                    break;
                }
                if matches!(token,Token::Event(e) if e.trim_matches('\u{1}').lines().next()==Some("PAUSE"))
                {
                    break;
                }
            }
            let trailing_break = shown.ends_with('\n') || clear;
            result = Some((
                cursor,
                shown.trim_end_matches('\n').to_owned(),
                clear,
                trailing_break,
            ));
        }
    }
    if !input.is_empty() {
        return Err(crate::read::invalid(
            "original text state has trailing glyph data",
        ));
    }
    result.ok_or_else(|| crate::read::invalid("original text page is out of range"))
}

fn read_asset<R: Read + Seek>(archive: &mut Archive<R>, path: &str) -> io::Result<Vec<u8>> {
    archive.read(path).or_else(|error| {
        let normalized = normalize(path);
        match normalized.rsplit_once('/') {
            Some((dir, name)) if error.kind() == io::ErrorKind::NotFound => {
                archive.read(&format!("{dir}/_{name}")).map_err(|_| error)
            }
            _ => Err(error),
        }
    })
}

// ImgNew layout expressions refer to the stage size before the fields
// controlling playback (repeat and start frame) have been evaluated.
fn set_stage_size(component: &mut Component, bytes: &[u8]) -> io::Result<()> {
    let mut dimensions = bytes
        .get(13..21)
        .ok_or_else(|| crate::read::invalid("missing timeline dimensions"))?;
    for key in [scene::WIDTH, scene::HEIGHT] {
        let value = crate::read::u32_le(&mut dimensions)? as i32;
        component.fields.insert(key, Value::Integer(value.max(0)));
    }
    Ok(())
}

fn parse_cinema<R: Read + Seek>(
    archive: &mut Archive<R>,
    path: &str,
    bytes: &[u8],
    looping: bool,
) -> io::Result<Cinema> {
    Cinema::parse_animated(bytes, path, looping, |asset| {
        crate::gal::decode_animation_named(asset, &read_asset(archive, asset)?)
            .map_err(|error| io::Error::other(format!("{asset}: {error}")))
    })
}

/// `SetProp(image, 2, path)` swaps the picture: GAL stills and LiveCinema files are both used.
/// Other components and properties are stored as plain fields.
fn set_property<R: Read + Seek>(
    scene: &mut Scene,
    archive: &mut Archive<R>,
    snapshots: &HashMap<String, crate::gal::Bitmap>,
    media: (&mut Option<Vec<AudioEvent>>, &mut Vec<String>),
    name: &str,
    key: usize,
    value: Value,
) -> Result<(), String> {
    if scene.is_sound(name) {
        // Audio slots are replaceable: scripts rename the next background track
        // into a slot that can still contain the outgoing/fading sound.
        if key == scene::NAME {
            let target = value.as_text()?;
            if target != name && scene.is_sound(target) {
                scene.delete(target);
                media.1.retain(|track| track != target);
            }
        }
        let event = match key {
            scene::NAME => Some(AudioEvent::Rename {
                track: name.into(),
                name: value.as_text()?.into(),
            }),
            28 => Some(AudioEvent::Pause {
                track: name.into(),
                paused: value.number()? != 0,
            }),
            29 => Some(AudioEvent::Volume {
                track: name.into(),
                value: value.number()?,
                millis: 0,
            }),
            _ => None,
        };
        scene.set(name, key, value.clone())?;
        if key == scene::NAME {
            for track in media.1 {
                if track == name {
                    *track = value.as_text()?.into();
                }
            }
        }
        if let (Some(events), Some(event)) = (media.0, event) {
            events.push(event);
        }
        return Ok(());
    }
    if key != scene::SOURCE
        || !matches!(
            scene.kind_of(name),
            Some(Kind::Image | Kind::Button | Kind::Cinema)
        )
    {
        return scene.set(name, key, value);
    }
    let path = value.as_text()?.to_owned();
    if path.is_empty() {
        scene.set_image_source(name, path, None, None);
        return Ok(());
    }
    if let Some(bitmap) = snapshots.get(&path) {
        scene.set_image_source(name, path, Some(bitmap.clone()), None);
        return Ok(());
    }
    if let Some(bitmap) = crate::gal::solid_source(&path, scene.size()) {
        scene.set_image_source(name, path, Some(bitmap), None);
        return Ok(());
    }
    let bytes = match read_asset(archive, &path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let _ = writeln!(io::stderr(), "SetProp {path}: missing, left empty");
            scene.set_image_source(name, path, None, None);
            return Ok(());
        }
        Err(error) => return Err(format!("{path}: {error}")),
    };
    if bytes.starts_with(b"LiveCinema") || bytes.starts_with(b"LiveMotion") {
        let looping = scene.get(name, scene::REPEAT, None).number().unwrap_or(0) != 0;
        let cinema = parse_cinema(archive, &path, &bytes, looping)
            .map_err(|error| format!("{path}: {error}"))?;
        scene.set_image_source(name, path, None, Some(cinema));
    } else {
        let bitmap =
            crate::gal::decode_named(&path, &bytes).map_err(|error| format!("{path}: {error}"))?;
        scene.set_image_source(name, path, Some(bitmap), None);
    }
    Ok(())
}

const SLOT_MAGIC: &[u8; 9] = b"HZLMSLOT1";
const SLOT_STATE: &[u8; 6] = b"HZCTX1";

const SPIN_LIMIT: u32 = 2_000;

fn number(value: &Value) -> Result<i32, String> {
    value.number()
}

fn unsigned(field: Option<&str>) -> u32 {
    field.and_then(|value| value.parse().ok()).unwrap_or(0)
}

fn aligned(position: &str, extent: i32) -> i32 {
    match position {
        "C" => extent / 2,
        "R" | "B" => extent,
        "L" | "T" => 0,
        number => number.parse().unwrap_or(0),
    }
}

fn property_id(value: &Value) -> Result<usize, String> {
    let value = value.number()?;
    usize::try_from(value)
        .ok()
        .and_then(|key| key.checked_add(1))
        .filter(|key| *key <= 512)
        .ok_or_else(|| format!("invalid property number {value}"))
}

fn extended(number: i32) -> [u8; 10] {
    let mut bytes = [0; 10];
    if number != 0 {
        let magnitude = number.unsigned_abs();
        let bit = magnitude.ilog2();
        let mantissa = u64::from(magnitude) << (63 - bit);
        let exponent = (0x3fff + bit as u16) | if number < 0 { 0x8000 } else { 0 };
        bytes[..8].copy_from_slice(&mantissa.to_le_bytes());
        bytes[8..].copy_from_slice(&exponent.to_le_bytes());
    }
    bytes
}

fn condition_true(value: Option<Value>) -> Result<bool, String> {
    value.map_or(Ok(true), |value| Ok(number(&value)? != 0))
}

fn is_constant_true(expression: &Expression) -> bool {
    match expression.as_slice() {
        [] => true,
        [op] if op.operator == 0x01 => {
            matches!(
                op.operands.as_slice(),
                [Operand::Flag(flag)] if *flag != 0
            ) || matches!(
                op.operands.as_slice(),
                [Operand::Integer(value)] if *value != 0
            )
        }
        _ => false,
    }
}

struct Inputs<'a, R> {
    globals: &'a HashMap<String, Value>,
    position: &'a Position,
    scene: &'a mut Scene,
    archive: &'a mut Archive<R>,
    database: &'a mut Database,
    var_stack: &'a mut VariableStack,
    mem_files: &'a mut HashSet<String>,
    snapshots: &'a mut HashMap<String, crate::gal::Bitmap>,
    save_captions: &'a HashMap<i32, String>,
    capture_renderer: Option<CaptureRenderer>,
    save_dir: Option<&'a std::path::Path>,
    temp: &'a mut Option<String>,
    random: &'a mut u32,
    ticks: i32,
    call_depth: i32,
    staged: Option<&'a Component>,
    sounds: &'a mut Vec<String>,
    audio: &'a mut Option<Vec<AudioEvent>>,
    mouse: (i32, i32),
    mouse_buttons: (bool, bool),
    keys_down: &'a HashSet<i32>,
    clicks: &'a HashSet<i32>,
    click_mask: &'a HashSet<i32>,
    active_component: &'a str,
    suppressed_keys: &'a HashSet<i32>,
}

pub const CLICK_LEFT: i32 = -1;
pub const CLICK_RIGHT: i32 = -2;
pub const CLICK_WHEEL_UP: i32 = -3;
pub const CLICK_WHEEL_DOWN: i32 = -4;
pub const KEY_REPEAT: i32 = 0x1000;
/// LiveMaker reports the wheel to `@KeyClick` as pseudo keys 256 (down) and 257 (up).
pub const KEY_WHEEL_DOWN: i32 = 256;
pub const KEY_WHEEL_UP: i32 = 257;

impl<R> Inputs<'_, R> {
    fn clicked(&self, code: i32) -> bool {
        let key = if code >= KEY_REPEAT {
            code - KEY_REPEAT
        } else {
            code
        };
        self.clicks.contains(&code)
            && !self.click_mask.contains(&code)
            && !self.suppressed_keys.contains(&key)
    }
}

struct Evaluation {
    bindings: HashMap<String, Value>,
    history_pages: Vec<(String, u32)>,
    delete_stack: usize,
}

#[derive(Clone)]
struct ArrayElement {
    variable: String,
    indexes: Vec<usize>,
}

fn evaluate<R: Read + Seek>(
    inputs: Inputs<'_, R>,
    expression: &Expression,
) -> Result<Evaluation, String> {
    let mut results = HashMap::new();
    let mut elements = HashMap::<String, ArrayElement>::new();
    let mut delete_stack = 0usize;
    let mut history_pages = Vec::new();
    for operation in expression {
        let operand = |value: &Operand| match value {
            Operand::Variable(name) if name.eq_ignore_ascii_case("@Temp") => {
                let bound = inputs
                    .temp
                    .as_deref()
                    .ok_or("@Temp has no bound variable")?;
                Ok(results
                    .get("@Temp")
                    .or_else(|| results.get(bound))
                    .or_else(|| inputs.position.locals.get(bound))
                    .or_else(|| inputs.globals.get(bound))
                    .cloned()
                    .unwrap_or(Value::Integer(0)))
            }
            Operand::Variable(name) => results
                .get(name)
                .or_else(|| inputs.position.locals.get(name))
                .or_else(|| inputs.globals.get(name))
                .cloned()
                .or_else(|| match name.to_ascii_lowercase().as_str() {
                    "@scrwidth" => Some(Value::Integer(inputs.scene.size().0 as i32)),
                    "@scrheight" => Some(Value::Integer(inputs.scene.size().1 as i32)),
                    "@sender" => Some(Value::Text(inputs.position.sender.clone())),
                    "@tickcount" => Some(Value::Integer(inputs.ticks)),
                    "@mousex" => Some(Value::Integer(inputs.mouse.0)),
                    "@mousey" => Some(Value::Integer(inputs.mouse.1)),
                    "@lpush" => Some(Value::Flag(u8::from(inputs.mouse_buttons.0))),
                    "@rpush" => Some(Value::Flag(u8::from(inputs.mouse_buttons.1))),
                    "@lclick" => Some(Value::Flag(u8::from(inputs.clicked(CLICK_LEFT)))),
                    "@rclick" => Some(Value::Flag(u8::from(inputs.clicked(CLICK_RIGHT)))),
                    "@wheelup" => Some(Value::Flag(u8::from(inputs.clicked(CLICK_WHEEL_UP)))),
                    "@wheeldown" => Some(Value::Flag(u8::from(inputs.clicked(CLICK_WHEEL_DOWN)))),
                    "@fullscr" | "@cgdither" | "@displaymodeindex" | "@midiport" | "@keyrepeat" => {
                        Some(Value::Integer(0))
                    }
                    "@historycount" => Some(Value::Integer(inputs.scene.history_size())),
                    "@displaymodecount" => Some(Value::Integer(1)),
                    "@historymaxcount" => Some(Value::Integer(100)),
                    "@soundon" => Some(Value::Flag(1)),
                    "@stackcount" => Some(Value::Integer(inputs.call_depth)),
                    "@pi" => Some(Value::Real(std::f64::consts::PI)),
                    "@year" | "@month" | "@day" | "@hour" | "@min" | "@sec" => {
                        let (y, m, d, hh, mm, ss) = current_utc_datetime();
                        Some(Value::Integer(match name.to_ascii_lowercase().as_str() {
                            "@year" => y,
                            "@month" => m,
                            "@day" => d,
                            "@hour" => hh,
                            "@min" => mm,
                            _ => ss,
                        }))
                    }
                    "@activecompo" => Some(Value::Text(
                        if inputs
                            .scene
                            .layers()
                            .iter()
                            .any(|l| l.name == inputs.active_component)
                        {
                            inputs.active_component.into()
                        } else {
                            String::new()
                        },
                    )),
                    "@title" => Some(Value::Text(String::new())),
                    "@fonts" | "@midiports" => Some(Value::Array(Vec::new().into())),
                    "@paramcount" => Some(Value::Integer(inputs.position.parameters.len() as i32)),
                    "@paramstr" | "@paramint" => {
                        Some(Value::Array(inputs.position.parameters.clone().into()))
                    }
                    "@result" => inputs.position.locals.get("@Result").cloned(),
                    _ => None,
                })
                .ok_or_else(|| format!("variable {name:?} has no value")),
            Operand::Integer(value) => Ok(Value::Integer(*value)),
            Operand::Flag(value) => Ok(Value::Flag(*value)),
            Operand::Text(value) => Ok(Value::Text(value.clone())),
            Operand::Extended(value) => Ok(Value::Extended(*value)),
        };
        let value = match (operation.operator, operation.operands.as_slice()) {
            (1, [value]) => operand(value)?,
            (code @ 2..=6, [left, right])
                if matches!(operand(left)?, Value::Real(_) | Value::Extended(_))
                    || matches!(operand(right)?, Value::Real(_) | Value::Extended(_)) =>
            {
                let a = operand(left)?.real().ok_or("invalid left real operand")?;
                let b = operand(right)?.real().ok_or("invalid right real operand")?;
                let value = match code {
                    2 => a + b,
                    3 => a - b,
                    4 => a * b,
                    5 => a / b,
                    _ => a % b,
                };
                if !value.is_finite() {
                    return Err("invalid real arithmetic".into());
                }
                Value::Real(value)
            }
            (2..=6, [left, right]) => {
                let a = number(&operand(left)?)?;
                let b = number(&operand(right)?)?;
                let value = match operation.operator {
                    2 => a.checked_add(b),
                    3 => a.checked_sub(b),
                    4 => a.checked_mul(b),
                    5 => a.checked_div(b),
                    _ => a.checked_rem(b),
                }
                .ok_or_else(|| "integer operation overflow or division by zero".to_owned())?;
                Value::Integer(value)
            }
            (0x0a, [Operand::Variable(name), index])
                if name.eq_ignore_ascii_case("@ParamInt")
                    || name.eq_ignore_ascii_case("@ParamStr") =>
            {
                let index = usize::try_from(number(&operand(index)?)?)
                    .map_err(|_| "negative call parameter index")?;
                let value = inputs
                    .position
                    .parameters
                    .get(index)
                    .ok_or("call parameter index is out of range")?;
                let want_int = name.eq_ignore_ascii_case("@ParamInt");
                match (want_int, value) {
                    (true, Value::Integer(_) | Value::Flag(_)) | (false, Value::Text(_)) => {
                        value.clone()
                    }
                    // Callers pass literals of either type; the accessor converts like IntToStr
                    // and StrToIntDef(…, 0).
                    (true, Value::Text(_) | Value::Real(_) | Value::Extended(_)) => {
                        Value::Integer(value.number()?)
                    }
                    (false, Value::Integer(_) | Value::Flag(_)) => {
                        Value::Text(format_value(value)?)
                    }
                    _ => return Err("call parameter conversion is not implemented".into()),
                }
            }
            (0x0a, [Operand::Variable(name), key]) if name.eq_ignore_ascii_case("@KeyPush") => {
                let vk = number(&operand(key)?)?;
                // A tap shorter than one idle frame still counts as pressed for that frame.
                Value::Flag(u8::from(
                    !inputs.click_mask.contains(&vk)
                        && !inputs.suppressed_keys.contains(&vk)
                        && (inputs.keys_down.contains(&vk) || inputs.clicked(vk)),
                ))
            }
            (0x0a, [Operand::Variable(name), key]) if name.eq_ignore_ascii_case("@KeyClick") => {
                let vk = number(&operand(key)?)?;
                Value::Flag(u8::from(inputs.clicked(vk)))
            }
            (0x0a, [Operand::Variable(name), key]) if name.eq_ignore_ascii_case("@KeyRepeat") => {
                let vk = number(&operand(key)?)?;
                Value::Flag(u8::from(
                    inputs.clicked(KEY_REPEAT + vk) || inputs.clicked(vk),
                ))
            }
            (0x0a, [array, indexes @ ..]) if !indexes.is_empty() => {
                let mut value = operand(array)?;
                let indexes = indexes
                    .iter()
                    .map(|index| {
                        usize::try_from(operand(index)?.number()?)
                            .map_err(|_| String::from("negative array index"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if let Operand::Variable(variable) = array
                    && operation.destination.starts_with("____d_")
                {
                    let mut element =
                        elements
                            .get(variable)
                            .cloned()
                            .unwrap_or_else(|| ArrayElement {
                                variable: if variable == "@Temp" {
                                    inputs.temp.clone().unwrap_or_else(|| variable.clone())
                                } else {
                                    variable.clone()
                                },
                                indexes: Vec::new(),
                            });
                    element.indexes.extend(&indexes);
                    elements.insert(operation.destination.clone(), element);
                }
                // The gallery starts with an undimensioned string. LiveParser
                // reads its first cell before ever calling SetArrayLength.
                if indexes == [0] && matches!(value, Value::Text(_)) {
                    value = Value::Array(vec![value].into());
                }
                for index in indexes {
                    value = match value {
                        Value::Lines(lines) => lines.get(index).cloned().map(Value::Text),
                        Value::Array(values) => values.get(index).cloned(),
                        _ => return Err("unsupported array value".into()),
                    }
                    .ok_or_else(|| format!("array index {index} is out of range"))?;
                }
                value
            }
            (0x07..=0x09, [left, right]) => {
                let a = number(&operand(left)?)?;
                let b = number(&operand(right)?)?;
                Value::Integer(match operation.operator {
                    7 => a | b,
                    8 => a & b,
                    _ => a ^ b,
                })
            }
            (0x0c..=0x10 | 0x14, [left, right]) => {
                let left = operand(left)?;
                let right = operand(right)?;
                let comparison = match (&left, &right) {
                    (Value::Text(a), Value::Text(b)) => a.cmp(b),
                    (Value::Text(a), other)
                        if matches!(other, Value::Array(_) | Value::Lines(_))
                            || other.real().is_none()
                            || (!a.trim().is_empty() && a.trim().parse::<f64>().is_err()) =>
                    {
                        a.cmp(&format_value(other)?)
                    }
                    (other, Value::Text(b))
                        if matches!(other, Value::Array(_) | Value::Lines(_))
                            || other.real().is_none()
                            || (!b.trim().is_empty() && b.trim().parse::<f64>().is_err()) =>
                    {
                        format_value(other)?.cmp(b)
                    }
                    _ => left
                        .real()
                        .ok_or("invalid number")?
                        .total_cmp(&right.real().ok_or("invalid number")?),
                };
                let condition = match operation.operator {
                    0x0c => comparison.is_eq(),
                    0x0d => comparison.is_gt(),
                    0x0e => comparison.is_lt(),
                    0x0f => !comparison.is_lt(),
                    0x10 => !comparison.is_gt(),
                    _ => !comparison.is_eq(),
                };
                Value::Flag(u8::from(condition))
            }
            (0x13, [left, right]) => {
                let left = operand(left)?;
                let right = operand(right)?;
                Value::Text(format!("{}{}", format_value(&left)?, format_value(&right)?))
            }
            (0x0b, [object, property]) if operation.function == Some(0x02) => {
                let name = format_value(&operand(object)?)?;
                let property = property_id(&operand(property)?)?;
                inputs.scene.script_property(&name, property, inputs.staged)
            }
            (0x0b, [value]) if operation.function == Some(0x00) => {
                Value::Text(format_value(&operand(value)?)?)
            }
            (0x0b, [value]) if operation.function == Some(0x11) => {
                Value::Text(format_value(&operand(value)?)?.trim().to_owned())
            }
            (0x0b, [a, b]) if operation.function == Some(0x0e) => {
                let a = format_value(&operand(a)?)?.to_lowercase();
                let b = format_value(&operand(b)?)?.to_lowercase();
                Value::Integer(match a.cmp(&b) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                })
            }
            (0x0b, [value]) if operation.function == Some(0x26) => Value::Real(
                operand(value)?
                    .real()
                    .ok_or("Float needs a numeric argument")?,
            ),
            (0x0b, [text]) if operation.function == Some(0x4c) => {
                let text = format_value(&operand(text)?)?;
                Value::Text(text.rsplit(['\\', '/']).next().unwrap_or("").into())
            }
            (0x0b, [text, extension]) if operation.function == Some(0x50) => {
                let text = format_value(&operand(text)?)?;
                let extension = format_value(&operand(extension)?)?;
                let last = text.rfind(['\\', '/']).map_or(0, |i| i + 1);
                let end = text[last..].rfind('.').map_or(text.len(), |i| last + i);
                Value::Text(format!("{}{extension}", &text[..end]))
            }
            (0x0b, [text, count]) if operation.function == Some(0x52) => {
                let text = format_value(&operand(text)?)?;
                let count = operand(count)?.number()?.clamp(0, 1_000_000) as usize;
                Value::Text(
                    text.chars()
                        .next()
                        .map_or_else(String::new, |ch| ch.to_string().repeat(count)),
                )
            }
            (0x0b, [text, fallback]) if operation.function == Some(0x8a) => {
                let value = operand(text)?;
                Value::Integer(value.number().unwrap_or(operand(fallback)?.number()?))
            }
            (0x0b, [code]) if operation.function == Some(0x98) => {
                let code = operand(code)?.number()? as u16;
                let pair = code.to_be_bytes();
                Value::Text(
                    cp932(if pair[0] == 0 { &pair[1..] } else { &pair })
                        .map_err(|e| e.to_string())?,
                )
            }
            (0x0b, [text]) if operation.function == Some(0x99) => {
                let text = format_value(&operand(text)?)?;
                let ch = text.chars().next().unwrap_or('\0').to_string();
                let (encoded, _, _) = encoding_rs::SHIFT_JIS.encode(&ch);
                Value::Integer(
                    encoded
                        .iter()
                        .take(2)
                        .fold(0, |a, &n| a * 256 + i32::from(n)),
                )
            }
            (0x0b, [array, text, flags @ ..])
                if operation.function == Some(0x1e) && flags.len() <= 1 =>
            {
                let array = operand(array)?;
                let text = format_value(&operand(text)?)?;
                let ignore = flags
                    .first()
                    .map(|f| operand(f).and_then(|v| v.number()))
                    .transpose()?
                    .unwrap_or(0)
                    != 0;
                let mut values = Vec::new();
                flatten(array, &mut values);
                Value::Integer(
                    values
                        .iter()
                        .position(|v| {
                            format_value(v).is_ok_and(|s| {
                                if ignore {
                                    s.to_lowercase() == text.to_lowercase()
                                } else {
                                    s == text
                                }
                            })
                        })
                        .map_or(-1, |i| i as i32),
                )
            }
            (0x0b, [name]) if operation.function == Some(0x45) => {
                let name = format_value(&operand(name)?)?;
                Value::Flag(u8::from(inputs.scene.in_primary(&name)))
            }
            (0x0b, [object, property, value]) if operation.function == Some(0x03) => {
                let name = format_value(&operand(object)?)?;
                let key = property_id(&operand(property)?)?;
                let value = operand(value)?;
                let exists = inputs.scene.contains(&name);
                set_property(
                    inputs.scene,
                    inputs.archive,
                    inputs.snapshots,
                    (inputs.audio, inputs.sounds),
                    &name,
                    key,
                    value,
                )?;
                Value::Flag(u8::from(exists))
            }
            (0x0b, [source, start, count @ ..])
                if operation.function == Some(0x07) && count.len() <= 1 =>
            {
                let source = format_value(&operand(source)?)?;
                let (encoded, _, _) = encoding_rs::SHIFT_JIS.encode(&source);
                let start = operand(start)?.number()?.saturating_sub(1).max(0) as usize;
                let count = match count {
                    [] => usize::MAX,
                    [count] => operand(count)?.number()?.max(0) as usize,
                    _ => unreachable!(),
                };
                let slice = encoded
                    .get(start..start.saturating_add(count).min(encoded.len()))
                    .unwrap_or(&[]);
                Value::Text(cp932(slice).map_err(|error| error.to_string())?)
            }
            (0x0b, [source, start, count @ ..]) if operation.function == Some(0x08) => {
                let source = operand(source)?;
                let start = operand(start)?.number()?.saturating_sub(1).max(0) as usize;
                let count = match count {
                    [] => usize::MAX,
                    [count] => operand(count)?.number()?.max(0) as usize,
                    _ => return Err("invalid JCopy arguments".into()),
                };
                Value::Text(source.as_text()?.chars().skip(start).take(count).collect())
            }
            (0x0b, [target @ Operand::Variable(name), start, count @ ..])
                if matches!(operation.function, Some(0x09 | 0x0a)) && count.len() <= 1 =>
            {
                let text = format_value(&operand(target)?)?;
                let start = operand(start)?.number()?.saturating_sub(1).max(0) as usize;
                let count = match count {
                    [] => usize::MAX,
                    [count] => operand(count)?.number()?.max(0) as usize,
                    _ => unreachable!(),
                };
                let updated = if operation.function == Some(0x0a) {
                    let chars: Vec<char> = text.chars().collect();
                    let head = start.min(chars.len());
                    let tail = head.saturating_add(count).min(chars.len());
                    chars[..head].iter().chain(&chars[tail..]).collect()
                } else {
                    let (encoded, _, _) = encoding_rs::SHIFT_JIS.encode(&text);
                    let head = start.min(encoded.len());
                    let tail = head.saturating_add(count).min(encoded.len());
                    let mut combined = Vec::with_capacity(encoded.len() - (tail - head));
                    combined.extend_from_slice(&encoded[..head]);
                    combined.extend_from_slice(&encoded[tail..]);
                    cp932(&combined).map_err(|error| error.to_string())?
                };
                results.insert(name.clone(), Value::Text(updated));
                Value::Flag(1)
            }
            // ListCompo(array, type, owner, recursive): enumerates components by LiveMaker type.
            (0x0b, [target @ Operand::Variable(name), rest @ ..])
                if operation.function == Some(0x20) && rest.len() <= 3 =>
            {
                let code = match rest.first() {
                    None => 0,
                    Some(code) => operand(code)?.number()?,
                };
                let owner = match rest.get(1) {
                    Some(owner) => format_value(&operand(owner)?)?,
                    None => String::new(),
                };
                let recursive = match rest.get(2) {
                    Some(flag) => operand(flag)?.number()? != 0,
                    None => false,
                };
                let _ = target;
                let names = match code {
                    0 => inputs.scene.list_components(None, &owner, recursive),
                    2 => inputs
                        .scene
                        .list_components(Some(Kind::Panel), &owner, recursive),
                    4 => inputs
                        .scene
                        .list_components(Some(Kind::Cinema), &owner, recursive),
                    8 => inputs
                        .scene
                        .list_components(Some(Kind::Image), &owner, recursive),
                    9 => inputs
                        .scene
                        .list_components(Some(Kind::Caption), &owner, recursive),
                    16 => inputs
                        .scene
                        .list_components(Some(Kind::Movie), &owner, recursive),
                    17 => {
                        if owner.is_empty() {
                            inputs.sounds.to_vec()
                        } else {
                            Vec::new()
                        }
                    }
                    26 => {
                        if owner.is_empty() {
                            inputs.scene.list_motions()
                        } else {
                            Vec::new()
                        }
                    }
                    code => {
                        return Err(format!(
                            "ListCompo component type {code} is not implemented"
                        ));
                    }
                };
                let count = i32::try_from(names.len()).map_err(|_| "too many components")?;
                let names: Vec<_> = names.into_iter().map(Value::Text).collect();
                results.insert(name.clone(), Value::Array(names.into()));
                Value::Integer(count)
            }
            // Pos counts Shift_JIS bytes, JPos counts characters. Both are 1-based, 0 when absent.
            (0x0b, [needle, haystack]) if matches!(operation.function, Some(0x0f | 0x10)) => {
                let needle = format_value(&operand(needle)?)?;
                let haystack = format_value(&operand(haystack)?)?;
                let found = (!needle.is_empty())
                    .then(|| haystack.find(&needle))
                    .flatten();
                let position = match found {
                    None => 0,
                    Some(byte) if operation.function == Some(0x10) => {
                        haystack[..byte].chars().count() + 1
                    }
                    Some(byte) => encoding_rs::SHIFT_JIS.encode(&haystack[..byte]).0.len() + 1,
                };
                Value::Integer(position.try_into().map_err(|_| "string is too long")?)
            }
            (0x0b, [array]) if operation.function == Some(0x04) => {
                let size = match operand(array)? {
                    Value::Lines(lines) => lines.len(),
                    Value::Array(values) => values.len(),
                    _ => 0,
                };
                Value::Integer(size.try_into().map_err(|_| "array is too large")?)
            }
            (0x0b, [text]) if matches!(operation.function, Some(0x05 | 0x06)) => {
                let text = format_value(&operand(text)?)?;
                let length = if operation.function == Some(0x05) {
                    encoding_rs::SHIFT_JIS.encode(&text).0.len()
                } else {
                    text.chars().count()
                };
                Value::Integer(length.try_into().map_err(|_| "string is too long")?)
            }
            (0x0b, [target @ Operand::Variable(name), lengths @ ..])
                if operation.function == Some(0x15) =>
            {
                if !(1..=3).contains(&lengths.len()) {
                    return Err("unsupported array dimensions".into());
                }
                let lengths: Vec<_> = lengths
                    .iter()
                    .map(|arg| {
                        usize::try_from(operand(arg)?.number()?)
                            .map_err(|_| "negative array length".to_owned())
                    })
                    .collect::<Result<_, _>>()?;
                if lengths.iter().any(|&len| len > 65_536)
                    || lengths.iter().copied().fold(1usize, usize::saturating_mul) > 65_536
                {
                    return Err("LiveMaker array size exceeds limit".into());
                }
                let previous = operand(target)?;
                let mut old = Vec::new();
                let initial = match previous {
                    Value::Array(_) | Value::Lines(_) => {
                        flatten(previous, &mut old);
                        match old.first() {
                            Some(Value::Text(_)) => Value::Text(String::new()),
                            _ => Value::Integer(0),
                        }
                    }
                    scalar => scalar,
                };
                let mut elements = old.into_iter();
                let array = reshape(&lengths, &mut elements, &initial);
                results.insert(name.clone(), array);
                Value::Flag(1)
            }
            (0x0b, [target @ Operand::Variable(name), value])
                if operation.function == Some(0x16) =>
            {
                let Value::Array(values) = operand(target)? else {
                    return Err("FillMem expects an array".into());
                };
                let value = operand(value)?;
                results.insert(name.clone(), fill_array(&values, &value));
                Value::Flag(1)
            }
            (0x0b, [target @ Operand::Variable(name), source])
                if matches!(operation.function, Some(0x17 | 0x46)) =>
            {
                let source = operand(source)?;
                if !matches!(source, Value::Array(_) | Value::Lines(_)) {
                    return Err("array copy requires an array source".into());
                }
                let value = if operation.function == Some(0x46) {
                    source
                } else {
                    let mut values = Vec::new();
                    flatten(source, &mut values);
                    copy_array_memory(&operand(target)?, &mut values.into_iter())?
                };
                results.insert(name.clone(), value);
                Value::Flag(1)
            }
            (0x0b, [target @ Operand::Variable(name), append])
                if operation.function == Some(0x42) =>
            {
                let mut elements = Vec::new();
                flatten(operand(target)?, &mut elements);
                flatten(operand(append)?, &mut elements);
                let len = elements.len();
                if len > 65_536 {
                    return Err("AddArray exceeds the array size limit".into());
                }
                results.insert(name.clone(), Value::Array(elements.into()));
                Value::Integer(len as i32)
            }
            (0x0b, [target @ Operand::Variable(name), start, count])
                if operation.function == Some(0x44) =>
            {
                let mut elements = Vec::new();
                flatten(operand(target)?, &mut elements);
                let start = operand(start)?.number()?.max(0) as usize;
                let count = operand(count)?.number()?.max(0) as usize;
                if start < elements.len() {
                    elements.drain(start..start.saturating_add(count).min(elements.len()));
                }
                results.insert(name.clone(), Value::Array(elements.into()));
                Value::Flag(1)
            }
            (0x0b, [target @ Operand::Variable(name)]) if operation.function == Some(0xa5) => {
                let mut elements = Vec::new();
                flatten(operand(target)?, &mut elements);
                elements.retain(|item| !matches!(item, Value::Text(text) if text.is_empty()));
                results.insert(name.clone(), Value::Array(elements.into()));
                Value::Flag(1)
            }
            (0x0b, [delimiter, text]) if operation.function == Some(0x85) => {
                let delimiter = format_value(&operand(delimiter)?)?;
                let text = format_value(&operand(text)?)?;
                if text.is_empty() {
                    Value::Text(String::new())
                } else {
                    Value::Text(format!("{text}{delimiter}"))
                }
            }
            (0x0b, [source, delimiter @ ..])
                if operation.function == Some(0x1c) && delimiter.len() <= 1 =>
            {
                let delimiter = match delimiter {
                    [] => "\r\n".to_owned(),
                    [delimiter] => format_value(&operand(delimiter)?)?,
                    _ => unreachable!(),
                };
                let joined = match operand(source)? {
                    Value::Lines(lines) => lines.join(&delimiter),
                    Value::Array(values) => {
                        let mut parts = Vec::new();
                        flatten(Value::Array(values), &mut parts);
                        let strings: Vec<_> =
                            parts.iter().map(format_value).collect::<Result<_, _>>()?;
                        strings.join(&delimiter)
                    }
                    other => format_value(&other)?,
                };
                Value::Text(joined)
            }
            (0x0b, [source, Operand::Variable(target), delimiter @ ..])
                if operation.function == Some(0x1d) =>
            {
                let source = operand(source)?;
                let delimiter = match delimiter {
                    [] => Value::Text("\r\n".into()),
                    [delimiter] => operand(delimiter)?,
                    _ => return Err("invalid StringToArray arguments".into()),
                };
                let lines = source
                    .as_text()?
                    .split(delimiter.as_text()?)
                    .map(str::to_owned)
                    .collect();
                results.insert(target.clone(), Value::Lines(lines));
                Value::Flag(1)
            }
            (0x0b, [name, flags]) if operation.function == Some(0x57) => {
                let name = operand(name)?.as_text()?.to_owned();
                let persistent = operand(flags)?.number()? != 0;
                inputs.database.create(name, persistent);
                Value::Flag(1)
            }
            (0x0b, [name, _kind, default @ ..])
                if operation.function == Some(0x59) && default.len() <= 1 =>
            {
                let name = operand(name)?.as_text()?.to_owned();
                let default = match default {
                    [] => String::new(),
                    [default] => format_value(&operand(default)?)?,
                    _ => unreachable!(),
                };
                Value::Flag(u8::from(inputs.database.add_field(name, default)))
            }
            (0x0b, []) if operation.function == Some(0x5b) => {
                Value::Flag(u8::from(inputs.database.add_record()))
            }
            (0x0b, []) if operation.function == Some(0x5c) => {
                Value::Flag(u8::from(inputs.database.delete_record()))
            }
            (0x0b, [name]) if operation.function == Some(0x54) => {
                let name = operand(name)?;
                *inputs.temp = Some(name.as_text()?.to_owned());
                Value::Flag(1)
            }
            (0x0b, [source, pattern, replacement, flags @ ..])
                if operation.function == Some(0x53) && flags.len() <= 2 =>
            {
                let source = format_value(&operand(source)?)?;
                let pattern = format_value(&operand(pattern)?)?;
                let replacement = format_value(&operand(replacement)?)?;
                let all = match flags.first() {
                    Some(flag) => operand(flag)?.number()? != 0,
                    None => true,
                };
                let ignore_case = match flags.get(1) {
                    Some(flag) => operand(flag)?.number()? != 0,
                    None => false,
                };
                Value::Text(replace_text(
                    &source,
                    &pattern,
                    &replacement,
                    all,
                    ignore_case,
                ))
            }
            (0x0b, [limit]) if operation.function == Some(0x1a) => {
                let limit = operand(limit)?.number()?.max(1) as u32;
                *inputs.random = inputs
                    .random
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                Value::Integer(((*inputs.random as u64 * u64::from(limit)) >> 32) as i32)
            }
            (0x0b, [name]) if operation.function == Some(0x58) => {
                let name = operand(name)?;
                Value::Flag(u8::from(inputs.database.activate(name.as_text()?)))
            }
            (0x0b, []) if operation.function == Some(0x7a) => {
                Value::Text(inputs.database.active_name().to_owned())
            }
            (0x0b, []) if operation.function == Some(0x78) => {
                inputs.database.clear();
                Value::Flag(1)
            }
            (0x0b, []) if operation.function == Some(0x9f) => {
                Value::Integer(inputs.database.tables_count() as i32)
            }
            (
                0x0b,
                [
                    index,
                    Operand::Variable(name),
                    Operand::Variable(persistent),
                ],
            ) if operation.function == Some(0xa0) => {
                let info = usize::try_from(operand(index)?.number()?)
                    .ok()
                    .and_then(|index| inputs.database.table_info(index))
                    .map(|(table, persistent)| (table.to_owned(), persistent));
                if let Some((table, is_persistent)) = info {
                    results.insert(name.clone(), Value::Text(table));
                    results.insert(persistent.clone(), Value::Flag(u8::from(is_persistent)));
                    Value::Flag(1)
                } else {
                    Value::Flag(0)
                }
            }
            (0x0b, [name]) if operation.function == Some(0x75) => {
                Value::Flag(u8::from(inputs.database.delete(operand(name)?.as_text()?)))
            }
            (0x0b, [path]) if operation.function == Some(0x6b) => {
                let path = operand(path)?;
                match inputs.archive.read(path.as_text()?) {
                    Ok(bytes) => {
                        inputs
                            .database
                            .load(&cp932(&bytes).map_err(|e| e.to_string())?)?;
                        Value::Flag(1)
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Value::Flag(0),
                    Err(error) => return Err(error.to_string()),
                }
            }
            (0x0b, [name, value]) if operation.function == Some(0x6a) => {
                let key = operand(name)?;
                let value = format_value(&operand(value)?)?;
                Value::Flag(u8::from(inputs.database.locate(key.as_text()?, &value)))
            }
            (0x0b, [field, value]) if operation.function == Some(0x5e) => {
                let field = operand(field)?;
                let value = operand(value)?.number()?.to_string();
                Value::Flag(u8::from(inputs.database.set_text(field.as_text()?, value)))
            }
            (0x0b, [name]) if operation.function == Some(0x9a) => {
                let name = operand(name)?;
                Value::Flag(u8::from(inputs.scene.in_cabinet(name.as_text()?)))
            }
            (0x0b, [table, key, value, ignore_case, partial, field, fallback])
                if matches!(operation.function, Some(0x6c | 0x6e)) =>
            {
                let table = operand(table)?;
                let key = operand(key)?;
                let value = format_value(&operand(value)?)?;
                let ignore_case = operand(ignore_case)?.number()? != 0;
                let partial = operand(partial)?.number()? != 0;
                let field = operand(field)?;
                let fallback = operand(fallback)?;
                let cell = inputs.database.direct_text(
                    table.as_text()?,
                    (key.as_text()?, &value),
                    ignore_case,
                    partial,
                    field.as_text()?,
                );
                if operation.function == Some(0x6e) {
                    let number = cell
                        .and_then(|text| text.trim().parse::<f64>().ok())
                        .filter(|n| n.is_finite())
                        .unwrap_or_else(|| fallback.real().unwrap_or(0.0));
                    Value::Real(number)
                } else {
                    let number = cell
                        .and_then(|text| text.trim().parse::<i32>().ok())
                        .unwrap_or(fallback.number()?);
                    Value::Integer(number)
                }
            }
            (0x0b, [table, key, value, ignore_case, partial, field, fallback])
                if operation.function == Some(0x72) =>
            {
                let table = operand(table)?;
                let key = operand(key)?;
                let value = format_value(&operand(value)?)?;
                let ignore_case = operand(ignore_case)?.number()? != 0;
                let partial = operand(partial)?.number()? != 0;
                let field = operand(field)?;
                let fallback = operand(fallback)?;
                let text = match inputs.database.direct_text(
                    table.as_text()?,
                    (key.as_text()?, &value),
                    ignore_case,
                    partial,
                    field.as_text()?,
                ) {
                    Some(found) => found.to_owned(),
                    None => format_value(&fallback)?,
                };
                Value::Text(text)
            }
            (0x0b, [field]) if matches!(operation.function, Some(0x5d | 0x5f | 0x63)) => {
                let field = operand(field)?;
                let value = inputs.database.text(field.as_text()?);
                match operation.function {
                    Some(0x63) => Value::Text(value.replace("\\n", "\n")),
                    Some(0x5f) => Value::Real(
                        value
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|n| n.is_finite())
                            .unwrap_or(0.0),
                    ),
                    _ => Value::Integer(value.parse().unwrap_or(0)),
                }
            }
            (0x0b, [name]) if operation.function == Some(0x65) => {
                Value::Integer(inputs.database.named_count(operand(name)?.as_text()?))
            }
            (0x0b, [row]) if operation.function == Some(0x5a) => {
                Value::Flag(u8::from(inputs.database.seek(operand(row)?.number()?)))
            }
            (0x0b, []) if operation.function == Some(0x69) => {
                Value::Flag(u8::from(inputs.database.prior()))
            }
            (0x0b, []) if matches!(operation.function, Some(0x65 | 0x66 | 0x68 | 0x7b)) => {
                match operation.function {
                    Some(0x65) => Value::Integer(inputs.database.count()),
                    Some(0x7b) => Value::Integer(inputs.database.position()),
                    Some(0x66) => Value::Flag(u8::from(inputs.database.first())),
                    _ => Value::Flag(u8::from(inputs.database.next())),
                }
            }
            (0x0b, [Operand::Variable(target), path]) if operation.function == Some(0x48) => {
                let path = operand(path)?;
                let path = path.as_text()?;
                match inputs.archive.read(path) {
                    Ok(bytes) => {
                        let text = if let Some(bytes) = bytes.strip_prefix(b"\xef\xbb\xbf") {
                            String::from_utf8(bytes.to_vec()).map_err(|error| error.to_string())?
                        } else {
                            cp932(&bytes).map_err(|error| error.to_string())?
                        };
                        let lines = text.lines().map(str::to_owned).collect();
                        results.insert(target.clone(), Value::Lines(lines));
                        // The navigator appends the rows to a scratch string, then reshapes
                        // it into a table. Chapter returns reuse the same VM.
                        if target == "ナビデータ"
                            && matches!(
                                path,
                                "ノベルシステム\\ナビデータ.txt" | "ノベルシステム/ナビデータ.txt"
                            )
                        {
                            results.insert("二元配列".into(), Value::Text(String::new()));
                        }
                        Value::Flag(1)
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Value::Flag(0),
                    Err(error) => return Err(format!("{path}: {error}")),
                }
            }
            (0x0b, [format, pages]) if operation.function == Some(0x90) => {
                let format = operand(format)?.as_text()?.to_owned();
                let pages = u32::try_from(number(&operand(pages)?)?)
                    .map_err(|_| "negative history capacity")?;
                history_pages.push((format, pages));
                Value::Integer(0)
            }
            (0x0b, [value]) if operation.function == Some(0x14) => {
                Value::Flag(u8::from(number(&operand(value)?)? == 0))
            }
            (0x0b, [name]) if operation.function == Some(0x13) => {
                let name = format_value(&operand(name)?)?;
                Value::Flag(u8::from(inputs.scene.component_exists(&name)))
            }
            (0x0b, [format]) if operation.function == Some(0x8e) => {
                Value::Integer(inputs.scene.history_len(operand(format)?.as_text()?))
            }
            (0x0b, [prefix, text, length]) if operation.function == Some(0x51) => {
                let prefix = format_value(&operand(prefix)?)?;
                let text = format_value(&operand(text)?)?;
                let length = operand(length)?.number()?.max(0) as usize;
                Value::Flag(u8::from(
                    prefix.chars().take(length).eq(text.chars().take(length)),
                ))
            }
            (0x0b, [a, b]) if operation.function == Some(0x7e) => {
                Value::Integer(operand(a)?.number()?.min(operand(b)?.number()?))
            }
            (0x0b, [a, b]) if operation.function == Some(0x7f) => {
                Value::Integer(operand(a)?.number()?.max(operand(b)?.number()?))
            }
            (0x0b, [value]) if operation.function == Some(0x30) => {
                Value::Integer(operand(value)?.number()?.saturating_abs())
            }
            (0x0b, [value]) if operation.function == Some(0x25) => {
                let value = operand(value)?;
                Value::Integer(if let Some(real) = value.real() {
                    real.trunc() as i32
                } else {
                    value.number()?
                })
            }
            (0x0b, [menu, index, rest @ ..])
                if matches!(
                    (operation.function, rest.len()),
                    (Some(0x83 | 0x8c | 0x92), 0) | (Some(0x84 | 0x8d | 0x93), 1)
                ) =>
            {
                let flag = match operation.function {
                    Some(0x83 | 0x84) => scene::MenuFlag::Enabled,
                    Some(0x8c | 0x8d) => scene::MenuFlag::Visible,
                    _ => scene::MenuFlag::Selected,
                };
                let menu = format_value(&operand(menu)?)?;
                let index = operand(index)?.number()?;
                if let [value] = rest {
                    let value = operand(value)?.number()? != 0;
                    let changed = inputs.scene.set_menu_item_flag(&menu, index, flag, value);
                    if !changed && inputs.scene.contains(&menu) {
                        return Err(format!("{menu:?} has no menu item {index}"));
                    }
                    Value::Flag(u8::from(changed))
                } else {
                    let state = inputs.scene.menu_item_flag(&menu, index, flag);
                    Value::Flag(u8::from(state.unwrap_or(false)))
                }
            }
            (0x0b, [text]) if operation.function == Some(0x4a) => {
                Value::Text(format_value(&operand(text)?)?.to_ascii_uppercase())
            }
            (0x0b, [path]) if operation.function == Some(0x4d) => {
                let path = format_value(&operand(path)?)?;
                let file = path.rsplit(['\\', '/']).next().unwrap_or(&path);
                let ext = file.rfind('.').map_or("", |dot| &file[dot..]);
                Value::Text(ext.to_owned())
            }
            (0x0b, [menu, item]) if operation.function == Some(0x2f) => {
                let menu = format_value(&operand(menu)?)?;
                let item = format_value(&operand(item)?)?;
                Value::Integer(inputs.scene.menu_item_index(&menu, &item))
            }
            (0x0b, [menu, index]) if operation.function == Some(0xa3) => {
                let name = format_value(&operand(menu)?)?;
                let index = usize::try_from(operand(index)?.number()?).ok();
                Value::Text(
                    index
                        .and_then(|i| inputs.scene.menu_item_name(&name, i))
                        .unwrap_or("")
                        .to_owned(),
                )
            }
            (0x0b, [menu, index]) if operation.function == Some(0x91) => {
                let menu = format_value(&operand(menu)?)?;
                let index = operand(index)?.number()?;
                Value::Integer(inputs.scene.menu_item_group(&menu, index).unwrap_or(0))
            }
            (0x0b, [object, coordinate]) if matches!(operation.function, Some(0x23 | 0x24)) => {
                let object = operand(object)?;
                let axis = if operation.function == Some(0x23) {
                    scene::LEFT
                } else {
                    scene::TOP
                };
                let offset = inputs.scene.screen_offset(object.as_text()?, axis);
                Value::Integer(offset.saturating_add(operand(coordinate)?.number()?))
            }
            (0x0b, [name]) if operation.function == Some(0x32) => {
                let Value::Text(name) = operand(name)? else {
                    return Err("VarExists requires a string".into());
                };
                Value::Flag(u8::from(
                    inputs.globals.contains_key(&name)
                        || inputs.position.locals.contains_key(&name)
                        || results.contains_key(&name),
                ))
            }
            (0x0b, [source, insert, index]) if operation.function == Some(0x0c) => {
                let source = format_value(&operand(source)?)?;
                let insert = format_value(&operand(insert)?)?;
                let index = operand(index)?.number()?.saturating_sub(1).max(0) as usize;
                let chars: Vec<char> = source.chars().collect();
                let split = index.min(chars.len());
                let mut out = String::with_capacity(source.len() + insert.len());
                out.extend(&chars[..split]);
                out.push_str(&insert);
                out.extend(&chars[split..]);
                Value::Text(out)
            }
            (0x0b, [y, x]) if operation.function == Some(0x2d) => {
                let y = operand(y)?.real().ok_or("ArcTan2 expects numeric y")?;
                let x = operand(x)?.real().ok_or("ArcTan2 expects numeric x")?;
                Value::Real(y.atan2(x))
            }
            (0x0b, [year, month, day]) if operation.function == Some(0x33) => {
                Value::Real(encode_date(
                    operand(year)?.number()?,
                    operand(month)?.number()?,
                    operand(day)?.number()?,
                )?)
            }
            (0x0b, [hour, minute, second, rest @ ..])
                if operation.function == Some(0x34) && rest.len() <= 1 =>
            {
                let (hour, minute, second) = (
                    operand(hour)?.number()?,
                    operand(minute)?.number()?,
                    operand(second)?.number()?,
                );
                let ms = rest
                    .first()
                    .map(|x| operand(x).and_then(|v| v.number()))
                    .transpose()?
                    .unwrap_or(0);
                if !(0..24).contains(&hour)
                    || !(0..60).contains(&minute)
                    || !(0..60).contains(&second)
                    || !(0..1000).contains(&ms)
                {
                    return Err("invalid EncodeTime fields".into());
                }
                Value::Real(
                    f64::from(((hour * 60 + minute) * 60 + second) * 1000 + ms) / 86_400_000.0,
                )
            }
            (0x0b, [x, y]) if operation.function == Some(0x2e) => {
                let x = operand(x)?.real().ok_or("Hypot expects numeric x")?;
                let y = operand(y)?.real().ok_or("Hypot expects numeric y")?;
                Value::Real(x.hypot(y))
            }
            (0x0b, [path]) if operation.function == Some(0x47) => {
                let path = format_value(&operand(path)?)?;
                let exists = inputs.mem_files.contains(&path) || inputs.archive.read(&path).is_ok();
                Value::Flag(u8::from(exists))
            }
            (0x0b, [dest, field, value]) if operation.function == Some(0x74) => {
                let dest = operand(dest)?;
                let field = operand(field)?;
                let value = format_value(&operand(value)?)?;
                Value::Flag(u8::from(inputs.database.extract(
                    dest.as_text()?,
                    field.as_text()?,
                    &value,
                )))
            }
            (0x0b, [expr]) if operation.function == Some(0x88) => {
                let stmt = format_value(&operand(expr)?)?;
                eval_calc_stmt(&stmt, &inputs, &mut results)?;
                Value::Flag(1)
            }
            (0x0b, [path, rest @ ..]) if operation.function == Some(0x89) => {
                let path = format_value(&operand(path)?)?;
                if !path.is_empty() {
                    if let Some(render) = inputs.capture_renderer {
                        let mut bitmap = render(inputs.scene)?;
                        if let [width, height, ..] = rest {
                            let width = operand(width)?.number()?.clamp(1, 8192) as usize;
                            let height = operand(height)?.number()?.clamp(1, 8192) as usize;
                            if width * height > 33_554_432 {
                                return Err("capture is too large".into());
                            }
                            let mut rgba = Vec::with_capacity(width * height * 4);
                            for y in 0..height {
                                for x in 0..width {
                                    let pixel = (y * bitmap.height / height * bitmap.width
                                        + x * bitmap.width / width)
                                        * 4;
                                    rgba.extend_from_slice(&bitmap.rgba[pixel..pixel + 4]);
                                }
                            }
                            bitmap = crate::gal::Bitmap {
                                width,
                                height,
                                rgba,
                                opaque: bitmap.opaque,
                                hd: None,
                            };
                        }
                        inputs.snapshots.insert(path.clone(), bitmap);
                    }
                    inputs.mem_files.insert(path);
                }
                Value::Flag(1)
            }
            (0x0b, [path, ..]) if operation.function == Some(0x97) => {
                let path = format_value(&operand(path)?)?;
                if let Some(bitmap) = inputs.snapshots.get(&path)
                    && let Some(root) = inputs.save_dir
                {
                    // The original exports to its game directory. Keep the port's captures
                    // beside its own saves, never in the read-only game archive directory.
                    save_capture(root, bitmap)?;
                }
                inputs.mem_files.insert(path);
                Value::Flag(1)
            }
            (0x0b, names) if operation.function == Some(0x9b) => {
                let mut frame = Vec::with_capacity(names.len());
                for arg in names {
                    let name = format_value(&operand(arg)?)?;
                    let current = results
                        .get(&name)
                        .or_else(|| inputs.position.locals.get(&name))
                        .or_else(|| inputs.globals.get(&name))
                        .cloned();
                    frame.push((name, current));
                }
                inputs.var_stack.push(frame);
                Value::Flag(1)
            }
            (0x0b, []) if operation.function == Some(0x9c) => {
                if let Some(frame) = inputs.var_stack.pop() {
                    for (name, value) in frame {
                        if let Some(value) = value {
                            results.insert(name, value);
                        }
                    }
                }
                Value::Flag(1)
            }
            (0x0b, [menu, index, checked]) if operation.function == Some(0x19) => {
                let menu = format_value(&operand(menu)?)?;
                let index = operand(index)?.number()?;
                let checked = operand(checked)?.number()? != 0;
                let ok = index >= 0 && inputs.scene.set_menu_check(&menu, index as usize, checked);
                Value::Flag(u8::from(ok))
            }
            (0x0b, [slot]) if operation.function == Some(0x1b) => {
                let slot = operand(slot)?.number()?;
                let caption = inputs
                    .save_captions
                    .get(&slot)
                    .cloned()
                    .or_else(|| {
                        if slot < 0 {
                            return None;
                        }
                        match inputs.globals.get("セーブのキャプション") {
                            Some(Value::Array(items)) => {
                                items.get(slot as usize).and_then(|v| format_value(v).ok())
                            }
                            _ => None,
                        }
                    })
                    .unwrap_or_default();
                Value::Text(caption)
            }
            (0x0b, [text]) if operation.function == Some(0x40) => {
                let text = format_value(&operand(text)?)?;
                let cleaned = text
                    .trim_end_matches(|c: char| c == '\u{FFFD}' || c.is_control())
                    .to_owned();
                Value::Text(cleaned)
            }
            (0x0b, [index, wd, ht, bp, refresh]) if operation.function == Some(0x41) => {
                let index = operand(index)?.number()?;
                if index == 0 {
                    let (sw, sh) = inputs.scene.size();
                    for (arg, val) in [(wd, sw as i32), (ht, sh as i32), (bp, 32), (refresh, 60)] {
                        if let Operand::Variable(name) = arg {
                            results.insert(name.clone(), Value::Integer(val));
                        }
                    }
                    Value::Flag(1)
                } else {
                    Value::Flag(0)
                }
            }
            (0x0b, [_, _]) if operation.function == Some(0x7d) => {
                // SetWallPaper: safe no-op in portable recompile (never overwrite desktop wallpaper).
                Value::Flag(0)
            }
            (0x0b, [_]) if operation.function == Some(0x87) => {
                // OpenUrl: safe no-op in portable recompile (never unexpectedly launch browser).
                Value::Flag(0)
            }
            (0x0b, [count]) if operation.function == Some(0x9d) => {
                let count = operand(count)?.number()?.max(0) as usize;
                delete_stack = delete_stack.saturating_add(count);
                Value::Flag(1)
            }
            (0x0b, [src, dst]) if operation.function == Some(0x9e) => {
                let src = format_value(&operand(src)?)?;
                let dst = format_value(&operand(dst)?)?;
                let bitmap = inputs.snapshots.get(&src).cloned().or_else(|| {
                    read_asset(inputs.archive, &src)
                        .ok()
                        .and_then(|bytes| crate::gal::decode_named(&src, &bytes).ok())
                });
                let copied = if let Some(bitmap) = bitmap {
                    if let Some(rest) = dst.strip_prefix("save:")
                        && let Some(root) = inputs.save_dir
                    {
                        let _ = save_thumb(root, rest, &bitmap);
                    }
                    inputs.snapshots.insert(dst.clone(), bitmap);
                    inputs.mem_files.insert(dst);
                    true
                } else {
                    false
                };
                Value::Flag(u8::from(copied))
            }
            (0x0b, [cinema, part, prop, val]) if operation.function == Some(0xaa) => {
                let cinema = format_value(&operand(cinema)?)?;
                let part = format_value(&operand(part)?)?;
                let prop = format_value(&operand(prop)?)?;
                let val = format_value(&operand(val)?)?;
                let updated = if prop.eq_ignore_ascii_case("text") || prop == "テキスト" {
                    inputs.scene.set_cinema_text(&cinema, &part, val)
                } else {
                    let bitmap = inputs.snapshots.get(&val).cloned().or_else(|| {
                        read_asset(inputs.archive, &val)
                            .ok()
                            .and_then(|bytes| crate::gal::decode_named(&val, &bytes).ok())
                    });
                    bitmap.is_some_and(|b| inputs.scene.set_cinema_bitmap(&cinema, &part, b))
                };
                Value::Flag(u8::from(updated))
            }
            (0x0b, _) => {
                return Err(format!(
                    "LiveParser function {:#04x} is not implemented",
                    operation.function.unwrap_or(0)
                ));
            }
            (code, _) => {
                return Err(format!(
                    "LiveParser operator {code:#04x} is not implemented"
                ));
            }
        };
        if operation.operator == 1
            && let Some(element) = elements.get(&operation.destination)
        {
            let mut array = results
                .get(&element.variable)
                .or_else(|| inputs.position.locals.get(&element.variable))
                .or_else(|| inputs.globals.get(&element.variable))
                .cloned()
                .ok_or_else(|| format!("array {:?} has no value", element.variable))?;
            if element.indexes == [0] && matches!(array, Value::Text(_)) {
                array = Value::Array(vec![array].into());
            }
            let mut slot = &mut array;
            for &index in &element.indexes {
                if let Value::Lines(lines) = slot {
                    *slot =
                        Value::Array(std::mem::take(lines).into_iter().map(Value::Text).collect());
                }
                let Value::Array(values) = slot else {
                    return Err("indexed assignment requires an array".into());
                };
                slot = std::sync::Arc::make_mut(values)
                    .get_mut(index)
                    .ok_or_else(|| format!("array index {index} is out of range"))?;
            }
            *slot = value.clone();
            results.insert(element.variable.clone(), array);
        }
        results.insert(operation.destination.clone(), value);
    }
    Ok(Evaluation {
        bindings: results,
        history_pages,
        delete_stack,
    })
}

fn replace_text(
    source: &str,
    pattern: &str,
    replacement: &str,
    all: bool,
    ignore_case: bool,
) -> String {
    if pattern.is_empty() {
        return source.to_owned();
    }
    if !ignore_case {
        return if all {
            source.replace(pattern, replacement)
        } else {
            source.replacen(pattern, replacement, 1)
        };
    }
    let needle = pattern.to_ascii_lowercase();
    let haystack = source.to_ascii_lowercase();
    let mut out = String::with_capacity(source.len());
    let mut rest = 0;
    while let Some(pos) = haystack[rest..].find(&needle) {
        let start = rest + pos;
        let end = start + pattern.len();
        out.push_str(&source[rest..start]);
        out.push_str(replacement);
        rest = end;
        if !all {
            break;
        }
    }
    out.push_str(&source[rest..]);
    out
}

fn save_thumb(
    root: &std::path::Path,
    name: &str,
    bitmap: &crate::gal::Bitmap,
) -> Result<(), String> {
    let clean: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        return Ok(());
    }
    let directory = root.join("thumbs");
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let path = directory.join(format!("{clean}.png"));
    let tmp = directory.join(format!("{clean}.tmp"));
    let file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(file, bitmap.width as u32, bitmap.height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .map_err(|e| e.to_string())?
        .write_image_data(&bitmap.rgba)
        .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

fn save_capture(root: &std::path::Path, bitmap: &crate::gal::Bitmap) -> Result<(), String> {
    let directory = root.join("SS");
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    for index in 1..=100_000 {
        let path = directory.join(format!("capture-{index:05}.png"));
        let file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        };
        let mut encoder = png::Encoder::new(file, bitmap.width as u32, bitmap.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .map_err(|e| e.to_string())?
            .write_image_data(&bitmap.rgba)
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    Err("screenshot directory is full".into())
}

fn decode_screenshot(bytes: &[u8]) -> io::Result<crate::gal::Bitmap> {
    if !bytes.starts_with(b"\x89PNG") {
        return crate::gal::decode(bytes);
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(io::Error::other)?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).map_err(io::Error::other)?;
    let rgba = pixels[..info.buffer_size()]
        .chunks_exact(info.color_type.samples())
        .flat_map(|p| match info.color_type {
            png::ColorType::Rgb => [p[0], p[1], p[2], 255],
            png::ColorType::Rgba => [p[0], p[1], p[2], p[3]],
            png::ColorType::Grayscale => [p[0], p[0], p[0], 255],
            png::ColorType::GrayscaleAlpha => [p[0], p[0], p[0], p[1]],
            _ => unreachable!("palette expanded by the decoder"),
        })
        .collect();
    Ok(crate::gal::Bitmap {
        width: info.width as usize,
        height: info.height as usize,
        rgba,
        opaque: info.color_type != png::ColorType::Rgba
            && info.color_type != png::ColorType::GrayscaleAlpha,
        hd: None,
    })
}

fn merge_album_slots(current: &mut Value, incoming: &Value, slots: &[usize]) {
    if let (Value::Array(current), Value::Array(incoming)) = (current, incoming) {
        let current = std::sync::Arc::make_mut(current);
        if incoming
            .first()
            .is_some_and(|v| matches!(v, Value::Array(_)))
        {
            for (current, incoming) in current.iter_mut().zip(incoming.iter()) {
                merge_album_slots(current, incoming, slots);
            }
        } else {
            for &index in slots {
                if let (Some(current), Some(incoming)) =
                    (current.get_mut(index), incoming.get(index))
                {
                    *current = incoming.clone();
                }
            }
        }
    }
}

/// Import an original album once, preserving port captures and leaving the source untouched.
pub fn import_screenshots(source: &std::path::Path, save_dir: &std::path::Path) -> io::Result<()> {
    let marker = save_dir.join("screenshots-imported");
    if std::fs::read(&marker).is_ok_and(|bytes| bytes == b"2") || !source.is_dir() {
        return Ok(());
    }
    let target = save_dir.join("SS");
    std::fs::create_dir_all(&target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        if !entry.file_type()?.is_file()
            || !entry
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("gal") || e.eq_ignore_ascii_case("png"))
        {
            continue;
        }
        let path = target.join(entry.file_name());
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(mut dest) => {
                io::copy(&mut std::fs::File::open(entry.path())?, &mut dest)?;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    if let Some(parent) = source.parent()
        && parent.join("save.dat").is_file()
    {
        let mut archive = Archive::open(parent.join("save.dat"))?;
        let status = crate::save::parse(&archive.read("STATUSSAVEDATA")?)?;
        let entries: Vec<_> = status
            .variables
            .iter()
            .filter(|(name, _)| {
                ["アルバム配列", "アルバム存在", "アルバム情報", "タグ"].contains(&name.as_str())
            })
            .map(|(name, value)| (name.as_str(), value))
            .collect();
        std::fs::write(
            save_dir.join("album-import.dat"),
            crate::save::encode(entries, &[]),
        )?;
    }
    std::fs::write(marker, b"2")
}

pub(crate) fn format_value(value: &Value) -> Result<String, String> {
    match value {
        Value::Text(text) => Ok(text.clone()),
        Value::Real(_) | Value::Extended(_) => Ok(value.real().ok_or("invalid real")?.to_string()),
        Value::Array(items) => items
            .first()
            .map_or_else(|| Ok(String::new()), format_value),
        Value::Lines(lines) => Ok(lines.first().cloned().unwrap_or_default()),
        _ => Ok(value.number()?.to_string()),
    }
}

fn collect_target_names(value: &Value, output: &mut Vec<String>) -> Result<(), String> {
    match value {
        Value::Text(text) => {
            for line in text.split('\n') {
                let name = line.trim_end_matches('\r');
                if !name.is_empty() {
                    output.push(name.to_owned());
                }
            }
        }
        Value::Lines(lines) => {
            for line in lines {
                if !line.is_empty() {
                    output.push(line.clone());
                }
            }
        }
        Value::Array(items) => {
            for item in items.iter() {
                collect_target_names(item, output)?;
            }
        }
        other => {
            let text = format_value(other)?;
            if !text.is_empty() {
                output.push(text);
            }
        }
    }
    Ok(())
}

fn fill_array(values: &[Value], replacement: &Value) -> Value {
    Value::Array(
        values
            .iter()
            .map(|value| match value {
                Value::Array(nested) => fill_array(nested, replacement),
                _ => replacement.clone(),
            })
            .collect::<Vec<_>>()
            .into(),
    )
}

fn flatten(value: Value, output: &mut Vec<Value>) {
    match value {
        Value::Array(values) => {
            for value in values.iter().cloned() {
                flatten(value, output);
            }
        }
        Value::Lines(lines) => output.extend(lines.into_iter().map(Value::Text)),
        scalar => output.push(scalar),
    }
}

fn reshape(lengths: &[usize], old: &mut impl Iterator<Item = Value>, initial: &Value) -> Value {
    match lengths.split_first() {
        Some((&len, rest)) => Value::Array(
            (0..len)
                .map(|_| reshape(rest, old, initial))
                .collect::<Vec<_>>()
                .into(),
        ),
        None => old.next().unwrap_or_else(|| initial.clone()),
    }
}

fn eval_calc_stmt<R: Read + Seek>(
    stmt: &str,
    inputs: &Inputs<'_, R>,
    results: &mut HashMap<String, Value>,
) -> Result<(), String> {
    let Some((lhs, rhs)) = stmt.split_once('=') else {
        return Ok(());
    };
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if lhs.is_empty() || rhs.is_empty() {
        return Ok(());
    }
    let lookup = |name: &str| -> Option<Value> {
        results
            .get(name)
            .or_else(|| inputs.position.locals.get(name))
            .or_else(|| inputs.globals.get(name))
            .cloned()
    };
    let value = if let Some(inner) = rhs
        .strip_prefix("GetProp(")
        .and_then(|s| s.strip_suffix(')'))
    {
        if let Some((obj_expr, prop_expr)) = inner.rsplit_once(',') {
            let mut obj_name = String::new();
            for part in obj_expr.split("++") {
                let part = part.trim();
                if let Some(lit) = part.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                    obj_name.push_str(lit);
                } else if let Some(val) = lookup(part.trim_start_matches('$')) {
                    obj_name.push_str(&format_value(&val)?);
                } else {
                    obj_name.push_str(part);
                }
            }
            let prop_num: i32 = prop_expr.trim().parse().unwrap_or(0);
            let prop = property_id(&Value::Integer(prop_num))?;
            inputs.scene.script_property(&obj_name, prop, inputs.staged)
        } else {
            Value::Text(String::new())
        }
    } else if let Some(lit) = rhs.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        Value::Text(lit.to_owned())
    } else if let Ok(n) = rhs.parse::<i32>() {
        Value::Integer(n)
    } else if let Some(val) = lookup(rhs.trim_start_matches('$')) {
        val
    } else {
        Value::Text(String::new())
    };
    results.insert(lhs.to_owned(), value);
    Ok(())
}

fn copy_array_memory(
    target: &Value,
    source: &mut impl Iterator<Item = Value>,
) -> Result<Value, String> {
    match target {
        Value::Array(values) => Ok(Value::Array(
            values
                .iter()
                .map(|v| match v {
                    Value::Array(_) | Value::Lines(_) => copy_array_memory(v, source),
                    _ => Ok(source.next().unwrap_or_else(|| v.clone())),
                })
                .collect::<Result<Vec<_>, _>>()?
                .into(),
        )),
        Value::Lines(lines) => Ok(Value::Lines(
            lines
                .iter()
                .map(|s| {
                    source
                        .next()
                        .map(|v| format_value(&v))
                        .unwrap_or_else(|| Ok(s.clone()))
                })
                .collect::<Result<Vec<_>, _>>()?,
        )),
        _ => Err("CopyMem requires an array destination".into()),
    }
}

fn encode_date(year: i32, month: i32, day: i32) -> Result<f64, String> {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day < 1
        || day > days[(month - 1) as usize]
    {
        return Err("invalid EncodeDate fields".into());
    }
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month) + if month > 2 { -3 } else { 9 };
    let doy = (153 * m + 2) / 5 + i64::from(day) - 1;
    // Delphi TDateTime counts days from 1899-12-30.
    Ok((era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468 + 25569) as f64)
}

fn current_utc_datetime() -> (i32, i32, i32, i32, i32, i32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = (rem / 3600) as i32;
    let min = ((rem % 3600) / 60) as i32;
    let sec = (rem % 60) as i32;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as i32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as i32;
    let year = (y + i64::from(m <= 2)) as i32;
    (year, m, d, hour, min, sec)
}

#[cfg(test)]
mod text_playback_tests {
    use super::*;
    use crate::script::Operation;
    use std::io::Cursor;

    #[test]
    #[ignore = "requires HAZAMA_EXE pointing to the original archive"]
    fn live_motion_stages() -> io::Result<()> {
        let mut archive = Archive::open(std::env::var_os("HAZAMA_EXE").expect("HAZAMA_EXE"))?;
        for (path, size) in [
            ("グラフィック/背景/赤顔.lmt", (960, 540)),
            ("グラフィック/リファレンス用/シークバー.lmt", (900, 5)),
        ] {
            let bytes = read_asset(&mut archive, path)?;
            let mut motion = parse_cinema(&mut archive, path, &bytes, false)?;
            assert_eq!(motion.size, size);
            if size.1 == 5 {
                assert!(matches!(
                    motion.sprites().next().unwrap().content,
                    scene::CinemaSpriteContent::Rectangle {
                        width: 900,
                        height: 5,
                        ..
                    }
                ));
                continue;
            }
            assert_eq!(motion.duration(), 30);
            // LiveMotion111, one 28-byte record header at offset 42.
            // Both scale curves are type 1. The interior samples use the
            // remaining angle, while the two endpoints are exact.
            let body = &bytes[42 + 28..];
            assert_eq!((body[58], body[118]), (1, 1));
            for (ms, frame, scale) in [
                (0, 0, 1.0),
                (100, 6, 1.0664195735027983),
                (150, 15, 1.3308693936411418),
                (150, 24, 1.7411809548974793),
                (100, 29, 2.0),
            ] {
                motion.tick(ms, |_, _, _| {});
                assert_eq!(motion.frame(), frame);
                let sprite = motion.sprites().next().unwrap();
                assert!(matches!(
                    sprite.content,
                    scene::CinemaSpriteContent::Bitmap(_)
                ));
                assert!((sprite.scale.0 - scale).abs() < 1e-12);
                assert!((sprite.scale.1 - scale).abs() < 1e-12);
                assert_eq!(sprite.pivot, (480.0, 270.0));
                assert_eq!((sprite.x, sprite.y), sprite.pivot);
                assert_eq!(sprite.alpha, 255);
            }
            assert!(motion.finished());
        }
        Ok(())
    }

    #[test]
    fn image_colour_survives_property_change_and_save() {
        let mut vm = vm(Vec::new());
        let mut scene = Scene::new(4, 3);
        scene
            .insert(Component::new(Kind::Image, "overlay".into()))
            .unwrap();
        set_property(
            &mut scene,
            &mut vm.archive,
            &vm.snapshots,
            (&mut vm.audio, &mut vm.sounds),
            "overlay",
            scene::SOURCE,
            Value::Text("$0000FF".into()),
        )
        .unwrap();
        let mut data = crate::persist::Writer::default();
        scene.encode(&mut data);
        let mut restored = Scene::new(4, 3);
        let warnings = restored
            .restore(&mut crate::persist::Reader::new(&data.bytes), &mut |_| {
                panic!("colour literal is not a file")
            })
            .unwrap();
        assert!(warnings.is_empty());
        for s in [&scene, &restored] {
            let layers = s.layers();
            let image = layers
                .iter()
                .find(|l| l.name == "overlay")
                .unwrap()
                .bitmap
                .unwrap();
            assert_eq!(image.rgba, [255, 0, 0, 255].repeat(12));
        }
    }

    #[test]
    fn numeric_fields_keep_integer_counters_across_page_boundaries() {
        let mut vm = vm(Vec::new());
        let mut pos = vm.current.clone().unwrap();
        vm.variables.insert("max".into(), Value::Integer(0));
        vm.variables
            .insert("label".into(), Value::Text(String::new()));
        pos.locals.insert("id".into(), Value::Integer(0));
        vm.commit_bindings(
            &mut pos,
            HashMap::from([
                ("max".into(), Value::Text("99".into())),
                ("label".into(), Value::Text("99".into())),
                ("id".into(), Value::Text("0099".into())),
            ]),
        )
        .unwrap();
        let less = vec![Operation {
            operator: 0x0e,
            destination: "result".into(),
            function: None,
            operands: vec![Operand::Variable("max".into()), Operand::Text("100".into())],
        }];
        assert_eq!(vm.required(&mut pos, &less).unwrap().number().unwrap(), 1);
        assert_eq!(vm.variables["label"].as_text().unwrap(), "99");
        assert_eq!(pos.locals["id"].as_text().unwrap(), "0099");
    }

    #[test]
    fn encoded_dates_use_the_delphi_epoch_and_validate_leap_years() {
        assert_eq!(encode_date(1899, 12, 30).unwrap(), 0.0);
        assert_eq!(encode_date(1970, 1, 1).unwrap(), 25569.0);
        assert_eq!(
            encode_date(2000, 3, 1).unwrap() - encode_date(2000, 2, 28).unwrap(),
            2.0
        );
        assert!(encode_date(1900, 2, 29).is_err());
        assert!(encode_date(2026, 0, 1).is_err());
    }

    #[test]
    fn copy_array_accepts_call_parameters_and_copy_mem_preserves_shape() {
        let mut vm = vm(Vec::new());
        let mut position = vm.current.clone().unwrap();
        position.parameters = vec![Value::Integer(7), Value::Integer(8)];
        vm.variables
            .insert("dest".into(), Value::Array(Vec::new().into()));
        let expression = vec![Operation {
            operator: 0x0b,
            destination: "result".into(),
            function: Some(0x46),
            operands: vec![
                Operand::Variable("dest".into()),
                Operand::Variable("@ParamStr".into()),
            ],
        }];
        vm.required(&mut position, &expression).unwrap();
        let Value::Array(values) = &vm.variables["dest"] else {
            panic!("copied array")
        };
        assert_eq!(values.len(), 2);
        assert_eq!(values[1].number().unwrap(), 8);
        let target = Value::Array(
            vec![
                Value::Array(vec![Value::Integer(0), Value::Integer(0)].into()),
                Value::Integer(9),
            ]
            .into(),
        );
        let copied = copy_array_memory(
            &target,
            &mut vec![Value::Integer(1), Value::Integer(2)].into_iter(),
        )
        .unwrap();
        let Value::Array(values) = copied else {
            panic!("shaped array")
        };
        let Value::Array(row) = &values[0] else {
            panic!("row")
        };
        assert_eq!(row[0].number().unwrap(), 1);
        assert_eq!(row[1].number().unwrap(), 2);
        assert_eq!(values[1].number().unwrap(), 9);
    }

    fn expression(destination: &str, operator: u8, operands: Vec<Operand>) -> Expression {
        vec![Operation {
            operator,
            destination: destination.into(),
            function: None,
            operands,
        }]
    }

    fn literal(operand: Operand) -> Expression {
        expression("____arg", 1, vec![operand])
    }

    fn command(name: &'static str, arguments: Vec<Argument>) -> Command {
        Command {
            name,
            indent: 0,
            muted: false,
            no_update: false,
            line: 42,
            arguments,
        }
    }

    fn calc(destination: &str, operator: u8, operands: Vec<Operand>) -> Command {
        command(
            "Calc",
            vec![Argument::Expression(expression(
                destination,
                operator,
                operands,
            ))],
        )
    }

    fn exit() -> Command {
        command(
            "Exit",
            vec![Argument::Expression(literal(Operand::Flag(1)))],
        )
    }

    fn vm(tokens: Vec<Token>) -> Vm<Cursor<Vec<u8>>> {
        // An empty main script in a single-entry, uncompressed VFF.
        let script = [
            117u32.to_le_bytes().as_slice(),
            &[0],
            &0u32.to_le_bytes(),
            &1u32.to_le_bytes(),
            &0u32.to_le_bytes(),
        ]
        .concat();
        let mut bytes = b"vf".to_vec();
        bytes.extend(102u32.to_le_bytes());
        bytes.extend(1u32.to_le_bytes());
        bytes.extend(8u32.to_le_bytes());
        let mut key = 0u32;
        for ch in b"main.lsb" {
            key = key.wrapping_mul(5).wrapping_add(0x75d6_ee39);
            bytes.push(ch ^ key as u8);
        }
        key = 0;
        for offset in [48, 48 + script.len() as u32] {
            key = key.wrapping_mul(5).wrapping_add(0x75d6_ee39);
            bytes.extend((offset ^ key).to_le_bytes());
            bytes.extend(key.to_le_bytes());
        }
        bytes.push(1); // stored without compression
        bytes.extend([0; 9]);
        bytes.extend(script);
        let mut vm =
            Vm::boot(Archive::read_index(Cursor::new(bytes)).unwrap(), "main.lsb").unwrap();
        vm.still = true;
        vm.scripts.get_mut("main.lsb").unwrap().commands =
            vec![calc("advanced", 1, vec![Operand::Flag(1)]), exit()];
        let position = vm.current.as_mut().unwrap();
        position.parameters = vec![Value::Text("caller".into())];
        position.text = Some(TextPlayback {
            target: "msg".into(),
            timings: vec![50; tokens.len()].into(),
            tokens: tokens.into(),
            cursor: 0,
            text: String::new(),
            history_len: 0,
            history_enabled: true,
            pending_ms: 0,
            clear: false,
            line: 42,
            phase: TextPhase::Start,
        });
        let mut msg = Component::new(Kind::Message, "msg".into());
        for (key, handler) in [
            (0x66, "start.lsc"),
            (0x22, "notify.lsc:pause"),
            (0x2c, "end.lsc"),
        ] {
            msg.fields.insert(key, Value::Text(handler.into()));
        }
        vm.scene.insert(msg).unwrap();
        let parameter = |destination: &str, index| {
            expression(
                destination,
                0x0a,
                vec![
                    Operand::Variable("@ParamStr".into()),
                    Operand::Integer(index),
                ],
            )
        };
        vm.scripts.insert(
            "start.lsb".into(),
            Script {
                commands: vec![
                    command(
                        "Call",
                        vec![
                            Argument::Target(Target {
                                page: "helper.lsb".into(),
                                index: 0,
                            }),
                            Argument::Text(String::new()),
                            Argument::Expression(literal(Operand::Flag(1))),
                            Argument::ExpressionList(vec![
                                literal(Operand::Variable("@Sender".into())),
                                parameter("____arg", 0),
                            ]),
                        ],
                    ),
                    exit(),
                    calc("unreachable", 1, vec![Operand::Flag(1)]),
                ],
            },
        );
        vm.scripts.insert(
            "helper.lsb".into(),
            Script {
                commands: vec![
                    calc("start_sender", 1, vec![Operand::Variable("@Sender".into())]),
                    command(
                        "Calc",
                        vec![Argument::Expression(parameter("argument_sender", 0))],
                    ),
                    command("Calc", vec![Argument::Expression(parameter("read", 1))]),
                    calc("replacement", 1, vec![Operand::Text("Z".into())]),
                    exit(),
                ],
            },
        );
        vm.scripts.insert(
            "notify.lsb".into(),
            Script {
                commands: vec![
                    calc("unreachable", 1, vec![Operand::Flag(1)]),
                    command("Label", vec![Argument::Text("pause".into())]),
                    command(
                        "Calc",
                        vec![Argument::Expression(parameter("notification", 0))],
                    ),
                    exit(),
                ],
            },
        );
        vm.variables.insert("ends".into(), Value::Integer(0));
        // End by falling off the handler, exercising the other return path.
        vm.scripts.insert(
            "end.lsb".into(),
            Script {
                commands: vec![calc(
                    "ends",
                    2,
                    vec![Operand::Variable("ends".into()), Operand::Integer(1)],
                )],
            },
        );
        vm.scripts.insert(
            "ui.lsb".into(),
            Script {
                commands: vec![exit()],
            },
        );
        vm
    }

    fn until_page(vm: &mut Vm<Cursor<Vec<u8>>>) {
        for _ in 0..100 {
            match vm.step().unwrap() {
                Some(Event::Page) => return,
                None => panic!("ended before click wait"),
                _ => {}
            }
        }
        panic!("did not reach click wait");
    }

    fn finish(vm: &mut Vm<Cursor<Vec<u8>>>) {
        for _ in 0..100 {
            match vm.step().unwrap() {
                None => return,
                Some(Event::Page) => panic!("extra click wait"),
                _ => {}
            }
        }
        panic!("playback did not finish");
    }

    #[test]
    fn sound_volume_motion_reaches_host_without_canceling_interpolation() {
        let mut vm = vm(vec![]);
        vm.enable_audio();
        vm.audio_event(AudioEvent::Play {
            track: "fade".into(),
            path: "test.ogg".into(),
            looping: true,
            volume: 1000,
            delay: 0,
            paused: false,
        });
        vm.take_audio();
        vm.scene
            .animate_named("fade-motion", ("fade", 29), 0, 1000, Easing::Linear)
            .unwrap();
        for (step, expected) in [(250, 750), (250, 500), (500, 0)] {
            vm.tick(step);
            assert!(
                matches!(vm.take_audio().as_slice(), [AudioEvent::Volume { track, value, millis: 0 }] if track == "fade" && *value == expected)
            );
        }
        assert!(!vm.scene.contains("fade-motion"));
        vm.tick(100);
        assert!(vm.take_audio().is_empty());
    }

    #[test]
    fn sound_rename_position_pause_repeat_and_completion() {
        let mut vm = vm(vec![]);
        vm.enable_audio();
        vm.audio_event(AudioEvent::Play {
            track: "BGM".into(),
            path: "test.ogg".into(),
            looping: false,
            volume: 750,
            delay: 100,
            paused: false,
        });
        vm.scene
            .set("BGM", scene::SOUND_DURATION, Value::Integer(1000))
            .unwrap();
        vm.tick(350);
        assert_eq!(vm.scene.get("BGM", scene::INDEX, None), Value::Integer(250));
        set_property(
            &mut vm.scene,
            &mut vm.archive,
            &vm.snapshots,
            (&mut vm.audio, &mut vm.sounds),
            "BGM",
            scene::NAME,
            Value::Text("ending".into()),
        )
        .unwrap();
        assert!(!vm.scene.contains("BGM"));
        assert!(vm.scene.contains("ending"));
        assert!(
            matches!(vm.take_audio().last(), Some(AudioEvent::Rename { name, .. }) if name=="ending")
        );
        vm.audio_event(AudioEvent::Pause {
            track: "ending".into(),
            paused: true,
        });
        vm.tick(2000);
        assert_eq!(
            vm.scene.get("ending", scene::INDEX, None),
            Value::Integer(250)
        );
        vm.audio_event(AudioEvent::Pause {
            track: "ending".into(),
            paused: false,
        });
        vm.tick(749);
        assert!(vm.scene.contains("ending"));
        vm.tick(1);
        assert!(!vm.scene.contains("ending"));
        assert!(vm.sounds.is_empty());
        vm.audio_event(AudioEvent::Play {
            track: "loop".into(),
            path: "test.ogg".into(),
            looping: true,
            volume: 1000,
            delay: 0,
            paused: false,
        });
        vm.scene
            .set("loop", scene::SOUND_DURATION, Value::Integer(1000))
            .unwrap();
        vm.tick(2250);
        assert_eq!(
            vm.scene.get("loop", scene::INDEX, None),
            Value::Integer(250)
        );
        vm.use_native_audio();
        vm.tick(5000);
        assert_eq!(
            vm.scene.get("loop", scene::INDEX, None),
            Value::Integer(250)
        );
        vm.update_sound("loop", 500, false);
        assert_eq!(
            vm.scene.get("loop", scene::INDEX, None),
            Value::Integer(500)
        );
        vm.update_sound("loop", 1000, true);
        assert!(!vm.scene.contains("loop"));
    }

    #[test]
    fn handlers_preserve_order_parameters_nested_calls_and_suspended_playback() {
        let mut vm = vm(vec![
            Token::Variable("replacement".into()),
            Token::Event("PAUSE".into()),
            Token::Character('B'),
            Token::Break(1),
        ]);
        assert_eq!(vm.step().unwrap(), Some(Event::Advance));
        assert_eq!(vm.current.as_ref().unwrap().page, "start.lsb");
        assert!(vm.current.as_ref().unwrap().event_root);
        assert_eq!(
            vm.scene.get("msg", scene::TEXT, None).as_text().unwrap(),
            ""
        );
        until_page(&mut vm);
        assert_eq!(vm.variables["start_sender"].as_text().unwrap(), "msg");
        assert_eq!(vm.variables["argument_sender"].as_text().unwrap(), "msg");
        assert_eq!(vm.variables["read"].as_text().unwrap(), "0");
        assert_eq!(vm.variables["notification"].as_text().unwrap(), "PAUSE");
        assert_eq!(vm.variables["ends"].number().unwrap(), 0);
        assert!(!vm.variables.contains_key("unreachable"));
        let cursor = vm.current.as_ref().unwrap().text.as_ref().unwrap().cursor;
        vm.dispatch("ui.lsc", "button").unwrap();
        assert_eq!(vm.step().unwrap(), Some(Event::Return));
        assert_eq!(
            vm.current.as_ref().unwrap().text.as_ref().unwrap().cursor,
            cursor
        );
        assert_eq!(
            vm.current.as_ref().unwrap().parameters[0]
                .as_text()
                .unwrap(),
            "caller"
        );
        until_page(&mut vm);
        assert_eq!(
            vm.scene.get("msg", scene::TEXT, None).as_text().unwrap(),
            "ZB"
        );
        assert_eq!(vm.variables["ends"].number().unwrap(), 1);
        finish(&mut vm);
        assert_eq!(
            vm.scene.get("msg", scene::TEXT, None).as_text().unwrap(),
            "",
            "PAGE clears text after the click even when it is the final token"
        );
        assert_eq!(
            vm.variables["ends"].number().unwrap(),
            1,
            "trailing break must not fire end twice"
        );
        assert_eq!(vm.variables["advanced"].number().unwrap(), 1);
        assert_eq!(vm.call_depth(), 0);
    }

    #[test]
    fn expanded_variables_apply_decoration_to_every_character() {
        let mut vm = vm(vec![
            Token::StyledVariable {
                name: "expanded".into(),
                color: 0xff00,
                link: -1,
                style: 1,
            },
            Token::Break(1),
        ]);
        vm.variables
            .insert("expanded".into(), Value::Text("XYZ".into()));
        until_page(&mut vm);
        let layers = vm.scene.layers();
        let message = layers.iter().find(|l| l.name == "msg").unwrap();
        assert_eq!(message.text, "XYZ");
        assert_eq!(message.text_styles.len(), 3);
        assert!(
            message
                .text_styles
                .iter()
                .enumerate()
                .all(|(i, s)| s.index == i && s.style == 1 && s.color == 0xff00)
        );
    }

    #[test]
    fn clear_break_and_exhaustion_fire_end_without_forwarding_native_events() {
        let mut vm = vm(vec![
            Token::Character('A'),
            Token::Break(3),
            Token::Event("QUAKESTOP\n0".into()),
            Token::Character('B'),
        ]);
        until_page(&mut vm);
        assert_eq!(vm.variables["ends"].number().unwrap(), 1);
        finish(&mut vm);
        assert_eq!(vm.variables["ends"].number().unwrap(), 2);
        assert_eq!(
            vm.scene.get("msg", scene::TEXT, None).as_text().unwrap(),
            "AB"
        );
        assert!(!vm.variables.contains_key("notification"));
    }

    #[test]
    fn trailing_pause_notifies_before_wait_and_ends_only_after_click() {
        let mut vm = vm(vec![
            Token::Character('A'),
            Token::Event("\u{1}PAUSE\u{1}".into()),
        ]);
        until_page(&mut vm);
        assert_eq!(vm.variables["notification"].as_text().unwrap(), "PAUSE");
        assert_eq!(vm.variables["ends"].number().unwrap(), 0);
        finish(&mut vm);
        assert_eq!(vm.variables["ends"].number().unwrap(), 1);
    }

    #[test]
    fn text_ins_hist_survives_restore_without_hiding_the_text() {
        for enabled in [0, 1] {
            let mut vm = vm(vec![]);
            vm.scene.set("msg", 153, Value::Flag(1)).unwrap();
            vm.scene.format_history("msg", "hist".into()).unwrap();
            let mut raw = b"TpWord105".to_vec();
            for n in [0u32, 0, 0, 2] {
                raw.extend(n.to_le_bytes());
            }
            raw.push(1);
            raw.extend([0; 12]);
            raw.extend([b'A', 0, 0, 0, 0, 0]);
            raw.extend([3, 0, 0, 0, 0, 1]);
            let cmd = command(
                "TextIns",
                vec![
                    Argument::Novel(raw.into()),
                    Argument::Expression(literal(Operand::Text("msg".into()))),
                    Argument::Expression(literal(Operand::Flag(enabled))),
                    Argument::Expression(vec![]),
                    Argument::Expression(vec![]),
                ],
            );
            assert_eq!(original_hist(&cmd), enabled != 0);
            vm.scripts.get_mut("main.lsb").unwrap().commands = vec![cmd, exit()];
            vm.current.as_mut().unwrap().text = None;
            assert_eq!(vm.step().unwrap(), Some(Event::Advance));
            let mut out = crate::persist::Writer::default();
            vm.encode_position(&mut out, vm.current.as_ref().unwrap());
            vm.current = Some(
                vm.decode_position(&mut crate::persist::Reader::new(&out.bytes))
                    .unwrap(),
            );
            until_page(&mut vm);
            assert_eq!(
                vm.scene.get("msg", scene::TEXT, None).as_text().unwrap(),
                "A"
            );
            assert_eq!(vm.scene.history_len("hist") > 0, enabled != 0);
        }
    }

    #[test]
    fn multi_pause_page_records_history_delta_without_duplicates() {
        let mut vm = vm(vec![
            Token::Character('A'),
            Token::Break(0),
            Token::Event("\u{1}PAUSE\u{1}".into()),
            Token::Character('B'),
            Token::Break(1),
        ]);
        vm.scene.set("msg", 153, Value::Flag(1)).unwrap();
        vm.scene.format_history("msg", "hist".into()).unwrap();
        vm.variables
            .insert("メッセージボックス名".into(), Value::Text("hist".into()));
        until_page(&mut vm);
        until_page(&mut vm);
        let mut log = Component::new(Kind::Message, "log".into());
        log.fields.insert(scene::WIDTH, Value::Integer(400));
        log.fields.insert(scene::HEIGHT, Value::Integer(400));
        vm.scene.insert(log).unwrap();
        vm.scene.call_history("log", 0, 400, "hist").unwrap();
        assert_eq!(
            vm.scene.get("log", scene::TEXT, None).as_text().unwrap(),
            "A\n\nB"
        );
    }

    fn save_command() -> Command {
        command(
            "GameSave",
            vec![
                Argument::Expression(literal(Operand::Integer(150))),
                Argument::Text(String::new()),
                Argument::Word(0),
                Argument::Expression(literal(Operand::Variable("caption".into()))),
            ],
        )
    }

    fn slot_vm(commands: Vec<Command>) -> Vm<Cursor<Vec<u8>>> {
        let mut vm = vm(vec![]);
        vm.variables
            .insert("caption".into(), Value::Text("before".into()));
        vm.current.as_mut().unwrap().text = None;
        vm.scripts.get_mut("main.lsb").unwrap().commands = commands;
        vm.enable_live_text();
        vm
    }

    #[test]
    #[ignore = "requires HAZAMA_EXE for Shigatsu Youka 2.0.0.4"]
    fn shigatsu_dynamic_slot_commands() -> Result<(), Box<dyn std::error::Error>> {
        let exe = std::path::PathBuf::from(std::env::var_os("HAZAMA_EXE").ok_or("HAZAMA_EXE")?);
        let (mut vm, _) = Vm::boot_project(Archive::open(exe)?)?;
        // Supply only the menu's locals and call arguments. Exercise the
        // original variable/parameter expressions without touching any files.
        let menu = "セーブロードメニュー.lsb";
        let save = "ノベルシステム/システムメニュー/セーブ.lsb";
        let load = "ノベルシステム/システムメニュー/ロード.lsb";
        for (page, pc, slot, caption, target, label) in [
            (menu, 47, 21, "キャプション", menu, 100),
            ("ノベルシステム/■セーブ.lsb", 22, 22, "S", save, 46),
            (
                "ノベルシステム/システムメニュー/_セーブ.lsb",
                35,
                23,
                "S",
                save,
                46,
            ),
            (save, 35, 24, "S", save, 46),
        ] {
            vm.capture_at(page, pc)?;
            vm.variables
                .insert("saved_slot".into(), Value::Integer(slot));
            let frame = vm.current.as_mut().unwrap();
            frame.parameters = vec![
                Value::Integer(22),
                Value::Integer(if pc == 35 { slot } else { 0 }),
            ];
            frame.locals.insert("セーブ番号".into(), Value::Integer(21));
            frame
                .locals
                .insert(caption.into(), Value::Text(format!("slot {slot}")));
            assert_eq!(vm.step()?, Some(Event::Advance));
            assert_eq!(vm.save_captions[&slot], format!("slot {slot}"));
            assert_eq!(vm.session_saves[&slot].page, target);
            assert_eq!(vm.session_saves[&slot].index, label);
        }
        for (page, pc, slot, target, label) in [
            (menu, 83, 21, menu, 100),
            ("ノベルシステム/■ロード.lsb", 1, 22, save, 46),
            (load, 9, 24, save, 46),
        ] {
            vm.capture_at(page, pc)?;
            let frame = vm.current.as_mut().unwrap();
            frame.parameters = vec![Value::Integer(22), Value::Integer(24)];
            frame.locals.insert("セーブ番号".into(), Value::Integer(21));
            assert_eq!(vm.step()?, Some(Event::Reset(target.into(), label)));
            assert_eq!(vm.variables["saved_slot"], Value::Integer(slot));
        }
        Ok(())
    }

    #[test]
    fn slot_not_update_uses_effective_loop_flags_and_captures_arguments_early() {
        let mut save = save_command();
        save.no_update = true;
        let init = command(
            "WhileInit",
            vec![Argument::Expression(literal(Operand::Integer(1)))],
        );
        let next = command(
            "WhileLoop",
            vec![
                Argument::Expression(literal(Operand::Integer(2))),
                Argument::Word(3),
            ],
        );
        let mut vm = slot_vm(vec![
            save,
            init,
            next,
            calc("caption", 1, vec![Operand::Text("after".into())]),
            exit(),
        ]);
        for _ in 0..3 {
            assert_eq!(vm.step().unwrap(), Some(Event::Advance));
            assert!(!vm.session_saves.contains_key(&150));
        }
        vm.step().unwrap();
        assert_eq!(vm.save_captions[&150], "before");
        vm.load_game_slot(150).unwrap();
        assert_eq!(vm.variables["caption"], Value::Text("after".into()));
        assert_eq!(vm.current.as_ref().unwrap().index, 4);
    }

    #[test]
    fn slot_event_commits_at_do_event_and_load_preserves_late_status_writes() {
        let mut vm = slot_vm(vec![
            save_command(),
            calc("x", 1, vec![Operand::Integer(22)]),
            command("DoEvent", vec![]),
            calc("x", 1, vec![Operand::Integer(33)]),
            command(
                "GameLoad",
                vec![Argument::Expression(literal(Operand::Integer(150)))],
            ),
            calc("status", 1, vec![Operand::Integer(1)]),
            exit(),
        ]);
        vm.mark_status("status");
        vm.current.as_mut().unwrap().event_root = true;
        for _ in 0..2 {
            vm.step().unwrap();
            assert!(!vm.session_saves.contains_key(&150));
        }
        assert_eq!(vm.step().unwrap(), Some(Event::Wait(0)));
        assert_eq!(vm.session_saves[&150].variables["x"], Value::Integer(22));
        for _ in 0..3 {
            assert_eq!(vm.step().unwrap(), Some(Event::Advance));
        }
        assert_eq!(vm.variables["x"], Value::Integer(33));
        assert!(matches!(vm.step().unwrap(), Some(Event::Reset(_, 3))));
        assert_eq!(vm.variables["x"], Value::Integer(22));
        assert_eq!(vm.variables["status"], Value::Integer(1));
    }

    #[test]
    fn slot_resume_label_runs_immediately_after_a_handler_wait() {
        let mut save = save_command();
        save.arguments[1] = Argument::Text("main.lsb".into());
        save.arguments[2] = Argument::Word(3);
        let wait = command(
            "Wait",
            [1, 150, 0]
                .into_iter()
                .map(|n| Argument::Expression(literal(Operand::Integer(n))))
                .collect(),
        );
        let mut vm = slot_vm(vec![
            save,
            wait,
            exit(),
            calc("resumed", 1, vec![Operand::Integer(1)]),
            exit(),
        ]);
        vm.current.as_mut().unwrap().event_root = true;
        vm.step().unwrap();
        assert_eq!(vm.step().unwrap(), Some(Event::Wait(150)));
        assert_eq!(
            vm.load_game_slot(150).unwrap(),
            Event::Reset("main.lsb".into(), 3)
        );
        assert_eq!(vm.step().unwrap(), Some(Event::Advance));
        assert_eq!(vm.variables["resumed"], Value::Integer(1));
    }

    #[test]
    fn slot_round_trip_restores_pushvar_remaining_time_and_end_of_script() {
        let wait = command(
            "Wait",
            [1, 150, 1]
                .into_iter()
                .map(|n| Argument::Expression(literal(Operand::Integer(n))))
                .collect(),
        );
        let commands = vec![save_command(), wait];
        let mut vm = slot_vm(commands.clone());
        let dir = std::env::temp_dir().join(format!(
            "hazama-clock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        vm.set_save_dir(dir.clone());
        vm.tick(70_000);
        vm.mark_status("shared");
        vm.variables.insert("shared".into(), Value::Integer(42));
        vm.read_marks.insert("main.lsb", 9, 2);
        vm.var_stack.push(vec![
            ("a".into(), Some(Value::Integer(7))),
            ("b".into(), None),
        ]);
        vm.current.as_mut().unwrap().event_root = true;
        vm.step().unwrap();
        assert_eq!(vm.step().unwrap(), Some(Event::Wait(150)));
        vm.tick(20_000);
        let status = std::fs::read(dir.join("status.dat")).unwrap();
        vm.write_port_status(&status).unwrap();
        assert!(!dir.join("backups/status.dat").exists());
        let mut restarted = slot_vm(commands.clone());
        restarted.set_save_dir(dir.clone());
        restarted.load_status_bytes(&status).unwrap();
        assert_eq!(restarted.variables["shared"], Value::Integer(42));
        assert!(restarted.read_marks.contains("main.lsb", 9, 2));
        for reader in [&mut vm, &mut restarted] {
            reader.var_stack.clear();
            reader.load_game_slot(150).unwrap();
            assert_eq!(
                reader.var_stack.pop().unwrap(),
                vec![("a".into(), Some(Value::Integer(7))), ("b".into(), None)]
            );
            reader.tick(149);
            assert_eq!(reader.step().unwrap(), Some(Event::Wait(0)));
            assert!(reader.events_blocked());
            reader.tick(1);
            assert!(!reader.events_blocked());
            assert_eq!(reader.step().unwrap(), None);
        }
        // HZLMSLOT1 through 0.6.17 ended after the last sound name.
        // A legacy absolute wake time cannot be applied to a fresh clock.
        let path = dir.join("slot150.dat");
        let bytes = std::fs::read(&path).unwrap();
        let end = bytes
            .windows(SLOT_STATE.len())
            .rposition(|w| w == SLOT_STATE)
            .unwrap();
        let mut legacy = slot_vm(commands);
        legacy.set_save_dir(dir.clone());
        for len in [end + 1, end + SLOT_STATE.len(), bytes.len() - 1] {
            std::fs::write(&path, &bytes[..len]).unwrap();
            assert!(legacy.load_game_slot(150).is_err());
            assert_eq!(legacy.current.as_ref().unwrap().index, 0);
        }
        std::fs::write(&path, &bytes[..end]).unwrap();
        legacy.load_game_slot(150).unwrap();
        assert!(legacy.var_stack.is_empty());
        assert!(!legacy.events_blocked());
        assert_eq!(legacy.step().unwrap(), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn stopping_vm(wait: u8, block: u8, millis: i32) -> Vm<Cursor<Vec<u8>>> {
        let mut vm = vm(vec![]);
        vm.current.as_mut().unwrap().text = None;
        let args = [
            Operand::Text("track".into()),
            Operand::Integer(millis),
            Operand::Flag(wait),
            Operand::Flag(block),
        ]
        .into_iter()
        .map(|arg| Argument::Expression(literal(arg)))
        .collect();
        vm.scripts.get_mut("main.lsb").unwrap().commands = vec![command("MovieStop", args), exit()];
        vm
    }

    #[test]
    fn movie_stop_waits_only_for_an_existing_fade_and_respects_stop_event() {
        for (wait, block) in [(0, 1), (1, 0), (1, 1)] {
            let mut vm = stopping_vm(wait, block, 500);
            vm.audio_event(AudioEvent::Play {
                track: "track".into(),
                path: "test.ogg".into(),
                looping: true,
                volume: 1000,
                delay: 0,
                paused: false,
            });
            let expected = if wait != 0 {
                Event::Wait(500)
            } else {
                Event::Advance
            };
            assert_eq!(vm.step().unwrap(), Some(expected));
            vm.tick(499);
            assert_eq!(vm.events_blocked(), wait != 0 && block != 0);
            if wait != 0 {
                assert_eq!(vm.step().unwrap(), Some(Event::Wait(0)));
            }
            vm.tick(1);
            assert!(!vm.events_blocked());
            assert!(!vm.scene.contains("track"));
            assert_eq!(vm.step().unwrap(), Some(Event::Return));
        }
        let mut missing = stopping_vm(1, 1, 500);
        assert_eq!(missing.step().unwrap(), Some(Event::Advance));
        let mut immediate = stopping_vm(1, 1, 0);
        immediate
            .scene
            .insert(Component::new(Kind::Movie, "track".into()))
            .unwrap();
        assert_eq!(immediate.step().unwrap(), Some(Event::Advance));
        assert!(!immediate.scene.contains("track"));
    }

    #[test]
    fn movie_stop_does_not_wait_for_or_remove_a_replacement() {
        let mut vm = stopping_vm(1, 1, 500);
        vm.scene
            .insert(Component::new(Kind::Movie, "track".into()))
            .unwrap();
        assert_eq!(vm.step().unwrap(), Some(Event::Wait(500)));
        vm.tick(200);
        assert!(vm.scene.contains("track"));
        vm.scene.delete("track");
        vm.scene
            .insert(Component::new(Kind::Movie, "track".into()))
            .unwrap();
        assert!(!vm.events_blocked());
        assert_eq!(vm.step().unwrap(), Some(Event::Return));
        vm.tick(300);
        assert!(vm.scene.contains("track"));
        assert!(vm.scene.stop_movie("track", 200));
        vm.tick(200);
        assert!(!vm.scene.contains("track"));
    }

    #[test]
    fn video_playing_completion_and_sound_mute_state() {
        let mut vm = vm(vec![]);
        assert!(vm.sound_on());
        vm.variables.insert("@SoundON".into(), Value::Flag(0));
        assert!(!vm.sound_on());
        vm.variables.insert("@SoundON".into(), Value::Flag(1));
        assert!(vm.sound_on());

        let mut movie = Component::new(Kind::Movie, "vid".into());
        movie
            .fields
            .insert(scene::SOURCE, Value::Text("MOVIE/a.wmv".into()));
        movie.fields.insert(scene::REPEAT, Value::Flag(0));
        movie.fields.insert(scene::AUTO_CLOSE, Value::Flag(0));
        vm.scene.insert(movie).unwrap();
        assert_eq!(vm.scene.get("vid", 139, None).number().unwrap(), 1);
        assert!(vm.complete_movie("vid").is_some());
        assert_eq!(vm.scene.get("vid", 139, None).number().unwrap(), 0);
        assert!(vm.scene.resume_media("vid"));
        assert_eq!(vm.scene.get("vid", 139, None).number().unwrap(), 1);
        assert!(vm.scene.stop_movie("vid", 0));
        assert!(!vm.scene.contains("vid"));
    }

    #[test]
    fn newly_implemented_system_functions_succeed() {
        use crate::script::{Operand, Operation};
        let mut vm = vm(vec![]);
        let mut menu = Component::new(Kind::Menu, "m".into());
        menu.fields.insert(scene::WIDTH, Value::Integer(100));
        vm.scene.insert(menu).unwrap();
        vm.save_captions.insert(2, "Slot Two".into());
        vm.snapshots.insert(
            "mem:thumb.gal".into(),
            crate::gal::Bitmap {
                width: 2,
                height: 2,
                rgba: vec![255; 16],
                opaque: true,
                hd: None,
            },
        );
        let pos = vm.current.as_ref().unwrap().clone();
        let eval_fn = |vm: &mut Vm<io::Cursor<Vec<u8>>>, func: u8, ops: Vec<Operand>| {
            let expr = vec![Operation {
                operator: 0x0b,
                function: Some(func),
                operands: ops,
                destination: "out".into(),
            }];
            vm.evaluate(&pos, &expr, None).unwrap()
        };

        // SetCheck (0x19)
        assert_eq!(
            eval_fn(
                &mut vm,
                0x19,
                vec![
                    Operand::Text("m".into()),
                    Operand::Integer(1),
                    Operand::Flag(1)
                ]
            )
            .bindings["out"]
                .number()
                .unwrap(),
            1
        );
        // GetSaveCaption (0x1b)
        assert_eq!(
            eval_fn(&mut vm, 0x1b, vec![Operand::Integer(2)]).bindings["out"]
                .as_text()
                .unwrap(),
            "Slot Two"
        );
        // FixStr (0x40)
        assert_eq!(
            eval_fn(&mut vm, 0x40, vec![Operand::Text("abc\u{FFFD}".into())]).bindings["out"]
                .as_text()
                .unwrap(),
            "abc"
        );
        // GetDisplayMode (0x41)
        let dm = eval_fn(
            &mut vm,
            0x41,
            vec![
                Operand::Integer(0),
                Operand::Variable("w".into()),
                Operand::Variable("h".into()),
                Operand::Variable("b".into()),
                Operand::Variable("r".into()),
            ],
        );
        assert_eq!(dm.bindings["out"].number().unwrap(), 1);
        assert_eq!(dm.bindings["w"].number().unwrap(), 960);
        assert_eq!(dm.bindings["h"].number().unwrap(), 540);
        // SetWallPaper (0x7d) & OpenUrl (0x87) safe no-ops
        assert_eq!(
            eval_fn(
                &mut vm,
                0x7d,
                vec![Operand::Text("x.bmp".into()), Operand::Integer(0)]
            )
            .bindings["out"]
                .number()
                .unwrap(),
            0
        );
        assert_eq!(
            eval_fn(&mut vm, 0x87, vec![Operand::Text("https://example".into())]).bindings["out"]
                .number()
                .unwrap(),
            0
        );
        // DeleteStack (0x9d)
        let ds = eval_fn(&mut vm, 0x9d, vec![Operand::Integer(3)]);
        assert_eq!(ds.delete_stack, 3);
        // CopyFile (0x9e)
        assert_eq!(
            eval_fn(
                &mut vm,
                0x9e,
                vec![
                    Operand::Text("mem:thumb.gal".into()),
                    Operand::Text("save:__savescr2.gal".into()),
                ]
            )
            .bindings["out"]
                .number()
                .unwrap(),
            1
        );
        assert!(vm.snapshots.contains_key("save:__savescr2.gal"));
        // SetCinemaProp (0xaa)
        assert_eq!(
            eval_fn(
                &mut vm,
                0xaa,
                vec![
                    Operand::Text("missing".into()),
                    Operand::Text("p".into()),
                    Operand::Text("text".into()),
                    Operand::Text("hi".into()),
                ]
            )
            .bindings["out"]
                .number()
                .unwrap(),
            0
        );
    }

    #[test]
    fn first_gallery_entry_materializes_a_string_array_and_survives_growth() {
        use crate::script::{Operand, Operation};
        let mut vm = vm(vec![]);
        let pos = vm.current.as_ref().unwrap().clone();
        vm.variables
            .insert("gallery".into(), Value::Text(String::new()));
        vm.mark_status("gallery");
        let index = |i| Operation {
            operator: 10,
            destination: "____d_0".into(),
            function: None,
            operands: vec![Operand::Variable("gallery".into()), Operand::Integer(i)],
        };
        assert!(vm.evaluate(&pos, &vec![index(1)], None).is_err());
        let write = Operation {
            operator: 1,
            destination: "____d_0".into(),
            function: None,
            operands: vec![Operand::Text("first".into())],
        };
        let result = vm.evaluate(&pos, &vec![index(0), write], None).unwrap();
        vm.variables
            .insert("gallery".into(), result.bindings["gallery"].clone());
        let saved = vm.status_bytes();
        vm.variables.remove("gallery");
        vm.load_status_bytes(&saved).unwrap();
        let grow = Operation {
            operator: 11,
            destination: "out".into(),
            function: Some(0x15),
            operands: vec![Operand::Variable("gallery".into()), Operand::Integer(2)],
        };
        let result = vm.evaluate(&pos, &vec![grow], None).unwrap();
        assert_eq!(
            result.bindings["gallery"],
            Value::Array(vec![Value::Text("first".into()), Value::Text(String::new())].into())
        );
    }

    #[test]
    fn array_and_lines_compare_against_empty_text_without_invalid_number() {
        use crate::script::{Operand, Operation};
        let mut vm = vm(vec![]);
        let pos = vm.current.as_ref().unwrap().clone();
        let eval_eq = |vm: &mut Vm<io::Cursor<Vec<u8>>>, val: Value, rhs: &str| -> i32 {
            vm.variables.insert("list".into(), val);
            let expr = vec![Operation {
                operator: 0x0c,
                destination: "out".into(),
                function: None,
                operands: vec![Operand::Variable("list".into()), Operand::Text(rhs.into())],
            }];
            vm.evaluate(&pos, &expr, None).unwrap().bindings["out"]
                .number()
                .unwrap()
        };
        assert_eq!(eval_eq(&mut vm, Value::Lines(Vec::new()), ""), 1);
        assert_eq!(eval_eq(&mut vm, Value::Lines(vec!["000".into()]), ""), 0);
        assert_eq!(eval_eq(&mut vm, Value::Array(Vec::new().into()), ""), 1);
        assert_eq!(
            eval_eq(
                &mut vm,
                Value::Array(vec![Value::Text("".into())].into()),
                ""
            ),
            1
        );
        assert_eq!(
            eval_eq(
                &mut vm,
                Value::Array(vec![Value::Text("000".into())].into()),
                ""
            ),
            0
        );
    }

    #[test]
    fn message_script_property_counts_crlf_and_trailing_break() {
        let mut vm = vm(vec![]);
        let msg = Component::new(Kind::Message, "msg".into());
        vm.scene.insert(msg).unwrap();

        // Single line followed by a break (e.g. 00000488.lsb:34 PAUSE + Break(0)): 22 + 2 = 24.
        vm.set_message_text(
            "msg",
            "警察署が見えてきた。もうすぐ……もうすぐだ。".into(),
            true,
        )
        .unwrap();
        assert_eq!(
            vm.scene
                .script_property("msg", scene::TEXT, None)
                .as_text()
                .unwrap()
                .chars()
                .count(),
            24
        );
        // Raw scene::TEXT stays clean for rendering and clipboard hooker.
        assert_eq!(
            vm.scene
                .get("msg", scene::TEXT, None)
                .as_text()
                .unwrap()
                .chars()
                .count(),
            22
        );

        // Mid-line PAUSE (no trailing break): 12 + 0 = 12.
        vm.set_message_text("msg", "「もしもし、お姉ちゃん？".into(), false)
            .unwrap();
        assert_eq!(
            vm.scene
                .script_property("msg", scene::TEXT, None)
                .as_text()
                .unwrap()
                .chars()
                .count(),
            12
        );

        // Multi-line page with 4 internal line breaks + trailing break: 5 visible + 5*2 = 15.
        vm.set_message_text("msg", "a\nb\nc\nd\ne".into(), true)
            .unwrap();
        assert_eq!(
            vm.scene
                .script_property("msg", scene::TEXT, None)
                .as_text()
                .unwrap(),
            "a\r\nb\r\nc\r\nd\r\ne\r\n"
        );
    }
}
