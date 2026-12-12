// SPDX-License-Identifier: MPL-2.0
/// Select TH low and continuously copy port 1's data register to work RAM.
fn pad_reader(title: u8) -> Vec<u8> {
    let mut rom = with_sram(synthetic_cartridge(), title);
    let program = [
        0x13, 0xfc, 0x00, 0x40, 0x00, 0xa1, 0x00, 0x09, // move.b #$40,$a10009
        0x13, 0xfc, 0x00, 0x00, 0x00, 0xa1, 0x00, 0x03, // move.b #0,$a10003
        0x13, 0xf9, 0x00, 0xa1, 0x00, 0x03, 0x00, 0xff, 0x00, 0x00, // move.b $a10003,$ff0000
        0x60, 0xf4, // bra.s to the port read
    ];
    rom[0x200..0x200 + program.len()].copy_from_slice(&program);
    rom
}

/// The bits the emulated 68000 read for the active-low Start and A lines.
fn start_and_a(core: &mut crate::GameRuntime) -> u8 {
    command(core, Command::Pause);
    command(core, Command::RunField);
    core.runtime
        .inspect(|probe, _| {
            let mut byte = [0];
            probe
                .unwrap()
                .peek(top_session::M68K_SPACE, 0x00ff_0000, &mut byte)
                .unwrap();
            byte[0] & 0x30
        })
        .unwrap()
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
}

/// A game's binding layer follows the game through the open flow
/// (reference 342 on reference 341): a game opens with its overrides, a refused switch
/// keeps them, and a switch hands the next game its own layer. A
/// later edit for the running game reaches its runtime.
#[test]
fn a_games_bindings_follow_it_through_open_and_switch() {
    use top_runtime::input::{Button, Port, RowOverride};
    let scratch = Scratch::new("desktop-bindings");
    let root = scratch.0.join("config");
    let space = Control::Key(0x2c);
    let mut keys = input::ScriptedInput::default();
    keys.push(
        0,
        input::ControlChange {
            control: space,
            pressed: true,
        },
    );
    let mut app = desktop_with_input(&root, keys);
    let first_rom = pad_reader(b'A');
    let first = write(&scratch.0, "first.bin", &first_rom);
    let refused_rom = counter(b'B');
    let refused = write(&scratch.0, "refused.bin", &refused_rom);
    let refused_save = save_of(&root, &refused_rom);
    fs::create_dir_all(refused_save.parent().unwrap()).unwrap();
    fs::write(&refused_save, [0]).unwrap();
    let second_rom = pad_reader(b'C');
    let second = write(&scratch.0, "second.bin", &second_rom);

    let first_key = game_key(&first_rom);
    app.config.settings.game_bindings.insert(
        first_key.clone(),
        vec![RowOverride::new(Port::One, Button::Start, vec![space])],
    );
    let global = app.config.settings.bindings.clone();
    let first_layer = app.game_bindings(&first_key);
    assert_ne!(first_layer, global);
    assert!(first_layer.contains(&input::Binding::new(space, Port::One, Button::Start)));

    app.open(&first).unwrap();
    assert_eq!(game(&mut app).key, first_key);
    assert_eq!(app.live_bindings(), first_layer);
    assert_eq!(start_and_a(&mut game(&mut app).core), 0x10, "Start held");

    app.open(&refused).unwrap();
    assert!(app.dialog.take().is_some(), "the refusal is shown");
    assert_eq!(game(&mut app).key, first_key);
    assert_eq!(app.live_bindings(), first_layer);
    assert_eq!(start_and_a(&mut game(&mut app).core), 0x10, "Start held");

    app.open(&second).unwrap();
    assert!(
        app.dialog.is_none(),
        "{:?}",
        app.dialog.as_ref().map(|d| &d.lines)
    );
    let second_key = game_key(&second_rom);
    assert_eq!(game(&mut app).key, second_key);
    assert_eq!(app.live_bindings(), global);
    assert_eq!(start_and_a(&mut game(&mut app).core), 0x30, "both released");

    // An edit in the running game's settings becomes its override and
    // goes to its runtime, not to the game it replaced.
    let mut edited = app.game_bindings(&second_key);
    input::assign(&mut edited, space, Port::One, Button::Y); // Mega Drive A
    app.notice = None; // the tests' missing audio device
    app.store_bindings(Some(&second_key), edited.clone());
    assert!(app.notice.is_none(), "{:?}", app.notice);
    let live = app.live_bindings();
    assert_eq!(live.len(), edited.len());
    assert!(edited.iter().all(|binding| live.contains(binding)));
    assert_eq!(start_and_a(&mut game(&mut app).core), 0x20, "A held");
    assert!(app.config.settings.game_bindings.contains_key(&second_key));
    assert_eq!(app.game_bindings(&first_key), first_layer);
    app.close().unwrap();
}
/// The reference 342 review's case, through the Controls page's store: a game's
/// overrides are stored Up before Start, under a comment. Rebinding
/// Start to the key it already has writes nothing. A real rebind
/// rewrites that row only, and the comments and the Up row stay.
#[cfg(unix)]
#[test]
fn a_rebind_that_changes_nothing_leaves_the_config_alone() {
    use std::os::unix::fs::MetadataExt;
    use top_runtime::input::{Button, Port};
    let scratch = Scratch::new("desktop-config");
    let root = scratch.0.join("config");
    fs::create_dir_all(&root).unwrap();
    let path = root.join("config.toml");
    let source = "# Keep Space on Start for this one.\n\
        version = 1\n\
        \n\
        [[game_bindings.synthetic-game]]\n\
        port = \"One\"\n\
        button = \"Up\"\n\
        controls = [{ Key = 26 }]\n\
        \n\
        # Space starts it.\n\
        [[game_bindings.synthetic-game]]\n\
        port = \"One\"\n\
        button = \"Start\"\n\
        controls = [{ Key = 44 }]\n";
    fs::write(&path, source).unwrap();
    let inode = fs::metadata(&path).unwrap().ino();
    let mut app = desktop(&root);
    let game = "synthetic-game";
    let rebind = |app: &mut Desktop, key| {
        let mut layer = app.game_bindings(game);
        input::assign(&mut layer, Control::Key(key), Port::One, Button::Start);
        app.store_bindings(Some(game), layer);
    };

    rebind(&mut app, 44);
    assert!(app.notice.is_none(), "{:?}", app.notice);
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode, "not rewritten");

    rebind(&mut app, 0x11);
    assert!(app.notice.is_none(), "{:?}", app.notice);
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.starts_with("# Keep Space on Start for this one.\n"));
    let up = written.find("controls = [{ Key = 26 }]").expect(&written);
    let comment = written.find("# Space starts it.").expect(&written);
    let start = written.find("controls = [{ Key = 17 }]").expect(&written);
    assert!(up < comment && comment < start, "{written}");
}
