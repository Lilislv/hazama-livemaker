//! Platform-neutral component tree for the first LiveMaker controls.
use crate::cinema::Cinema;
pub use crate::cinema::{Sprite as CinemaSprite, SpriteContent as CinemaSpriteContent};
use crate::gal::Bitmap;
use crate::menu::Menu;
use crate::persist::{Reader, Writer};
use crate::read::invalid;
use crate::value::Value;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;

pub(crate) const NAME: usize = 1;
pub(crate) const PARENT: usize = 2;
pub(crate) const SOURCE: usize = 3;
pub(crate) const LEFT: usize = 4;
pub(crate) const TOP: usize = 5;
pub(crate) const WIDTH: usize = 6;
pub(crate) const HEIGHT: usize = 7;
const COLOR: usize = 9;
const BORDER_WIDTH: usize = 10;
const BORDER_COLOR: usize = 11;
pub(crate) const ALPHA: usize = 12;
pub(crate) const PRIORITY: usize = 13;
pub(crate) const OFFSET_X: usize = 14;
pub(crate) const OFFSET_Y: usize = 15;
pub(crate) const PAUSE: usize = 28;
pub(crate) const REPEAT: usize = 0x1e;
pub(crate) const INDEX: usize = 0x2d;
pub(crate) const FONT_NAME: usize = 16;
pub(crate) const FONT_HEIGHT: usize = 17;
const FONT_STYLE: usize = 18;
pub(crate) const LINE_SPACE: usize = 19;
const FONT_COLOR: usize = 20;
const FONT_BORDER_COLOR: usize = 22;
const FONT_BORDER: usize = 26;
const FONT_EDGE: usize = 143;
const HOVER_FONT_COLOR: usize = 0x17;
pub(crate) const VISIBLE: usize = 48;
pub(crate) const MENU_MARGIN: usize = 0x32;
pub(crate) const TEXT: usize = 51;
pub(crate) const SLIDER_KNOB: usize = 122;
const SLIDER_MIN: usize = 124;
pub(crate) const SLIDER_MAX: usize = 125;
pub(crate) const SLIDER_VALUE: usize = 126;
const ALIGN_X: usize = 0x36;
const ON_EVENT: usize = 0x22;
const ON_MOUSE_OUT: usize = 0x24;
const ON_LBTN_DOWN: usize = 0x25;
const ON_CLICK: usize = 0x26;
const ON_RBTN_DOWN: usize = 0x27;
const ON_KEY_DOWN: usize = 0x91;
const ON_WHEEL_DOWN: usize = 0x29;
const ON_WHEEL_UP: usize = 0x2a;
pub(crate) const AUTO_CLOSE: usize = 0x48;
pub(crate) const ON_BEFORE_OPEN: usize = 0x4b;
const TEXT_CURSOR_X: usize = 0x4f;
const TEXT_CURSOR_Y: usize = 0x50;
const IGNORE_MOUSE: usize = 0x51;
const MENU_WIDTH: usize = 0x5b;
const MENU_HEIGHT: usize = 0x5c;
const ON_MOUSE_IN: usize = 0x68;
const ON_IDLE: usize = 0x72;
const ON_PLAY_END: usize = 0x2c;
const COUNT: usize = 0x2e;
const ON_SELECT: usize = 0x49;
const ON_MAP_IN: usize = 0x69;
const ON_MAP_OUT: usize = 0x6a;
const ZOOM_X: usize = 0xa9;
const ZOOM_Y: usize = 0xaa;
const INT_ZOOM_X: usize = 0x08;
const INT_ZOOM_Y: usize = 0x85;
const MAX_PARENT_DEPTH: usize = 128;
// Private component fields also survive the ordinary cabinet/slot serialization.
const TIMER_ELAPSED: usize = 0xfff0;
const HISTORY_TEXT: usize = 0xfff1;
const HISTORY_FORMAT: usize = 0xfff2;
const MOTION_TARGET: usize = 0xfff3;
const MOTION_PROPERTY: usize = 0xfff4;
const TEXT_STYLES: usize = 0xfff5;
const HISTORY_STYLES: usize = 0xfff6;
pub(crate) const TEXT_TRAILING_BREAK: usize = 0xfff7;
const TEXT_TIMINGS: usize = 0xfff8;
pub(crate) const SOUND_DURATION: usize = 0xffe0;
pub(crate) const SOUND_POSITION: usize = 0xffe1;
pub(crate) const SOUND_DELAY: usize = 0xffe2;
pub(crate) const SOUND_NATIVE: usize = 0xffe3;
pub(crate) const MEDIA_STOP: usize = 0xffe4;
pub(crate) const MOVIE_FINISHED: usize = 0xffe5;
const MENU_CHECKS: usize = 0xffe6;

pub(crate) fn cinema_layout_field(key: usize) -> bool {
    matches!(
        key,
        PARENT
            | LEFT
            | TOP
            | WIDTH
            | HEIGHT
            | PRIORITY
            | OFFSET_X
            | OFFSET_Y
            | PAUSE
            | VISIBLE
            | ALPHA
            | REPEAT
            | INDEX
            | AUTO_CLOSE
            | IGNORE_MOUSE
            | ON_CLICK
            | ON_MOUSE_IN
            | ON_MOUSE_OUT
            | ON_IDLE
            | ON_PLAY_END
            | INT_ZOOM_X
            | INT_ZOOM_Y
            | ZOOM_X
            | ZOOM_Y
    )
}

#[cfg(test)]
mod list_tests {
    use super::*;

    #[test]
    fn renaming_an_outgoing_component_preserves_its_motion_and_children() {
        let mut scene = Scene::new(100, 100);
        scene
            .insert(Component::new(Kind::Image, "image".into()))
            .unwrap();
        let mut child = Component::new(Kind::Caption, "label".into());
        child.fields.insert(PARENT, Value::Text("image".into()));
        scene.insert(child).unwrap();
        scene
            .animate_named("move", ("image", LEFT), 100, 100, Easing::Linear)
            .unwrap();
        scene
            .set("image", NAME, Value::Text("image_2".into()))
            .unwrap();
        scene.tick(50, |_, _, _, _| {});
        assert_eq!(scene.get("image_2", LEFT, None).number().unwrap(), 50);
        assert_eq!(scene.objects["label"].parent(), "image_2");
        assert_eq!(scene.objects["move"].text(MOTION_TARGET), "image_2");
        scene.tick(50, |_, _, _, _| {});
        assert!(!scene.contains("move"));
    }

    #[test]
    fn typing_excludes_message_shadows_and_read_only_controls() {
        let mut scene = Scene::new(100, 100);
        let mut message = Component::new(Kind::Message, "message".into());
        message
            .fields
            .extend([(TEXT, Value::Text("sample".into())), (144, Value::Flag(1))]);
        scene.insert(message).unwrap();
        assert!(scene.layers().iter().any(|l| l.kind == Kind::Memo));
        assert!(scene.text_entry("").is_none());
        let mut entry = Component::new(Kind::Memo, "entry".into());
        entry.fields.insert(99, Value::Flag(1));
        scene.insert(entry).unwrap();
        assert!(scene.text_entry("").is_none());
        scene.set("entry", 99, Value::Flag(0)).unwrap();
        assert_eq!(scene.text_entry("entry"), Some(("entry", "")));
        assert!(scene.text_entry("message").is_none());
    }

    #[test]
    fn key_release_and_repeat_have_their_own_callbacks() {
        let mut scene = Scene::new(100, 100);
        let mut control = Component::new(Kind::Panel, "control".into());
        control.fields.extend([
            (WIDTH, Value::Integer(100)),
            (HEIGHT, Value::Integer(100)),
            (ON_KEY_DOWN, Value::Text("down".into())),
            (146, Value::Text("up".into())),
            (147, Value::Text("repeat".into())),
        ]);
        scene.insert(control).unwrap();
        assert_eq!(
            scene.key_down_handler(),
            Some(("control".into(), "down".into()))
        );
        assert_eq!(
            scene.key_up_handler(),
            Some(("control".into(), "up".into()))
        );
        assert_eq!(
            scene.key_repeat_handler(),
            Some(("control".into(), "repeat".into()))
        );
        scene.set("control", VISIBLE, Value::Flag(0)).unwrap();
        assert!(scene.key_up_handler().is_none());
    }

    #[test]
    fn panel_pivots_and_mirrored_images_keep_their_children_inside() {
        let mut scene = Scene::new(960, 540);
        let mut panel = Component::new(Kind::Panel, "tooltip".into());
        panel.fields.extend([
            (LEFT, Value::Integer(120)),
            (TOP, Value::Integer(500)),
            (WIDTH, Value::Integer(245)),
            (HEIGHT, Value::Integer(38)),
            (OFFSET_Y, Value::Integer(38)),
        ]);
        scene.insert(panel).unwrap();
        let mut text = Component::new(Kind::Caption, "label".into());
        text.fields.extend([
            (PARENT, Value::Text("tooltip".into())),
            (LEFT, Value::Integer(2)),
            (TOP, Value::Integer(2)),
        ]);
        scene.insert(text).unwrap();
        let mut image = Component::new(Kind::Image, "right header".into());
        image.fields.extend([
            (LEFT, Value::Integer(960)),
            (WIDTH, Value::Integer(405)),
            (HEIGHT, Value::Integer(43)),
            (112, Value::Flag(1)),
        ]);
        scene.insert(image).unwrap();
        let layers = scene.layers();
        assert_eq!(
            layers
                .iter()
                .find(|l| l.name == "tooltip")
                .unwrap()
                .bounds
                .y,
            462
        );
        assert_eq!(
            layers.iter().find(|l| l.name == "label").unwrap().clip.y,
            464
        );
        let image = layers.iter().find(|l| l.name == "right header").unwrap();
        assert_eq!(image.bounds.x, 555);
        assert!(image.flip_x);
    }

    #[test]
    fn history_keeps_styles_reflows_and_retains_repeated_pages() {
        let mut scene = Scene::new(960, 540);
        let mut source = Component::new(Kind::Message, "source".into());
        source.fields.extend([
            (153, Value::Flag(1)),
            (WIDTH, Value::Integer(120)),
            (FONT_HEIGHT, Value::Integer(20)),
        ]);
        scene.insert(source).unwrap();
        scene
            .insert(Component::new(Kind::Message, "log".into()))
            .unwrap();
        scene.format_history("source", "format".into()).unwrap();
        scene.set_text_style("source", 0, 0x00ff00, -1, 1);
        scene.record_history("source", "Repeated", Some("format"));
        scene.record_history("source", "Repeated", Some("format"));
        scene.call_history("log", 0, 480, "format").unwrap();
        let log = scene.objects.get("log").unwrap();
        assert_eq!(log.text(TEXT), "Repeated\nRepeated");
        let styles = log.text_styles();
        assert_eq!(styles.len(), 2);
        assert_eq!(styles[1].index, 9);
        assert_eq!(styles[0].style, 1);
        assert_eq!(styles[0].color, 0x00ff00);
        scene.clear_history();
        assert_eq!(scene.history_len("format"), 0);
    }

    #[test]
    fn scrollbar_arrows_use_the_scripted_step_and_clamp_to_its_range() {
        let mut scene = Scene::new(100, 200);
        let mut bar = Component::new(Kind::Slider, "bar".into());
        bar.fields.extend([
            (WIDTH, Value::Integer(16)),
            (HEIGHT, Value::Integer(180)),
            (SLIDER_MAX, Value::Integer(100)),
            (SLIDER_VALUE, Value::Integer(50)),
            (128, Value::Integer(12)),
            (ON_EVENT, Value::Text("changed".into())),
        ]);
        bar.scrollbar_arrows = Some(Bitmap {
            width: 96,
            height: 16,
            rgba: vec![255; 96 * 16 * 4],
            opaque: true,
            hd: None,
        });
        scene.insert(bar).unwrap();
        assert_eq!(
            scene.slider_input_at(8, 8),
            Some(("bar".into(), "changed".into(), 38))
        );
        assert_eq!(
            scene.slider_input_at(8, 175),
            Some(("bar".into(), "changed".into(), 50))
        );
        scene.set("bar", SLIDER_VALUE, Value::Integer(5)).unwrap();
        assert_eq!(scene.slider_input_at(8, 8).unwrap().2, 0);
    }

    #[test]
    fn absent_parent_stays_hidden_and_image_pivot_uses_zoom() {
        let mut scene = Scene::new(960, 540);
        let mut child = Component::new(Kind::Image, "thumbnail".into());
        child.fields.extend([
            (PARENT, Value::Text("album".into())),
            (LEFT, Value::Integer(115)),
            (TOP, Value::Integer(45)),
            (WIDTH, Value::Integer(960)),
            (HEIGHT, Value::Integer(540)),
            (OFFSET_X, Value::Integer(480)),
            (OFFSET_Y, Value::Integer(45)),
            (INT_ZOOM_X, Value::Integer(43)),
            (INT_ZOOM_Y, Value::Integer(43)),
        ]);
        scene.insert(child).unwrap();
        assert!(scene.layers().is_empty());
        scene
            .insert(Component::new(Kind::Image, "album".into()))
            .unwrap();
        let layers = scene.layers();
        let thumbnail = layers.iter().find(|l| l.name == "thumbnail").unwrap();
        assert_eq!(
            thumbnail.bounds,
            Rect {
                x: 34,
                y: 37,
                width: 161,
                height: 91
            }
        );
        assert_eq!(scene.screen_offset("thumbnail", LEFT), 34);
        assert_eq!(scene.get("thumbnail", WIDTH, None), Value::Integer(161));
        assert_eq!(scene.get("thumbnail", HEIGHT, None), Value::Integer(91));
    }

    #[test]
    fn list_components_filters_by_type_and_owner_in_creation_order() {
        let mut scene = Scene::new(960, 540);
        let mut add = |kind, name: &str, parent: &str| {
            let mut component = Component::new(kind, name.into());
            component.fields.insert(PARENT, Value::Text(parent.into()));
            scene.insert(component).unwrap();
        };
        add(Kind::Panel, "base", "");
        add(Kind::Panel, "row2", "base");
        add(Kind::Image, "icon", "base");
        add(Kind::Panel, "row1", "base");
        add(Kind::Panel, "cell", "row1");
        assert_eq!(
            scene.list_components(Some(Kind::Panel), "base", false),
            ["row2", "row1"]
        );
        assert_eq!(
            scene.list_components(None, "base", true),
            ["row2", "icon", "row1", "cell"]
        );
        assert_eq!(scene.list_components(None, "", false).len(), 5);
    }

    #[test]
    fn image_source_replacement_resizes_and_clears_with_empty_path() {
        let mut scene = Scene::new(960, 540);
        scene
            .insert(Component::new(Kind::Image, "detail".into()))
            .unwrap();
        let bitmap = Bitmap {
            width: 3,
            height: 2,
            rgba: vec![0; 24],
            opaque: false,
            hd: None,
        };
        scene.set_image_source("detail", "a.gal".into(), Some(bitmap), None);
        assert_eq!(scene.get("detail", WIDTH, None), Value::Integer(3));
        scene.set_image_source("detail", String::new(), None, None);
        assert_eq!(scene.get("detail", HEIGHT, None), Value::Integer(0));
    }

    #[test]
    fn flip_moves_back_screen_to_front_and_handles_stay_and_delete() {
        let mut scene = Scene::new(960, 540);
        let add = |scene: &mut Scene, name: &str, parent: &str| {
            let mut component = Component::new(Kind::Panel, name.into());
            component.fields.insert(PARENT, Value::Text(parent.into()));
            component.fields.insert(WIDTH, Value::Integer(10));
            component.fields.insert(HEIGHT, Value::Integer(10));
            scene.insert(component).unwrap();
        };
        add(&mut scene, "bg", "");
        add(&mut scene, "old_menu", "");
        add(&mut scene, "new_menu", "\u{1}");
        add(&mut scene, "child", "new_menu");

        // Act=0 (FL_OUT), Delete=true: delete targets on front, bring back to front.
        scene.flip(false, &[String::new(), "old_menu".into()], true);
        assert!(!scene.contains("old_menu"));
        let names: Vec<_> = scene.layers().into_iter().map(|l| l.name).collect();
        assert_eq!(names, ["bg", "new_menu", "child"]);

        // Act=1 (FL_STAY), Delete=false: keep targets on front, move rest to back.
        add(&mut scene, "overlay", "\u{1}");
        scene.flip(true, &["bg".into()], false);
        let names: Vec<_> = scene.layers().into_iter().map(|l| l.name).collect();
        assert_eq!(names, ["bg", "overlay"]);
        assert!(scene.contains("new_menu"));
        assert_eq!(
            scene.get("new_menu", PARENT, None),
            Value::Text("\u{1}".into())
        );

        // Act=0 (FL_OUT), Delete=true: remove overlay and restore saved back screen.
        scene.flip(false, &["overlay".into()], true);
        let names: Vec<_> = scene.layers().into_iter().map(|l| l.name).collect();
        assert_eq!(names, ["bg", "new_menu", "child"]);

        // Act=1 (FL_STAY), Delete=true: clear front except targets.
        scene.flip(true, &[], true);
        assert!(scene.layers().is_empty());
        assert!(!scene.contains("bg"));
    }

    #[test]
    fn message_cursor_keeps_the_script_object_and_draws_the_replacement() {
        let mut scene = Scene::new(960, 540);
        let name = "メッセージカーソル";
        let mut marker = Component::new(Kind::Image, name.into());
        marker.fields.extend([
            (WIDTH, Value::Integer(18)),
            (HEIGHT, Value::Integer(18)),
            (
                SOURCE,
                Value::Text(r"ノベルシステム\画像\メッセージ続き.gal".into()),
            ),
        ]);
        scene.insert(marker).unwrap();
        assert!(scene.contains(name));
        assert_eq!(scene.get(name, WIDTH, None), Value::Integer(18));
        assert!(scene.layers().is_empty());
        scene
            .set(name, SOURCE, Value::Text("custom.gal".into()))
            .unwrap();
        assert_eq!(scene.layers()[0].name, name);
        let replacement = "メッセージカーソル改";
        scene
            .insert(Component::new(Kind::Cinema, replacement.into()))
            .unwrap();
        assert_eq!(scene.layers().len(), 1);
        assert_eq!(scene.layers()[0].name, replacement);
    }

    #[test]
    fn message_cursor_measures_the_actual_last_line_with_repeated_text() {
        let mut scene = Scene::new(960, 540);
        let mut msg = Component::new(Kind::Message, "msg".into());
        msg.fields.extend([
            (WIDTH, Value::Integer(580)),
            (HEIGHT, Value::Integer(480)),
            (FONT_NAME, Value::Text("MS UI Gothic".into())),
            (FONT_HEIGHT, Value::Integer(30)),
            (LINE_SPACE, Value::Integer(4)),
            (TEXT, Value::Text("日日\r\n日日".into())),
        ]);
        scene.insert(msg).unwrap();
        for index in [4, 5] {
            scene.set_text_style("msg", index, -1, 0, 1);
        }
        assert_eq!(scene.message_cursor("msg"), Some((68, 37)));
        scene.set("msg", WIDTH, Value::Integer(70)).unwrap();
        assert_eq!(scene.message_cursor("msg"), Some((34, 74)));
    }

