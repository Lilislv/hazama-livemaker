//! Offline chapter probes. No plot text, game saves, windows or audio output.
//! Start each script with a fresh VM. This checks execution, not visual parity.
use super::*;
use hazama_livemaker::novel::Token;
use std::collections::BTreeSet;

const EXIT: &str = "000015DC.lsb";

fn inventory(raw: &[u8]) -> Result<Option<String>, Box<dyn Error>> {
    let script = Script::parse(raw)?;
    if !script.commands.iter().any(|c| {
        !c.muted
            && c.name == "Jump"
            && c.arguments
                .iter()
                .any(|a| matches!(a,Argument::Target(t) if t.page==EXIT))
    }) {
        return Ok(None);
    }
    let mut effects = BTreeSet::new();
    let mut speeds = BTreeSet::new();
    let mut blocks = 0;
    for command in script.commands.iter().filter(|c| !c.muted) {
        if matches!(
            command.name,
            "Movie" | "PropMotion" | "Cinema" | "Flip" | "GameSave" | "GameLoad" | "Menu" | "While"
        ) {
            effects.insert(command.name.to_string());
        }
        for arg in &command.arguments {
            if let Argument::Novel(raw) = arg {
                blocks += 1;
                let novel = NovelText::parse(raw)?;
                speeds.extend(novel.records.iter().filter_map(|r| r.speed));
                for token in novel.tokens {
                    if let Token::Event(e) = token
                        && let Some(kind) = e.trim_matches('\u{1}').lines().next()
                        && !kind.is_empty()
                        && kind.chars().all(|c| c.is_ascii_uppercase() || c == '_')
                    {
                        effects.insert(kind.to_owned());
                    }
                }
            }
        }
    }
    // Two menu helpers share the exit routine but contain no playable pages.
    if !effects.contains("PAUSE") {
        return Ok(None);
    }
    Ok(Some(format!(
        "{blocks}\t{}\t{}",
        speeds
            .iter()
            .map(i32::to_string)
            .collect::<Vec<_>>()
            .join(","),
        effects.into_iter().collect::<Vec<_>>().join(",")
    )))
}

