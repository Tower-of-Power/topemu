// SPDX-License-Identifier: MPL-2.0
fn desktop(root: &Path) -> Desktop {
    desktop_with_input(root, SdlInput::default())
}

/// A desktop whose library has files only. The titles of the build are taken
/// out, so that a test about files does not change with each family that
/// declares some. A test about them adds its own, or uses
/// [`desktop_as_started`].
fn desktop_with_input<I: input::InputProvider + Clone + 'static>(
    root: &Path,
    input: I,
) -> Desktop<I> {
    let mut app = desktop_as_started(root, input);
    app.library.forget_built_in();
    app.publish_library();
    app
}

/// A desktop as the program starts it, with the titles of the build.
fn desktop_as_started<I: input::InputProvider + Clone + 'static>(
    root: &Path,
    input: I,
) -> Desktop<I> {
    fs::create_dir_all(root).unwrap();
    let mut config = ConfigFile::open(root.join("config.toml")).unwrap();
    // Desktop fixtures use cached indexes or a loopback transport.
    config.settings.library_view.entry("online_database").or_insert(false.into());
    Desktop::new(
        config,
        Folders::legacy(root.to_owned()),
        SdlBackend::default(),
        Err("no audio in tests".into()),
        input,
    )
}
/// An SRAM cartridge that adds one to its first save byte and stops.
fn counter(title: u8) -> Vec<u8> {
    let mut cart = with_sram(synthetic_cartridge(), title);
    cart[0x200..0x214].copy_from_slice(&[
        0x13, 0xfc, 0x00, 0x01, 0x00, 0xa1, 0x30, 0xf1, // move.b #1,$a130f1
        0x52, 0x39, 0x00, 0x20, 0x00, 0x01, // addq.b #1,$200001
        0x4e, 0x72, 0x27, 0x00, // stop #$2700
        0x60, 0xfe, // bra.s *
    ]);
    cart
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn save_of(root: &Path, rom: &[u8]) -> PathBuf {
    root.join("games").join(game_key(rom)).join("save.ram")
}

fn game<I>(app: &mut Desktop<I>) -> &mut Running {
    app.game.as_mut().expect("a game is running")
}
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(2));
    }
}
/// One UI pass of the shell at the default window size.
fn pass(app: &mut Desktop, events: Vec<top_ui::UiEvent>) -> (UiFrame, Vec<ShellCommand>) {
    let time = app.clock.now().as_secs_f64();
    let input = top_ui::UiInput {
        size: [1152, 720],
        scale: 1.,
        time,
        focused: true,
    };
    let (mut frame, output, _) = app.layout(input, false, events);
    frame.textures.clear();
    (frame, output.commands)
}
/// Every command sent so far has taken effect.
fn barrier(app: &mut Desktop<impl input::InputProvider + Clone + 'static>) {
    let done = game(app).core.runtime.inspect(|_, _| ()).unwrap();
    done.recv_timeout(Duration::from_secs(20)).unwrap();
}