    #[test]
    fn message_text_height_wraps_and_clear_messages_preserves_captions() {
        let mut scene = Scene::new(960, 540);
        let mut msg = Component::new(Kind::Message, "detail".into());
        msg.fields.insert(WIDTH, Value::Integer(100));
        msg.fields.insert(HEIGHT, Value::Integer(24));
        msg.fields.insert(FONT_HEIGHT, Value::Integer(20));
        msg.fields.insert(LINE_SPACE, Value::Integer(4));
        msg.fields
            .insert(TEXT, Value::Text("1234567890\nsecond line".into()));
        scene.insert(msg).unwrap();

        let mut cap = Component::new(Kind::Caption, "label".into());
        cap.fields.insert(TEXT, Value::Text("keep me".into()));
        scene.insert(cap).unwrap();

        let measured = scene.get("detail", TEXT_CURSOR_Y, None).number().unwrap();
        assert!(
            measured > 24,
            "expected wrapped height > 24, got {measured}"
        );

        scene.clear_messages();
        assert_eq!(scene.get("detail", TEXT, None), Value::Text(String::new()));
        assert_eq!(
            scene.get("label", TEXT, None),
            Value::Text("keep me".into())
        );
    }

    #[test]
    fn auto_close_cinema_finishes_and_screen_ignore_mouse_is_noop() {
        let mut scene = Scene::new(960, 540);
        let mut cinema = Component::new(Kind::Cinema, "intro".into());
        cinema.fields.insert(AUTO_CLOSE, Value::Integer(1));
        cinema.fields.insert(REPEAT, Value::Integer(0));
        scene.insert(cinema).unwrap();

        assert!(scene.contains("intro"));
        scene.finish_one_shot_cinemas();
        assert!(!scene.contains("intro"));

        scene.set("", IGNORE_MOUSE, Value::Integer(1)).unwrap();
        scene.set("\u{1}", VISIBLE, Value::Integer(0)).unwrap();
    }

    #[test]
    fn wheel_handler_at_picks_topmost_visible_handler_respecting_bounds_and_ignore_mouse() {
        let mut scene = Scene::new(960, 540);
        let mut map = Component::new(Kind::Panel, "map".into());
        map.fields.insert(WIDTH, Value::Integer(960));
        map.fields.insert(HEIGHT, Value::Integer(540));
        map.fields.insert(IGNORE_MOUSE, Value::Integer(2)); // bit 0 is 0 => accepts wheel
        map.fields
            .insert(ON_WHEEL_DOWN, Value::Text("map:next".into()));
        map.fields
            .insert(ON_WHEEL_UP, Value::Text("map:prev".into()));
        scene.insert(map).unwrap();

        let mut overlay = Component::new(Kind::Panel, "overlay".into());
        overlay.fields.insert(LEFT, Value::Integer(100));
        overlay.fields.insert(TOP, Value::Integer(100));
        overlay.fields.insert(WIDTH, Value::Integer(200));
        overlay.fields.insert(HEIGHT, Value::Integer(200));
        overlay.fields.insert(PRIORITY, Value::Integer(10));
        overlay
            .fields
            .insert(ON_WHEEL_DOWN, Value::Text("overlay:down".into()));
        scene.insert(overlay).unwrap();

        assert_eq!(
            scene.wheel_handler_at(Some((150, 150)), true),
            Some(("overlay".into(), "overlay:down".into()))
        );
        assert_eq!(
            scene.wheel_handler_at(Some((50, 50)), true),
            Some(("map".into(), "map:next".into()))
        );
        assert_eq!(
            scene.wheel_handler_at(Some((150, 150)), false),
            Some(("map".into(), "map:prev".into()))
        );
        assert_eq!(
            scene.wheel_handler_at(None, false),
            Some(("map".into(), "map:prev".into()))
        );
    }

    #[test]
    fn mouse_down_and_right_click_handlers_respect_ignore_mouse_bits() {
        let mut scene = Scene::new(960, 540);
        let mut base = Component::new(Kind::Panel, "base".into());
        base.fields.insert(WIDTH, Value::Integer(400));
        base.fields.insert(HEIGHT, Value::Integer(300));
        base.fields
            .insert(ON_LBTN_DOWN, Value::Text("base:ldown".into()));
        base.fields
            // LSB property 39 is OnRButtonDown; 40 is the button-up event.
            .insert(39, Value::Text("base:rdown".into()));
        scene.insert(base).unwrap();

        let mut shield = Component::new(Kind::Panel, "shield".into());
        shield.fields.insert(WIDTH, Value::Integer(200));
        shield.fields.insert(HEIGHT, Value::Integer(200));
        shield.fields.insert(PRIORITY, Value::Integer(10));
        // Bit 2 (4) blocks right-click while leaving left-click active.
        shield.fields.insert(IGNORE_MOUSE, Value::Integer(4));
        shield
            .fields
            .insert(ON_LBTN_DOWN, Value::Text("shield:ldown".into()));
        shield
            .fields
            .insert(ON_RBTN_DOWN, Value::Text("shield:rdown".into()));
        scene.insert(shield).unwrap();

        assert_eq!(
            scene.left_down_handler_at(50, 50),
            Some(("shield".into(), "shield:ldown".into()))
        );
        assert_eq!(
            scene.right_click_handler_at(50, 50),
            Some(("base".into(), "base:rdown".into()))
        );
        assert_eq!(
            scene.left_down_handler_at(250, 50),
            Some(("base".into(), "base:ldown".into()))
        );
    }

    #[test]
    fn paused_cinema_does_not_advance_until_unpaused() {
        // Minimal valid LiveCinema112 with a single 30-frame rectangle clip.
        let mut lcm = b"LiveCinema112".to_vec();
        lcm.extend_from_slice(&100u32.to_le_bytes());
        lcm.extend_from_slice(&100u32.to_le_bytes());
        lcm.resize(lcm.len() + 17, 0);
        lcm.extend_from_slice(&1u32.to_le_bytes());
        let mut header = vec![0u8; 24];
        header[1..5].copy_from_slice(&(-1i32).to_le_bytes());
        header[0] = 2; // rectangle record
        header[5..9].copy_from_slice(&30i32.to_le_bytes()); // duration = 30 frames
        lcm.extend_from_slice(&header);
        lcm.extend_from_slice(&0u32.to_le_bytes()); // empty name
        lcm.resize(lcm.len() + (144 - 28), 0);

        let cinema = Cinema::parse(&lcm, "intro.lcm", false, |_| unreachable!()).unwrap();
        let mut scene = Scene::new(960, 540);
        let mut component = Component::new(Kind::Cinema, "intro".into());
        component.fields.insert(PAUSE, Value::Flag(1));
        component.cinema = Some(cinema);
        scene.insert(component).unwrap();

        scene.tick(500, |_, _, _, _| {});
        assert_eq!(scene.get("intro", INDEX, None), Value::Integer(0));

        scene.set("intro", PAUSE, Value::Flag(0)).unwrap();
        scene.tick(500, |_, _, _, _| {});
        assert_eq!(scene.get("intro", INDEX, None), Value::Integer(29));
    }

    #[test]
    fn remove_one_shot_movies_keeps_non_auto_close_movie_and_children() {
        let mut scene = Scene::new(960, 540);
        let mut auto = Component::new(Kind::Movie, "cutscene".into());
        auto.fields.insert(REPEAT, Value::Flag(0));
        auto.fields.insert(AUTO_CLOSE, Value::Flag(1));
        scene.insert(auto).unwrap();

        let mut container = Component::new(Kind::Movie, "bg_movie".into());
        container.fields.insert(REPEAT, Value::Flag(0));
        container.fields.insert(AUTO_CLOSE, Value::Flag(0));
        scene.insert(container).unwrap();

        let mut child = Component::new(Kind::Cinema, "intro_anim".into());
        child.fields.insert(PARENT, Value::Text("bg_movie".into()));
        scene.insert(child).unwrap();

        scene.remove_one_shot_movies();
        assert!(!scene.contains("cutscene"));
        assert!(scene.contains("bg_movie"));
        assert!(scene.contains("intro_anim"));
    }
}

#[cfg(test)]
mod motion_tests {
    use super::*;

    #[test]
    fn named_motion_wait_lifetime_and_cancellation() {
        let mut scene = Scene::new(960, 540);
        scene
            .insert(Component::new(Kind::Panel, "card".into()))
            .unwrap();
        scene
            .animate_named("slide", ("card", LEFT), 100, 1000, Easing::Linear)
            .unwrap();
        assert_eq!(scene.list_motions(), ["slide"]);
        scene.tick(500, |_, _, _, _| {});
        assert!(scene.contains("slide"));
        assert_eq!(scene.get("card", LEFT, None), Value::Integer(50));
        scene.tick(500, |_, _, _, _| {});
        assert!(!scene.contains("slide"));
        assert_eq!(scene.get("card", LEFT, None), Value::Integer(100));
        scene
            .animate_named("slide", ("card", LEFT), 200, 1000, Easing::Linear)
            .unwrap();
        scene.tick(500, |_, _, _, _| {});
        scene.delete("slide");
        scene.tick(500, |_, _, _, _| {});
        assert_eq!(scene.get("card", LEFT, None), Value::Integer(150));
        assert!(scene.list_motions().is_empty());
    }

    #[test]
    fn sampled_motion_can_be_replaced_by_an_immediate_command() {
        let mut scene = Scene::new(960, 540);
        let name = "character";
        scene
            .insert(Component::new(Kind::Image, name.into()))
            .unwrap();
        scene.set(name, LEFT, Value::Integer(-700)).unwrap();
        scene
            .animate(name, LEFT, -200, 5000, Easing::Decelerate)
            .unwrap();
        assert!(scene.tick(2500, |_, _, _, _| {}));
        assert_eq!(scene.get(name, LEFT, None), Value::Integer(-325));
        scene
            .animate(name, LEFT, -200, 0, Easing::Decelerate)
            .unwrap();
        assert!(!scene.tick(1000, |_, _, _, _| {}));
        assert_eq!(scene.get(name, LEFT, None), Value::Integer(-200));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Panel,
    Message,
    Caption,
    Image,
    Button,
    Movie,
    Cinema,
    Menu,
    Memo,
    Slider,
}

#[cfg(test)]
mod persist_tests {
    use super::*;
    use crate::menu::MenuItem;
    use std::io::Write;

    fn image_bytes() -> Vec<u8> {
        let xml = br#"<Frames Width="1" Height="1" Bpp="24" CompType="1" BlockWidth="0" BlockHeight="0"><Frame><Layers><Layer AlphaOn="1"/></Layers></Frame></Frames>"#;
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(xml).unwrap();
        let mut data = b"GaleX200".to_vec();
        for block in [
            encoder.finish().unwrap(),
            vec![10, 20, 30, 0],
            vec![128, 0, 0, 0],
        ] {
            data.extend((block.len() as u32).to_le_bytes());
            data.extend(block);
        }
        data
    }