fn probe(source: &Path, page: &str, limit: usize) -> Result<String, Box<dyn Error>> {
    let (mut vm, _) = Vm::boot_project(open(source)?)?;
    let render = std::env::var_os("HAZAMA_QA_RENDER").is_some();
    if render {
        configure_renderer(&mut vm, true)?;
    }
    for _ in 0..10_000 {
        if vm.step()? == Some(Event::Jump("0000001C.lsb".into(), 0)) {
            break;
        }
    }
    run_initializer(&mut vm, "0000001C.lsb", 7474)?;
    vm.capture_at("000000F2.lsb", 287)?;
    for _ in 287..294 {
        vm.step()?;
    }
    run_initializer(&mut vm, "00001F85.lsb", 3)?;
    vm.set_save_dir(
        std::env::temp_dir().join(format!("hazama-survey-{}-{page}", std::process::id())),
    );
    vm.enable_live_text();
    vm.capture_at(page, 0)?;
    let mut pages = 0usize;
    let mut samples = 0;
    let mut sampled_timed = false;
    let mut wait_at = None;
    let mut repeated = 0;
    for _ in 0..2_000_000 {
        if vm.instruction_location().is_some_and(|(p, _)| p == EXIT) {
            if render {
                eprintln!(
                    "{page}: {samples} message frames, negative speed sampled={sampled_timed}"
                );
                assert!(samples > 0);
            }
            return Ok(format!("exit\t{pages}"));
        }
        match vm.step() {
            Ok(Some(Event::Page)) => {
                pages += 1;
                if render {
                    let scene = vm.scene();
                    let layers = scene.layers();
                    if let Some(message) = layers.iter().find(|l| {
                        l.kind == hazama_livemaker::scene::Kind::Message
                            && !l.text.is_empty()
                            && l.alpha > 0
                    }) {
                        let timed = message.text_timings.iter().any(|speed| *speed < 0);
                        if samples == 0 || pages.is_multiple_of(40) || (timed && !sampled_timed) {
                            assert!(scene.message_cursor(message.name).is_some());
                            for scale in [1.0, 8.0 / 3.0] {
                                let (w, h) = preview::scaled_size(scene, scale);
                                let mut rgb = vec![0; (w * h * 3) as usize];
                                let draw = |pixels: &mut [u8]| {
                                    preview::render_scaled(
                                        scene,
                                        None,
                                        scene.caption_font(),
                                        false,
                                        None,
                                        scale,
                                        pixels,
                                    )
                                };
                                draw(&mut rgb);
                                let first = rgb.clone();
                                rgb.fill(127);
                                draw(&mut rgb);
                                assert!(rgb == first, "unstable redraw at {page}, page {pages}");
                            }
                            samples += 1;
                            sampled_timed |= timed;
                        }
                    }
                }
                if pages >= limit {
                    return Ok(format!("sample\t{pages}"));
                }
                vm.tick(80);
            }
            Ok(Some(Event::Wait(ms) | Event::TextDelay { millis: ms, .. })) => {
                let at = vm
                    .instruction_location()
                    .map(|(p, l)| (p.to_owned(), l, vm.text_cursor()));
                if wait_at == at {
                    repeated += 1;
                } else {
                    wait_at = at;
                    repeated = 0;
                }
                if repeated == 10
                    && vm.instruction_location().is_some_and(|(p, l)| {
                        p.ends_with("/イベント.lsb") && matches!(l, 579 | 584)
                    })
                {
                    vm.click(hazama_livemaker::vm::CLICK_LEFT);
                } else if repeated == 11 {
                    vm.end_input_frame();
                }
                if repeated > 7500 {
                    eprintln!("wait {page} {wait_at:?}");
                    return Ok(format!("wait\t{pages}"));
                }
                vm.tick(ms.max(80));
                for (sender, handler) in vm.timer_handlers() {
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
            Ok(None) => return Ok(format!("end\t{pages}")),
            Err(e) => {
                eprintln!("stop {page}: {e}");
                return Ok(format!("stop-{}-{}\t{pages}", e.command, e.line));
            }
            _ => {}
        }
    }
    Ok(format!("budget\t{pages}"))
}

#[test]
#[ignore = "requires HAZAMA_GAME and extracted target/game-data"]
fn survey_scenarios() -> Result<(), Box<dyn Error>> {
    let source = PathBuf::from(std::env::var_os("HAZAMA_GAME").ok_or("HAZAMA_GAME")?);
    let limit = std::env::var("HAZAMA_PAGES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let mut entries = BTreeMap::new();
    let mut scripts = 0;
    for file in fs::read_dir("target/game-data")? {
        let path = file?.path();
        if path.extension() != Some(OsStr::new("lsb")) {
            continue;
        }
        scripts += 1;
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if let Some(data) = inventory(&fs::read(path)?)?
            && name != EXIT
        {
            entries.insert(name, data);
        }
    }
    if let Ok(only) = std::env::var("HAZAMA_ONLY") {
        entries.retain(|name, _| only.split(',').any(|p| p == name));
    }
    let mut report = fs::File::create(format!("target/scenario-survey-{limit}.tsv"))?;
    writeln!(report, "script\tresult\tpages\tblocks\tspeeds\teffects")?;
    let mut counts = BTreeMap::new();
    let jobs = entries.iter().collect::<Vec<_>>();
    for batch in jobs.chunks(4) {
        std::thread::scope(|scope| -> std::io::Result<()> {
            let tasks = batch
                .iter()
                .map(|(name, data)| {
                    let task = scope.spawn(|| {
                        probe(&source, name, limit).unwrap_or_else(|_| "setup-error\t0".to_owned())
                    });
                    (name, data, task)
                })
                .collect::<Vec<_>>();
            for (name, data, task) in tasks {
                let result = task.join().expect("chapter probe panicked");
                *counts
                    .entry(result.split('\t').next().unwrap().to_owned())
                    .or_insert(0usize) += 1;
                writeln!(report, "{name}\t{result}\t{data}")?;
            }
            Ok(())
        })?;
    }
    eprintln!(
        "{scripts} scripts, {} exit references: {counts:?}",
        entries.len()
    );
    assert!(!entries.is_empty());
    assert!(
        counts
            .keys()
            .all(|result| matches!(result.as_str(), "exit" | "sample")),
        "incomplete probes: {counts:?}"
    );
    Ok(())
}
