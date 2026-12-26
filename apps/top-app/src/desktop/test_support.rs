// SPDX-License-Identifier: MPL-2.0
pub(super) fn desktop(root: &Path) -> Desktop {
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
fn wait_for(_what: &str, mut done: impl FnMut() -> bool) {
    while !done() {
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
    done.recv()
        .expect("core thread closed before answering barrier");
}

#[path = "../../../../testroms/disc/chd_fixture.rs"]
mod chd_fixture;

pub(super) fn write_disc_formats(
    dir: &Path,
    name: &str,
    tracks: &[Option<&[[u8; 2048]]>],
) -> [std::path::PathBuf; 2] {
    use std::fmt::Write as _;

    const UNIT: usize = 2448;
    let mut cue_text = String::new();
    let mut metadata = Vec::new();
    let mut chd_data = Vec::new();
    for (index, track) in tracks.iter().enumerate() {
        let number = index + 1;
        let member = format!("{name}-{number}.bin");
        let (cue_kind, chd_kind, frames) = if let Some(data) = track {
            write(dir, &member, data.as_flattened());
            for block in *data {
                chd_data.extend_from_slice(block);
                chd_data.resize(chd_data.len() + UNIT - 2048, 0);
            }
            ("MODE1/2048", "MODE1", data.len())
        } else {
            write(dir, &member, &[0; 2352 * 4]);
            chd_data.resize(chd_data.len() + UNIT * 4, 0);
            ("AUDIO", "AUDIO", 4)
        };
        let padding = frames.next_multiple_of(4) - frames;
        chd_data.resize(chd_data.len() + padding * UNIT, 0);
        writeln!(
            cue_text,
            "FILE \"{member}\" BINARY\nTRACK {number:02} {cue_kind}\nINDEX 01 00:00:00",
        )
        .unwrap();
        metadata.push(format!(
            "TRACK:{number} TYPE:{chd_kind} SUBTYPE:NONE FRAMES:{frames} PREGAP:0 PGTYPE:{chd_kind} PGSUB:NONE POSTGAP:0"
        ));
    }
    let cue = write(dir, &format!("{name}.cue"), cue_text.as_bytes());
    let chd = dir.join(format!("{name}.chd"));
    let metadata = metadata.iter().map(String::as_str).collect::<Vec<_>>();
    chd_fixture::synthetic_with_data(&chd, &metadata, &chd_data);
    [cue, chd]
}
