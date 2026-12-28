use super::*;
use hazama_livemaker::vm::Event;
use std::collections::BTreeSet;
use std::io::Write;

// Reach menus through their original scripts, then exercise the same control
// dispatch as the Windows host. Do not select by changing game variables.
fn press(app: &mut App, key: u16) -> Result<(), String> {
    let code = i32::from(key);
    app.title.vm.set_key(code, true);
    if !app.control_key(key, false)? || !app.title.vm.key_suppressed(code) {
        return Err(format!(
            "unhandled key {code} at {:?}",
            app.title.vm.instruction_location()
        ));
    }
    if matches!(key, VK_RETURN | VK_ESCAPE | VK_SPACE | VK_TAB) {
        // A held confirmation must not skip the following screen or page.
        assert!(app.control_key(key, true)?);
        assert!(!app.title.vm.clicked(code));
        assert!(
            !app.title
                .vm
                .clicked(hazama_livemaker::vm::KEY_REPEAT + code)
        );
    }
    app.title.vm.set_key(code, false);
    assert!(!app.title.vm.key_suppressed(code));
    Ok(())
}

// A mouse-enter handler can replace the original image with a clickable
// overlay. Repeat hit testing, just as the Windows host does at button-up.
fn click(app: &mut App, x: i32, y: i32, item: Option<usize>) -> Result<(), Box<dyn Error>> {
    app.title.vm.set_mouse(x, y);
    app.hover(app.title.hover_button_at(x, y))?;
    app.title.vm.focus_at(x, y);
    let b = app.title.button_at(x, y).ok_or("lost after hover")?;
    assert!(!b.click.is_empty());
    assert_eq!(b.item, item);
    app.title.vm.click(CLICK_LEFT);
    if app.title.reading_choices {
        app.activate(&b)?;
    } else {
        app.reading_button(&b)?;
    }
    assert!(!app.title.vm.clicked(CLICK_LEFT));
    app.hover(None)?;
    Ok(())
}

fn choose(app: &mut App, item: usize, keyboard: bool) -> Result<(), Box<dyn Error>> {
    assert!(app.title.reading_choices);
    let r = app
        .title
        .vm
        .scene()
        .layers()
        .into_iter()
        .find(|l| l.accepts_click && l.menu_item == Some(item))
        .ok_or("item missing")?
        .clip;
    let (x, y) = (r.x + r.width / 2, r.y + r.height / 2);
    let b = app.title.button_at(x, y).ok_or("center not clickable")?;
    assert_eq!(b.item, Some(item));
    if keyboard {
        for _ in 0..=item {
            press(app, VK_DOWN)?;
        }
        assert_eq!(app.hover.as_ref().and_then(|b| b.item), Some(item));
        if item > 0 {
            press(app, VK_UP)?;
            assert_eq!(app.hover.as_ref().and_then(|b| b.item), Some(item - 1));
            press(app, VK_DOWN)?;
        }
        press(app, if item == 0 { VK_SPACE } else { VK_RETURN })?;
    } else {
        click(app, x, y, Some(item))?;
    }
    Ok(())
}

#[derive(Default, Debug)]
struct ResultRow {
    outcome: &'static str,
    pages: usize,
    menus: usize,
    edits: usize,
    notices: usize,
    timers: usize,
}

fn start(page: &str, path: &[usize]) -> Result<App, Box<dyn Error>> {
    let source = PathBuf::from(std::env::var_os("HAZAMA_GAME").ok_or("HAZAMA_GAME")?);
    let (mut vm, _) = hazama_livemaker::vm::Vm::boot_project(crate::open(&source)?)?;
    let dir = std::env::temp_dir().join(format!(
        "hazama-choice-{}-{page}-{path:?}",
        std::process::id()
    ));
    vm.set_save_dir(dir.clone());
    for _ in 0..10_000 {
        if vm.step()? == Some(Event::Jump("0000001C.lsb".into(), 0)) {
            break;
        }
    }
    crate::run_initializer(&mut vm, "0000001C.lsb", 7474)?;
    vm.capture_at("000000F2.lsb", 287)?;
    for _ in 287..294 {
        vm.step()?;
    }
    crate::run_initializer(&mut vm, "00001F85.lsb", 3)?;
    // Entering a chapter directly skips the navigator. Its progress routine
    // (0000001C:1224) counts both text totals from the original database.
    // The final set of notices uses these totals to display the percentage.
    crate::run_initializer(&mut vm, "0000001C.lsb", 3706)?;
    vm.enable_live_text();
    vm.capture_at(page, 0)?;
    let t = Title {
        vm,
        reading: true,
        reading_choices: false,
        idle_delay: None,
    };
    let mut app = headless(t, source, dir.join("status.dat"), dir);
    app.view = View::Reading;
    Ok(app)
}