    fn cinema_bytes() -> Vec<u8> {
        let mut data = b"LiveCinema112".to_vec();
        data.extend(1u32.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        data.extend([0; 17]);
        data.extend(2u32.to_le_bytes());
        let mut clip = vec![0; 163];
        clip[1..5].copy_from_slice(&(-1i32).to_le_bytes());
        clip[5..9].copy_from_slice(&120u32.to_le_bytes());
        for offset in [70, 78, 130, 138] {
            clip[offset..offset + 8].copy_from_slice(&1f64.to_le_bytes());
        }
        data.extend(clip);
        data.extend(9u32.to_le_bytes());
        data.extend(b"image.gal");
        let mut cue = [0; 28];
        cue[1..5].copy_from_slice(&(-1i32).to_le_bytes());
        cue[0] = 4;
        cue[5..9].copy_from_slice(&120u32.to_le_bytes());
        data.extend(cue);
        data.extend(7u32.to_le_bytes());
        data.extend(b"cue.wav");
        data.extend([0; 18]);
        data
    }

    fn item() -> MenuItem {
        MenuItem {
            name: "choice 日本語".into(),
            left: 12,
            top: 34,
            width: 56,
            height: 78,
            normal: None,
            hover: None,
            group: 7,
            enabled: false,
            visible: false,
            selected: true,
        }
    }

    fn encoded(scene: &Scene) -> Vec<u8> {
        let mut w = Writer::default();
        scene.encode(&mut w);
        w.bytes
    }

    #[test]
    fn back_replacement_survives_cabinet_load_flip_and_outgoing_deletion() {
        let mut scene = Scene::new(960, 540);
        let back = |kind| {
            let mut item = Component::new(kind, "bg".into());
            item.fields.insert(PARENT, Value::Text("\u{1}".into()));
            item
        };
        let mut panel = back(Kind::Panel);
        panel.fields.insert(LEFT, Value::Integer(37));
        scene.insert(panel).unwrap();
        let mut child = Component::new(Kind::Image, "detail".into());
        child.fields.insert(PARENT, Value::Text("bg".into()));
        scene.insert(child).unwrap();
        scene.save_cabinet("pending".into(), false, &["bg".into()]);
        scene.reserve_back_name("bg").unwrap();
        assert_eq!(scene.get("bg_2", LEFT, None), Value::Integer(37));
        scene.insert(back(Kind::Cinema)).unwrap();
        scene.load_cabinet("pending", true, &[]);
        assert_eq!(scene.objects["detail"].parent(), "bg_2");
        scene.flip(false, &["bg_2".into(), "bg_2".into()], false);
        scene.delete("bg_2");
        assert!(scene.in_primary("bg"));
        assert_eq!(scene.kind_of("bg"), Some(Kind::Cinema));
        assert!(!scene.contains("detail"));
    }

    #[test]
    fn replacement_skips_names_already_used_in_cabinets_and_on_screen() {
        let mut scene = Scene::new(960, 540);
        for name in ["bg", "bg_2", "bg_3"] {
            scene
                .insert(Component::new(Kind::Image, name.into()))
                .unwrap();
        }
        scene.save_cabinet("pending".into(), false, &["bg_2".into()]);
        scene.reserve_back_name("bg").unwrap();
        assert!(scene.in_cabinet("bg_2"));
        assert!(scene.contains("bg_3") && scene.contains("bg_4"));
        assert!(!scene.contains("bg"));
    }

    #[test]
    fn staged_cabinet_exists_until_its_last_component_is_loaded() {
        let mut scene = Scene::new(960, 540);
        for name in ["a", "b"] {
            scene
                .insert(Component::new(Kind::Image, name.into()))
                .unwrap();
        }
        assert!(!scene.component_exists("staged"));
        scene.save_cabinet("staged".into(), false, &["a".into(), "b".into()]);
        assert!(scene.component_exists("staged"));
        assert!(!scene.contains("staged"));
        assert!(!scene.component_exists("a"));
        scene.load_cabinet("staged", false, &["a".into()]);
        assert!(scene.component_exists("staged"));
        assert!(scene.component_exists("a"));
        scene.load_cabinet("staged", true, &[]);
        assert!(!scene.component_exists("staged"));
        assert!(scene.component_exists("b"));
    }

    #[test]
    fn scene_round_trip_restores_components_cabinets_history_and_menus() {
        let bytes = image_bytes();
        let bitmap = crate::gal::decode(&bytes).unwrap();
        let xml = b"<PrevMenu><BGFile>bg.gal</BGFile><Button><Item><Name>choice</Name><Path>normal.gal</Path><InImagePath>hover.gal</InImagePath></Item></Button></PrevMenu>";
        let mut scene = Scene::new(960, 540);
        scene.background = [0x123456, 0xabcdef];
        let mut parent = Component::new(Kind::Panel, "parent".into());
        parent.fields.insert(LEFT, Value::Integer(20));
        scene.insert(parent).unwrap();
        let mut child = Component::new(Kind::Panel, "child".into());
        child.fields.insert(PARENT, Value::Text("parent".into()));
        scene.insert(child).unwrap();
        let mut caption = Component::new(Kind::Caption, "caption".into());
        caption
            .fields
            .insert(TEXT, Value::Text("caption 日本語\nsecond line".into()));
        caption
            .fields
            .insert(FONT_NAME, Value::Text("installed font".into()));
        scene.insert(caption).unwrap();
        // CHANGECG may put pixels on any existing component kind.
        for (index, kind) in [
            Kind::Image,
            Kind::Button,
            Kind::Slider,
            Kind::Panel,
            Kind::Message,
            Kind::Caption,
            Kind::Memo,
            Kind::Movie,
            Kind::Cinema,
        ]
        .into_iter()
        .enumerate()
        {
            let mut component = Component::new(kind, format!("pixels{index}"));
            component
                .fields
                .insert(SOURCE, Value::Text("image.gal".into()));
            component.fields.insert(WIDTH, Value::Integer(25));
            component.bitmap = Some(bitmap.clone());
            scene.insert(component).unwrap();
        }
        // A real Movie source is not a GAL bitmap recipe.
        let mut movie = Component::new(Kind::Movie, "video".into());
        movie.fields.insert(SOURCE, Value::Text("movie.avi".into()));
        scene.insert(movie).unwrap();
        scene.format_history("pixels4", "history".into()).unwrap();
        scene.history_limit("history", 42).unwrap();
        scene.save_cabinet("stored".into(), false, &["pixels0".into()]);
        let mut preview = Component::new(Kind::Menu, "preview".into());
        preview
            .fields
            .insert(SOURCE, Value::Text("menus/choices.lpm".into()));
        preview.bitmap = Some(bitmap.clone());
        let mut preview_item = item();
        preview_item.normal = Some(bitmap.clone());
        preview_item.hover = Some(bitmap.clone());
        scene
            .insert_menu(
                preview,
                Menu {
                    items: vec![preview_item],
                    hovered: Some(0),
                    auto_close: true,
                },
            )
            .unwrap();
        scene
            .insert_menu(
                Component::new(Kind::Menu, "text menu".into()),
                Menu {
                    items: vec![item()],
                    hovered: Some(0),
                    auto_close: false,
                },
            )
            .unwrap();
        scene
            .animate("child", LEFT, 100, 1000, Easing::Accelerate)
            .unwrap();
        scene
            .animate("caption", TOP, 200, 1000, Easing::Decelerate)
            .unwrap();
        scene.fade_out("video", 1000).unwrap();
        scene.tick(123, |_, _, _, _| {});
        scene.change_bitmap("pixels1", "image.gal".into(), bitmap.clone(), 190, 1000);
        // CHANGECG can also give a text menu a background without changing its items.
        scene.change_bitmap("text menu", "image.gal".into(), bitmap, 255, 0);
        scene.shake("child", "WAVE", false, (5, 8), 1000, 250);
        assert!(scene.objects["pixels1"].dissolve.is_some());
        assert!(scene.objects["child"].shake.is_some());
        let saved = encoded(&scene);
        let mut restored = Scene::new(320, 240);
        restored
            .insert(Component::new(Kind::Panel, "stale".into()))
            .unwrap();
        restored
            .histories
            .insert("stale".into(), History::default());
        restored.cabinets.insert("stale".into(), HashMap::new());
        restored
            .animate("stale", LEFT, 10, 100, Easing::Linear)
            .unwrap();
        let mut loaded = Vec::new();
        let mut load = |path: &str| {
            loaded.push(path.to_owned());
            match path {
                "menus/choices.lpm" => Ok(xml.to_vec()),
                "image.gal" | "menus\\bg.gal" | "menus\\normal.gal" | "menus\\hover.gal" => {
                    Ok(bytes.clone())
                }
                _ => panic!("unexpected resource {path}"),
            }
        };
        let mut r = Reader::new(&saved);
        assert!(restored.restore(&mut r, &mut load).unwrap().is_empty());
        assert!(r.input.is_empty());
        assert_eq!(restored.size(), (320, 240));
        assert_eq!(encoded(&restored), saved);
        assert!(!restored.contains("stale"));
        assert_eq!(restored.background, [0x123456, 0xabcdef]);
        assert_eq!(restored.objects["child"].parent(), "parent");
        assert_eq!(
            restored.objects["caption"].text(TEXT),
            "caption 日本語\nsecond line"
        );
        assert_eq!(
            restored.list_components(None, "", false),
            scene.list_components(None, "", false)
        );
        assert_eq!(
            restored.histories["history"].styles,
            scene.histories["history"].styles
        );
        assert_eq!(
            restored.history_format("history"),
            scene.history_format("history")
        );
        assert!(restored.in_cabinet("pixels0"));
        assert_eq!(
            restored.cabinets["stored"]["pixels0"]
                .bitmap
                .as_ref()
                .unwrap()
                .rgba,
            [30, 20, 10, 128]
        );
        for index in 1..9 {
            let c = &restored.objects[&format!("pixels{index}")];
            assert_eq!(c.bitmap.as_ref().unwrap().rgba, [30, 20, 10, 128]);
            assert!(c.dissolve.is_none());
        }
        assert!(restored.objects["child"].shake.is_none());
        let preview = &restored.objects["preview"];
        assert!(preview.bitmap.is_some());
        let menu = preview.menu.as_ref().unwrap();
        assert!(menu.items[0].normal.is_some());
        assert!(menu.items[0].hover.is_some());
        assert!(!menu.items[0].enabled && !menu.items[0].visible && menu.items[0].selected);
        assert_eq!(menu.items[0].group, 7);
        assert_eq!(menu.hovered, Some(0));
        assert!(menu.auto_close);
        let text_menu = restored.objects["text menu"].menu.as_ref().unwrap();
        assert!(restored.objects["text menu"].bitmap.is_some());
        assert_eq!(text_menu.items[0].name, "choice 日本語");
        assert_eq!(
            (
                text_menu.items[0].left,
                text_menu.items[0].top,
                text_menu.items[0].width,
                text_menu.items[0].height
            ),
            (12, 34, 56, 78)
        );
        assert!(text_menu.items[0].normal.is_none() && text_menu.items[0].hover.is_none());
        assert!(loaded.iter().any(|path| path == "menus\\hover.gal"));
        scene.tick(877, |_, _, _, _| {});
        restored.tick(877, |_, _, _, _| {});
        assert_eq!(encoded(&restored), encoded(&scene));
        assert!(!restored.contains("video"));
        assert_eq!(restored.get("child", LEFT, None), Value::Integer(100));
        restored.load_cabinet("stored", false, &["pixels0".into()]);
        assert!(restored.contains("pixels0"));
        let order = restored.next_order;
        restored
            .insert(Component::new(Kind::Panel, "new".into()))
            .unwrap();
        assert_eq!(restored.objects["new"].order, order);
    }

    #[test]
    fn cinema_round_trip_preserves_exact_playback_and_component_alpha() {
        let gal = image_bytes();
        let lcm = cinema_bytes();
        for (looping, started, finished) in [
            (false, false, false),
            (false, true, false),
            (false, true, true),
            (true, true, false),
        ] {
            let mut scene = Scene::new(1, 1);
            // SetProp can attach a cinema to an Image, so use runtime presence rather than kind.
            let mut component = Component::new(Kind::Image, "cinema".into());
            component
                .fields
                .insert(SOURCE, Value::Text("clips/test.lcm".into()));
            let mut cinema = Cinema::parse(&lcm, "clips/test.lcm", looping, |_| {
                crate::gal::decode(&gal)
            })
            .unwrap();
            cinema.start_at(3);
            if started {
                cinema.tick(2017, |_, _, _| {});
            }
            if finished {
                cinema.finish();
            }
            component.cinema = Some(cinema);
            component.cinema_component_alpha = true;
            scene.insert(component).unwrap();
            let saved = encoded(&scene);
            let mut restored = Scene::new(1, 1);
            let warnings = restored
                .restore(&mut Reader::new(&saved), &mut |path| match path {
                    "clips/test.lcm" => Ok(lcm.clone()),
                    "clips/image.gal" => Ok(gal.clone()),
                    _ => panic!("unexpected cinema resource {path}"),
                })
                .unwrap();
            assert!(warnings.is_empty());
            assert_eq!(encoded(&restored), saved);
            let old = scene.objects["cinema"].cinema.as_ref().unwrap();
            let new = restored.objects["cinema"].cinema.as_ref().unwrap();
            assert_eq!(old.playback(), new.playback());
            assert_eq!(old.frame(), new.frame());
            assert_eq!(old.finished(), new.finished());
            assert!(restored.objects["cinema"].cinema_component_alpha);
            let mut old_cues = Vec::new();
            let mut new_cues = Vec::new();
            scene.tick(33, |_, track, path, volume| {
                old_cues.push((track, path.to_owned(), volume))
            });
            restored.tick(33, |_, track, path, volume| {
                new_cues.push((track, path.to_owned(), volume))
            });
            assert_eq!(old_cues, new_cues);
            assert_eq!(encoded(&restored), encoded(&scene));
        }
    }

    #[test]
    fn missing_menu_image_and_cinema_dependency_keep_other_scene_data() {
        let gal = image_bytes();
        let bitmap = crate::gal::decode(&gal).unwrap();
        let lcm = cinema_bytes();
        let xml = b"<PrevMenu><BGFile>bg.gal</BGFile><Button><Item><Path>missing.gal</Path><InImagePath>hover.gal</InImagePath></Item></Button></PrevMenu>";
        let mut scene = Scene::new(1, 1);
        let mut preview = Component::new(Kind::Menu, "menu".into());
        preview
            .fields
            .insert(SOURCE, Value::Text("menu.lpm".into()));
        preview.bitmap = Some(bitmap.clone());
        scene
            .insert_menu(
                preview,
                Menu {
                    items: vec![item()],
                    hovered: Some(0),
                    auto_close: true,
                },
            )
            .unwrap();
        let mut c = Component::new(Kind::Cinema, "cinema".into());
        c.fields.insert(SOURCE, Value::Text("test.lcm".into()));
        c.cinema = Some(Cinema::parse(&lcm, "test.lcm", false, |_| Ok(bitmap.clone())).unwrap());
        scene.insert(c).unwrap();
        let mut restored = Scene::new(1, 1);
        let warnings = restored
            .restore(&mut Reader::new(&encoded(&scene)), &mut |path| match path {
                "menu.lpm" => Ok(xml.to_vec()),
                "test.lcm" => Ok(lcm.clone()),
                "bg.gal" | "hover.gal" => Ok(gal.clone()),
                _ => Err(io::ErrorKind::NotFound.into()),
            })
            .unwrap();
        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().any(|warning| warning.contains("image.gal")));
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("missing.gal"))
        );
        let cinema = restored
            .objects
            .get_mut("cinema")
            .unwrap()
            .cinema
            .as_mut()
            .unwrap();
        assert_eq!(cinema.sprites().count(), 0);
        let mut sounds = Vec::new();
        cinema.tick(16, |_, path, _| sounds.push(path.to_string()));
        assert_eq!(sounds, ["cue.wav"]);
        let menu = &restored.objects["menu"];
        assert!(menu.bitmap.is_some());
        let menu = menu.menu.as_ref().unwrap();
        assert!(menu.items[0].normal.is_none());
        assert!(menu.items[0].hover.is_some());
        assert!(menu.items[0].selected);
        assert_eq!(menu.hovered, Some(0));
        assert!(menu.auto_close);
    }

    #[test]
    fn missing_resources_warn_and_malformed_data_does_not_replace_scene() {
        let gal = image_bytes();
        let bitmap = crate::gal::decode(&gal).unwrap();
        let mut scene = Scene::new(1, 1);
        for path in ["missing.gal", "bad.gal", "mem:capture"] {
            let mut c = Component::new(Kind::Image, path.into());
            c.fields.insert(SOURCE, Value::Text(path.into()));
            c.bitmap = Some(bitmap.clone());
            scene.insert(c).unwrap();
        }
        let mut preview = Component::new(Kind::Menu, "menu".into());
        preview
            .fields
            .insert(SOURCE, Value::Text("missing.lpm".into()));
        scene
            .insert_menu(
                preview,
                Menu {
                    items: vec![item()],
                    hovered: Some(0),
                    auto_close: true,
                },
            )
            .unwrap();
        let mut c = Component::new(Kind::Cinema, "cinema".into());
        c.fields.insert(SOURCE, Value::Text("missing.lcm".into()));
        c.cinema = Some(
            Cinema::parse(
                &cinema_bytes(),
                "missing.lcm",
                false,
                |_| Ok(bitmap.clone()),
            )
            .unwrap(),
        );
        scene.insert(c).unwrap();
        let saved = encoded(&scene);
        let mut restored = Scene::new(50, 60);
        let warnings = restored
            .restore(&mut Reader::new(&saved), &mut |path| {
                assert!(!path.starts_with("mem:"));
                if path == "bad.gal" {
                    Ok(vec![0])
                } else {
                    Err(io::Error::from(io::ErrorKind::NotFound))
                }
            })
            .unwrap();
        assert_eq!(warnings.len(), 5);
        for path in [
            "missing.gal",
            "bad.gal",
            "mem:capture",
            "missing.lpm",
            "missing.lcm",
        ] {
            assert!(
                warnings.iter().any(|warning| warning.contains(path)),
                "{path}: {warnings:?}"
            );
        }
        assert_eq!(restored.objects.len(), 5);
        assert!(
            restored
                .objects
                .values()
                .all(|c| c.bitmap.is_none() && c.cinema.is_none())
        );
        assert_eq!(
            restored.objects["menu"].menu.as_ref().unwrap().items[0].name,
            "choice 日本語"
        );
        // Every truncation fails without committing any partially decoded component.
        let before = encoded(&restored);
        for len in 0..saved.len() {
            assert!(
                restored
                    .restore(&mut Reader::new(&saved[..len]), &mut |_| Err(
                        io::ErrorKind::NotFound.into()
                    ))
                    .is_err()
            );
            assert_eq!(encoded(&restored), before);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn clip(self, area: Self) -> Option<Self> {
        let x = self.x.max(area.x);
        let y = self.y.max(area.y);
        let right = self
            .x
            .saturating_add(self.width)
            .min(area.x.saturating_add(area.width));
        let bottom = self
            .y
            .saturating_add(self.height)
            .min(area.y.saturating_add(area.height));
        if right <= x || bottom <= y {
            return None;
        }
        Some(Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x
            && y >= self.y
            && x < self.x.saturating_add(self.width)
            && y < self.y.saturating_add(self.height)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Component {
    pub kind: Kind,
    pub fields: BTreeMap<usize, Value>,
    pub bitmap: Option<Bitmap>,
    pub slider_knob: Option<Bitmap>,
    pub scrollbar_arrows: Option<Bitmap>,
    pub cinema: Option<Cinema>,
    pub cinema_component_alpha: bool,
    rendered_bitmap: Option<Bitmap>,
    rendered_cinema: Option<Cinema>,
    pub(crate) menu: Option<Menu>,
    dissolve: Option<Dissolve>,
    shake: Option<Shake>,
    order: u64,
}

impl Component {
    fn refresh_picture(&mut self) {
        self.rendered_bitmap = None;
        self.rendered_cinema = None;
        let Some(bitmap) = &self.bitmap else {
            return;
        };
        let brightness = self.number(43, 0).clamp(-255, 255);
        let angle = self
            .fields
            .get(&168)
            .and_then(Value::real)
            .unwrap_or_else(|| f64::from(self.number(32, 0)).to_radians());
        if brightness == 0 && angle == 0.0 {
            return;
        }
        let mut picture = bitmap.clone();
        picture.hd = None;
        if brightness != 0 {
            for pixel in picture.rgba.chunks_exact_mut(4) {
                for ch in &mut pixel[..3] {
                    *ch = (i32::from(*ch) + brightness).clamp(0, 255) as u8;
                }
            }
        }
        if angle != 0.0 {
            self.rendered_cinema = Some(Cinema::transformed_image(
                picture,
                angle,
                (
                    f64::from(self.number(OFFSET_X, 0)),
                    f64::from(self.number(OFFSET_Y, 0)),
                ),
            ));
        } else {
            self.rendered_bitmap = Some(picture);
        }
    }
    fn text_styles(&self) -> Vec<crate::text_layout::GlyphStyle> {
        match self.fields.get(&TEXT_STYLES) {
            Some(Value::Array(styles)) => styles
                .iter()
                .filter_map(|v| {
                    let Value::Array(v) = v else { return None };
                    Some(crate::text_layout::GlyphStyle {
                        index: v.first()?.number().ok()? as usize,
                        color: v.get(1)?.number().ok()?,
                        link: v.get(2)?.number().ok()?,
                        style: v.get(3)?.number().ok()?,
                    })
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn message_pitch(&self) -> f32 {
        crate::text_layout::message_line_height(
            self.font_height() as f32,
            self.number(LINE_SPACE, 0),
            self.text_styles().iter().any(|s| s.style & 1 != 0),
        )
    }
    pub fn new(kind: Kind, name: String) -> Self {
        Self {
            kind,
            fields: BTreeMap::from([(NAME, Value::Text(name))]),
            bitmap: None,
            slider_knob: None,
            scrollbar_arrows: None,
            cinema: None,
            cinema_component_alpha: false,
            rendered_bitmap: None,
            rendered_cinema: None,
            menu: None,
            dissolve: None,
            shake: None,
            order: 0,
        }
    }

    pub(crate) fn text(&self, property: usize) -> &str {
        self.fields
            .get(&property)
            .and_then(|value| value.as_text().ok())
            .unwrap_or("")
    }

    pub(crate) fn number(&self, property: usize, default: i32) -> i32 {
        self.fields
            .get(&property)
            .and_then(|value| value.number().ok())
            .unwrap_or(default)
    }

    pub fn name(&self) -> &str {
        self.text(NAME)
    }

    fn parent(&self) -> &str {
        self.text(PARENT)
    }

    fn property(&self, key: usize) -> Value {
        self.fields.get(&key).cloned().unwrap_or_else(|| match key {
            VISIBLE => Value::Integer(1),
            ALPHA => Value::Integer(255),
            INT_ZOOM_X | INT_ZOOM_Y => Value::Integer(256),
            FONT_COLOR => Value::Integer(0xffffff),
            FONT_HEIGHT => Value::Integer(self.font_height()),
            _ => initial_value(key),
        })
    }

    fn has_font_border(&self) -> bool {
        self.number(FONT_EDGE, 0) != 0
            || (self.kind == Kind::Message && self.number(FONT_BORDER, 0) != 0)
    }

    fn font_height(&self) -> i32 {
        self.number(
            FONT_HEIGHT,
            match self.kind {
                Kind::Caption => 16,
                Kind::Memo => 20,
                _ => 24,
            },
        )
    }

    fn offset_moves_bounds(&self) -> bool {
        matches!(
            self.kind,
            Kind::Caption | Kind::Cinema | Kind::Image | Kind::Panel
        )
    }

    fn display_offset(&self, property: usize) -> i32 {
        if self.offset_moves_bounds() {
            self.display_size(
                property,
                if property == OFFSET_X { ZOOM_X } else { ZOOM_Y },
                0,
            )
        } else {
            self.number(property, 0)
        }
    }

    fn display_size(&self, dimension: usize, zoom: usize, fallback: i32) -> i32 {
        let size = self.number(dimension, fallback);
        (f64::from(size) * self.zoom_scale(zoom)).round() as i32
    }

    fn zoom_scale(&self, zoom: usize) -> f64 {
        // FloatZoom is a factor. The older integer ZoomX/ZoomY use 256 for 100%: the reference
        // viewer writes 255 for "no zoom" and 128 halves its 96 px side buttons to 48 px.
        let integer_zoom = if zoom == ZOOM_X {
            INT_ZOOM_X
        } else {
            INT_ZOOM_Y
        };
        self.fields
            .get(&zoom)
            .and_then(Value::real)
            .filter(|v| *v > 0.0)
            .or_else(|| {
                self.fields
                    .get(&integer_zoom)
                    .and_then(Value::real)
                    .filter(|v| *v > 0.0)
                    .map(|v| v / 256.0)
            })
            .unwrap_or(1.0)
    }
}

fn initial_value(key: usize) -> Value {
    if matches!(
        key,
        NAME | PARENT | SOURCE | FONT_NAME | TEXT | 0x21..=0x2a | 0x2c | 0x2f | 0x66 | 0x72 | 152
    ) {
        Value::Text(String::new())
    } else {
        Value::Integer(0)
    }
}

fn saved_index(r: &mut Reader<'_>) -> io::Result<usize> {
    usize::try_from(r.u64()?).map_err(|_| invalid("saved scene index"))
}

fn encode_fields(fields: &BTreeMap<usize, Value>, w: &mut Writer) {
    w.len(fields.len());
    for (key, value) in fields {
        w.u64(*key as u64);
        w.value(value);
    }
}

fn decode_fields(r: &mut Reader<'_>) -> io::Result<BTreeMap<usize, Value>> {
    (0..r.len()?)
        .map(|_| Ok((saved_index(r)?, r.value()?)))
        .collect()
}

fn encode_components(components: &HashMap<String, Component>, w: &mut Writer) {
    let mut components: Vec<_> = components.iter().collect();
    components.sort_by_key(|(name, _)| *name);
    w.len(components.len());
    for (name, component) in components {
        w.str(name);
        w.u8(match component.kind {
            Kind::Panel => 0,
            Kind::Message => 1,
            Kind::Caption => 2,
            Kind::Image => 3,
            Kind::Button => 4,
            Kind::Movie => 5,
            Kind::Cinema => 6,
            Kind::Menu => 7,
            Kind::Memo => 8,
            Kind::Slider => 9,
        });
        encode_fields(&component.fields, w);
        w.u64(component.order);
        // Presence matters: Movie sources are video files, and most text controls have no pixels.
        // Any kind can nevertheless acquire a bitmap through CHANGECG.
        w.bool(component.bitmap.is_some());
        w.bool(component.cinema.is_some());
        if let Some(cinema) = &component.cinema {
            let (first_frame, elapsed, started, looping) = cinema.playback();
            w.u32(first_frame);
            w.u32(elapsed);
            w.bool(started);
            w.bool(looping);
        }
        w.bool(component.cinema_component_alpha);
        w.bool(component.menu.is_some());
        if let Some(menu) = &component.menu {
            menu.encode(w);
        }
    }
}

fn reload_bitmap(
    path: &str,
    owner: &str,
    load: &mut dyn FnMut(&str) -> io::Result<Vec<u8>>,
    warnings: &mut Vec<String>,
) -> Option<Bitmap> {
    if path.starts_with("mem:") {
        warnings.push(format!("{owner}: skipped runtime capture {path:?}"));
        return None;
    }
    if path.is_empty() {
        warnings.push(format!("{owner}: bitmap has no saved resource path"));
        return None;
    }
    match load(path).and_then(|bytes| crate::gal::decode_named(path, &bytes)) {
        Ok(bitmap) => Some(bitmap),
        Err(error) => {
            warnings.push(format!("{owner}: cannot reload {path:?}: {error}"));
            None
        }
    }
}

fn decode_components(
    r: &mut Reader<'_>,
    stage: (u32, u32),
    load: &mut dyn FnMut(&str) -> io::Result<Vec<u8>>,
    warnings: &mut Vec<String>,
) -> io::Result<HashMap<String, Component>> {
    let mut components = HashMap::new();
    for _ in 0..r.len()? {
        let name = r.str()?;
        let kind = match r.u8()? {
            0 => Kind::Panel,
            1 => Kind::Message,
            2 => Kind::Caption,
            3 => Kind::Image,
            4 => Kind::Button,
            5 => Kind::Movie,
            6 => Kind::Cinema,
            7 => Kind::Menu,
            8 => Kind::Memo,
            9 => Kind::Slider,
            _ => return Err(invalid("unknown saved component kind")),
        };
        let mut component = Component::new(kind, name.clone());
        component.fields = decode_fields(r)?;
        component.order = r.u64()?;
        let had_bitmap = r.bool()?;
        let source = component.text(SOURCE).to_owned();
        if r.bool()? {
            let first_frame = r.u32()?;
            let elapsed = r.u32()?;
            let started = r.bool()?;
            let looping = r.bool()?;
            let cinema = if source.starts_with("mem:") {
                Err(invalid("runtime capture cannot be reloaded"))
            } else {
                load(&source).and_then(|bytes| {
                    Cinema::parse_animated(&bytes, &source, looping, |asset| {
                        if asset.starts_with("mem:") {
                            return Err(invalid(format!("runtime capture {asset:?}")));
                        }
                        let data = load(asset).inspect_err(|err| {
                            if err.kind() == io::ErrorKind::NotFound {
                                warnings.push(format!("{name}: missing cinema bitmap {asset:?}"));
                            }
                        })?;
                        crate::gal::decode_animation_named(asset, &data)
                            .map_err(|error| io::Error::other(format!("{asset}: {error}")))
                    })
                })
            };
            match cinema {
                Ok(mut cinema) => {
                    cinema.restore_playback(first_frame, elapsed, started, looping);
                    component.cinema = Some(cinema);
                }
                Err(error) => {
                    warnings.push(format!("{name}: cannot reload cinema {source:?}: {error}"))
                }
            }
        }
        component.cinema_component_alpha = r.bool()?;
        if r.bool()? {
            component.menu = Some(Menu::decode(r)?);
        }
        if let Some(menu) = component.menu.as_mut()
            && source
                .rsplit_once('.')
                .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("lpm"))
        {
            // Re-parse preview resources, retaining the saved item order, layout and flags.
            let spec = if source.starts_with("mem:") {
                Err(invalid("runtime capture cannot be reloaded"))
            } else {
                load(&source).and_then(|bytes| crate::menu::parse(&bytes))
            };
            match spec {
                Ok(spec) => {
                    if had_bitmap {
                        component.bitmap = reload_bitmap(
                            &crate::menu::sibling(&source, &spec.background),
                            &name,
                            load,
                            warnings,
                        );
                    }
                    for (index, item) in menu.items.iter_mut().enumerate() {
                        let Some(recipe) = spec.items.get(index) else {
                            warnings.push(format!(
                                "{name}: preview menu item {} has no resource recipe",
                                item.name
                            ));
                            continue;
                        };
                        if !recipe.path.is_empty() {
                            item.normal = reload_bitmap(
                                &crate::menu::sibling(&source, &recipe.path),
                                &name,
                                load,
                                warnings,
                            );
                        }
                        if !recipe.hover_path.is_empty() {
                            item.hover = reload_bitmap(
                                &crate::menu::sibling(&source, &recipe.hover_path),
                                &name,
                                load,
                                warnings,
                            );
                        }
                    }
                }
                Err(error) => {
                    warnings.push(format!("{name}: cannot reload menu {source:?}: {error}"))
                }
            }
        } else if had_bitmap {
            component.bitmap = crate::gal::solid_source(&source, stage)
                .or_else(|| reload_bitmap(&source, &name, load, warnings));
        }
        if component.kind == Kind::Slider && !component.text(SLIDER_KNOB).is_empty() {
            component.slider_knob =
                reload_bitmap(component.text(SLIDER_KNOB), &name, load, warnings);
        }
        if component.kind == Kind::Slider && !component.text(123).is_empty() {
            component.scrollbar_arrows = reload_bitmap(component.text(123), &name, load, warnings);
        }
        component.refresh_picture();
        components.insert(name, component);
    }
    Ok(components)
}

fn layer_index(name: &str) -> Option<usize> {
    match name {
        "" => Some(0),
        "\u{1}" => Some(1),
        _ => None,
    }
}

fn rename_component(
    objects: &mut HashMap<String, Component>,
    mut component: Component,
    old: &str,
    new: String,
) {
    for child in objects.values_mut() {
        for key in [PARENT, MOTION_TARGET] {
            if child.text(key) == old {
                child.fields.insert(key, Value::Text(new.clone()));
            }
        }
    }
    component.fields.insert(NAME, Value::Text(new.clone()));
    objects.insert(new, component);
}

fn cabinet_selection(
    objects: &HashMap<String, Component>,
    exclude: bool,
    targets: &[String],
) -> HashSet<String> {
    let targets: HashSet<_> = targets.iter().map(String::as_str).collect();
    let mut matching = HashSet::new();
    for name in objects.keys() {
        let mut node = name.as_str();
        for _ in 0..MAX_PARENT_DEPTH {
            if targets.contains(node) {
                matching.insert(name.as_str());
                break;
            }
            let Some(component) = objects.get(node) else {
                break;
            };
            node = component.parent();
        }
    }
    if exclude {
        // Keep the ancestors of excluded children on their current screen as well.
        for &target in &targets {
            let mut node = target;
            for _ in 0..MAX_PARENT_DEPTH {
                let Some(component) = objects.get(node) else {
                    break;
                };
                matching.insert(node);
                node = component.parent();
            }
        }
    }
    objects
        .keys()
        .filter(|name| matching.contains(name.as_str()) != exclude)
        .cloned()
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum MenuFlag {
    Enabled,
    Visible,
    Selected,
}

#[derive(Clone, Debug)]
pub struct Layer<'a> {
    pub priority: i32,
    pub name: &'a str,
    pub kind: Kind,
    pub bounds: Rect,
    pub clip: Rect,
    /// Text in a cinema may extend beyond its stage, but remains inside its owner.
    pub content_clip: Rect,
    /// Component zoom (ZoomX/ZoomY) applied to cinema sprites; the bounds already include it.
    pub zoom: (f64, f64),
    pub alpha: u8,
    pub color: i32,
    pub border_width: i32,
    pub border_color: i32,
    pub text: &'a str,
    pub text_delay: i32,
    pub text_timings: Vec<i32>,
    pub text_styles: Vec<crate::text_layout::GlyphStyle>,
    pub font_name: &'a str,
    pub font_height: i32,
    pub font_style: i32,
    pub font_border: bool,
    pub font_border_color: i32,
    pub line_space: i32,
    pub font_color: i32,
    pub align_x: i32,
    pub source: &'a str,
    pub repeating: bool,
    pub movie_playing: bool,
    pub flip_x: bool,
    pub flip_y: bool,
    pub bitmap: Option<&'a Bitmap>,
    pub slider_knob: Option<&'a Bitmap>,
    pub scrollbar_arrows: Option<&'a Bitmap>,
    pub slider_fraction: f32,
    pub outgoing: Option<(&'a Bitmap, Rect, Rect, u8)>,
    cinema: Option<&'a Cinema>,
    pub on_click: &'a str,
    pub mouse_enter: &'a str,
    pub mouse_leave: &'a str,
    pub accepts_click: bool,
    /// Index of a preview menu item. Its layer carries the menu's name and events.
    pub menu_item: Option<usize>,
    /// Handler run after `on_click` finishes, with the same item parameters.
    pub after_click: &'a str,
}

impl Layer<'_> {
    pub fn cinema_background(&self) -> Option<i32> {
        self.cinema.and_then(|c| c.background)
    }

    pub fn cinema_sprites(&self) -> impl Iterator<Item = CinemaSprite<'_>> {
        self.cinema.into_iter().flat_map(Cinema::sprites)
    }
}

#[derive(Clone, Default)]
struct History {
    styles: BTreeMap<usize, Value>,
    pages: u32,
}

#[derive(Clone)]
pub struct Scene {
    width: u32,
    height: u32,
    background: [i32; 2],
    objects: HashMap<String, Component>,
    cabinets: HashMap<String, HashMap<String, Component>>,
    histories: HashMap<String, History>,
    next_order: u64,
    motions: HashMap<(String, usize), Motion>,
    caption_font: Option<FontArc>,
    fonts: HashMap<String, FontArc>,
    transition: Option<(crate::effects::Transition, Component)>,
    // A cut leaves no prepared outgoing surface for the next blurred wipe.
    last_flip_animated: bool,
    // The host owns the decoded frame. A saved scene must never retain a
    // whole video frame or draw it over a different movie after a flip.
    movie_frames: HashMap<String, std::sync::Weak<Bitmap>>,
    revision: u64,
}

#[derive(Clone, Copy)]
pub(crate) enum Easing {
    Linear,
    Accelerate,
    Decelerate,
}

#[derive(Clone)]
struct Motion {
    from: f64,
    to: i32,
    duration: u32,
    elapsed: u32,
    easing: Easing,
    remove: bool,
}

#[derive(Clone, Debug)]
struct Dissolve {
    bitmap: Bitmap,
    duration: u32,
    elapsed: u32,
    alpha: u8,
}

#[derive(Clone, Copy, Debug)]
enum ShakeMode {
    Random,
    Wave,
    Bound,
}

#[derive(Clone, Debug)]
struct Shake {
    mode: ShakeMode,
    amplitude: (u32, u32),
    elapsed: u32,
    duration: u32,
    cycle: u32,
    phase: u32,
    release: Option<(u32, u32)>,
}

impl Shake {
    fn offset(&self) -> (i32, i32) {
        let time = self.elapsed.wrapping_add(self.phase);
        let strength = self.release.map_or(1.0, |(remaining, total)| {
            f64::from(remaining) / f64::from(total)
        });
        let amplitude = |phase: f64, range| (phase * f64::from(range) * strength).round() as i32;
        let direction = match self.mode {
            ShakeMode::Random => {
                let frame = time / self.cycle.max(16);
                let random = frame.wrapping_mul(1_664_525).rotate_left(13);
                let sample = |value: u16| f64::from(value) / 32767.5 - 1.0;
                (sample(random as u16), sample((random >> 16) as u16))
            }
            ShakeMode::Wave | ShakeMode::Bound => {
                let cycle = f64::from(time % self.cycle.max(32)) / f64::from(self.cycle.max(32));
                let (x, y) = (cycle * std::f64::consts::TAU).sin_cos();
                (
                    x,
                    if matches!(self.mode, ShakeMode::Bound) {
                        -y.abs()
                    } else {
                        y
                    },
                )
            }
        };
        (
            amplitude(direction.0, self.amplitude.0),
            amplitude(direction.1, self.amplitude.1),
        )
    }
}

impl Scene {
    /// Sample the scripted shake independently of visibility or clipping.
    pub fn shake_offset(&self, name: &str) -> Option<(i32, i32)> {
        Some(self.objects.get(name)?.shake.as_ref()?.offset())
    }

    pub fn visual_offset(&self, name: &str) -> Option<(i32, i32)> {
        let c = self.objects.get(name)?;
        let (x, y) = c.shake.as_ref().map_or((0, 0), Shake::offset);
        Some((x + c.number(160, 0), y + c.number(161, 0)))
    }
    pub(crate) fn set_text_timing(&mut self, name: &str, index: usize, speed: i32) {
        if let Some(c) = self.objects.get_mut(name) {
            let mut timings = match c.fields.get(&TEXT_TIMINGS) {
                Some(Value::Array(a)) => a.to_vec(),
                _ => Vec::new(),
            };
            timings.resize((index + 1).max(timings.len()), Value::Integer(50));
            timings[index] = Value::Integer(speed);
            c.fields.insert(TEXT_TIMINGS, Value::Array(timings.into()));
        }
    }
    pub(crate) fn clear_original_import(&mut self) {
        self.movie_frames.clear();
        self.objects.clear();
        self.cabinets.clear();
        self.histories.clear();
        self.motions.clear();
        self.transition = None;
        self.last_flip_animated = false;
        self.next_order = 0;
        self.background = [0; 2];
    }

    /// Save recipes and exact motion progress; transient dissolves and shakes are omitted.
    pub(crate) fn encode(&self, w: &mut Writer) {
        for color in self.background {
            w.i32(color);
        }
        w.u64(self.next_order);
        encode_components(&self.objects, w);
        let mut cabinets: Vec<_> = self.cabinets.iter().collect();
        cabinets.sort_by_key(|(name, _)| *name);
        w.len(cabinets.len());
        for (name, components) in cabinets {
            w.str(name);
            encode_components(components, w);
        }
        let mut histories: Vec<_> = self.histories.iter().collect();
        histories.sort_by_key(|(name, _)| *name);
        w.len(histories.len());
        for (name, history) in histories {
            w.str(name);
            encode_fields(&history.styles, w);
            w.u32(history.pages);
        }
        let mut motions: Vec<_> = self.motions.iter().collect();
        motions.sort_by_key(|(key, _)| *key);
        w.len(motions.len());
        for ((name, property), motion) in motions {
            w.str(name);
            w.u64(*property as u64);
            w.f64(motion.from);
            w.i32(motion.to);
            w.u32(motion.duration);
            w.u32(motion.elapsed);
            w.u8(match motion.easing {
                Easing::Linear => 0,
                Easing::Accelerate => 1,
                Easing::Decelerate => 2,
            });
            w.bool(motion.remove);
        }
    }

    /// Replace saved state while retaining the host's dimensions and installed fonts.
    /// Asset failures leave empty pixels and warnings; malformed save data returns an error.
    pub(crate) fn restore(
        &mut self,
        r: &mut Reader<'_>,
        load: &mut dyn FnMut(&str) -> io::Result<Vec<u8>>,
    ) -> io::Result<Vec<String>> {
        let mut warnings = Vec::new();
        let background = [r.i32()?, r.i32()?];
        let next_order = r.u64()?;
        let objects = decode_components(r, self.size(), load, &mut warnings)?;
        let mut cabinets = HashMap::new();
        for _ in 0..r.len()? {
            let name = r.str()?;
            cabinets.insert(
                name,
                decode_components(r, self.size(), load, &mut warnings)?,
            );
        }
        let mut histories = HashMap::new();
        for _ in 0..r.len()? {
            let name = r.str()?;
            histories.insert(
                name,
                History {
                    styles: decode_fields(r)?,
                    pages: r.u32()?,
                },
            );
        }
        let mut motions = HashMap::new();
        for _ in 0..r.len()? {
            let key = (r.str()?, saved_index(r)?);
            let from = r.f64()?;
            if !from.is_finite() {
                return Err(invalid("non-finite saved motion"));
            }
            let to = r.i32()?;
            let duration = r.u32()?;
            let elapsed = r.u32()?;
            let easing = match r.u8()? {
                0 => Easing::Linear,
                1 => Easing::Accelerate,
                2 => Easing::Decelerate,
                _ => return Err(invalid("unknown saved motion easing")),
            };
            motions.insert(
                key,
                Motion {
                    from,
                    to,
                    duration,
                    elapsed,
                    easing,
                    remove: r.bool()?,
                },
            );
        }
        self.background = background;
        self.next_order = next_order;
        self.objects = objects;
        self.cabinets = cabinets;
        self.histories = histories;
        self.motions = motions;
        self.transition = None;
        self.last_flip_animated = false;
        self.movie_frames.clear();
        self.mark_dirty();
        Ok(warnings)
    }

    pub(crate) fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            background: [0; 2],
            objects: HashMap::new(),
            cabinets: HashMap::new(),
            histories: HashMap::new(),
            next_order: 0,
            motions: HashMap::new(),
            caption_font: None,
            fonts: HashMap::new(),
            transition: None,
            last_flip_animated: false,
            movie_frames: HashMap::new(),
            revision: 1,
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn set_movie_frame(&mut self, source: &str, frame: &std::sync::Arc<Bitmap>) {
        self.movie_frames.retain(|_, f| f.strong_count() > 0);
        self.movie_frames
            .insert(source.to_owned(), std::sync::Arc::downgrade(frame));
    }

    pub fn movie_frame(&self, source: &str) -> Option<std::sync::Arc<Bitmap>> {
        self.movie_frames.get(source)?.upgrade()
    }

    fn mark_dirty(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn record_flip(&mut self, animated: bool) -> bool {
        std::mem::replace(&mut self.last_flip_animated, animated)
    }

    pub(crate) fn begin_transition(&mut self, transition: crate::effects::Transition) {
        let bitmap = transition
            .fade_layers()
            .is_none()
            .then(|| transition.sample());
        let mut overlay = Component::new(Kind::Image, "\u{1}screen-transition".into());
        overlay.fields.extend([
            (WIDTH, Value::Integer(self.width as i32)),
            (HEIGHT, Value::Integer(self.height as i32)),
            (PRIORITY, Value::Integer(i32::MAX)),
            (IGNORE_MOUSE, Value::Integer(5)),
        ]);
        overlay.bitmap = bitmap;
        overlay.order = u64::MAX;
        self.transition = Some((transition, overlay));
        self.mark_dirty();
    }

    pub fn transition_state(&self) -> Option<(u32, u32, u32)> {
        self.transition
            .as_ref()
            .map(|(t, _)| (t.mode, t.elapsed, t.duration))
    }

    pub fn caption_font(&self) -> Option<&FontArc> {
        self.caption_font.as_ref()
    }

    pub(crate) fn set_caption_font(&mut self, font: FontArc) {
        self.caption_font = Some(font);
    }

    pub fn font_for(&self, family: &str) -> Option<&FontArc> {
        self.fonts.get(family).or(self.caption_font.as_ref())
    }

    pub(crate) fn set_text_style(
        &mut self,
        name: &str,
        index: usize,
        color: i32,
        link: i32,
        style: i32,
    ) {
        if let Some(c) = self.objects.get_mut(name) {
            let entry = c
                .fields
                .entry(TEXT_STYLES)
                .or_insert_with(|| Value::Array(Vec::new().into()));
            if let Value::Array(styles) = entry {
                let mut next = styles.to_vec();
                next.push(Value::Array(
                    vec![
                        Value::Integer(index as i32),
                        Value::Integer(color),
                        Value::Integer(link),
                        Value::Integer(style),
                    ]
                    .into(),
                ));
                *styles = next.into();
            }
            self.mark_dirty();
        }
    }

    pub(crate) fn set_font_face(&mut self, family: &str, font: FontArc) {
        self.fonts.insert(family.into(), font);
    }
    pub fn background(&self) -> i32 {
        self.background[0]
    }
    pub fn history_count(&self) -> usize {
        self.histories.len()
    }
    pub fn history_format(&self, name: &str) -> Option<(u32, usize)> {
        self.histories
            .get(name)
            .map(|history| (history.pages, history.styles.len()))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.objects.contains_key(name)
    }

    /// LiveMaker's ExistComponent also sees a cabinet while it holds staged
    /// components. It is not itself a drawable or a hit target.
    pub(crate) fn component_exists(&self, name: &str) -> bool {
        self.contains(name) || self.cabinets.get(name).is_some_and(|c| !c.is_empty())
    }

    /// The message caret in local text coordinates, including hidden message controls.
    pub fn message_cursor(&self, name: &str) -> Option<(i32, i32)> {
        let c = self.objects.get(name).filter(|c| c.kind == Kind::Message)?;
        Some((
            self.component_property(c, TEXT_CURSOR_X).number().ok()?,
            self.component_property(c, TEXT_CURSOR_Y).number().ok()?,
        ))
    }

    /// Names for `ListCompo` in creation order. `owner` is a parent component or a cabinet;
    /// an empty owner lists the whole scene. Without `recursive` only direct children count.
    pub(crate) fn list_components(
        &self,
        kind: Option<Kind>,
        owner: &str,
        recursive: bool,
    ) -> Vec<String> {
        let source = self.cabinets.get(owner).unwrap_or(&self.objects);
        let in_cabinet = self.cabinets.contains_key(owner);
        let below = |component: &Component| {
            if owner.is_empty() || in_cabinet {
                return true;
            }
            let mut parent = component.parent();
            loop {
                if parent == owner {
                    return true;
                }
                if !recursive || parent.is_empty() {
                    return false;
                }
                match source.get(parent) {
                    Some(next) if next.parent() != parent => parent = next.parent(),
                    _ => return false,
                }
            }
        };
        let mut found: Vec<_> = source
            .values()
            .filter(|component| kind.is_none_or(|kind| component.kind == kind))
            .filter(|component| below(component))
            .map(|component| (component.order, component.name().to_owned()))
            .collect();
        found.sort();
        found.into_iter().map(|(_, name)| name).collect()
    }

    pub(crate) fn list_motions(&self) -> Vec<String> {
        let named: Vec<_> = self
            .objects
            .values()
            .filter(|c| c.fields.contains_key(&MOTION_TARGET))
            .collect();
        let mut names: Vec<_> = named.iter().map(|c| c.name().to_owned()).collect();
        names.extend(
            self.motions
                .keys()
                .filter(|(object, property)| {
                    !named.iter().any(|c| {
                        c.text(MOTION_TARGET) == object
                            && c.number(MOTION_PROPERTY, 0) as usize == *property
                    })
                })
                .map(|(object, property)| format!("{object}:{property}")),
        );
        names
    }

    pub(crate) fn insert_menu(
        &mut self,
        mut component: Component,
        menu: Menu,
    ) -> Result<(), String> {
        component.menu = Some(menu);
        self.insert(component)
    }

    pub(crate) fn menu_auto_close(&self, name: &str) -> bool {
        self.objects
            .get(name)
            .and_then(|component| component.menu.as_ref())
            .is_some_and(|menu| menu.auto_close)
    }

    pub(crate) fn text_extent(&self, text: &str, font_name: &str, font_height: i32) -> (i32, i32) {
        let size = font_height.clamp(1, 128) as f32;
        if let Some(font) = self.font_for(font_name) {
            let scaled = font.as_scaled(PxScale::from(size));
            let width: f32 = text
                .chars()
                .filter(|&ch| ch != '\r' && ch != '\n')
                .map(|ch| scaled.h_advance(scaled.glyph_id(ch)))
                .sum();
            ((width + 2.0).ceil() as i32, (size + 2.0).ceil() as i32)
        } else {
            let count = text.chars().filter(|&ch| ch != '\r' && ch != '\n').count() as i32;
            (count.saturating_mul(font_height.max(1)), font_height.max(1))
        }
    }

    /// A menu item flag for GetEnabled/GetVisible/GetSelected; `None` without such an item.
    pub(crate) fn menu_item_flag(&self, name: &str, index: i32, flag: MenuFlag) -> Option<bool> {
        let item = self
            .objects
            .get(name)?
            .menu
            .as_ref()?
            .items
            .get(usize::try_from(index).ok()?)?;
        Some(match flag {
            MenuFlag::Enabled => item.enabled,
            MenuFlag::Visible => item.visible,
            MenuFlag::Selected => item.selected,
        })
    }

    pub(crate) fn set_menu_item_flag(
        &mut self,
        name: &str,
        index: i32,
        flag: MenuFlag,
        value: bool,
    ) -> bool {
        let Some(item) = self
            .objects
            .get_mut(name)
            .and_then(|component| component.menu.as_mut())
            .and_then(|menu| menu.items.get_mut(usize::try_from(index).ok()?))
        else {
            return false;
        };
        match flag {
            MenuFlag::Enabled => {
                if item.enabled == value {
                    return true;
                }
                item.enabled = value;
            }
            MenuFlag::Visible => {
                if item.visible == value {
                    return true;
                }
                item.visible = value;
            }
            MenuFlag::Selected => {
                if item.selected == value {
                    return true;
                }
                item.selected = value;
            }
        }
        self.mark_dirty();
        true
    }

    pub(crate) fn menu_item_group(&self, name: &str, index: i32) -> Option<i32> {
        let menu = self.objects.get(name)?.menu.as_ref()?;
        Some(menu.items.get(usize::try_from(index).ok()?)?.group)
    }

    pub(crate) fn menu_item_name(&self, name: &str, index: usize) -> Option<&str> {
        let menu = self.objects.get(name)?.menu.as_ref()?;
        Some(&menu.items.get(index)?.name)
    }

    pub(crate) fn menu_item_index(&self, name: &str, item: &str) -> i32 {
        self.objects
            .get(name)
            .and_then(|component| component.menu.as_ref())
            .and_then(|menu| menu.items.iter().position(|entry| entry.name == item))
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1)
    }

    /// Show the hover image of one menu item; `None` restores all items.
    pub fn set_menu_hover(&mut self, name: &str, index: Option<usize>) {
        if let Some(menu) = self.objects.get_mut(name).and_then(|c| c.menu.as_mut())
            && menu.hovered != index
        {
            menu.hovered = index;
            self.mark_dirty();
        }
    }

    pub(crate) fn kind_of(&self, name: &str) -> Option<Kind> {
        self.objects.get(name).map(|component| component.kind)
    }

    pub(crate) fn clear_messages(&mut self) {
        let mut changed = false;
        for component in self.objects.values_mut() {
            if component.kind == Kind::Message
                && component.fields.get(&TEXT).and_then(|v| v.as_text().ok()) != Some("")
            {
                component.fields.insert(TEXT, Value::Text(String::new()));
                changed = true;
            }
        }
        if changed {
            self.mark_dirty();
        }
    }

    /// Replace an image's picture after `SetProp(name, 2, path)`.
    /// The size follows the new picture, as the reference viewer reads it right after.
    pub(crate) fn set_image_source(
        &mut self,
        name: &str,
        source: String,
        bitmap: Option<Bitmap>,
        cinema: Option<Cinema>,
    ) {
        let Some(component) = self.objects.get_mut(name) else {
            return;
        };
        let (width, height) = match (&bitmap, &cinema) {
            (Some(bitmap), _) => (bitmap.width as i32, bitmap.height as i32),
            (None, Some(cinema)) => cinema.size,
            (None, None) => (0, 0),
        };
        component.cinema_component_alpha = cinema.is_some() && component.kind != Kind::Cinema;
        component.bitmap = bitmap;
        component.cinema = cinema;
        component.dissolve = None;
        component.fields.insert(WIDTH, Value::Integer(width.max(0)));
        component
            .fields
            .insert(HEIGHT, Value::Integer(height.max(0)));
        component.fields.insert(SOURCE, Value::Text(source));
        component.refresh_picture();
        self.mark_dirty();
    }

    pub(crate) fn in_cabinet(&self, name: &str) -> bool {
        self.cabinets
            .values()
            .any(|cabinet| cabinet.contains_key(name))
    }

    pub(crate) fn in_primary(&self, name: &str) -> bool {
        self.root_layer(name) == Some(0)
    }

    // A cabinet suspends drawing but its visual objects still occupy names.
    // Reserve the outgoing object before evaluating the replacement's fields.
    pub(crate) fn reserve_back_name(&mut self, name: &str) -> Result<(), String> {
        if layer_index(name).is_some() || !(self.in_primary(name) || self.in_cabinet(name)) {
            return Ok(());
        }
        let (stem, mut suffix) = name
            .rsplit_once('_')
            .and_then(|(base, n)| Some((base, n.parse::<u32>().ok()?)))
            .filter(|(base, n)| !base.is_empty() && *n >= 2)
            .map_or((name, 2), |(base, n)| (base, u64::from(n)));
        let backup = loop {
            let candidate = format!("{stem}_{suffix}");
            if !self.component_exists(&candidate) && !self.in_cabinet(&candidate) {
                break candidate;
            }
            suffix += 1;
        };
        if self.in_primary(name) {
            return self.set(name, NAME, Value::Text(backup));
        }
        for cabinet in self.cabinets.values_mut() {
            if let Some(component) = cabinet.remove(name) {
                rename_component(cabinet, component, name, backup);
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn save_cabinet(&mut self, name: String, exclude: bool, targets: &[String]) {
        let selected = cabinet_selection(&self.objects, exclude, targets);
        let cabinet = self.cabinets.entry(name).or_default();
        let mut changed = false;
        for name in selected {
            if let Some(component) = self.objects.remove(&name) {
                self.motions.retain(|(object, _), _| object != &name);
                cabinet.insert(name, component);
                changed = true;
            }
        }
        if changed {
            self.mark_dirty();
        }
    }

    pub(crate) fn load_cabinet(&mut self, name: &str, exclude: bool, targets: &[String]) {
        let Some(cabinet) = self.cabinets.get_mut(name) else {
            return;
        };
        let selected = cabinet_selection(cabinet, exclude, targets);
        let mut changed = false;
        for name in &selected {
            if let Some(mut component) = cabinet.remove(name) {
                let parent = component.parent();
                if layer_index(parent).is_none()
                    && !selected.contains(parent)
                    && !self.objects.contains_key(parent)
                {
                    component.fields.remove(&PARENT);
                }
                self.motions.retain(|(object, _), _| object != name);
                self.objects.insert(name.clone(), component);
                changed = true;
            }
        }
        if changed {
            self.mark_dirty();
        }
    }

    /// Apply a LiveMaker screen `Flip` between front (`""`) and back (`"\u{1}"`).
    ///
    /// With `stay == false` (`FL_OUT`), `targets` leave the front screen while everything else on
    /// front stays. With `stay == true` (`FL_STAY`), `targets` stay on front while all other front
    /// objects leave. Leaving objects are deleted if `delete` is true, or moved to the back screen
    /// otherwise. Anything already staged on the back screen moves to the front screen.
    pub(crate) fn flip(&mut self, stay: bool, targets: &[String], delete: bool) {
        let target_set: HashSet<&str> = targets
            .iter()
            .map(String::as_str)
            .filter(|name| layer_index(name).is_none())
            .collect();

        let entering_front: Vec<String> = self
            .objects
            .values()
            .filter(|component| component.parent() == "\u{1}")
            .map(|component| component.name().to_owned())
            .collect();

        let front_objects: HashSet<String> = self
            .objects
            .keys()
            .filter(|name| self.root_layer(name) == Some(0))
            .cloned()
            .collect();

        if stay {
            let mut keeping = HashSet::new();
            for name in &front_objects {
                let mut node = name.as_str();
                for _ in 0..MAX_PARENT_DEPTH {
                    if target_set.contains(node) {
                        keeping.insert(name.clone());
                        break;
                    }
                    let Some(component) = self.objects.get(node) else {
                        break;
                    };
                    node = component.parent();
                }
            }
            for &target in &target_set {
                if !front_objects.contains(target) {
                    continue;
                }
                let mut node = target;
                for _ in 0..MAX_PARENT_DEPTH {
                    if !front_objects.contains(node) {
                        break;
                    }
                    keeping.insert(node.to_owned());
                    let Some(component) = self.objects.get(node) else {
                        break;
                    };
                    node = component.parent();
                }
            }
            let leaving: Vec<String> = front_objects
                .iter()
                .filter(|name| !keeping.contains(*name))
                .cloned()
                .collect();
            if delete {
                for name in &leaving {
                    self.objects.remove(name);
                    self.motions.retain(|(object, _), _| object != name);
                }
            } else {
                let reparent: Vec<String> = leaving
                    .iter()
                    .filter(|name| {
                        let parent = self.objects[name.as_str()].parent();
                        parent.is_empty() || keeping.contains(parent)
                    })
                    .cloned()
                    .collect();
                for name in reparent {
                    if let Some(component) = self.objects.get_mut(&name) {
                        component.fields.insert(PARENT, Value::Text("\u{1}".into()));
                    }
                }
            }
        } else {
            let leaving_roots: Vec<String> = front_objects
                .iter()
                .filter(|name| target_set.contains(name.as_str()))
                .filter(|name| {
                    let mut parent = self.objects[name.as_str()].parent();
                    for _ in 0..MAX_PARENT_DEPTH {
                        if layer_index(parent).is_some() {
                            return true;
                        }
                        if target_set.contains(parent) {
                            return false;
                        }
                        let Some(component) = self.objects.get(parent) else {
                            return true;
                        };
                        parent = component.parent();
                    }
                    true
                })
                .cloned()
                .collect();
            if delete {
                for name in leaving_roots {
                    self.delete(&name);
                }
            } else {
                for name in leaving_roots {
                    if let Some(component) = self.objects.get_mut(&name) {
                        component.fields.insert(PARENT, Value::Text("\u{1}".into()));
                    }
                }
            }
        }

        for name in entering_front {
            if let Some(component) = self.objects.get_mut(&name) {
                component.fields.remove(&PARENT);
            }
        }
        self.mark_dirty();
    }

    fn root_layer<'a>(&'a self, mut name: &'a str) -> Option<usize> {
        for _ in 0..MAX_PARENT_DEPTH {
            if let Some(layer) = layer_index(name) {
                return Some(layer);
            }
            name = self.objects.get(name)?.parent();
        }
        None
    }

    /// Every visible component with an OnIdle handler, in creation order.
    pub fn idle_handlers(&self) -> Vec<(String, String)> {
        let mut handlers: Vec<_> = self
            .objects
            .values()
            .filter(|object| object.number(VISIBLE, 1) != 0 && !object.text(ON_IDLE).is_empty())
            .map(|object| {
                (
                    object.order,
                    object.name().to_owned(),
                    object.text(ON_IDLE).to_owned(),
                )
            })
            .collect();
        handlers.sort();
        handlers
            .into_iter()
            .map(|(_, name, handler)| (name, handler))
            .collect()
    }

    pub fn idle_handler(&self, name: &str) -> Option<&str> {
        let object = self.objects.get(name)?;
        let handler = object.text(ON_IDLE);
        (object.number(VISIBLE, 1) != 0 && !handler.is_empty()).then_some(handler)
    }

    pub(crate) fn timer_handlers(&mut self) -> Vec<(String, String)> {
        let mut due = Vec::new();
        for c in self.objects.values_mut() {
            if c.kind == Kind::Panel
                && c.fields.contains_key(&27)
                && !c.text(ON_EVENT).is_empty()
                && c.number(PAUSE, 0) == 0
                && c.number(TIMER_ELAPSED, 0) >= c.number(27, 0)
            {
                due.push((c.order, c.name().to_owned(), c.text(ON_EVENT).to_owned()));
                c.fields.insert(TIMER_ELAPSED, Value::Integer(0));
                if c.number(AUTO_CLOSE, 0) != 0 {
                    c.fields.insert(PAUSE, Value::Integer(1));
                }
            }
        }
        due.sort();
        due.into_iter().map(|(_, n, h)| (n, h)).collect()
    }

    /// Topmost visible component with a mouse-wheel handler at `point` (or anywhere when `None`).
    pub fn wheel_handler_at(
        &self,
        point: Option<(i32, i32)>,
        down: bool,
    ) -> Option<(String, String)> {
        let key = if down { ON_WHEEL_DOWN } else { ON_WHEEL_UP };
        self.layers().into_iter().rev().find_map(|layer| {
            if !layer.accepts_click {
                return None;
            }
            if let Some((x, y)) = point
                && !layer.clip.contains(x, y)
            {
                return None;
            }
            let handler = self.objects.get(layer.name)?.text(key);
            (!handler.is_empty()).then(|| (layer.name.to_owned(), handler.to_owned()))
        })
    }

    /// Topmost visible component with a left-button-down (`ON_LBTN_DOWN`) handler at `(x, y)`.
    pub fn left_down_handler_at(&self, x: i32, y: i32) -> Option<(String, String)> {
        self.layers().into_iter().rev().find_map(|layer| {
            if !layer.accepts_click || !layer.clip.contains(x, y) {
                return None;
            }
            let handler = self.objects.get(layer.name)?.text(ON_LBTN_DOWN);
            (!handler.is_empty()).then(|| (layer.name.to_owned(), handler.to_owned()))
        })
    }

    /// Native sliders and scrollbars report their new value through OnEvent.
    pub(crate) fn slider_input_at(&mut self, x: i32, y: i32) -> Option<(String, String, i32)> {
        let layer = self
            .layers()
            .into_iter()
            .rev()
            .find(|l| l.kind == Kind::Slider && l.accepts_click && l.clip.contains(x, y))?;
        let name = layer.name.to_owned();
        let c = self.objects.get(&name)?;
        let min = c.number(SLIDER_MIN, 0);
        let max = c.number(SLIDER_MAX, 100).max(min);
        let current = c.number(SLIDER_VALUE, min).clamp(min, max);
        let value = if let Some(arrows) = layer.scrollbar_arrows {
            let arrow = arrows.height as i32;
            let step = c.number(128, 1).max(1);
            if y < layer.bounds.y + arrow {
                current.saturating_sub(step)
            } else if y >= layer.bounds.y + layer.bounds.height - arrow {
                current.saturating_add(step)
            } else {
                let travel = (layer.bounds.height - 2 * arrow).max(1);
                min + ((y - layer.bounds.y - arrow) as f64 / f64::from(travel)
                    * f64::from(max - min))
                .round() as i32
            }
        } else {
            let knob = layer.slider_knob.map_or(0, |k| (k.width / 3) as i32);
            let travel = (layer.bounds.width - knob).max(1);
            min + ((x - layer.bounds.x - knob / 2) as f64 / f64::from(travel)
                * f64::from(max - min))
            .round() as i32
        }
        .clamp(min, max);
        let handler = c.text(ON_EVENT).to_owned();
        self.set(&name, SLIDER_VALUE, Value::Integer(value)).ok()?;
        Some((name, handler, value))
    }

    /// Topmost visible component with a key-down (`ON_KEYDOWN`) handler. The navigator's arc
    /// backgrounds use it for the R/D/T shortcuts; the script reads the key from @KeyPush.
    pub fn key_down_handler(&self) -> Option<(String, String)> {
        self.key_handler(ON_KEY_DOWN)
    }

    pub fn key_up_handler(&self) -> Option<(String, String)> {
        self.key_handler(146)
    }

    pub fn key_repeat_handler(&self) -> Option<(String, String)> {
        self.key_handler(147)
    }

    fn key_handler(&self, property: usize) -> Option<(String, String)> {
        self.layers().into_iter().rev().find_map(|layer| {
            let handler = self.objects.get(layer.name)?.text(property);
            (!handler.is_empty()).then(|| (layer.name.to_owned(), handler.to_owned()))
        })
    }

    /// Only actual editable controls accept typing; text shadows also use Memo
    /// layout, but are derived layers of a Message or Caption.
    pub fn text_entry(&self, focused: &str) -> Option<(&str, &str)> {
        self.layers().into_iter().rev().find_map(|layer| {
            let control = self.objects.get(layer.name)?;
            (control.kind == Kind::Memo
                && layer.accepts_click
                && control.number(99, 0) == 0
                && (focused.is_empty() || focused == layer.name))
                .then(|| (control.name(), control.text(TEXT)))
        })
    }

    /// Topmost visible component with a right-button (`ON_RBTN_DOWN`) handler at `(x, y)`.
    /// Respects bit 2 (`4`) of `IGNORE_MOUSE`, which blocks right-clicks.
    pub fn right_click_handler_at(&self, x: i32, y: i32) -> Option<(String, String)> {
        for layer in self.layers().into_iter().rev() {
            if !layer.clip.contains(x, y) {
                continue;
            }
            let Some(object) = self.objects.get(layer.name) else {
                continue;
            };
            if object.number(IGNORE_MOUSE, 0) & 4 != 0 {
                continue;
            }
            let handler = object.text(ON_RBTN_DOWN);
            if !handler.is_empty() {
                return Some((layer.name.to_owned(), handler.to_owned()));
            }
            // A release-only control owns this gesture; don't activate a background on down.
            if !object.text(40).is_empty() {
                return None;
            }
        }
        None
    }

    pub fn right_up_handler_at(&self, x: i32, y: i32) -> Option<(String, String)> {
        self.layers().into_iter().rev().find_map(|layer| {
            if !layer.clip.contains(x, y) {
                return None;
            }
            let object = self.objects.get(layer.name)?;
            let handler = object.text(40);
            (object.number(IGNORE_MOUSE, 0) & 4 == 0 && !handler.is_empty())
                .then(|| (layer.name.to_owned(), handler.to_owned()))
        })
    }

    pub(crate) fn cinema_millis(&self, name: &str) -> u32 {
        self.objects
            .get(name)
            .and_then(|component| component.cinema.as_ref())
            .map_or(0, Cinema::millis)
    }

    pub(crate) fn screen_offset<'a>(&'a self, mut name: &'a str, axis: usize) -> i32 {
        let mut offset = 0i32;
        let scroll = if axis == LEFT { OFFSET_X } else { OFFSET_Y };
        let mut is_parent = false;
        while let Some(component) = self.objects.get(name) {
            offset = offset.saturating_add(component.number(axis, 0));
            if is_parent || component.offset_moves_bounds() {
                offset = offset.saturating_sub(component.display_offset(scroll));
            }
            if component.kind == Kind::Image
                && component.number(if axis == LEFT { 112 } else { 113 }, 0) != 0
            {
                offset = offset.saturating_sub(component.display_size(
                    if axis == LEFT { WIDTH } else { HEIGHT },
                    if axis == LEFT { ZOOM_X } else { ZOOM_Y },
                    0,
                ));
            }
            is_parent = true;
            name = component.parent();
        }
        offset
    }

    pub(crate) fn remove_one_shot_movies(&mut self) {
        let mut to_delete = Vec::new();
        for c in self.objects.values_mut() {
            if c.kind == Kind::Movie
                && !c.fields.contains_key(&SOUND_DURATION)
                && c.number(REPEAT, 0) == 0
            {
                if c.number(AUTO_CLOSE, 0) != 0 {
                    to_delete.push(c.name().to_owned());
                } else {
                    c.fields.insert(MOVIE_FINISHED, Value::Flag(1));
                }
            }
        }
        for name in to_delete {
            self.delete(&name);
        }
    }

    pub(crate) fn complete_movie(&mut self, name: &str) -> Option<String> {
        let component = self.objects.get(name)?;
        if component.fields.contains_key(&SOUND_DURATION)
            || component.kind != Kind::Movie
            || component.number(REPEAT, 0) != 0
        {
            return None;
        }
        let handler = component.text(ON_PLAY_END).to_owned();
        if component.number(AUTO_CLOSE, 0) != 0 {
            self.delete(name);
        } else if let Some(component) = self.objects.get_mut(name) {
            component.fields.insert(MOVIE_FINISHED, Value::Flag(1));
            self.mark_dirty();
        }
        Some(handler)
    }

    pub(crate) fn media_stopping(&self, name: &str) -> bool {
        self.objects
            .get(name)
            .is_some_and(|c| c.fields.contains_key(&MEDIA_STOP))
    }

    pub(crate) fn stop_movie(&mut self, name: &str, millis: u32) -> bool {
        let Some(component) = self.objects.get_mut(name) else {
            return false;
        };
        if !matches!(component.kind, Kind::Movie | Kind::Cinema)
            || component.fields.contains_key(&SOUND_DURATION)
        {
            return false;
        }
        if millis == 0 {
            self.delete(name);
        } else {
            // Keep the layer alive until the stop expires. The timer belongs
            // to this component so reusing its name cannot delete a new movie.
            component
                .fields
                .insert(MEDIA_STOP, Value::Integer(millis as i32));
        }
        true
    }

    pub(crate) fn resume_media(&mut self, name: &str) -> bool {
        let Some(component) = self.objects.get_mut(name) else {
            return false;
        };
        if component.kind == Kind::Movie && !component.fields.contains_key(&SOUND_DURATION) {
            component.fields.insert(PAUSE, Value::Flag(0));
            component.fields.remove(&MOVIE_FINISHED);
            self.mark_dirty();
            return true;
        }
        if let Some(cinema) = component.cinema.as_mut() {
            component.fields.insert(PAUSE, Value::Flag(0));
            if cinema.finished() {
                cinema.restart();
            }
            self.mark_dirty();
            return true;
        }
        false
    }

    pub(crate) fn set_menu_check(&mut self, name: &str, index: usize, checked: bool) -> bool {
        let Some(component) = self.objects.get_mut(name) else {
            return false;
        };
        let mut checks = match component.fields.remove(&MENU_CHECKS) {
            Some(Value::Array(items)) => items.to_vec(),
            _ => Vec::new(),
        };
        if index >= checks.len() {
            checks.resize(index + 1, Value::Flag(0));
        }
        checks[index] = Value::Flag(u8::from(checked));
        component
            .fields
            .insert(MENU_CHECKS, Value::Array(checks.into()));
        self.mark_dirty();
        true
    }

    pub(crate) fn set_cinema_bitmap(
        &mut self,
        name: &str,
        part: &str,
        bitmap: crate::gal::Bitmap,
    ) -> bool {
        let changed = self
            .objects
            .get_mut(name)
            .and_then(|c| c.cinema.as_mut())
            .is_some_and(|cinema| cinema.set_part_bitmap(part, bitmap));
        if changed {
            self.mark_dirty();
        }
        changed
    }

    pub(crate) fn set_cinema_text(&mut self, name: &str, part: &str, text: String) -> bool {
        let changed = self
            .objects
            .get_mut(name)
            .and_then(|c| c.cinema.as_mut())
            .is_some_and(|cinema| cinema.set_part_text(part, text));
        if changed {
            self.mark_dirty();
        }
        changed
    }

    pub(crate) fn sound_millis(&self, name: &str) -> u32 {
        self.objects
            .get(name)
            .filter(|c| c.fields.contains_key(&SOUND_DURATION))
            .map_or(0, |c| {
                let dur = c.number(SOUND_DURATION, 0).max(0) as u32;
                let pos = c.number(SOUND_POSITION, 0).max(0) as u32;
                dur.saturating_sub(pos)
            })
    }

    pub(crate) fn finish_one_shot_cinemas(&mut self) {
        let mut auto_close = Vec::new();
        for component in self.objects.values_mut() {
            if component.kind != Kind::Cinema || component.number(REPEAT, 0) != 0 {
                continue;
            }
            if component.number(AUTO_CLOSE, 0) != 0 {
                auto_close.push(component.name().to_owned());
            } else if let Some(cinema) = component.cinema.as_mut() {
                cinema.finish();
            }
        }
        for name in auto_close {
            self.delete(&name);
        }
        self.mark_dirty();
    }

    pub(crate) fn is_sound(&self, name: &str) -> bool {
        self.objects
            .get(name)
            .is_some_and(|c| c.fields.contains_key(&SOUND_DURATION))
    }

    pub(crate) fn get(&self, name: &str, key: usize, staged: Option<&Component>) -> Value {
        if let Some(component) = staged.filter(|component| component.name() == name) {
            return self.component_property(component, key);
        }
        if let Some(layer) = layer_index(name) {
            return match key {
                WIDTH => Value::Integer(self.width as i32),
                HEIGHT => Value::Integer(self.height as i32),
                COLOR => Value::Integer(self.background[layer]),
                _ => initial_value(key),
            };
        }
        self.objects
            .get(name)
            .or_else(|| self.cabinets.values().find_map(|cabinet| cabinet.get(name)))
            .map_or_else(
                || initial_value(key),
                |component| self.component_property(component, key),
            )
    }

    /// Script-visible `GetProp` reading. Original Delphi LiveMaker returns `Message`
    /// `PR_TEXT` with `\r\n` line endings (including a trailing `\r\n` when a line or
    /// page break terminates the shown segment), which scripts feed into `JLength` for
    /// the top-bar character counter.
    pub(crate) fn script_property(
        &self,
        name: &str,
        key: usize,
        staged: Option<&Component>,
    ) -> Value {
        if key == TEXT {
            let component = staged
                .filter(|component| component.name() == name)
                .or_else(|| self.objects.get(name));
            if let Some(component) = component.filter(|c| c.kind == Kind::Message) {
                let raw = component.text(TEXT);
                if raw.is_empty() {
                    return Value::Text(String::new());
                }
                let mut out = String::with_capacity(raw.len() + 8);
                let mut prev_cr = false;
                for ch in raw.chars() {
                    if ch == '\n' && !prev_cr {
                        out.push('\r');
                    }
                    out.push(ch);
                    prev_cr = ch == '\r';
                }
                if component.number(TEXT_TRAILING_BREAK, 0) != 0 && !raw.ends_with('\n') {
                    out.push_str("\r\n");
                }
                return Value::Text(out);
            }
        }
        self.get(name, key, staged)
    }

    fn component_property(&self, component: &Component, key: usize) -> Value {
        if component.fields.contains_key(&SOUND_DURATION) {
            match key {
                141 => return Value::Integer(17),
                INDEX => return Value::Integer(component.number(SOUND_POSITION, 0)),
                139 => return Value::Flag(u8::from(component.number(PAUSE, 0) == 0)),
                _ => {}
            }
        }
        if key == 141 && !component.fields.contains_key(&key) {
            return Value::Integer(match component.kind {
                Kind::Panel => {
                    if component.fields.contains_key(&27) {
                        15
                    } else {
                        2
                    }
                }
                Kind::Message => 13,
                Kind::Caption => 9,
                Kind::Image => 8,
                Kind::Button => 3,
                Kind::Movie => 16,
                Kind::Cinema => 4,
                Kind::Menu => 12,
                Kind::Memo => 11,
                Kind::Slider => 21,
            });
        }
        if key == 139 {
            if let Some(cinema) = &component.cinema {
                return Value::Flag(u8::from(
                    component.number(PAUSE, 0) == 0 && !cinema.finished(),
                ));
            }
            if component.kind == Kind::Movie {
                return Value::Flag(u8::from(
                    component.number(PAUSE, 0) == 0 && component.number(MOVIE_FINISHED, 0) == 0,
                ));
            }
        }
        if matches!(key, 91 | 92) {
            let size = component
                .bitmap
                .as_ref()
                .map(|b| (b.width as i32, b.height as i32))
                .or_else(|| component.cinema.as_ref().map(|c| c.size));
            if let Some((w, h)) = size {
                return Value::Integer(if key == 91 { w } else { h });
            }
        }
        if key == COUNT {
            if let Some(menu) = &component.menu {
                return Value::Integer(menu.items.len() as i32);
            }
            if let Some(cinema) = &component.cinema {
                return Value::Integer(cinema.duration() as i32);
            }
        }
        if key == INDEX
            && let Some(cinema) = &component.cinema
        {
            return Value::Integer(cinema.frame() as i32);
        }
        if key == MENU_WIDTH && component.kind == Kind::Menu {
            return component.property(WIDTH);
        }
        if key == MENU_HEIGHT && component.kind == Kind::Menu {
            return component.property(HEIGHT);
        }
        if component.kind == Kind::Message {
            if key == TEXT_CURSOR_X {
                let (_, lines) = self.message_layout(component);
                return Value::Integer(lines.last().map_or(0, |l| l.width.round() as i32));
            }
            if key == TEXT_CURSOR_Y {
                let (_, lines) = self.message_layout(component);
                let pitch = component.message_pitch();
                return Value::Integer(
                    (lines.len().saturating_sub(1) as f32 * pitch).round() as i32
                );
            }
            if key == 162 {
                return Value::Integer(component.font_height());
            }
        }
        // A newly created Movie already occupies the stage when its script
        // asks for the size to compute a centred position, before decoding.
        if component.kind == Kind::Movie
            && !component.fields.contains_key(&SOUND_DURATION)
            && matches!(key, WIDTH | HEIGHT)
            && !component.fields.contains_key(&key)
        {
            return Value::Integer(if key == WIDTH {
                self.width
            } else {
                self.height
            } as i32);
        }
        if matches!(key, WIDTH | HEIGHT)
            && !component.fields.contains_key(&key)
            && let Some((width, height)) = self.caption_size(component)
        {
            return Value::Integer(if key == WIDTH { width } else { height });
        }
        if matches!(component.kind, Kind::Image | Kind::Cinema) && matches!(key, WIDTH | HEIGHT) {
            return Value::Integer(component.display_size(
                key,
                if key == WIDTH { ZOOM_X } else { ZOOM_Y },
                0,
            ));
        }
        component.property(key)
    }

    fn message_text_height(&self, component: &Component) -> i32 {
        let text = component.text(TEXT);
        if text.is_empty() {
            return 0;
        }
        let size = component.font_height().clamp(1, 128) as f32;
        let line_height = component.message_pitch();
        let lines = self.message_layout(component).1.len();
        ((lines.saturating_sub(1) as f32) * line_height + size).ceil() as i32
    }

    // The Windows player falls back to UI Gothic in the story text control
    // when MS Mincho isn't installed. Labels use their own fallback face.
    fn display_font<'a>(&self, c: &'a Component) -> &'a str {
        let face = c.text(FONT_NAME);
        if c.kind == Kind::Message
            && face == "ＭＳ 明朝"
            && self.fonts.contains_key("MS UI Gothic")
            && !self.fonts.contains_key("MS Mincho")
        {
            "MS UI Gothic"
        } else {
            face
        }
    }

    fn message_layout(
        &self,
        c: &Component,
    ) -> (
        Vec<crate::text_layout::TextGlyph>,
        Vec<crate::text_layout::TextLine>,
    ) {
        let max = (c.number(WIDTH, self.width as i32) - 3).max(1) as f32;
        let size = c.font_height().clamp(1, 128) as f32;
        let face = self.display_font(c);
        let font = self
            .font_for(face)
            .map(|f| f.as_scaled(PxScale::from(size)));
        let glyphs = crate::text_layout::control_glyphs(
            c.text(TEXT),
            &c.text_styles(),
            c.number(FONT_STYLE, 0),
            size,
            c.has_font_border(),
            c.kind == Kind::Message && face == "MS UI Gothic",
            |ch| {
                font.as_ref().map_or_else(
                    || if ch.is_ascii() { size * 0.5 } else { size },
                    |f| f.h_advance(f.glyph_id(ch)),
                )
            },
        );
        let lines = crate::text_layout::wrap_lines(&glyphs, max);
        (glyphs, lines)
    }

    fn caption_size(&self, component: &Component) -> Option<(i32, i32)> {
        let text = component.text(TEXT);
        if component.kind != Kind::Caption || text.is_empty() {
            return None;
        }
        let size = component.font_height().clamp(1, 128) as f32;
        let font = self
            .font_for(component.text(FONT_NAME))?
            .as_scaled(PxScale::from(size));
        let mut max_width = 0.0f32;
        let mut lines = 0;
        for line in text.split('\n') {
            max_width = max_width.max(
                line.chars()
                    .filter(|&ch| ch != '\r')
                    .map(|ch| {
                        crate::text_layout::glyph_advance(
                            font.h_advance(font.glyph_id(ch)),
                            component.number(FONT_STYLE, 0) & 1 != 0 || component.has_font_border(),
                        )
                    })
                    .sum(),
            );
            lines += 1;
        }
        let gap = component.number(LINE_SPACE, 0) as f32;
        // LiveMaker includes the trailing line spacing in Caption.Height. Scripts
        // use that extent to place decorations below a caption's baseline.
        let height = lines as f32 * (size + gap).max(1.0);
        Some((
            (max_width + 2.0).ceil() as i32,
            (height + 2.0).ceil() as i32,
        ))
    }

    pub(crate) fn insert(&mut self, mut component: Component) -> Result<(), String> {
        component.refresh_picture();
        let parent = component.parent();
        if parent == component.name() {
            component.fields.remove(&PARENT);
        }
        let name = component.name();
        if layer_index(name).is_some() {
            return Err("a component needs a nonempty name".into());
        }
        self.validate_parent(name, component.parent())?;
        self.motions.retain(|(object, _), _| object != name);
        component.order = self.next_order;
        self.next_order += 1;
        self.objects.insert(component.name().to_owned(), component);
        self.mark_dirty();
        Ok(())
    }

    pub(crate) fn set(&mut self, name: &str, key: usize, mut value: Value) -> Result<(), String> {
        if key == TEXT && !matches!(value, Value::Text(_)) {
            value = Value::Text(crate::vm::format_value(&value)?);
        }
        let mut had_styles = false;
        if key == TEXT
            && value.as_text().is_ok_and(str::is_empty)
            && let Some(component) = self.objects.get_mut(name)
        {
            had_styles |= component.fields.remove(&TEXT_STYLES).is_some();
            had_styles |= component.fields.remove(&TEXT_TIMINGS).is_some();
        }
        self.motions
            .retain(|(object, property), _| object != name || *property != key);
        if let Some(layer) = layer_index(name) {
            match key {
                COLOR => {
                    let next = value.number()?;
                    if self.background[layer] != next {
                        self.background[layer] = next;
                        self.mark_dirty();
                    }
                }
                IGNORE_MOUSE | VISIBLE => {}
                _ => return Err(format!("screen property {key} is not writable yet")),
            }
            return Ok(());
        }
        if key == NAME {
            let new_name = value.as_text()?.to_owned();
            if name == new_name || !self.objects.contains_key(name) {
                return Ok(());
            }
            if layer_index(&new_name).is_some() || self.objects.contains_key(&new_name) {
                return Err(format!("duplicate or reserved name {new_name:?}"));
            }
            if let Some(component) = self.objects.remove(name) {
                let moving: Vec<_> = self
                    .motions
                    .keys()
                    .filter(|(object, _)| object == name)
                    .cloned()
                    .collect();
                for key in moving {
                    if let Some(motion) = self.motions.remove(&key) {
                        self.motions.insert((new_name.clone(), key.1), motion);
                    }
                }
                rename_component(&mut self.objects, component, name, new_name);
                self.mark_dirty();
            }
            return Ok(());
        }
        if key == PARENT {
            self.validate_parent(name, value.as_text()?)?;
        }
        if let Some(component) = self.objects.get_mut(name) {
            let mut changed = had_styles;
            if key == INDEX
                && let Some(cinema) = component.cinema.as_mut()
                && let Ok(frame) = value.number()
            {
                let target = frame.max(0) as u32;
                if cinema.frame() != target {
                    cinema.set_frame(target);
                    changed = true;
                }
            }
            if component.fields.get(&key) != Some(&value) {
                component.fields.insert(key, value);
                changed = true;
                if matches!(key, 32 | 43 | 168 | OFFSET_X | OFFSET_Y) {
                    component.refresh_picture();
                }
            }
            if changed {
                self.mark_dirty();
            }
        }
        Ok(())
    }

    pub(crate) fn change_bitmap(
        &mut self,
        name: &str,
        source: String,
        bitmap: Bitmap,
        alpha: i32,
        duration: u32,
    ) {
        if let Some(component) = self.objects.get_mut(name) {
            let previous_alpha = component.number(ALPHA, 255).clamp(0, 255) as u8;
            let previous = component.bitmap.replace(bitmap);
            component.cinema = None;
            component.dissolve = previous.filter(|_| duration != 0).map(|bitmap| Dissolve {
                bitmap,
                duration,
                elapsed: 0,
                alpha: previous_alpha,
            });
            let bitmap = component.bitmap.as_ref().unwrap();
            component
                .fields
                .insert(WIDTH, Value::Integer(bitmap.width as i32));
            component
                .fields
                .insert(HEIGHT, Value::Integer(bitmap.height as i32));
            component.fields.insert(SOURCE, Value::Text(source));
            component.fields.insert(ALPHA, Value::Integer(alpha));
            component.refresh_picture();
            self.motions
                .retain(|(object, property), _| object != name || *property != ALPHA);
            self.mark_dirty();
        }
    }

    pub(crate) fn animate(
        &mut self,
        name: &str,
        key: usize,
        to: i32,
        duration: u32,
        easing: Easing,
    ) -> Result<(), String> {
        if !self.contains(name) || duration == 0 {
            return self.set(name, key, Value::Integer(to));
        }
        let key_pair = (name.into(), key);
        if self
            .motions
            .get(&key_pair)
            .is_some_and(|motion| motion.to == to && motion.duration == duration && !motion.remove)
        {
            return Ok(());
        }
        let from = f64::from(self.get(name, key, None).number()?);
        self.motions.insert(
            key_pair,
            Motion {
                from,
                to,
                duration,
                elapsed: 0,
                easing,
                remove: false,
            },
        );
        Ok(())
    }

    /// A script can wait on, enumerate, or delete a PropMotion by its own name.
    /// Keep its lifetime in an invisible component so ordinary slot serialization
    /// preserves it together with the target's interpolation.
    pub(crate) fn animate_named(
        &mut self,
        motion: &str,
        (target, key): (&str, usize),
        to: i32,
        duration: u32,
        easing: Easing,
    ) -> Result<(), String> {
        self.delete(motion);
        let replaced: Vec<_> = self
            .objects
            .values()
            .filter(|c| {
                c.text(MOTION_TARGET) == target && c.number(MOTION_PROPERTY, 0) as usize == key
            })
            .map(|c| c.name().to_owned())
            .collect();
        for name in replaced {
            self.delete(&name);
        }
        self.animate(target, key, to, duration, easing)?;
        if duration == 0 || !self.contains(target) {
            return Ok(());
        }
        let mut marker = Component::new(Kind::Panel, motion.into());
        marker.fields.extend([
            (VISIBLE, Value::Flag(0)),
            (MOTION_TARGET, Value::Text(target.into())),
            (MOTION_PROPERTY, Value::Integer(key as i32)),
        ]);
        self.insert(marker)?;
        Ok(())
    }

    pub(crate) fn fade_out(&mut self, name: &str, duration: u32) -> Result<(), String> {
        if duration == 0 {
            self.delete(name);
        } else {
            self.animate(name, ALPHA, 0, duration, Easing::Linear)?;
            if let Some(motion) = self.motions.get_mut(&(name.into(), ALPHA)) {
                motion.remove = true;
            }
        }
        Ok(())
    }

    pub(crate) fn shake(
        &mut self,
        names: &str,
        mode: &str,
        staggered: bool,
        amplitude: (u32, u32),
        duration: u32,
        cycle: u32,
    ) {
        let mode = match mode {
            "WAVE" => ShakeMode::Wave,
            "BOUND" | "BOUNCE" => ShakeMode::Bound,
            _ => ShakeMode::Random,
        };
        for name in names.split(',') {
            if let Some(component) = self.objects.get_mut(name.trim()) {
                component.shake = Some(Shake {
                    mode,
                    amplitude,
                    elapsed: 0,
                    duration,
                    cycle,
                    phase: if staggered {
                        (component.order as u32).wrapping_mul(31)
                    } else {
                        0
                    },
                    release: None,
                });
                self.mark_dirty();
            }
        }
    }

    pub(crate) fn stop_shake(&mut self, duration: u32) {
        let mut changed = false;
        for component in self.objects.values_mut() {
            if duration == 0 {
                if component.shake.take().is_some() {
                    changed = true;
                }
            } else if let Some(shake) = component.shake.as_mut() {
                shake.release = Some((duration, duration));
                changed = true;
            }
        }
        if changed {
            self.mark_dirty();
        }
    }

    pub(crate) fn tick(
        &mut self,
        elapsed: u32,
        mut audio: impl FnMut(&str, u32, &str, i32),
    ) -> bool {
        let mut redraw = false;
        if let Some((transition, overlay)) = &mut self.transition {
            transition.elapsed = transition
                .elapsed
                .saturating_add(elapsed)
                .min(transition.duration);
            if transition.elapsed >= transition.duration {
                self.transition = None;
                redraw = true;
            } else if elapsed != 0 {
                if transition.fade_layers().is_none() {
                    overlay.bitmap = Some(transition.sample());
                }
                redraw = true;
            }
        }
        let mut removed = Vec::new();
        for component in self.objects.values_mut() {
            let native_sound = component.number(SOUND_NATIVE, 0) != 0;
            if !native_sound && component.fields.contains_key(&MEDIA_STOP) {
                let left = component
                    .number(MEDIA_STOP, 0)
                    .saturating_sub(elapsed.min(i32::MAX as u32) as i32);
                if left <= 0 {
                    removed.push(component.name().to_owned());
                    redraw |= !component.fields.contains_key(&SOUND_DURATION);
                    continue;
                }
                component.fields.insert(MEDIA_STOP, Value::Integer(left));
            }
            if component.fields.contains_key(&SOUND_DURATION) && !native_sound {
                let mut step = elapsed.min(i32::MAX as u32) as i32;
                if component.number(PAUSE, 0) == 0 {
                    let delay = component.number(SOUND_DELAY, 0);
                    component.fields.insert(
                        SOUND_DELAY,
                        Value::Integer(delay.saturating_sub(step).max(0)),
                    );
                    step = step.saturating_sub(delay).max(0);
                    let position = component.number(SOUND_POSITION, 0).saturating_add(step);
                    let duration = component.number(SOUND_DURATION, 0);
                    if duration > 0 && position >= duration && component.number(REPEAT, 0) == 0 {
                        removed.push(component.name().to_owned());
                    }
                    component.fields.insert(
                        SOUND_POSITION,
                        Value::Integer(if duration > 0 && component.number(REPEAT, 0) != 0 {
                            position % duration
                        } else {
                            position
                        }),
                    );
                }
            }
            if component.kind == Kind::Panel
                && component.fields.contains_key(&27)
                && component.number(PAUSE, 0) == 0
            {
                let time = component
                    .number(TIMER_ELAPSED, 0)
                    .saturating_add(elapsed.min(i32::MAX as u32) as i32);
                component.fields.insert(TIMER_ELAPSED, Value::Integer(time));
            }
            if let Some(shake) = &mut component.shake {
                redraw = true;
                shake.elapsed = shake.elapsed.saturating_add(elapsed);
                if let Some((remaining, _)) = &mut shake.release {
                    *remaining = remaining.saturating_sub(elapsed);
                }
                if (shake.duration != 0 && shake.elapsed >= shake.duration)
                    || matches!(shake.release, Some((0, _)))
                {
                    component.shake = None;
                }
            }
            let (fields, cinema) = (&component.fields, &mut component.cinema);
            let paused = fields
                .get(&PAUSE)
                .and_then(|value| value.number().ok())
                .unwrap_or(0)
                != 0;
            if let Some(cinema) = cinema
                && !paused
            {
                let name = fields[&NAME].as_text().unwrap_or_default();
                redraw |= cinema.tick(elapsed, |track, path, volume| {
                    audio(name, track, path, volume)
                });
            }
            if component.kind == Kind::Cinema
                && component.number(REPEAT, 0) == 0
                && component.number(AUTO_CLOSE, 0) != 0
                && component.cinema.as_ref().is_none_or(Cinema::finished)
            {
                removed.push(component.name().to_owned());
                redraw = true;
            }
            if let Some(dissolve) = &mut component.dissolve {
                redraw = true;
                dissolve.elapsed = dissolve.elapsed.saturating_add(elapsed);
                if dissolve.elapsed >= dissolve.duration {
                    component.dissolve = None;
                }
            }
        }
        self.motions.retain(|(name, key), motion| {
            let Some(component) = self.objects.get_mut(name) else {
                return false;
            };
            motion.elapsed = motion.elapsed.saturating_add(elapsed).min(motion.duration);
            let t = f64::from(motion.elapsed) / f64::from(motion.duration);
            let progress = match motion.easing {
                Easing::Linear => t,
                Easing::Accelerate => t * t,
                Easing::Decelerate => 1.0 - (1.0 - t) * (1.0 - t),
            };
            let value = motion.from + (f64::from(motion.to) - motion.from) * progress;
            redraw = true;
            component
                .fields
                .insert(*key, Value::Integer(value.round() as i32));
            if matches!(*key, 32 | 43 | 168 | OFFSET_X | OFFSET_Y) {
                component.refresh_picture();
            }
            let running = motion.elapsed < motion.duration;
            if !running && motion.remove {
                removed.push(name.clone());
            }
            running
        });
        removed.extend(self.objects.values().filter_map(|component| {
            let target = component.fields.get(&MOTION_TARGET)?.as_text().ok()?;
            let key = component.number(MOTION_PROPERTY, 0) as usize;
            (!self.motions.contains_key(&(target.into(), key))).then(|| component.name().to_owned())
        }));
        for name in removed {
            self.delete(&name);
        }
        if redraw {
            self.mark_dirty();
        }
        redraw
    }

    fn validate_parent<'a>(&'a self, name: &str, mut parent: &'a str) -> Result<(), String> {
        for _ in 0..MAX_PARENT_DEPTH {
            if layer_index(parent).is_some() {
                return Ok(());
            }
            if parent == name {
                return Err(format!("cyclic parent for component {name:?}"));
            }
            let Some(component) = self.objects.get(parent) else {
                // A control under an absent parent stays off screen. Scripts can
                // create optional parents later; never promote their children to root.
                return Ok(());
            };
            parent = component.parent();
        }
        Err("component tree is too deep".into())
    }

    pub(crate) fn delete(&mut self, name: &str) {
        if layer_index(name).is_some() {
            return;
        }
        let mut remove = vec![name.to_owned()];
        let mut changed = false;
        while let Some(parent) = remove.pop() {
            if let Some(component) = self.objects.remove(&parent) {
                changed = true;
                if let Some(Value::Text(target)) = component.fields.get(&MOTION_TARGET) {
                    let key = component.number(MOTION_PROPERTY, 0) as usize;
                    self.motions.remove(&(target.clone(), key));
                }
                self.motions.retain(|(name, _), _| *name != parent);
                remove.extend(
                    self.objects
                        .values()
                        .filter(|component| component.parent() == parent)
                        .map(|component| component.name().to_owned()),
                );
            }
        }
        if changed {
            self.mark_dirty();
        }
    }

    pub(crate) fn format_history(&mut self, name: &str, format: String) -> Result<(), String> {
        let component = self
            .objects
            .get(name)
            .filter(|component| component.kind == Kind::Message)
            .ok_or_else(|| format!("history format needs a message component {name:?}"))?;
        let styles = component.fields.clone();
        self.objects
            .get_mut(name)
            .unwrap()
            .fields
            .insert(HISTORY_FORMAT, Value::Text(format.clone()));
        let history = self.histories.entry(format).or_default();
        let text = history.styles.remove(&HISTORY_TEXT);
        let runs = history.styles.remove(&HISTORY_STYLES);
        history.styles = styles;
        if let Some(text) = text {
            history.styles.insert(HISTORY_TEXT, text);
        }
        if let Some(runs) = runs {
            history.styles.insert(HISTORY_STYLES, runs);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn record_history(&mut self, name: &str, text: &str, format: Option<&str>) {
        self.record_history_slice(name, text, 0, format);
    }

    pub(crate) fn record_history_slice(
        &mut self,
        name: &str,
        text: &str,
        start_char: usize,
        format: Option<&str>,
    ) {
        if text.trim().is_empty() {
            return;
        }
        let Some(c) = self.objects.get(name) else {
            return;
        };
        if c.number(153, 0) == 0 {
            return;
        }
        let format = format.unwrap_or_else(|| c.text(HISTORY_FORMAT)).to_owned();
        let Some(h) = self.histories.get_mut(&format) else {
            return;
        };
        let mut runs = match h.styles.remove(&HISTORY_STYLES) {
            Some(Value::Array(v)) => v.to_vec(),
            _ => Vec::new(),
        };
        if let Some(Value::Lines(pages)) = h.styles.get(&HISTORY_TEXT) {
            runs.resize_with(pages.len(), || Value::Array(Vec::new().into()));
        }
        let slice_styles = match c.fields.get(&TEXT_STYLES) {
            Some(Value::Array(items)) if start_char > 0 => {
                let start = start_char as i32;
                let shifted: Vec<Value> = items
                    .iter()
                    .filter_map(|item| {
                        let Value::Array(fields) = item else {
                            return None;
                        };
                        let idx = fields.first()?.number().ok()?;
                        if idx < start {
                            return None;
                        }
                        let mut v = fields.to_vec();
                        v[0] = Value::Integer(idx - start);
                        Some(Value::Array(v.into()))
                    })
                    .collect();
                Value::Array(shifted.into())
            }
            Some(existing) => existing.clone(),
            None => Value::Array(Vec::new().into()),
        };
        runs.push(slice_styles);
        let entry = h
            .styles
            .entry(HISTORY_TEXT)
            .or_insert_with(|| Value::Lines(Vec::new()));
        if let Value::Lines(pages) = entry {
            pages.push(text.to_owned());
            let capacity = if h.pages == 0 { 100 } else { h.pages as usize };
            if pages.len() > capacity {
                let dropped = pages.len() - capacity;
                pages.drain(..dropped);
                runs.drain(..dropped.min(runs.len()));
            }
        }
        h.styles.insert(HISTORY_STYLES, Value::Array(runs.into()));
    }

    fn history_component(&self, format: &str) -> Option<Component> {
        let h = self.histories.get(format)?;
        let mut c = Component::new(Kind::Message, String::new());
        c.fields = h.styles.clone();
        let Some(Value::Lines(pages)) = h.styles.get(&HISTORY_TEXT) else {
            return None;
        };
        let runs = match h.styles.get(&HISTORY_STYLES) {
            Some(Value::Array(v)) => v.as_ref(),
            _ => &[],
        };
        let mut flattened = Vec::new();
        let mut offset = 0;
        for (i, page) in pages.iter().enumerate() {
            if let Some(Value::Array(styles)) = runs.get(i) {
                for style in styles.iter() {
                    if let Value::Array(v) = style {
                        let mut v = v.to_vec();
                        if let Some(index) = v.first_mut() {
                            *index = Value::Integer(index.number().unwrap_or(0) + offset);
                        }
                        flattened.push(Value::Array(v.into()));
                    }
                }
            }
            offset += page.chars().count() as i32 + 1;
        }
        c.fields.insert(TEXT, Value::Text(pages.join("\n")));
        c.fields.insert(TEXT_STYLES, Value::Array(flattened.into()));
        Some(c)
    }

    pub(crate) fn history_len(&self, format: &str) -> i32 {
        self.history_component(format)
            .map_or(0, |c| self.message_text_height(&c))
    }

    pub(crate) fn history_size(&self) -> i32 {
        self.histories
            .keys()
            .map(|format| self.history_len(format))
            .sum()
    }

    pub(crate) fn clear_history(&mut self) {
        for h in self.histories.values_mut() {
            h.styles.remove(&HISTORY_TEXT);
            h.styles.remove(&HISTORY_STYLES);
        }
    }

    pub(crate) fn call_history(
        &mut self,
        name: &str,
        start: i32,
        height: i32,
        format: &str,
    ) -> Result<(), String> {
        let Some(c) = self.history_component(format) else {
            return Ok(());
        };
        let line_height = c.message_pitch().max(1.0) as usize;
        // History is indexed in vertical pixels; crop the reflowed lines to the viewport.
        let (glyphs, lines) = self.message_layout(&c);
        let skip = start.max(0) as usize / line_height;
        let count = (height.max(1) as usize).div_ceil(line_height);
        let mut text = String::new();
        let mut styles = Vec::new();
        let source_styles = c.text_styles();
        for (i, line) in lines.into_iter().skip(skip).take(count).enumerate() {
            if i != 0 {
                text.push('\n');
            }
            let target = text.chars().count();
            let row = &glyphs[line.range];
            if let (Some(first), Some(last)) = (row.first(), row.last()) {
                for style in source_styles
                    .iter()
                    .filter(|s| (first.index..=last.index).contains(&s.index))
                {
                    if let Ok(index) = row.binary_search_by_key(&style.index, |g| g.index) {
                        let mut style = style.clone();
                        style.index = target + index;
                        styles.push(style);
                    }
                }
            }
            text.extend(row.iter().map(|g| g.character));
        }
        self.set(name, TEXT, Value::Text(text))?;
        if let Some(target) = self.objects.get_mut(name) {
            target.fields.remove(&TEXT_STYLES);
        }
        for s in styles {
            self.set_text_style(name, s.index, s.color, s.link, s.style);
        }
        Ok(())
    }

    pub(crate) fn history_limit(&mut self, format: &str, pages: u32) -> Result<(), String> {
        let history = self
            .histories
            .get_mut(format)
            .ok_or_else(|| format!("unknown history format {format:?}"))?;
        history.pages = pages;
        Ok(())
    }

    pub fn layers(&self) -> Vec<Layer<'_>> {
        let screen = Rect {
            x: 0,
            y: 0,
            width: self.width as i32,
            height: self.height as i32,
        };
        let mut components: Vec<_> = self.objects.values().collect();
        if let Some((_, overlay)) = &self.transition {
            components.push(overlay);
        }
        components
            .sort_unstable_by_key(|component| (component.number(PRIORITY, 0), component.order));
        let mut layers = Vec::with_capacity(components.len());
        self.collect_layers(
            "",
            screen,
            screen,
            255,
            (1.0, 1.0),
            &components,
            &mut layers,
        );
        if let Some((transition, _)) = &self.transition
            && let Some((before, after, alpha)) = transition.fade_layers()
            && let Some(layer) = layers
                .last_mut()
                .filter(|l| l.name == "\u{1}screen-transition")
        {
            layer.outgoing = Some((before, screen, screen, 255));
            layer.bitmap = Some(after);
            layer.alpha = alpha;
        }
        layers
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_layers<'a>(
        &self,
        parent: &str,
        bounds: Rect,
        clip: Rect,
        parent_alpha: u8,
        parent_zoom: (f64, f64),
        ordered: &[&'a Component],
        layers: &mut Vec<Layer<'a>>,
    ) {
        for component in ordered
            .iter()
            .copied()
            .filter(|component| component.parent() == parent)
        {
            if component.number(VISIBLE, 1) == 0 {
                continue;
            }
            if self.contains("システムメニュー背景")
                && component.text(SOURCE).contains("\\クイックメニュー\\")
            {
                continue;
            }
            // These two logical cursor names only have underscored backup
            // images in this edition. The native player uses their geometry
            // but leaves the spot empty until the scripted animation appears.
            if component.name() == "メッセージカーソル"
                && (self.contains("メッセージカーソル改")
                    || matches!(
                        component.text(SOURCE),
                        r"ノベルシステム\画像\メッセージ続き.gal"
                            | r"ノベルシステム\画像\メッセージ次のページ.gal"
                    ))
            {
                continue;
            }
            let (default_width, default_height) =
                self.caption_size(component).unwrap_or_else(|| {
                    if component.kind == Kind::Panel {
                        (0, 0)
                    } else {
                        (bounds.width, bounds.height)
                    }
                });
            // Text viewport controls and Cinema overlays inside a sized Box (or a zoomed Image
            // button like the title menu's 0.7x noise) stay within their owner's content area.
            // 0x0 anchor Boxes and unzoomed graphic owners still allow overflowing decorations.
            let parent_obj = self.objects.get(parent);
            let parent_is_panel = parent_obj.is_some_and(|p| p.kind == Kind::Panel);
            let parent_zoomed_image = parent_obj.is_some_and(|p| p.kind == Kind::Image)
                && ((parent_zoom.0 - 1.0).abs() > 1e-4 || (parent_zoom.1 - 1.0).abs() > 1e-4);
            let parent_clip = if (matches!(component.kind, Kind::Message | Kind::Memo)
                && parent_is_panel)
                || (component.kind == Kind::Cinema
                    && ((parent_is_panel && (bounds.width > 0 || bounds.height > 0))
                        || parent_zoomed_image))
            {
                clip.clip(bounds).unwrap_or_default()
            } else {
                clip
            };
            let own_zoom = (component.zoom_scale(ZOOM_X), component.zoom_scale(ZOOM_Y));
            // A frame sized from GetProp(parent, Width/Height) already has
            // the displayed size. Other children (e.g. cinema) use local units.
            let zoom = if parent_zoomed_image
                && component.kind == Kind::Panel
                && component.number(LEFT, 0) == 0
                && component.number(TOP, 0) == 0
                && component.number(WIDTH, 0) == bounds.width
                && component.number(HEIGHT, 0) == bounds.height
            {
                own_zoom
            } else {
                (parent_zoom.0 * own_zoom.0, parent_zoom.1 * own_zoom.1)
            };
            let rel_x = component
                .number(LEFT, 0)
                .saturating_add(component.number(160, 0));
            let rel_y = component
                .number(TOP, 0)
                .saturating_add(component.number(161, 0));
            let mut bounds = Rect {
                x: bounds
                    .x
                    .saturating_add((f64::from(rel_x) * parent_zoom.0).round() as i32),
                y: bounds
                    .y
                    .saturating_add((f64::from(rel_y) * parent_zoom.1).round() as i32),
                width: (f64::from(component.number(WIDTH, default_width)) * zoom.0).round() as i32,
                height: (f64::from(component.number(HEIGHT, default_height)) * zoom.1).round()
                    as i32,
            };
            if let Some(shake) = &component.shake {
                let (x, y) = shake.offset();
                bounds.x = bounds.x.saturating_add(x);
                bounds.y = bounds.y.saturating_add(y);
            }
            let move_bounds = component.offset_moves_bounds();
            if move_bounds {
                bounds.x = bounds.x.saturating_sub(component.display_offset(OFFSET_X));
                bounds.y = bounds.y.saturating_sub(component.display_offset(OFFSET_Y));
            }
            let flip_x = component.kind == Kind::Image && component.number(112, 0) != 0;
            let flip_y = component.kind == Kind::Image && component.number(113, 0) != 0;
            if flip_x {
                bounds.x = bounds.x.saturating_sub(bounds.width);
            }
            if flip_y {
                bounds.y = bounds.y.saturating_sub(bounds.height);
            }
            // Graphic owners position decorations but do not crop them. In
            // particular, a Cinema badge can extend above its image-button owner.
            let clips_children = matches!(
                component.kind,
                Kind::Message | Kind::Memo | Kind::Menu | Kind::Slider
            ) || component.number(119, 0) > 0
                || component.number(120, 0) > 0;
            let Some(mut clip) = bounds.clip(parent_clip) else {
                continue;
            };
            if component.number(119, 0) > 0 || component.number(120, 0) > 0 {
                let viewport = Rect {
                    x: bounds.x + component.number(117, 0),
                    y: bounds.y + component.number(118, 0),
                    width: if component.number(119, 0) > 0 {
                        component.number(119, 0)
                    } else {
                        bounds.width
                    },
                    height: if component.number(120, 0) > 0 {
                        component.number(120, 0)
                    } else {
                        bounds.height
                    },
                };
                let Some(cropped) = clip.clip(viewport) else {
                    continue;
                };
                clip = cropped;
            }
            let mut alpha = component.number(ALPHA, 255).clamp(0, 255) as u8;
            if component.kind == Kind::Cinema && !component.cinema_component_alpha {
                // Standalone Cinema uses percent for its global level. The keyframes use bytes.
                alpha = ((u16::from(alpha.min(100)) * 255 + 50) / 100) as u8;
            }
            alpha = ((u16::from(alpha) * u16::from(parent_alpha) + 127) / 255) as u8;
            let outgoing = component.dissolve.as_ref().and_then(|dissolve| {
                let old_bounds = Rect {
                    width: dissolve.bitmap.width as i32,
                    height: dissolve.bitmap.height as i32,
                    ..bounds
                };
                let amount = f64::from(dissolve.elapsed) / f64::from(dissolve.duration);
                alpha = (f64::from(alpha) * amount).round() as u8;
                // A new opaque frame can cover the old one without darkening the scene.
                let same_opaque_area = old_bounds == bounds
                    && dissolve.bitmap.opaque
                    && component
                        .bitmap
                        .as_ref()
                        .is_some_and(|bitmap| bitmap.opaque);
                let old_alpha = if same_opaque_area && component.number(ALPHA, 255) == 255 {
                    dissolve.alpha
                } else {
                    (f64::from(dissolve.alpha) * (1.0 - amount)).round() as u8
                };
                Some((
                    &dissolve.bitmap,
                    old_bounds,
                    old_bounds.clip(parent_clip)?,
                    ((u16::from(old_alpha) * u16::from(parent_alpha) + 127) / 255) as u8,
                ))
            });
            if component.fields.contains_key(&SOUND_DURATION) {
                continue;
            }
            layers.push(Layer {
                priority: component.number(PRIORITY, 0),
                name: component.name(),
                kind: component.kind,
                bounds,
                clip,
                content_clip: parent_clip,
                zoom,
                alpha,
                color: component.number(COLOR, if component.kind == Kind::Panel { -1 } else { 0 }),
                border_width: component.number(BORDER_WIDTH, 0),
                border_color: component.number(BORDER_COLOR, 0),
                text: component.text(TEXT),
                text_delay: component.number(83, 50),
                text_timings: component
                    .fields
                    .get(&TEXT_TIMINGS)
                    .and_then(|v| match v {
                        Value::Array(a) => {
                            Some(a.iter().map(|n| n.number().unwrap_or(50)).collect())
                        }
                        _ => None,
                    })
                    .unwrap_or_default(),
                text_styles: component.text_styles(),
                font_name: self.display_font(component),
                font_height: component.font_height(),
                font_style: component.number(FONT_STYLE, 0),
                font_border: component.has_font_border(),
                font_border_color: component.number(FONT_BORDER_COLOR, 0),
                line_space: component.number(LINE_SPACE, 0),
                font_color: component.number(FONT_COLOR, 0xffffff),
                align_x: if component.kind == Kind::Caption {
                    component.number(ALIGN_X, 0)
                } else {
                    0
                },
                source: component.text(SOURCE),
                repeating: component.number(REPEAT, 0) != 0,
                movie_playing: component.kind == Kind::Movie
                    && component.number(PAUSE, 0) == 0
                    && component.number(MOVIE_FINISHED, 0) == 0,
                flip_x,
                flip_y,
                bitmap: if component.rendered_cinema.is_some() {
                    None
                } else {
                    component
                        .rendered_bitmap
                        .as_ref()
                        .or(component.bitmap.as_ref())
                },
                slider_knob: component.slider_knob.as_ref(),
                scrollbar_arrows: component.scrollbar_arrows.as_ref(),
                slider_fraction: {
                    let min = component.number(SLIDER_MIN, 0);
                    let max = component.number(SLIDER_MAX, 100).max(min + 1);
                    ((component.number(SLIDER_VALUE, min) - min) as f32 / (max - min) as f32)
                        .clamp(0.0, 1.0)
                },
                outgoing,
                cinema: component
                    .rendered_cinema
                    .as_ref()
                    .or(component.cinema.as_ref()),
                on_click: if !component.text(ON_CLICK).is_empty() {
                    component.text(ON_CLICK)
                } else if component.kind == Kind::Button {
                    component.text(ON_EVENT)
                } else {
                    ""
                },
                mouse_enter: component.text(ON_MOUSE_IN),
                mouse_leave: component.text(ON_MOUSE_OUT),
                // Bit 1 blocks left-click/mouse; bit 4 ignores right-click only.
                accepts_click: component.number(IGNORE_MOUSE, 0) & 1 == 0,
                menu_item: None,
                after_click: "",
            });
            if component.number(144, 0) != 0 && !component.text(TEXT).is_empty() {
                let layer = layers.pop().unwrap();
                let mut shadow = layer.clone();
                // Keep the original layout kind and pitch. Caption shadows used to
                // bypass message wrapping, drawing the rest of the line outside it.
                shadow.kind = match layer.kind {
                    Kind::Message | Kind::Memo => Kind::Memo,
                    _ => Kind::Caption,
                };
                shadow.color = -1;
                shadow.bounds.x += 1;
                shadow.bounds.y += 1;
                shadow.clip = Rect {
                    x: layer.clip.x + 1,
                    y: layer.clip.y + 1,
                    ..layer.clip
                }
                .clip(parent_clip)
                .unwrap_or_default();
                shadow.font_color = component.number(142, 0);
                shadow.font_border_color = shadow.font_color;
                shadow.border_width = 0;
                for style in &mut shadow.text_styles {
                    style.color = shadow.font_color;
                    style.link = -1;
                }
                shadow.bitmap = None;
                shadow.cinema = None;
                shadow.outgoing = None;
                shadow.accepts_click = false;
                shadow.on_click = "";
                shadow.mouse_enter = "";
                shadow.mouse_leave = "";
                layers.push(shadow);
                layers.push(layer);
            }
            if let Some(menu) = &component.menu {
                let menu_layer = layers.last().unwrap().clone();
                // Bit 1 blocks the mouse; the choice runner also passes 4 for right clicks.
                let accepts = component.number(IGNORE_MOUSE, 0) & 1 == 0;
                for (index, item) in menu.items.iter().enumerate() {
                    if !item.visible {
                        continue;
                    }
                    let hovered = menu.hovered == Some(index) && item.enabled;
                    let bitmap = if hovered || item.selected {
                        item.hover.as_ref().or(item.normal.as_ref())
                    } else {
                        item.normal.as_ref()
                    };
                    if let Some(bitmap) = bitmap {
                        let item_bounds = Rect {
                            x: bounds.x.saturating_add(item.left),
                            y: bounds.y.saturating_add(item.top),
                            width: bitmap.width as i32,
                            height: bitmap.height as i32,
                        };
                        let Some(item_clip) = item_bounds.clip(clip) else {
                            continue;
                        };
                        layers.push(Layer {
                            kind: Kind::Image,
                            bounds: item_bounds,
                            clip: item_clip,
                            bitmap: Some(bitmap),
                            outgoing: None,
                            cinema: None,
                            text: "",
                            on_click: component.text(ON_SELECT),
                            mouse_enter: component.text(ON_MAP_IN),
                            mouse_leave: component.text(ON_MAP_OUT),
                            accepts_click: accepts && item.enabled,
                            menu_item: Some(index),
                            after_click: component.text(ON_PLAY_END),
                            ..menu_layer.clone()
                        });
                    } else if item.width > 0 && item.height > 0 {
                        let item_bounds = Rect {
                            x: bounds.x.saturating_add(item.left),
                            y: bounds.y.saturating_add(item.top),
                            width: item.width,
                            height: item.height,
                        };
                        let Some(item_clip) = item_bounds.clip(clip) else {
                            continue;
                        };
                        let font_color = if hovered || item.selected {
                            component.number(HOVER_FONT_COLOR, menu_layer.font_color)
                        } else {
                            menu_layer.font_color
                        };
                        layers.push(Layer {
                            kind: Kind::Caption,
                            bounds: item_bounds,
                            clip: item_clip,
                            bitmap: None,
                            outgoing: None,
                            cinema: None,
                            text: item.name.as_str(),
                            font_color,
                            align_x: component.number(ALIGN_X, 1),
                            on_click: component.text(ON_SELECT),
                            mouse_enter: component.text(ON_MAP_IN),
                            mouse_leave: component.text(ON_MAP_OUT),
                            accepts_click: accepts && item.enabled,
                            menu_item: Some(index),
                            after_click: component.text(ON_PLAY_END),
                            ..menu_layer.clone()
                        });
                    }
                }
            }
            let content_bounds = if move_bounds {
                bounds
            } else {
                Rect {
                    x: bounds.x.saturating_sub(component.number(OFFSET_X, 0)),
                    y: bounds.y.saturating_sub(component.number(OFFSET_Y, 0)),
                    ..bounds
                }
            };
            // A Box's alpha is its fill transparency (alpha-0 boxes are invisible containers);
            // only other components fade their children.
            let child_alpha = if component.kind == Kind::Panel {
                parent_alpha
            } else {
                alpha
            };
            let child_zoom = if component.kind == Kind::Image {
                zoom
            } else {
                parent_zoom
            };
            self.collect_layers(
                component.name(),
                content_bounds,
                if clips_children { clip } else { parent_clip },
                child_alpha,
                child_zoom,
                ordered,
                layers,
            );
        }
    }
}
#[cfg(test)]
mod component_defaults_tests {
    use super::*;

    #[test]
    fn transition_can_capture_both_live_movies_without_pinning_frames() {
        let mut scene = Scene::new(1, 1);
        let frame = std::sync::Arc::new(Bitmap {
            width: 1,
            height: 1,
            rgba: vec![10, 20, 30, 255],
            opaque: true,
            hd: None,
        });
        scene.set_movie_frame("first.wmv", &frame);
        let next = std::sync::Arc::new(Bitmap {
            rgba: vec![30, 20, 10, 255],
            ..(*frame).clone()
        });
        scene.set_movie_frame("next.wmv", &next);
        assert_eq!(scene.movie_frame("first.wmv").unwrap().rgba, frame.rgba);
        assert_eq!(scene.movie_frame("next.wmv").unwrap().rgba, next.rgba);
        let snapshot = scene.clone();
        drop(frame);
        assert!(snapshot.movie_frame("first.wmv").is_none());
        assert!(snapshot.movie_frame("next.wmv").is_some());
    }

    #[test]
    fn movie_size_before_decoding_matches_stage_unless_explicit() {
        let mut scene = Scene::new(960, 540);
        scene
            .insert(Component::new(Kind::Movie, "video".into()))
            .unwrap();
        assert_eq!(scene.get("video", WIDTH, None), Value::Integer(960));
        assert_eq!(scene.get("video", HEIGHT, None), Value::Integer(540));
        scene.set("video", WIDTH, Value::Integer(123)).unwrap();
        assert_eq!(scene.get("video", WIDTH, None), Value::Integer(123));
    }

    #[test]
    fn full_button_panel_uses_display_size_but_smaller_children_use_local_units() {
        let mut scene = Scene::new(960, 540);
        let mut image = Component::new(Kind::Image, "button".into());
        image.fields.extend([
            (WIDTH, Value::Integer(300)),
            (HEIGHT, Value::Integer(100)),
            (INT_ZOOM_X, Value::Integer(128)),
            (INT_ZOOM_Y, Value::Integer(128)),
        ]);
        scene.insert(image).unwrap();
        for (name, width) in [("border", 150), ("detail", 80)] {
            let mut child = Component::new(Kind::Panel, name.into());
            child.fields.extend([
                (PARENT, Value::Text("button".into())),
                (WIDTH, Value::Integer(width)),
                (HEIGHT, Value::Integer(50)),
            ]);
            scene.insert(child).unwrap();
        }
        let layers = scene.layers();
        let bounds = |name: &str| layers.iter().find(|l| l.name == name).unwrap().bounds;
        assert_eq!(bounds("button"), bounds("border"));
        assert_eq!(bounds("detail").width, 40);
    }
    #[test]
    fn full_size_default_zoom_is_available_to_script_snap_checks() {
        let mut scene = Scene::new(960, 540);
        scene
            .insert(Component::new(Kind::Image, "piece".into()))
            .unwrap();
        for property in [INT_ZOOM_X, INT_ZOOM_Y] {
            assert_eq!(scene.get("piece", property, None), Value::Integer(256));
            scene.set("piece", property, Value::Integer(0)).unwrap();
            assert_eq!(scene.get("piece", property, None), Value::Integer(0));
        }
    }
}
