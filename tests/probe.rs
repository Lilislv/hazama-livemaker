use hazama_livemaker::archive::Archive;
use hazama_livemaker::gal;
use hazama_livemaker::novel::{NovelText, Token};
use hazama_livemaker::scene::{Kind, Rect};
use hazama_livemaker::script::Script;
use hazama_livemaker::vm::{Event, GAME_ENTRY, Vm};
use std::io::{Cursor, Write};

fn word(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

#[test]
fn live_motion_blocks_input_for_its_scripted_duration() {
    let panel = [text(b"actor"), integer(20), integer(20)].concat();
    let motion = [
        text(b"move"),
        text(b"actor"),
        integer(3),
        integer(100),
        integer(1000),
        integer(0),
        integer(1),
    ]
    .concat();
    let wait = [integer(1), integer(100), integer(1)].concat();
    let code = script_with_property_bits(
        &[
            (8, 0, false, &panel),
            (57, 0, false, &motion),
            (7, 0, false, &wait),
        ],
        &[(8, &[1, 6, 7])],
    );
    let exe = archive(&[(GAME_ENTRY, 1, &code)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    vm.capture_at(GAME_ENTRY, 0).unwrap();
    vm.enable_live_text();
    vm.step().unwrap();
    vm.step().unwrap();
    assert!(vm.events_blocked());
    vm.step().unwrap();
    vm.tick(500);
    assert_eq!(
        vm.scene()
            .layers()
            .iter()
            .find(|l| l.name == "actor")
            .unwrap()
            .bounds
            .x,
        50
    );
    assert!(vm.events_blocked());
    vm.tick(500);
    assert_eq!(
        vm.scene()
            .layers()
            .iter()
            .find(|l| l.name == "actor")
            .unwrap()
            .bounds
            .x,
        100
    );
    assert!(!vm.events_blocked());
    assert!(!vm.scene().contains("move"));
}

#[test]
fn live_do_event_yields_before_the_following_visual_change() {
    let panel = [text(b"frame"), integer(20), integer(20)].concat();
    let code = script_with_property_bits(
        &[
            (8, 0, false, &panel),
            (46, 0, false, &[]),
            (19, 0, false, &text(b"frame")),
        ],
        &[(8, &[1, 6, 7])],
    );
    let exe = archive(&[(GAME_ENTRY, 1, &code)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    vm.capture_at(GAME_ENTRY, 0).unwrap();
    vm.enable_live_text();
    vm.step().unwrap();
    assert_eq!(vm.step().unwrap(), Some(Event::Wait(0)));
    assert!(vm.spinning());
    assert!(
        vm.scene().contains("frame"),
        "host can paint before the next opcode removes it"
    );
    vm.step().unwrap();
    assert!(!vm.scene().contains("frame"));
}

#[test]
fn galex_decodes_reused_color_blocks_and_independent_alpha() {
    let mut gale = b"GaleX200".to_vec();
    compressed(&mut gale, br#"<Frames Width="2" Height="1" Bpp="24" BlockWidth="1" BlockHeight="1"><Frame Count="0" Count="1"><Layers><Layer AlphaOn="1"/></Layers></Frame></Frames>"#);
    let mut color = Vec::new();
    for value in [(-1i32) as u32, 0, (-2i32) as u32, 0] {
        word(&mut color, value);
    }
    color.extend_from_slice(&[13, 29, 71]);
    compressed(&mut gale, &color);
    let mut mask = Vec::new();
    for value in [(-1i32) as u32, 0, (-1i32) as u32, 0] {
        word(&mut mask, value);
    }
    mask.extend_from_slice(&[255, 32]);
    compressed(&mut gale, &mask);

    let image = gal::decode(&gale).unwrap();
    assert_eq!((image.width, image.height), (2, 1));
    assert_eq!(image.rgba, [71, 29, 13, 255, 71, 29, 13, 32]);
    assert!(gal::decode(&gale[..gale.len() - 1]).is_err());
}

#[test]
fn galex_resolves_indexed_color_blocks() {
    let mut gale = b"GaleX200".to_vec();
    compressed(&mut gale, br#"<Frames Width="2" Height="1" Bpp="8" BlockWidth="1" BlockHeight="1"><Frame><Layers><RGB>12345687ABCD</RGB><Layer/></Layers></Frame></Frames>"#);
    let mut color = Vec::new();
    for value in [(-1i32) as u32, 0, (-1i32) as u32, 0] {
        word(&mut color, value);
    }
    color.extend_from_slice(&[1, 0]);
    compressed(&mut gale, &color);
    assert_eq!(
        gal::decode(&gale).unwrap().rgba,
        [135, 171, 205, 255, 18, 52, 86, 255]
    );
}

fn compressed(out: &mut Vec<u8>, bytes: &[u8]) {
    let mut zip = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    zip.write_all(bytes).unwrap();
    string(out, &zip.finish().unwrap());
}

fn string(out: &mut Vec<u8>, value: &[u8]) {
    word(out, value.len() as u32);
    out.extend_from_slice(value);
}

fn archive(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
    let mut directory = b"vf".to_vec();
    word(&mut directory, 102);
    word(&mut directory, entries.len() as u32);
    let word_for = |word: u32| word.wrapping_mul(5).wrapping_add(0x75d6_ee39);
    let mut name_key = 0;
    for (name, _, _) in entries {
        let (name, _, had_errors) = encoding_rs::SHIFT_JIS.encode(name);
        assert!(!had_errors);
        word(&mut directory, name.len() as u32);
        for input in name.iter() {
            name_key = word_for(name_key);
            directory.push(input ^ name_key as u8);
        }
    }
    let mut offset = (directory.len() + 8 + entries.len() * 18) as u32;
    let mut offset_key = 0;
    for size in entries.iter().map(|entry| entry.2.len()).chain([0]) {
        offset_key = word_for(offset_key);
        word(&mut directory, offset ^ offset_key);
        // The xor stream for offset high words starts from the same seed.
        word(&mut directory, offset_key);
        offset += size as u32;
    }
    directory.extend(entries.iter().map(|entry| entry.1));
    directory.resize(directory.len() + entries.len() * 9, 0);
    let mut exe = b"MZ".to_vec();
    exe.resize(64, 0);
    exe.extend(directory);
    for (_, _, bytes) in entries {
        exe.extend_from_slice(bytes);
    }
    word(&mut exe, 64);
    exe.extend_from_slice(b"lv");
    exe
}

fn script(commands: &[(u8, u32, bool, &[u8])]) -> Vec<u8> {
    script_with_properties(commands, &[])
}

fn script_with_properties(
    commands: &[(u8, u32, bool, &[u8])],
    properties: &[(usize, u8)],
) -> Vec<u8> {
    let mut out = Vec::new();
    word(&mut out, 117);
    out.push(0);
    word(&mut out, 64);
    word(&mut out, 1);
    let mut property_table = [0; 64];
    for &(opcode, mask) in properties {
        property_table[opcode] = mask;
    }
    out.extend_from_slice(&property_table);
    word(&mut out, commands.len() as u32);
    for (tag, indent, muted, arguments) in commands {
        out.push(*tag);
        word(&mut out, *indent);
        out.extend_from_slice(&[u8::from(*muted), 0]);
        let line = if *tag == 6 { 10 } else { 20 };
        word(&mut out, line);
        out.extend_from_slice(arguments);
    }
    out
}

fn integer(value: u32) -> Vec<u8> {
    let mut out = Vec::new();
    word(&mut out, 1);
    out.push(1);
    string(&mut out, b"____arg");
    word(&mut out, 1);
    out.push(1);
    word(&mut out, value);
    out
}

fn text(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    word(&mut out, 1);
    out.push(1);
    string(&mut out, b"____arg");
    word(&mut out, 1);
    out.push(4);
    string(&mut out, value);
    out
}

#[test]
fn reads_index_at_exe_trailer_and_decodes_shuffled_entry() {
    let mut shuffled = Vec::new();
    word(&mut shuffled, 2);
    word(&mut shuffled, 0x1234);
    shuffled.extend_from_slice(b"efcdghabi");
    let exe = archive(&[
        ("素材\\日本語.dat", 2, &shuffled),
        ("plain.dat", 1, b"bytes"),
    ]);
    let mut resource = Archive::read_index(Cursor::new(exe.clone())).unwrap();
    assert_eq!(resource.version(), 102);
    assert_eq!(resource.entries().len(), 2);
    assert_eq!(resource.read("素材/日本語.dat").unwrap(), b"abcdefghi");
    assert_eq!(resource.read("plain.dat").unwrap(), b"bytes");
    assert!(resource.read("missing").is_err());
    assert!(Archive::read_index(Cursor::new(&exe[..exe.len() - 1])).is_err());
}

#[test]
fn traces_a_call_and_stops_at_the_requested_effect() {
    let mut call = Vec::new();
    string(&mut call, b"setup.lsb");
    word(&mut call, 1);
    string(&mut call, b"");
    call.extend(integer(1));
    word(&mut call, 0);
    let start = script(&[(5, 0, false, &call), (9, 0, false, &[])]);
    let called = script(&[(9, 0, false, &[]), (6, 0, false, &integer(1))]);
    assert!(Script::parse(&start[..start.len() - 2]).is_err());
    let exe = archive(&[(GAME_ENTRY, 1, &start), ("setup.lsb", 1, &called)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    assert_eq!(
        vm.step().unwrap(),
        Some(Event::Call("setup.lsb".into(), 1, 0))
    );
    assert_eq!(vm.step().unwrap(), Some(Event::Return));
    let blocked = vm.step().unwrap_err();
    assert_eq!(
        (blocked.page.as_str(), blocked.command),
        (GAME_ENTRY, "ImgNew")
    );
}

#[test]
fn constructs_message_inside_panel_and_deletes_its_subtree() {
    let mut self_width = Vec::new();
    word(&mut self_width, 1);
    self_width.push(0x0b);
    string(&mut self_width, b"____arg");
    word(&mut self_width, 2);
    self_width.extend_from_slice(&[2, 4]);
    string(&mut self_width, b"panel");
    self_width.push(1);
    word(&mut self_width, 5);

    let panel = [
        text(b"panel"),
        self_width,
        integer(20),
        integer(100),
        integer(80),
    ]
    .concat();
    let message = [
        text(b"message"),
        text(b"panel"),
        integer(10),
        integer(10),
        integer(100),
        integer(60),
    ]
    .concat();
    let format = [text(b"message"), text(b"standard")].concat();
    let start = script_with_properties(
        &[
            (8, 0, false, &panel),
            (10, 0, false, &message),
            (58, 0, false, &format),
            (19, 0, false, &text(b"panel")),
        ],
        &[(8, 0b0111_1001), (10, 0b0111_1011)],
    );
    let exe = archive(&[(GAME_ENTRY, 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    assert_eq!(
        vm.step().unwrap(),
        Some(Event::Created(Kind::Panel, "panel".into()))
    );
    assert_eq!(
        vm.step().unwrap(),
        Some(Event::Created(Kind::Message, "message".into()))
    );
    let layers = vm.scene().layers();
    assert_eq!(layers.len(), 2);
    assert_eq!(
        layers[0].bounds,
        Rect {
            x: 100,
            y: 20,
            width: 100,
            height: 80
        }
    );
    assert_eq!(
        layers[1].bounds,
        Rect {
            x: 110,
            y: 30,
            width: 100,
            height: 60
        }
    );
    assert_eq!(
        layers[1].clip,
        Rect {
            width: 90,
            ..layers[1].bounds
        }
    );
    vm.step().unwrap();
    assert_eq!(vm.scene().history_count(), 1);
    vm.step().unwrap();
    assert!(vm.scene().layers().is_empty());
    assert!(vm.scene().history_format("standard").is_some());
}

#[test]
fn skips_inactive_conditional_body_and_runs_else() {
    let start = script(&[
        (0, 0, false, &integer(0)),
        (8, 1, false, &[]),
        (2, 0, false, &[]),
        (9, 1, false, &[]),
    ]);
    let exe = archive(&[(GAME_ENTRY, 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    assert_eq!(vm.step().unwrap(), Some(Event::Advance));
    assert_eq!(vm.step().unwrap(), Some(Event::Advance));
    assert_eq!(vm.step().unwrap_err().command, "ImgNew");
}

#[test]
fn decodes_japanese_glyphs_and_distinguishes_control_codes() {
    let mut text = b"TpWord105".to_vec();
    for value in [0, 0, 0, 3] {
        word(&mut text, value);
    }
    let (encoded, _, _) = encoding_rs::SHIFT_JIS.encode("日");
    text.push(1);
    text.extend_from_slice(&[0; 12]);
    text.extend(encoded.iter().rev());
    text.extend_from_slice(&[0; 4]);
    text.extend_from_slice(&[3, 0, 0, 0, 0, 1]);
    text.extend_from_slice(&[6, 0, 0, 0, 0]);
    string(&mut text, b"wait");
    let parsed = NovelText::parse(&text).unwrap();
    assert_eq!(parsed.literal_text(), "日\n");
    assert_eq!(parsed.tokens[2], Token::Event("wait".into()));
    assert!(NovelText::parse(&text[..text.len() - 1]).is_err());
}

fn script_with_property_bits(
    commands: &[(u8, u32, bool, &[u8])],
    properties: &[(usize, &[usize])],
) -> Vec<u8> {
    let mut out = Vec::new();
    word(&mut out, 117);
    out.push(0);
    word(&mut out, 64);
    word(&mut out, 12);
    let mut property_table = [0u8; 64 * 12];
    for &(opcode, keys) in properties {
        for &key in keys {
            let bit = key - 1;
            property_table[opcode * 12 + bit / 8] |= 1 << (bit % 8);
        }
    }
    out.extend_from_slice(&property_table);
    word(&mut out, commands.len() as u32);
    for (tag, indent, muted, arguments) in commands {
        out.push(*tag);
        word(&mut out, *indent);
        out.extend_from_slice(&[u8::from(*muted), 0]);
        word(&mut out, 20);
        out.extend_from_slice(arguments);
    }
    out
}

fn expr_ops(ops: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    word(&mut out, ops.len() as u32);
    for op in ops {
        out.extend_from_slice(op);
    }
    out
}

fn op_assign(dst: &[u8], operand: &[u8]) -> Vec<u8> {
    let mut out = vec![1];
    string(&mut out, dst);
    word(&mut out, 1);
    out.extend_from_slice(operand);
    out
}

fn op_index(dst: &[u8], array: &[u8], index: &[u8]) -> Vec<u8> {
    let mut out = vec![0x0a];
    string(&mut out, dst);
    word(&mut out, 2);
    out.extend_from_slice(&operand_var(array));
    out.extend_from_slice(index);
    out
}

fn op_func(dst: &[u8], func: u8, operands: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![0x0b];
    string(&mut out, dst);
    word(&mut out, operands.len() as u32);
    out.push(func);
    for operand in operands {
        out.extend_from_slice(operand);
    }
    out
}

fn operand_var(name: &[u8]) -> Vec<u8> {
    let mut out = vec![0];
    string(&mut out, name);
    out
}

fn operand_int(value: i32) -> Vec<u8> {
    let mut out = vec![1];
    out.extend_from_slice(&value.to_le_bytes());
    out
}

fn operand_flag(value: u8) -> Vec<u8> {
    vec![3, value]
}

fn operand_text(value: &[u8]) -> Vec<u8> {
    let mut out = vec![4];
    string(&mut out, value);
    out
}

fn var_new(name: &[u8], kind: u8, scope: u8) -> Vec<u8> {
    let mut out = Vec::new();
    string(&mut out, name);
    out.push(kind);
    word(&mut out, 0);
    out.push(scope);
    out
}

#[test]
fn memo_new_and_sound_list_compo() {
    let memo = [
        text(b"memo"),
        integer(10),
        integer(20),
        integer(200),
        integer(80),
        text(b"hello"),
    ]
    .concat();
    let sound = [text(b"bgm"), text(b"theme.ogg")].concat();
    let list_sounds = expr_ops(&[&op_func(
        b"count",
        0x20,
        &[&operand_var(b"tracks"), &operand_int(17)],
    )]);
    let start = script_with_property_bits(
        &[
            (44, 0, false, &memo),
            (42, 0, false, &sound),
            (15, 0, false, &var_new(b"tracks", 4, 0)),
            (14, 0, false, &list_sounds),
            (19, 0, false, &text(b"bgm")),
            (14, 0, false, &list_sounds),
        ],
        &[(44, &[1, 4, 5, 6, 7, 51]), (42, &[1, 3])],
    );
    let exe = archive(&[(GAME_ENTRY, 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    vm.capture_at(GAME_ENTRY, 0).unwrap();

    assert_eq!(
        vm.step().unwrap(),
        Some(Event::Created(Kind::Memo, "memo".into()))
    );
    let layers = vm.scene().layers();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].kind, Kind::Memo);
    assert_eq!(layers[0].text, "hello");

    assert_eq!(vm.step().unwrap(), Some(Event::Advance)); // Sound
    assert_eq!(vm.step().unwrap(), Some(Event::Advance)); // VarNew
    assert_eq!(vm.step().unwrap(), Some(Event::Advance)); // ListCompo before ObjDel
    assert_eq!(vm.variable_debug("count").as_deref(), Some("Integer(1)"));
    assert_eq!(
        vm.variable_debug("tracks").as_deref(),
        Some("Array([Text(\"bgm\")])")
    );

    assert_eq!(vm.step().unwrap(), Some(Event::Advance)); // ObjDel "bgm"
    assert_eq!(vm.step().unwrap(), Some(Event::Advance)); // ListCompo after ObjDel
    assert_eq!(vm.variable_debug("count").as_deref(), Some("Integer(0)"));
}

#[test]
fn liveparser_string_array_and_table_info_functions() {
    let create_temp = expr_ops(&[&op_func(
        b"____arg",
        0x57,
        &[&operand_text(b"temp"), &operand_flag(0)],
    )]);
    let create_keep = expr_ops(&[&op_func(
        b"____arg",
        0x57,
        &[&operand_text(b"keep"), &operand_flag(1)],
    )]);
    let table_info = expr_ops(&[
        &op_func(
            b"____0",
            0xa0,
            &[&operand_int(1), &operand_var(b"nm"), &operand_var(b"st")],
        ),
        &op_assign(b"____arg", &operand_var(b"____0")),
    ]);
    let upper_ext = expr_ops(&[
        &op_func(b"____0", 0x4d, &[&operand_text(b"dir\\clip.gal")]),
        &op_func(b"ext", 0x4a, &[&operand_var(b"____0")]),
    ]);
    let split = expr_ops(&[&op_func(
        b"____arg",
        0x1d,
        &[
            &operand_text(b"a,b"),
            &operand_var(b"items"),
            &operand_text(b","),
        ],
    )]);
    let join = expr_ops(&[&op_func(
        b"joined",
        0x1c,
        &[&operand_var(b"items"), &operand_text(b"|")],
    )]);
    let start = script(&[
        (15, 0, false, &var_new(b"nm", 4, 0)),
        (15, 0, false, &var_new(b"st", 3, 0)),
        (15, 0, false, &var_new(b"items", 4, 0)),
        (14, 0, false, &create_temp),
        (14, 0, false, &create_keep),
        (0, 0, false, &table_info),
        (14, 1, false, &upper_ext),
        (14, 0, false, &split),
        (14, 0, false, &join),
    ]);
    let exe = archive(&[(GAME_ENTRY, 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    while vm.step().unwrap().is_some() {}
    assert_eq!(vm.variable_debug("nm").as_deref(), Some("Text(\"keep\")"));
    assert_eq!(vm.variable_debug("st").as_deref(), Some("Flag(1)"));
    assert_eq!(vm.variable_debug("ext").as_deref(), Some("Text(\".GAL\")"));
    assert_eq!(
        vm.variable_debug("joined").as_deref(),
        Some("Text(\"a|b\")")
    );
}

#[test]
fn conditional_wait_parks_and_resumes_across_nested_handler() {
    let mut lbl_open = Vec::new();
    string(&mut lbl_open, b"open");
    let mut lbl_helper = Vec::new();
    string(&mut lbl_helper, b"helper");
    let mut lbl_dismiss = Vec::new();
    string(&mut lbl_dismiss, b"dismiss");

    let mut call_helper = Vec::new();
    string(&mut call_helper, b"");
    word(&mut call_helper, 7);
    string(&mut call_helper, b"");
    call_helper.extend(integer(1));
    word(&mut call_helper, 0);

    let wait_forever = [integer(1), integer(0), integer(0)].concat();
    let wait_500 = [integer(1), integer(500), integer(0)].concat();
    let wait_shield = [
        expr_ops(&[&op_func(b"____arg", 0x13, &[&operand_text(b"shield")])]),
        integer(0),
        integer(0),
    ]
    .concat();
    let shield_box = [text(b"shield"), integer(10), integer(10)].concat();
    let set_done = expr_ops(&[&op_assign(b"done", &operand_int(1))]);
    let set_idle_bug = expr_ops(&[&op_assign(b"idle_ran", &operand_int(1))]);

    let start = script_with_property_bits(
        &[
            // 0..2: idle main flow (Wait advances to index 1, which must not run on handler exit)
            (7, 0, false, &wait_forever),
            (14, 0, false, &set_idle_bug),
            // 2..7: outer event handler "open" -> creates shield, calls helper, sets done, exits
            (3, 0, false, &lbl_open),
            (8, 0, false, &shield_box),
            (5, 0, false, &call_helper),
            (14, 0, false, &set_done),
            (6, 0, false, &integer(1)),
            // 7..10: helper -> conditional Wait(Exists("shield"), 0, false) then Exit
            (3, 0, false, &lbl_helper),
            (7, 0, false, &wait_shield),
            (6, 0, false, &integer(1)),
            // 10..14: inner event handler "dismiss" -> Wait(500), deletes shield, exits
            (3, 0, false, &lbl_dismiss),
            (7, 0, false, &wait_500),
            (19, 0, false, &text(b"shield")),
            (6, 0, false, &integer(1)),
        ],
        &[(8, &[1, 6, 7])],
    );
    let exe = archive(&[(GAME_ENTRY, 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    vm.capture_at(GAME_ENTRY, 0).unwrap();

    // Main flow hits idle Wait(1, 0, 0).
    assert_eq!(vm.step().unwrap(), Some(Event::Wait(0)));
    assert!(!vm.spinning());

    // Dispatch outer event handler "open"; it parks in helper's conditional Wait.
    vm.dispatch(&format!("{GAME_ENTRY}:open"), "btn").unwrap();
    let outer_base = vm.call_depth();
    assert_eq!(outer_base, 1);
    loop {
        if vm.step().unwrap() == Some(Event::Wait(0)) {
            break;
        }
    }
    assert!(vm.spinning());
    assert_eq!(vm.event_base_depth(), outer_base);

    // Dispatch inner click handler "dismiss"; its Wait(500) must not clear helper's spinning flag.
    vm.dispatch(&format!("{GAME_ENTRY}:dismiss"), "shield")
        .unwrap();
    let mut base = vm.call_depth();
    assert_eq!(base, 3);
    loop {
        match vm.step().unwrap() {
            Some(Event::Return) if vm.call_depth() < base && vm.spinning() => {
                base = vm.event_base_depth();
                assert_eq!(base, outer_base);
            }
            Some(Event::Return) if vm.call_depth() < base => break,
            Some(_) => {}
            None => panic!("unexpected script end"),
        }
    }
    assert!(!vm.spinning());
    assert_eq!(vm.variable_debug("done").as_deref(), Some("Integer(1)"));
    assert_eq!(vm.variable_debug("idle_ran"), None);
}

#[test]
fn menu_lifecycle_bare_handlers_call_result_and_slider() {
    let menu_props = [
        text(b"choice"),
        integer(10),
        integer(20),
        text(b"First\r\nSecond"),
        integer(1),
        text(b"on_select.lsb"),
        text(b"before.lsb"),
    ]
    .concat();
    let keep_menu_props = [
        text(b"manual"),
        integer(10),
        integer(20),
        text(b"Only"),
        integer(0),
        text(b""),
        text(b""),
    ]
    .concat();
    let slider_props = [text(b"seek"), integer(100), integer(12)].concat();

    let mut get_w = text(b"choice");
    get_w.extend(integer(90)); // MENU_WIDTH (0x5b = 91, 0-based = 90)
    string(&mut get_w, b"mw");
    let mut get_h = text(b"choice");
    get_h.extend(integer(91)); // MENU_HEIGHT (0x5c = 92, 0-based = 91)
    string(&mut get_h, b"mh");

    let mut call_helper = Vec::new();
    string(&mut call_helper, b"helper.lsb");
    word(&mut call_helper, 0);
    string(&mut call_helper, b"call_ret");
    call_helper.extend(integer(1));
    word(&mut call_helper, 2);
    call_helper.extend(text(b"x"));
    call_helper.extend(text(b"y"));

    let main_script = script_with_property_bits(
        &[
            (25, 0, false, &menu_props),
            (17, 0, false, &get_w),
            (17, 0, false, &get_h),
            (25, 0, false, &keep_menu_props),
            (26, 0, false, &text(b"manual")),
            (51, 0, false, &slider_props),
            (5, 0, false, &call_helper),
        ],
        &[(25, &[1, 4, 5, 51, 72, 73, 75]), (51, &[1, 6, 7])],
    );
    // before.lsb reads lowercase $@sender to verify case-insensitive built-ins.
    let before_script = script(&[
        (
            14,
            0,
            false,
            &expr_ops(&[&op_assign(b"opened_by", &operand_var(b"@sender"))]),
        ),
        (6, 0, false, &integer(1)),
    ]);
    let select_script = script(&[
        (
            14,
            0,
            false,
            &expr_ops(&[&op_assign(b"selected_by", &operand_var(b"@Sender"))]),
        ),
        (6, 0, false, &integer(1)),
    ]);
    // helper.lsb inspects GetArraySize($@ParamStr) and returns 42 via @Result.
    let helper_script = script(&[
        (
            14,
            0,
            false,
            &expr_ops(&[&op_func(b"argc", 0x04, &[&operand_var(b"@ParamStr")])]),
        ),
        (
            14,
            0,
            false,
            &expr_ops(&[&op_assign(b"@Result", &operand_int(42))]),
        ),
        (6, 0, false, &integer(1)),
    ]);

    let exe = archive(&[
        (GAME_ENTRY, 1, &main_script),
        ("before.lsb", 1, &before_script),
        ("on_select.lsb", 1, &select_script),
        ("helper.lsb", 1, &helper_script),
    ]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    vm.capture_at(GAME_ENTRY, 0).unwrap();
    while vm.step().unwrap().is_some() {}

    assert_eq!(
        vm.variable_debug("opened_by").as_deref(),
        Some("Text(\"choice\")")
    );
    assert_eq!(vm.variable_debug("argc").as_deref(), Some("Integer(2)"));
    assert_eq!(
        vm.variable_debug("call_ret").as_deref(),
        Some("Integer(42)")
    );
    assert!(
        vm.variable_debug("mw").unwrap().starts_with("Integer(")
            && vm.variable_debug("mw").as_deref() != Some("Integer(0)")
    );
    assert!(
        vm.variable_debug("mh").unwrap().starts_with("Integer(")
            && vm.variable_debug("mh").as_deref() != Some("Integer(0)")
    );
    let layers = vm.scene().layers();
    assert!(
        layers
            .iter()
            .any(|l| l.name == "seek" && l.kind == Kind::Slider)
    );
    assert!(!layers.iter().any(|l| l.name == "manual"));
    let menu_items: Vec<_> = layers
        .iter()
        .filter(|l| l.name == "choice" && l.menu_item.is_some())
        .map(|l| (l.menu_item.unwrap(), l.text))
        .collect();
    assert_eq!(menu_items, [(0, "First"), (1, "Second")]);

    vm.dispatch_menu_select("on_select.lsb", "choice", 1)
        .unwrap();
    while vm.step().unwrap().is_some() {}
    assert_eq!(
        vm.variable_debug("selected_by").as_deref(),
        Some("Text(\"choice\")")
    );
    assert!(
        !vm.scene().layers().iter().any(|l| l.name == "choice"),
        "AUTO_CLOSE menu should be deleted when ON_SELECT returns"
    );
}

#[test]
fn text_clr_empty_and_extended_liveparser_functions() {
    let mut empty_expr = Vec::new();
    word(&mut empty_expr, 0);
    let msg_props = [
        text(b"box1"),
        integer(200),
        integer(60),
        text(b"hello world"),
    ]
    .concat();

    let copy_op = expr_ops(&[&op_func(
        b"v_copy",
        0x07,
        &[&operand_text(b"abcdef"), &operand_int(2), &operand_int(3)],
    )]);
    let del_op = expr_ops(&[
        &op_assign(b"v_del", &operand_text(b"abcdef")),
        &op_func(
            b"____arg",
            0x09,
            &[&operand_var(b"v_del"), &operand_int(2), &operand_int(2)],
        ),
    ]);
    let rep_op = expr_ops(&[&op_func(
        b"v_rep",
        0x53,
        &[
            &operand_text(b"Foo foo"),
            &operand_text(b"foo"),
            &operand_text(b"bar"),
            &operand_flag(1),
            &operand_flag(1),
        ],
    )]);
    let min_op = expr_ops(&[&op_func(
        b"v_min",
        0x7e,
        &[&operand_int(9), &operand_int(3)],
    )]);
    let delim_op = expr_ops(&[&op_func(
        b"v_delim",
        0x85,
        &[&operand_text(b","), &operand_text(b"item")],
    )]);
    let split_op = expr_ops(&[&op_func(
        b"____arg",
        0x1d,
        &[
            &operand_text(b"a,,b,"),
            &operand_var(b"arr"),
            &operand_text(b","),
        ],
    )]);
    let delempty_op = expr_ops(&[&op_func(b"____arg", 0xa5, &[&operand_var(b"arr")])]);
    let join_op = expr_ops(&[&op_func(
        b"v_joined",
        0x1c,
        &[&operand_var(b"arr"), &operand_text(b"/")],
    )]);
    let db_create = expr_ops(&[&op_func(
        b"____arg",
        0x57,
        &[&operand_text(b"t"), &operand_flag(0)],
    )]);
    let db_field_k = expr_ops(&[&op_func(
        b"____arg",
        0x59,
        &[&operand_text(b"k"), &operand_int(4), &operand_text(b"")],
    )]);
    let db_field_n = expr_ops(&[&op_func(
        b"____arg",
        0x59,
        &[&operand_text(b"n"), &operand_int(1), &operand_text(b"42")],
    )]);
    let db_add = expr_ops(&[&op_func(b"____arg", 0x5b, &[])]);
    let db_set = expr_ops(&[&op_func(
        b"____arg",
        0x5e,
        &[&operand_text(b"k"), &operand_int(7)],
    )]);
    let db_int = expr_ops(&[&op_func(
        b"v_dbint",
        0x6c,
        &[
            &operand_text(b"t"),
            &operand_text(b"k"),
            &operand_text(b"7"),
            &operand_flag(0),
            &operand_flag(0),
            &operand_text(b"n"),
            &operand_int(-1),
        ],
    )]);
    // DBDirectStr with a numeric fallback must stringify the fallback rather than erroring.
    let db_str_fallback = expr_ops(&[&op_func(
        b"v_dbstr",
        0x72,
        &[
            &operand_text(b"t"),
            &operand_text(b"k"),
            &operand_text(b"missing"),
            &operand_flag(0),
            &operand_flag(0),
            &operand_text(b"n"),
            &operand_int(1000),
        ],
    )]);
    let db_del = expr_ops(&[&op_func(b"____arg", 0x5c, &[])]);
    let db_cnt = expr_ops(&[&op_func(b"v_dbcnt", 0x65, &[])]);

    let start = script_with_property_bits(
        &[
            (10, 0, false, &msg_props),
            (28, 0, false, &empty_expr),
            (15, 0, false, &var_new(b"arr", 4, 0)),
            (14, 0, false, &copy_op),
            (14, 0, false, &del_op),
            (14, 0, false, &rep_op),
            (14, 0, false, &min_op),
            (14, 0, false, &delim_op),
            (14, 0, false, &split_op),
            (14, 0, false, &delempty_op),
            (14, 0, false, &join_op),
            (14, 0, false, &db_create),
            (14, 0, false, &db_field_k),
            (14, 0, false, &db_field_n),
            (14, 0, false, &db_add),
            (14, 0, false, &db_set),
            (14, 0, false, &db_int),
            (14, 0, false, &db_str_fallback),
            (14, 0, false, &db_del),
            (14, 0, false, &db_cnt),
        ],
        &[(10, &[1, 6, 7, 51])],
    );
    let exe = archive(&[(GAME_ENTRY, 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), GAME_ENTRY).unwrap();
    vm.capture_at(GAME_ENTRY, 0).unwrap();
    while vm.step().unwrap().is_some() {}

    assert_eq!(vm.scene().layers()[0].text, "");
    assert_eq!(
        vm.variable_debug("v_copy").as_deref(),
        Some("Text(\"bcd\")")
    );
    assert_eq!(
        vm.variable_debug("v_del").as_deref(),
        Some("Text(\"adef\")")
    );
    assert_eq!(
        vm.variable_debug("v_rep").as_deref(),
        Some("Text(\"bar bar\")")
    );
    assert_eq!(vm.variable_debug("v_min").as_deref(), Some("Integer(3)"));
    assert_eq!(
        vm.variable_debug("v_delim").as_deref(),
        Some("Text(\"item,\")")
    );
    assert_eq!(
        vm.variable_debug("v_joined").as_deref(),
        Some("Text(\"a/b\")")
    );
    assert_eq!(vm.variable_debug("v_dbint").as_deref(), Some("Integer(42)"));
    assert_eq!(
        vm.variable_debug("v_dbstr").as_deref(),
        Some("Text(\"1000\")")
    );
    assert_eq!(vm.variable_debug("v_dbcnt").as_deref(), Some("Integer(0)"));
}

fn novel_two_pages_with_lock() -> Vec<u8> {
    let mut out = b"TpWord105".to_vec();
    for value in [0, 0, 0, 6] {
        word(&mut out, value);
    }
    // Event("LOCK")
    out.extend_from_slice(&[6, 0, 0, 0, 0]);
    string(&mut out, b"LOCK");
    // 'A'
    out.push(1);
    out.extend_from_slice(&[0; 12]);
    out.extend_from_slice(&[b'A', 0]);
    out.extend_from_slice(&[0; 4]);
    // Page break (Break(1))
    out.extend_from_slice(&[3, 0, 0, 0, 0, 1]);
    // Event("UNLOCK")
    out.extend_from_slice(&[6, 0, 0, 0, 0]);
    string(&mut out, b"UNLOCK");
    // 'B'
    out.push(1);
    out.extend_from_slice(&[0; 12]);
    out.extend_from_slice(&[b'B', 0]);
    out.extend_from_slice(&[0; 4]);
    // Page break (Break(1))
    out.extend_from_slice(&[3, 0, 0, 0, 0, 1]);
    out
}

#[test]
#[ignore = "requires HAZAMA_EXE for Shigatsu Youka 2.0.0.4"]
fn shigatsu_fixed_slot_commands_round_trip_after_restart() -> Result<(), Box<dyn std::error::Error>>
{
    let exe = std::path::PathBuf::from(std::env::var_os("HAZAMA_EXE").ok_or("HAZAMA_EXE")?);
    let scratch = std::env::temp_dir().join(format!(
        "hazama-script-slots-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&scratch)?;
    let boot = || -> Result<_, Box<dyn std::error::Error>> {
        let (mut vm, _) = Vm::boot_project(Archive::open(&exe)?)?;
        vm.set_save_dir(scratch.join("hazama-save"));
        for _ in 0..10_000 {
            if vm.step()? == Some(Event::Jump("0000001C.lsb".into(), 0)) {
                vm.enable_live_text();
                return Ok(vm);
            }
        }
        Err("project startup did not reach 0000001C".into())
    };
    // Both slot 50 callers must return to their own label. Run actual
    // commands in isolation, without claiming coverage of the surrounding UI.
    let mut vm = boot()?;
    for (script, pc, slot, resume) in [
        ("0000001C", 4331, 50, 4379),
        ("0000001C", 4609, 10, 4626),
        ("00001FBE", 379, 50, 343),
        ("0000227A", 169, 1, 211),
        ("0000227A", 173, 2, 211),
        ("0000227A", 177, 3, 211),
        ("0000227A", 181, 4, 211),
        ("00002369", 9, 150, 10),
    ] {
        let page = format!("{script}.lsb");
        vm.capture_at(&page, pc)?;
        assert_eq!(vm.step()?, Some(Event::Advance));
        assert_eq!(vm.step()?, Some(Event::Wait(1)));
        vm.tick(1);
        assert_eq!(vm.load_game_slot(slot)?, Event::Reset(page.clone(), resume));
        vm = boot()?;
        assert_eq!(vm.load_game_slot(slot)?, Event::Reset(page, resume));
    }
    for (script, pc, expected, resume) in [
        ("0000001C", 4622, "0000001C", 4626),
        ("000000F2", 276, "0000001C", 4626),
        ("0000001E", 1215, "00001FBE", 343),
        ("0000001E", 2295, "00001FBE", 343),
        ("00001878", 380, "00001FBE", 343),
        ("00001878", 1743, "00001FBE", 343),
        ("00002496", 184, "00001FBE", 343),
        ("00002496", 797, "00001FBE", 343),
        ("0000227A", 364, "0000227A", 211),
        ("0000227A", 366, "0000227A", 211),
        ("0000227A", 368, "0000227A", 211),
        ("0000227A", 370, "0000227A", 211),
    ] {
        vm.capture_at(&format!("{script}.lsb"), pc)?;
        assert_eq!(
            vm.step()?,
            Some(Event::Reset(format!("{expected}.lsb"), resume))
        );
    }
    std::fs::remove_dir_all(scratch)?;
    Ok(())
}

#[test]
#[ignore = "requires HAZAMA_EXE and HAZAMA_LEGACY_SLOTS containing 0.6.17 slots 2, 4 and 150"]
fn shigatsu_reads_legacy_port_slots() -> Result<(), Box<dyn std::error::Error>> {
    let exe = std::path::PathBuf::from(std::env::var_os("HAZAMA_EXE").ok_or("HAZAMA_EXE")?);
    let source = std::path::PathBuf::from(
        std::env::var_os("HAZAMA_LEGACY_SLOTS").ok_or("HAZAMA_LEGACY_SLOTS")?,
    );
    let scratch = std::env::temp_dir().join(format!(
        "hazama-legacy-slots-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let dir = scratch.join("hazama-save");
    std::fs::create_dir(&scratch)?;
    std::fs::create_dir(&dir)?;
    // Keep the original save-path.txt out of the search path. A newer
    // original save would otherwise mask the port slot being tested.
    for (slot, page, pc, first) in [
        (2, "0000227A.lsb", 211, Event::Advance),
        (4, "0000227A.lsb", 211, Event::Advance),
        (150, "00002369.lsb", 10, Event::Wait(1)),
    ] {
        let name = format!("slot{slot}.dat");
        std::fs::copy(source.join(&name), dir.join(&name))?;
        let (mut vm, _) = Vm::boot_project(Archive::open(&exe)?)?;
        vm.set_save_dir(dir.clone());
        vm.capture_at(page, 0)?;
        vm.enable_live_text();
        assert_eq!(vm.load_game_slot(slot)?, Event::Reset(page.into(), pc));
        assert_eq!(vm.step()?, Some(first));
        assert_eq!(
            std::fs::read(dir.join(&name))?,
            std::fs::read(source.join(name))?
        );
    }
    std::fs::remove_dir_all(scratch)?;
    Ok(())
}

#[test]
fn game_save_load_and_mid_dialogue_dispatch_preserve_text_playback() {
    let msg_props = [text(b"msg"), integer(200), integer(60)].concat();
    let novel = novel_two_pages_with_lock();
    let mut text_ins = Vec::new();
    word(&mut text_ins, novel.len() as u32);
    text_ins.extend_from_slice(&novel);
    text_ins.extend(text(b"msg"));
    text_ins.extend(integer(0));
    text_ins.extend(integer(0));
    text_ins.extend(integer(0));

    let mut lbl_save = Vec::new();
    string(&mut lbl_save, b"do_save");
    let mut lbl_load = Vec::new();
    string(&mut lbl_load, b"do_load");
    let mut lbl_resumed = Vec::new();
    string(&mut lbl_resumed, b"resumed");

    let mut game_save = integer(1);
    string(&mut game_save, b"main.lsb");
    word(&mut game_save, 10); // resume at label "resumed"
    game_save.extend(text(b"Slot 1 caption"));

    let start = script_with_property_bits(
        &[
            // 0..5: setup msg, x=10, play 2-page text, then x=99, then Wait(0)
            (10, 0, false, &msg_props),
            (
                14,
                0,
                false,
                &expr_ops(&[&op_assign(b"x", &operand_int(10))]),
            ),
            (20, 0, false, &text_ins),
            (
                14,
                0,
                false,
                &expr_ops(&[&op_assign(b"x", &operand_int(99))]),
            ),
            (7, 0, false, &[integer(1), integer(0), integer(0)].concat()),
            // 5..8: do_save event handler
            (3, 0, false, &lbl_save),
            (38, 0, false, &game_save),
            (6, 0, false, &integer(1)),
            // 8..10: do_load event handler
            (3, 0, false, &lbl_load),
            (39, 0, false, &integer(1)),
            // 10..12: resumed target after GameLoad
            (3, 0, false, &lbl_resumed),
            (
                14,
                0,
                false,
                &expr_ops(&[&op_assign(b"loaded_flag", &operand_int(1))]),
            ),
        ],
        &[(10, &[1, 6, 7])],
    );

    let exe = archive(&[("main.lsb", 1, &start)]);
    let dir = std::env::temp_dir().join(format!(
        "hazama-page-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let boot = || {
        let mut vm = Vm::boot(
            Archive::read_index(Cursor::new(exe.clone())).unwrap(),
            "main.lsb",
        )
        .unwrap();
        vm.set_save_dir(dir.clone());
        vm.capture_at("main.lsb", 0).unwrap();
        vm
    };
    let mut vm = boot();

    // Advance to page 1 ("A")
    loop {
        if vm.step().unwrap() == Some(Event::Page) {
            break;
        }
    }
    assert_eq!(vm.scene().layers()[0].text, "A");

    let saved_cursor = vm.text_cursor().unwrap();
    // Dispatch save handler while paused mid-dialogue: must run GameSave, NOT advance to "B".
    vm.dispatch("main.lsb:do_save", "save_btn").unwrap();
    loop {
        let ev = vm.step().unwrap();
        assert_ne!(
            ev,
            Some(Event::Page),
            "dispatch must not advance caller text"
        );
        if ev == Some(Event::Return) {
            break;
        }
    }
    assert_eq!(vm.scene().layers()[0].text, "A");

    // Resume caller: now delivers page 2 ("B") and sets x = 99.
    assert_eq!(vm.step().unwrap(), Some(Event::Page));
    assert_eq!(vm.scene().layers()[0].text, "B");
    loop {
        if vm.step().unwrap() == Some(Event::Wait(0)) {
            break;
        }
    }
    assert_eq!(vm.variable_debug("x").as_deref(), Some("Integer(99)"));

    // GameLoad must yield the existing page once before the next reader input.
    vm.dispatch("main.lsb:do_load", "load_btn").unwrap();
    let mut restarted = boot();
    restarted.load_game_slot(1).unwrap();
    for mut loaded in [vm, restarted] {
        for _ in 0..20 {
            if loaded.step().unwrap() == Some(Event::Return) {
                break;
            }
        }
        assert_eq!(loaded.variable_debug("x").as_deref(), Some("Integer(10)"));
        assert_eq!(
            loaded.variable_debug("loaded_flag").as_deref(),
            Some("Integer(1)")
        );
        assert_eq!(loaded.step().unwrap(), Some(Event::Page));
        assert_eq!(loaded.text_cursor(), Some(saved_cursor));
        assert_eq!(loaded.scene().layers()[0].text, "A");
        assert_eq!(loaded.step().unwrap(), Some(Event::Page));
        assert_eq!(loaded.scene().layers()[0].text, "B");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn button_event_bitmask_edit_eval_and_new_runtime_primitives() {
    let mut empty_expr = Vec::new();
    word(&mut empty_expr, 0);

    // Button with ON_EVENT (0x22 = 34) and IGNORE_MOUSE (0x51 = 81) = 4 (right-click only)
    let btn_props = [
        text(b"ok_btn"),
        integer(100),
        integer(30),
        text(b"main.lsb:on_ok"),
        integer(4),
    ]
    .concat();
    let edit_props = [text(b"edit0"), integer(120), integer(24)].concat();
    // BoxNew with integer name 1
    let int_box_props = [integer(1), integer(40), integer(20)].concat();

    let mut lbl_ok = Vec::new();
    string(&mut lbl_ok, b"on_ok");
    let eval_op = expr_ops(&[
        &op_assign(b"i", &operand_int(0)),
        &op_func(
            b"____arg",
            0x88,
            &[&operand_text(b"picked = GetProp(\"edit\"++i,50)")],
        ),
    ]);

    let jinsert_op = expr_ops(&[&op_func(
        b"v_ins",
        0x0c,
        &[&operand_text(b"ac"), &operand_text(b"b"), &operand_int(2)],
    )]);
    let hypot_op = expr_ops(&[&op_func(
        b"v_hyp",
        0x2e,
        &[&operand_int(3), &operand_int(4)],
    )]);
    let cap_and_exists = expr_ops(&[
        &op_func(b"____0", 0x89, &[&operand_text(b"shot.gal")]),
        &op_func(b"v_exists", 0x47, &[&operand_text(b"shot.gal")]),
    ]);
    let push_pop_ops = expr_ops(&[
        &op_assign(b"keep", &operand_int(7)),
        &op_func(b"____0", 0x9b, &[&operand_text(b"keep")]),
        &op_assign(b"keep", &operand_int(99)),
        &op_func(b"____1", 0x9c, &[]),
    ]);
    let builtins_op = expr_ops(&[
        &op_assign(b"v_pi", &operand_var(b"@pi")),
        &op_assign(b"v_year", &operand_var(b"@year")),
        &op_assign(b"v_mx", &operand_var(b"@MouseX")),
        &op_assign(b"v_my", &operand_var(b"@MouseY")),
    ]);
    let mut set_int_box = integer(1);
    set_int_box.extend(integer(5)); // WIDTH (1-based 6 -> 0-based 5)
    set_int_box.extend(integer(77));
    let mut get_int_box = integer(1);
    get_int_box.extend(integer(5));
    string(&mut get_int_box, b"box_w");

    let start = script_with_property_bits(
        &[
            (30, 0, false, &btn_props),    // Button
            (43, 0, false, &edit_props),   // EditNew
            (8, 0, false, &int_box_props), // BoxNew with integer name 1
            (18, 0, false, &set_int_box),  // SetProp(1, 5, 77)
            (17, 0, false, &get_int_box),  // GetProp(1, 5, "box_w")
            (19, 0, false, &empty_expr),   // ObjDel () -> no-op
            (46, 0, false, &[]),           // DoEvent -> no-op
            // Orphaned Elseif (no prior If): runs body when true
            (1, 0, false, &integer(1)),
            (
                14,
                1,
                false,
                &expr_ops(&[&op_assign(b"orphan_elseif", &operand_int(1))]),
            ),
            // Orphaned Else at indent 0 after branch closes: skipped
            (14, 0, false, &jinsert_op),
            (2, 0, false, &[]),
            (
                14,
                1,
                false,
                &expr_ops(&[&op_assign(b"orphan_else", &operand_int(1))]),
            ),
            (14, 0, false, &hypot_op),
            (14, 0, false, &cap_and_exists),
            (14, 0, false, &push_pop_ops),
            (14, 0, false, &builtins_op),
            (7, 0, false, &[integer(1), integer(0), integer(0)].concat()),
            (3, 0, false, &lbl_ok),
            (14, 0, false, &eval_op),
            (6, 0, false, &integer(1)),
        ],
        &[(30, &[1, 6, 7, 34, 81]), (43, &[1, 6, 7]), (8, &[1, 6, 7])],
    );

    let exe = archive(&[("main.lsb", 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), "main.lsb").unwrap();
    vm.capture_at("main.lsb", 0).unwrap();
    vm.set_mouse(321, 123);
    loop {
        if vm.step().unwrap() == Some(Event::Wait(0)) {
            break;
        }
    }

    let handler = {
        let layers = vm.scene().layers();
        let btn = layers.iter().find(|l| l.name == "ok_btn").unwrap();
        assert_eq!(btn.kind, Kind::Button);
        assert_eq!(btn.on_click, "main.lsb:on_ok");
        assert!(
            btn.accepts_click,
            "IGNORE_MOUSE=4 must still allow left clicks"
        );
        btn.on_click.to_owned()
    };

    vm.set_component_text("edit0", "Alice".into()).unwrap();
    vm.dispatch(&handler, "ok_btn").unwrap();
    loop {
        if vm.step().unwrap() == Some(Event::Return) {
            break;
        }
    }

    assert_eq!(
        vm.variable_debug("picked").as_deref(),
        Some("Text(\"Alice\")")
    );
    assert_eq!(vm.variable_debug("box_w").as_deref(), Some("Integer(77)"));
    assert_eq!(
        vm.variable_debug("orphan_elseif").as_deref(),
        Some("Integer(1)")
    );
    assert_eq!(vm.variable_debug("orphan_else"), None);
    assert_eq!(vm.variable_debug("v_ins").as_deref(), Some("Text(\"abc\")"));
    assert_eq!(vm.variable_debug("v_hyp").as_deref(), Some("Real(5.0)"));
    assert_eq!(vm.variable_debug("v_exists").as_deref(), Some("Flag(1)"));
    assert_eq!(vm.variable_debug("keep").as_deref(), Some("Integer(7)"));
    assert!(
        vm.variable_debug("v_pi")
            .unwrap()
            .starts_with("Real(3.14159")
    );
    assert!(
        vm.variable_debug("v_year")
            .unwrap()
            .starts_with("Integer(20")
    );
    assert_eq!(vm.variable_debug("v_mx").as_deref(), Some("Integer(321)"));
    assert_eq!(vm.variable_debug("v_my").as_deref(), Some("Integer(123)"));
}

#[test]
fn missing_image_leaves_empty_component_and_input_state_reaches_script() {
    // ImgNew with a missing archive asset must leave an empty 0x0 image (tutorial thumbnails
    // check WIDTH == 0 to delete their frame), and @LPush/@RPush/@KeyPush reflect live inputs.
    let img_props = [text(b"thumb"), text(b"missing/thumb.gal")].concat();
    let mut get_w = text(b"thumb");
    get_w.extend(integer(5)); // WIDTH (1-based 6 -> 0-based 5)
    string(&mut get_w, b"thumb_w");
    let mut set_missing = text(b"thumb");
    set_missing.extend(integer(2)); // SOURCE (1-based 3 -> 0-based 2)
    set_missing.extend(text(b"missing/other.gal"));
    let read_inputs = expr_ops(&[
        &op_assign(b"lp", &operand_var(b"@LPush")),
        &op_assign(b"rp", &operand_var(b"@RPush")),
        &op_index(b"kp_space", b"@KeyPush", &operand_int(32)),
        &op_index(b"kp_esc", b"@KeyPush", &operand_int(27)),
    ]);
    let start = script_with_property_bits(
        &[
            (9, 0, false, &img_props),    // ImgNew
            (17, 0, false, &get_w),       // GetProp("thumb", 5, "thumb_w")
            (18, 0, false, &set_missing), // SetProp("thumb", 2, "missing/other.gal")
            (14, 0, false, &read_inputs), // Calc
        ],
        &[(9, &[1, 3])],
    );
    let exe = archive(&[("main.lsb", 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), "main.lsb").unwrap();
    vm.capture_at("main.lsb", 0).unwrap();
    vm.set_mouse_button(true, true);
    vm.set_mouse_button(false, false);
    vm.set_key(32, true);
    while vm.step().unwrap().is_some() {}

    assert_eq!(vm.variable_debug("thumb_w").as_deref(), Some("Integer(0)"));
    assert_eq!(vm.variable_debug("lp").as_deref(), Some("Flag(1)"));
    assert_eq!(vm.variable_debug("rp").as_deref(), Some("Flag(0)"));
    assert_eq!(vm.variable_debug("kp_space").as_deref(), Some("Flag(1)"));
    assert_eq!(vm.variable_debug("kp_esc").as_deref(), Some("Flag(0)"));

    vm.clear_inputs();
    vm.capture_at("main.lsb", 3).unwrap();
    while vm.step().unwrap().is_some() {}
    assert_eq!(vm.variable_debug("lp").as_deref(), Some("Flag(0)"));
    assert_eq!(vm.variable_debug("kp_space").as_deref(), Some("Flag(0)"));
}

#[test]
fn terminate_sets_flag_and_writable_mouse_does_not_shadow_live_input() {
    let clamp_mouse = expr_ops(&[
        &op_assign(b"@MouseX", &operand_int(300)),
        &op_assign(b"@MouseY", &operand_int(200)),
    ]);
    let read_mouse = expr_ops(&[
        &op_assign(b"mx", &operand_var(b"@MouseX")),
        &op_assign(b"my", &operand_var(b"@MouseY")),
    ]);
    let start = script(&[
        (14, 0, false, &clamp_mouse), // Calc @MouseX = 300; @MouseY = 200
        (14, 0, false, &read_mouse),  // Calc mx = @MouseX; my = @MouseY
        (45, 0, false, &[]),          // Terminate
    ]);
    let exe = archive(&[("main.lsb", 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), "main.lsb").unwrap();
    vm.capture_at("main.lsb", 0).unwrap();
    assert!(!vm.terminated());
    assert_eq!(vm.step().unwrap(), Some(Event::Advance));
    assert_eq!(vm.step().unwrap(), Some(Event::Advance));
    assert_eq!(vm.variable_debug("mx").as_deref(), Some("Integer(300)"));
    assert_eq!(vm.variable_debug("my").as_deref(), Some("Integer(200)"));
    assert_eq!(vm.step().unwrap(), Some(Event::Return));
    assert!(vm.terminated());
    assert_eq!(vm.step().unwrap(), None);

    // Updating mouse from the host after a script write must not be shadowed.
    vm.set_mouse(512, 410);
    vm.capture_at("main.lsb", 1).unwrap();
    assert!(!vm.terminated());
    assert_eq!(vm.step().unwrap(), Some(Event::Advance));
    assert_eq!(vm.variable_debug("mx").as_deref(), Some("Integer(512)"));
    assert_eq!(vm.variable_debug("my").as_deref(), Some("Integer(410)"));
}

#[test]
fn game_load_preserves_status_variables_and_db_locate_tolerates_empty_db() {
    // 0: VarNew global_v (scope 0), 1: VarNew status_v (scope 3)
    // 2: Calc global_v = 10; status_v = 1
    // 3: GameSave(50, "main.lsb", 6, "sys")
    // 4: Calc global_v = 99; status_v = 2; DBClear()
    // 5: GameLoad(50)
    // 6: Label resume -> DBLocate("k", "v") on empty DB returns Flag(0) without error
    let mut game_save = integer(50);
    string(&mut game_save, b"main.lsb");
    word(&mut game_save, 6);
    game_save.extend(text(b"sys"));

    let init_vars = expr_ops(&[
        &op_assign(b"global_v", &operand_int(10)),
        &op_assign(b"status_v", &operand_int(1)),
    ]);
    let mutate_vars = expr_ops(&[
        &op_assign(b"global_v", &operand_int(99)),
        &op_assign(b"status_v", &operand_int(2)),
        &op_func(b"____0", 0x78, &[]), // DBClear
    ]);
    let locate_empty = expr_ops(&[&op_func(
        b"loc_ok",
        0x6a,
        &[&operand_text(b"k"), &operand_text(b"v")],
    )]);
    let mut lbl_resume = Vec::new();
    string(&mut lbl_resume, b"resume");

    let start = script(&[
        (15, 0, false, &var_new(b"global_v", 1, 0)),
        (15, 0, false, &var_new(b"status_v", 1, 3)),
        (14, 0, false, &init_vars),
        (38, 0, false, &game_save),   // GameSave
        (14, 0, false, &mutate_vars), // Calc
        (39, 0, false, &integer(50)), // GameLoad
        (3, 0, false, &lbl_resume),
        (14, 0, false, &locate_empty),
    ]);
    let exe = archive(&[("main.lsb", 1, &start)]);
    let mut vm = Vm::boot(Archive::read_index(Cursor::new(exe)).unwrap(), "main.lsb").unwrap();
    vm.capture_at("main.lsb", 0).unwrap();
    while vm.step().unwrap().is_some() {}

    assert_eq!(
        vm.variable_debug("global_v").as_deref(),
        Some("Integer(10)")
    );
    assert_eq!(vm.variable_debug("status_v").as_deref(), Some("Integer(2)"));
    assert_eq!(vm.variable_debug("loc_ok").as_deref(), Some("Flag(0)"));
}