fn replay(page: &str, path: &[usize], keyboard: bool) -> Result<ResultRow, Box<dyn Error>> {
    let mut result = ResultRow::default();
    let mut app = start(page, path)?;
    let mut path_iter = path.iter().copied();

    let mut last = None;
    let mut repeat = 0;

    for _ in 0..2_000_000 {
        let vm = &mut app.title.vm;
        if vm.call_depth() == 0 && vm.instruction_location().is_some_and(|(p, _)| p != page) {
            assert!(path_iter.next().is_none(), "premature transfer");
            result.outcome = "transfer";
            return Ok(result);
        }
        match vm.step()? {
            None => {
                assert!(path_iter.next().is_none(), "premature end");
                result.outcome = "end";
                return Ok(result);
            }
            Some(Event::Page) => {
                result.pages += 1;
                vm.tick(80);
            }
            Some(Event::Wait(ms) | Event::TextDelay { millis: ms, .. }) => {
                let at = vm
                    .instruction_location()
                    .map(|(p, l)| (p.to_owned(), l, vm.text_cursor()));
                if last == at {
                    repeat += 1;
                } else {
                    last = at;
                    repeat = 0;
                }
                if repeat == 10
                    && vm.instruction_location().is_some_and(|(p, l)| {
                        p.ends_with("/イベント.lsb") && matches!(l, 579 | 584)
                    })
                {
                    vm.click(CLICK_LEFT);
                } else if repeat == 11 {
                    vm.end_input_frame();
                }
                if repeat == 30 {
                    let items = vm
                        .scene()
                        .layers()
                        .iter()
                        .filter(|l| l.accepts_click)
                        .filter_map(|l| l.menu_item)
                        .collect::<BTreeSet<_>>();
                    if !items.is_empty() {
                        let option = path_iter.next().ok_or("additional choice")?;
                        assert!(items.contains(&option));
                        app.title.wait_for_reader();
                        choose(&mut app, option, keyboard)?;
                        result.menus += 1;
                        last = None;
                        repeat = 0;
                        continue;
                    }
                    if let Some((name, _)) = vm.text_entry() {
                        let r = vm
                            .scene()
                            .layers()
                            .into_iter()
                            .find(|l| l.name == name)
                            .unwrap()
                            .clip;
                        vm.focus_at(r.x + r.width / 2, r.y + r.height / 2);
                        // Type a nonempty answer and verify editing, validation
                        // and the scripted second attempt retain the prior value.
                        let expected = if result.edits == 0 { "" } else { "テスト" };
                        assert_eq!(vm.text_entry().unwrap().1, expected);
                        if result.edits == 0 {
                            for c in "テストA".chars() {
                                assert!(app.type_char(c as u32)?);
                            }
                        } else {
                            assert!(app.type_char('A' as u32)?);
                        }
                        assert!(app.type_char(8)?);
                        assert_eq!(app.title.vm.text_entry().unwrap().1, "テスト");
                        press(&mut app, VK_TAB)?;
                        assert_eq!(app.title.vm.text_entry().unwrap().1, "テスト");
                        press(&mut app, VK_ESCAPE)?;
                        assert!(app.title.vm.text_entry().is_some());
                        if keyboard {
                            press(&mut app, VK_RETURN)?;
                        } else {
                            let r = bounds(&app, "文字列入力ダイアログOK");
                            click(&mut app, r.x + r.width / 2, r.y + r.height / 2, None)?;
                        }
                        assert!(app.title.vm.text_entry().is_none());
                        result.edits += 1;
                        last = None;
                        repeat = 0;
                        continue;
                    }
                    if let Some(r) = vm
                        .scene()
                        .layers()
                        .into_iter()
                        .find(|l| l.name == "確認ボタン1")
                        .map(|l| l.clip)
                    {
                        let (x, y) = (r.x + r.width / 2, r.y + r.height / 2);
                        click(&mut app, x, y, None)?;
                        result.notices += 1;
                        if result.notices > 20 {
                            return Err("looping notice".into());
                        }
                        last = None;
                        repeat = 0;
                        continue;
                    }
                }
                if repeat == 250 {
                    return Err(format!("wait {last:?}, {result:?}").into());
                }
                vm.tick(ms.max(80));
                for (sender, handler) in vm.timer_handlers() {
                    result.timers += 1;
                    let depth = vm.call_depth();
                    vm.dispatch(&handler, &sender)?;
                    for _ in 0..500 {
                        if vm.step()?.is_none() || vm.call_depth() <= depth {
                            break;
                        }
                    }
                }
                for name in vm
                    .scene()
                    .layers()
                    .iter()
                    .filter(|l| l.movie_playing && !l.repeating)
                    .map(|l| l.name.to_owned())
                    .collect::<Vec<_>>()
                {
                    vm.complete_movie(&name);
                }
            }
            _ => {}
        }
    }
    Err("probe timed out".into())
}

#[test]
#[ignore = "requires HAZAMA_GAME and the 0.6.16 menu audit"]
fn choice_paths() -> Result<(), Box<dyn Error>> {
    let jobs = std::fs::read_to_string("notes/2026-12-15-audit/choices.tsv")?;
    let rows = jobs
        .lines()
        .skip(1)
        .map(|row| row.split('\t').collect::<Vec<_>>())
        .filter(|f| matches!(f[3], "transfer" | "end" | "wait"))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 134);
    let root = PathBuf::from("target/qa-0618/gimmicks");
    std::fs::create_dir_all(&root)?;
    let mut log = std::fs::File::create(root.join("choices.tsv"))?;
    writeln!(
        log,
        "script\tpath\tcontrol\toutcome\tpages\tmenus\tedits\tnotices\ttimers"
    )?;
    let mut fails = 0;
    for batch in rows.chunks(4) {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = batch
                .iter()
                .map(|f| {
                    scope.spawn(move || {
                        let script = format!("{}.lsb", f[0]);
                        let mut path = f[1]
                            .split('.')
                            .filter(|n| *n != "-")
                            .map(|n| n.parse::<usize>().unwrap())
                            .collect::<Vec<_>>();
                        let keyboard = path.first().is_some_and(|&n| n % 2 == 1);
                        // The input form leads to a second menu. Answer 1 reopens
                        // the form, answer 0 accepts the entered value.
                        if f[0] == "000015C2" {
                            if keyboard {
                                path.push(1);
                            }
                            path.push(0);
                        }
                        let row = replay(&script, &path, keyboard).map_err(|e| e.to_string())?;
                        if f[3] != "wait" && (row.outcome != f[3] || row.pages.to_string() != f[4])
                        {
                            return Err(format!("expected {} {} got {row:?}", f[3], f[4]));
                        }
                        if f[3] == "wait" {
                            let expected = match f[0] {
                                "00001E29" => (14, 0, 1),
                                "000015C2" if keyboard => (56, 2, 0),
                                "000015C2" => (61, 1, 0),
                                "00001CA0" => (f[4].parse::<usize>().unwrap() + 10, 0, 7),
                                _ => return Err(format!("unknown wait {}", f[0])),
                            };
                            if row.outcome != "transfer"
                                || (row.pages, row.edits, row.notices) != expected
                            {
                                return Err(format!("expected {expected:?} got {row:?}"));
                            }
                        }
                        Ok((row, keyboard))
                    })
                })
                .collect();
            for (f, job) in batch.iter().zip(jobs) {
                match job
                    .join()
                    .unwrap_or_else(|_| Err("assertion failed".into()))
                {
                    Ok((r, keyboard)) => writeln!(
                        log,
                        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                        f[0],
                        f[1],
                        if keyboard { "key" } else { "mouse" },
                        r.outcome,
                        r.pages,
                        r.menus,
                        r.edits,
                        r.notices,
                        r.timers
                    )
                    .unwrap(),
                    Err(e) => {
                        fails += 1;
                        eprintln!("{} {} {e}", f[0], f[1]);
                    }
                }
            }
        });
    }
    assert_eq!(fails, 0);
    Ok(())
}

// Exercise the real frame scheduler too. In particular, Enter can resume a
// callback which yields a text delay before the next menu becomes visible.
#[test]
#[ignore = "requires HAZAMA_GAME"]
fn live_choice_edit() -> Result<(), Box<dyn Error>> {
    let mut app = start("000015C2.lsb", &[])?;
    app.advance_reading(app.last_tick)?;
    let mut menus = 0;
    let mut edits = 0;
    for frame in 1..=6000 {
        app.tick_script(app.last_tick + IDLE_PERIOD)?;
        app.title.vm.take_audio();
        let vm = &app.title.vm;
        if vm.events_blocked() || frame % 4 != 0 {
            continue;
        }
        if vm.spinning() && vm.text_entry().is_some() {
            if edits == 0 {
                // This script requires one to eight characters. Both invalid
                // attempts have to leave the modal editor in place.
                press(&mut app, VK_RETURN)?;
                assert_eq!(app.title.vm.text_entry().unwrap().1, "");
                for ch in "123456789".chars() {
                    assert!(app.type_char(ch as u32)?);
                }
                press(&mut app, VK_RETURN)?;
                assert_eq!(app.title.vm.text_entry().unwrap().1, "123456789");
                for _ in 0..9 {
                    assert!(app.type_char(8)?);
                }
                for ch in "テスト".chars() {
                    assert!(app.type_char(ch as u32)?);
                }
            }
            assert_eq!(app.title.vm.text_entry().unwrap().1, "テスト");
            press(&mut app, VK_TAB)?;
            press(&mut app, VK_ESCAPE)?;
            assert!(app.title.vm.text_entry().is_some());
            press(&mut app, VK_RETURN)?;
            assert!(app.title.vm.text_entry().is_none());
            assert_eq!(
                app.title.vm.variable_debug("プレイヤー名").as_deref(),
                Some("Text(\"テスト\")")
            );
            edits += 1;
        } else if vm.spinning()
            && vm
                .scene()
                .layers()
                .iter()
                .any(|l| l.accepts_click && l.menu_item.is_some())
        {
            choose(&mut app, usize::from(menus < 2), true)?;
            menus += 1;
        } else if vm.text_waiting_for_input() && app.title.reader_ready() {
            if menus == 3 {
                assert_eq!(edits, 2);
                return Ok(());
            }
            app.reading_input()?;
        }
    }
    Err(format!(
        "stalled after {menus} menus, {edits} edits at {:?}",
        app.title.vm.instruction_location()
    )
    .into())
}
